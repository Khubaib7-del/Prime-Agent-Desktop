//! "Test connection": real requests to the provider with the stored key: one that only succeeds
//! with a valid key (timed: that is the latency shown), for SubQ a 1-token Savant request that
//! shows whether the organization has Savant access, and the provider's model list. Requests go
//! through the system `curl` (Windows ships `%SystemRoot%\System32\curl.exe`, Schannel TLS), with
//! the URL, headers and body handed over on stdin as a curl config, so the key is never on a
//! command line, in a file or in a log. Nothing here is simulated: a failed request reports
//! curl's or the provider's own error, redacted.

use std::{
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{
    model_catalog::{self, Model},
    providers::{ProviderSpec, SUBQ, TestStyle},
    secret::{Secret, redact},
};

/// Most pages read from a paged model list (Anthropic pages at up to 1000 models).
const MAX_PAGES: usize = 20;

/// Whole-request limit per call.
const TIMEOUT_S: u64 = 30;

/// The model SubQ's access probe asks for (the alias the provider entry offers first).
pub const SUBQ_PROBE_MODEL: &str = "subq-savant-latest";

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub ok: bool,
    /// HTTP status of the request that decided the outcome (`None`: it never got one).
    pub status: Option<u16>,
    /// Time to the full response of the key check, as curl measured it.
    pub latency: Option<Duration>,
    pub models: Vec<String>,
    /// One line for the row: what worked or what went wrong.
    pub message: String,
}

/// What a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Succeeds only with a valid key; its time is the latency shown.
    Check,
    /// SubQ: can this key use Savant (a 1-token completion)?
    Access,
    /// The model list (may be public).
    List,
}

/// One HTTP request as a curl config (read by `curl --config -`).
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub role: Role,
    pub url: String,
    pub headers: Vec<String>,
    /// A JSON body makes it a POST.
    pub body: Option<String>,
}

impl Request {
    fn get(role: Role, url: String, headers: Vec<String>) -> Self {
        Self { role, url, headers, body: None }
    }

    /// The config text. Values are double-quoted with `\` and `"` escaped; anything with a line
    /// break is refused (it could smuggle another option).
    pub fn config(&self) -> Result<String, String> {
        fn quote(value: &str) -> Result<String, String> {
            if value.contains(['\n', '\r']) {
                return Err("A request value contains a line break.".into());
            }
            Ok(format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")))
        }
        let mut out = format!("url = {}\n", quote(&self.url)?);
        for header in &self.headers {
            out.push_str(&format!("header = {}\n", quote(header)?));
        }
        if let Some(body) = &self.body {
            out.push_str("header = \"Content-Type: application/json\"\n");
            out.push_str(&format!("data = {}\n", quote(body)?));
        }
        Ok(out)
    }
}

/// The requests a test makes, in order.
pub fn requests(spec: &ProviderSpec, base_url: &str, key: &Secret) -> Vec<Request> {
    let bearer = || vec![format!("Authorization: Bearer {}", key.expose())];
    match spec.test {
        TestStyle::OpenAiModels => vec![Request::get(Role::Check, format!("{base_url}/models"), bearer())],
        TestStyle::Anthropic => vec![Request::get(
            Role::Check,
            format!("{base_url}/models?limit=100"),
            vec![format!("x-api-key: {}", key.expose()), "anthropic-version: 2023-06-01".into()],
        )],
        TestStyle::OpenRouter => vec![
            Request::get(Role::Check, format!("{base_url}/key"), bearer()),
            Request::get(Role::List, format!("{base_url}/models"), bearer()),
        ],
        TestStyle::Subq => vec![
            Request::get(Role::Check, format!("{base_url}/files"), bearer()),
            Request {
                role: Role::Access,
                url: format!("{base_url}/chat/completions"),
                headers: bearer(),
                body: Some(
                    serde_json::json!({
                        "model": SUBQ_PROBE_MODEL,
                        "messages": [{ "role": "user", "content": "ping" }],
                        "max_tokens": 1,
                        "reasoning_effort": "low",
                    })
                    .to_string(),
                ),
            },
            Request::get(Role::List, format!("{base_url}/models"), bearer()),
        ],
    }
}

/// The marker that separates the body from curl's `--write-out` trailer.
const TRAILER: &str = "\n@@prime-desktop@@ ";

pub(crate) fn curl() -> std::path::PathBuf {
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        let system = std::path::PathBuf::from(root).join("System32").join("curl.exe");
        if system.is_file() {
            return system;
        }
    }
    "curl".into()
}

/// One request: `(status, seconds, body)`.
fn run(request: &Request, secrets: &[&Secret]) -> Result<(u16, f64, String), String> {
    let config = request.config()?;
    let mut command = Command::new(curl());
    command
        .args([
            "--silent",
            "--show-error",
            "--max-time",
            &TIMEOUT_S.to_string(),
            "--header",
            "Accept: application/json",
            "--write-out",
            &format!("{TRAILER}%{{http_code}} %{{time_total}}"),
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().map_err(|error| format!("could not start curl ({error})"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(config.as_bytes())
            .map_err(|error| format!("could not hand the request to curl ({error})"))?;
    }
    let output = child.wait_with_output().map_err(|error| format!("curl failed ({error})"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = redact(String::from_utf8_lossy(&output.stderr).trim(), secrets);
    let Some((body, trailer)) = stdout.rsplit_once(TRAILER) else {
        return Err(if stderr.is_empty() { "curl returned nothing".into() } else { stderr });
    };
    let mut fields = trailer.split_whitespace();
    let status: u16 = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let seconds: f64 = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0.);
    if status == 0 {
        return Err(if stderr.is_empty() { "the request did not complete".into() } else { stderr });
    }
    Ok((status, seconds, body.to_owned()))
}

/// Model ids from an OpenAI-style list (`{"data":[{"id":…}]}`) or a bare array.
pub fn model_ids(body: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    let list = value.get("data").unwrap_or(&value);
    let mut ids: Vec<String> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("id").and_then(Value::as_str).or(item.as_str()))
        .map(str::to_owned)
        .collect();
    ids.dedup();
    ids
}

/// The provider's own error text (`{"error":{"message","code"}}`, `{"error":"…"}`, `{"message"}`).
pub fn error_text(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    let error = value.get("error").unwrap_or(&value);
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .or(error.as_str())?
        .trim()
        .to_owned();
    let code = error.get("code").and_then(Value::as_str);
    Some(match code {
        Some(code) if !message.contains(code) => format!("{message} ({code})"),
        _ => message,
    })
}

fn failure(status: u16, body: &str, secrets: &[&Secret]) -> String {
    let lead = match status {
        401 => "The key was rejected",
        403 => "The key works but this access is not allowed",
        404 => "That address has no such endpoint",
        429 => "Rate limited",
        500..=599 => "The provider had an error",
        _ => "The request failed",
    };
    match error_text(body).map(|text| redact(&text, secrets)) {
        Some(detail) => format!("{lead} (HTTP {status}): {detail}"),
        None => format!("{lead} (HTTP {status})."),
    }
}

/// Folds the replies (role, status, seconds, body) into one outcome. Separate from the network
/// so it is tested.
pub fn judge(spec: &ProviderSpec, replies: &[(Role, u16, f64, &str)], secrets: &[&Secret]) -> Outcome {
    let mut outcome = Outcome { ok: false, status: None, latency: None, models: Vec::new(), message: String::new() };
    let mut notes: Vec<String> = Vec::new();
    for &(role, status, seconds, body) in replies {
        let fine = (200..300).contains(&status);
        match role {
            Role::Check => {
                outcome.status = Some(status);
                outcome.latency = Some(Duration::from_secs_f64(seconds.max(0.)));
                if !fine {
                    outcome.message = failure(status, body, secrets);
                    return outcome;
                }
                if spec.test != TestStyle::OpenRouter && spec.test != TestStyle::Subq {
                    outcome.models = model_ids(body);
                }
            }
            Role::Access => {
                if fine {
                    notes.push(format!("{SUBQ_PROBE_MODEL} answered"));
                } else {
                    outcome.status = Some(status);
                    outcome.message = format!("Key accepted, but {SUBQ_PROBE_MODEL}: {}", failure(status, body, secrets));
                    if status == 403 {
                        outcome.message.push_str(" Savant is early access and enabled per organization: request access at subq.ai.");
                    }
                    return outcome;
                }
            }
            Role::List => {
                if fine {
                    outcome.models = model_ids(body);
                } else if status == 0 {
                    notes.push("the model list could not be fetched".into());
                } else {
                    notes.push(format!("the model list failed (HTTP {status})"));
                }
            }
        }
    }
    outcome.ok = true;
    let mut message = match outcome.models.len() {
        0 => "Connected".to_owned(),
        1 => "Connected · 1 model".to_owned(),
        n => format!("Connected · {n} models"),
    };
    if spec.id == SUBQ && !outcome.models.is_empty() {
        // Snap is the Decisions API, not Chat Completions: Prime Agent cannot run on it.
        outcome.models.retain(|id| id.starts_with("subq-savant"));
        message = format!("Connected · {} Savant models", outcome.models.len());
    }
    for note in notes {
        message.push_str(" · ");
        message.push_str(&note);
    }
    outcome.message = message;
    outcome
}

/// Runs the test (blocking; call it off the UI thread).
pub fn test(spec: &ProviderSpec, base_url: &str, key: &Secret) -> Outcome {
    let secrets = [key];
    let mut replies: Vec<(Role, u16, f64, String)> = Vec::new();
    for request in requests(spec, base_url, key) {
        let started = Instant::now();
        match run(&request, &secrets) {
            Ok((status, seconds, body)) => {
                let stop = request.role != Role::List && !(200..300).contains(&status);
                replies.push((request.role, status, seconds, body));
                if stop {
                    break;
                }
            }
            // A list that cannot be fetched does not undo a passed key check.
            Err(_) if request.role == Role::List => replies.push((Role::List, 0, 0., String::new())),
            Err(error) => {
                return Outcome {
                    ok: false,
                    status: None,
                    latency: Some(started.elapsed()),
                    models: Vec::new(),
                    message: format!("Could not reach {}: {}", host(&request.url), redact(&error, &secrets)),
                };
            }
        }
    }
    let borrowed: Vec<(Role, u16, f64, &str)> =
        replies.iter().map(|(role, status, seconds, body)| (*role, *status, *seconds, body.as_str())).collect();
    judge(spec, &borrowed, &secrets)
}

/// The request for one page of the provider's whole model list (`after`: Anthropic's paging
/// cursor). OpenRouter's and SubQ's lists are public; the key goes along when there is one.
pub fn list_request(spec: &ProviderSpec, base_url: &str, key: Option<&Secret>, after: Option<&str>) -> Request {
    match spec.test {
        TestStyle::Anthropic => {
            let mut url = format!("{base_url}/models?limit=1000");
            if let Some(after) = after {
                url.push_str("&after_id=");
                url.push_str(after);
            }
            let mut headers: Vec<String> = key.map(|k| format!("x-api-key: {}", k.expose())).into_iter().collect();
            headers.push("anthropic-version: 2023-06-01".into());
            Request::get(Role::List, url, headers)
        }
        _ => Request::get(
            Role::List,
            format!("{base_url}/models"),
            key.map(|k| format!("Authorization: Bearer {}", k.expose())).into_iter().collect(),
        ),
    }
}

/// Fetches the provider's full model list (blocking; call it off the UI thread). Every model
/// comes from the provider's answer; a failure is the provider's or curl's own error, redacted.
pub fn list_models(spec: &ProviderSpec, base_url: &str, key: Option<&Secret>) -> Result<Vec<Model>, String> {
    let secrets: Vec<&Secret> = key.into_iter().collect();
    let mut models: Vec<Model> = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let request = list_request(spec, base_url, key, after.as_deref());
        let (status, _, body) = run(&request, &secrets)
            .map_err(|error| format!("Could not reach {}: {error}", host(&request.url)))?;
        if !(200..300).contains(&status) {
            return Err(failure(status, &body, &secrets));
        }
        for model in model_catalog::parse(&body)? {
            if !models.iter().any(|seen| seen.id == model.id) {
                models.push(model);
            }
        }
        match model_catalog::next_page(&body) {
            Some(next) if spec.test == TestStyle::Anthropic && after.as_deref() != Some(next.as_str()) => after = Some(next),
            _ => break,
        }
    }
    Ok(models)
}

fn host(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::spec;

    fn key() -> Secret {
        Secret::parse("sk-test-SECRET-0123456789").unwrap()
    }

    /// docs.subq.ai Models API sample (also what api.subq.ai/v1/models returned on 2026-12-04).
    const SUBQ_MODELS: &str = r#"{"object":"list","data":[{"id":"subq-savant-1.4","name":"SubQ Savant 1.4","object":"model","created":0,"owned_by":"subquadratic"},{"id":"subq-savant-latest","object":"model"},{"id":"subq-snap-1.2","object":"model"}]}"#;

    #[test]
    fn the_key_only_travels_in_the_stdin_config() {
        let k = key();
        let reqs = requests(spec("openai").unwrap(), "https://api.openai.com/v1", &k);
        assert_eq!(reqs.len(), 1);
        assert_eq!(
            reqs[0].config().unwrap(),
            "url = \"https://api.openai.com/v1/models\"\nheader = \"Authorization: Bearer sk-test-SECRET-0123456789\"\n"
        );
        let a = requests(spec("anthropic").unwrap(), "https://api.anthropic.com/v1", &k);
        assert!(a[0].headers.iter().any(|h| h.starts_with("x-api-key: ")));
        assert!(a[0].headers.iter().any(|h| h == "anthropic-version: 2023-06-01"));
        let o = requests(spec("openrouter").unwrap(), "https://openrouter.ai/api/v1", &k);
        assert_eq!(o.iter().map(|r| (r.role, r.url.as_str())).collect::<Vec<_>>(), [
            (Role::Check, "https://openrouter.ai/api/v1/key"),
            (Role::List, "https://openrouter.ai/api/v1/models")
        ]);
    }

    #[test]
    fn subq_checks_the_key_then_savant_then_lists() {
        let k = key();
        let reqs = requests(spec(SUBQ).unwrap(), "https://api.subq.ai/v1", &k);
        let urls: Vec<_> = reqs.iter().map(|r| (r.role, r.url.as_str())).collect();
        assert_eq!(urls, [
            (Role::Check, "https://api.subq.ai/v1/files"),
            (Role::Access, "https://api.subq.ai/v1/chat/completions"),
            (Role::List, "https://api.subq.ai/v1/models"),
        ]);
        let probe = reqs[1].config().unwrap();
        assert!(probe.contains("header = \"Content-Type: application/json\""));
        assert!(probe.contains(r#"data = "{\"max_tokens\":1,"#) || probe.contains(r#"\"max_tokens\":1"#));
        assert!(probe.contains(SUBQ_PROBE_MODEL));
        // No temperature (Savant rejects anything but 1).
        assert!(!probe.contains("temperature"));
    }

    #[test]
    fn model_list_requests_page_anthropic_and_carry_the_key_only_when_there_is_one() {
        let k = key();
        let first = list_request(spec("anthropic").unwrap(), "https://api.anthropic.com/v1", Some(&k), None);
        assert_eq!(first.url, "https://api.anthropic.com/v1/models?limit=1000");
        assert_eq!(first.headers[0], "x-api-key: sk-test-SECRET-0123456789");
        let next = list_request(spec("anthropic").unwrap(), "https://api.anthropic.com/v1", Some(&k), Some("claude-3-5-haiku-20241022"));
        assert_eq!(next.url, "https://api.anthropic.com/v1/models?limit=1000&after_id=claude-3-5-haiku-20241022");
        let open = list_request(spec("openrouter").unwrap(), "https://openrouter.ai/api/v1", None, None);
        assert_eq!((open.url.as_str(), open.headers.len()), ("https://openrouter.ai/api/v1/models", 0));
        let subq = list_request(spec(SUBQ).unwrap(), "https://api.subq.ai/v1", Some(&k), None);
        assert_eq!(subq.config().unwrap(), "url = \"https://api.subq.ai/v1/models\"\nheader = \"Authorization: Bearer sk-test-SECRET-0123456789\"\n");
    }

    #[test]
    fn config_values_cannot_inject_options() {
        let bad = Request::get(Role::Check, "https://x/\nurl = \"https://evil\"".into(), vec![]);
        assert!(bad.config().is_err());
        let quoted = Request::get(Role::Check, "https://x/\"a\\b".into(), vec![]);
        assert_eq!(quoted.config().unwrap(), "url = \"https://x/\\\"a\\\\b\"\n");
    }

    #[test]
    fn model_lists_parse_from_real_shapes() {
        assert_eq!(model_ids(SUBQ_MODELS), ["subq-savant-1.4", "subq-savant-latest", "subq-snap-1.2"]);
        assert_eq!(model_ids(r#"["a","b"]"#), ["a", "b"]);
        assert!(model_ids("<html>").is_empty());
    }

    #[test]
    fn subq_outcomes() {
        let k = key();
        let subq = spec(SUBQ).unwrap();
        let ok = judge(
            subq,
            &[(Role::Check, 200, 0.212, r#"{"data":[]}"#), (Role::Access, 200, 1.4, "{}"), (Role::List, 200, 0.1, SUBQ_MODELS)],
            &[&k],
        );
        assert!(ok.ok);
        assert_eq!(ok.latency, Some(Duration::from_millis(212)));
        assert_eq!(ok.models, ["subq-savant-1.4", "subq-savant-latest"]);
        assert_eq!(ok.message, "Connected · 2 Savant models · subq-savant-latest answered");
        // A bad key stops at the check (what api.subq.ai/v1/files answers a made-up key).
        let denied = judge(
            subq,
            &[(Role::Check, 401, 0.16, r#"{"error":{"message":"Invalid API key.","type":"authentication_error","code":"invalid_api_key"}}"#)],
            &[&k],
        );
        assert!(!denied.ok);
        assert_eq!(denied.message, "The key was rejected (HTTP 401): Invalid API key. (invalid_api_key)");
        // Savant not enabled for the organization.
        let gated = judge(
            subq,
            &[(Role::Check, 200, 0.2, "{}"), (Role::Access, 403, 0.2, r#"{"error":{"message":"Model not allowed","code":"model_not_allowed"}}"#)],
            &[&k],
        );
        assert!(!gated.ok);
        assert_eq!(gated.status, Some(403));
        assert!(gated.message.contains("model_not_allowed"));
        assert!(gated.message.contains("request access"));
    }

    #[test]
    fn errors_never_carry_the_key() {
        let k = key();
        let openai = spec("openai").unwrap();
        let out = judge(
            openai,
            &[(Role::Check, 401, 0.05, r#"{"error":{"message":"Invalid API key sk-test-SECRET-0123456789","code":"invalid_api_key"}}"#)],
            &[&k],
        );
        assert!(out.message.starts_with("The key was rejected (HTTP 401)"));
        assert!(!out.message.contains(k.expose()), "{}", out.message);
        assert!(out.message.contains("[redacted]"));
        let listed = judge(openai, &[(Role::Check, 200, 0.3, r#"{"data":[{"id":"gpt-5"}]}"#)], &[&k]);
        assert_eq!((listed.ok, listed.models.as_slice(), listed.message.as_str()), (true, &["gpt-5".to_owned()][..], "Connected · 1 model"));
    }
}
