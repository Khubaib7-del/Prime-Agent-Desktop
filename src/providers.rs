//! Model providers: the catalog the Providers settings page lists, the app's non-secret provider
//! settings (`%LOCALAPPDATA%\Prime Agent Desktop\providers.json`), the provider entries the app
//! keeps in Prime Agent's own `models.json`, and the environment a Prime Agent child gets.
//!
//! How Prime Agent finds providers (docs/providers.md has the sources):
//! - Built-in providers (Prime Inference, OpenAI, Anthropic, OpenRouter) read their key from a
//!   fixed env var (`pa-ai/src/env_api_keys.rs`), so the app only sets that var on the child.
//! - Anything else is a custom provider in `~/.prime/agent/models.json` (`pa-core` `models/custom.rs`):
//!   `baseUrl`, `api: "openai-completions"`, `models[]`, and an `apiKey` that is resolved as an
//!   env var name first (`auth/resolve_config_value.rs`). The app writes the env var's *name*
//!   there, never a key, and sets the var on the child.
//! - The ACP child forwards its whole environment to the session worker on `create`
//!   (`pa-types` `daemon/launch_env.rs`), so a key set on the child reaches the worker that calls
//!   the provider even when the Prime Agent daemon was already running.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{
    brands,
    model_catalog::{self, Model},
    secret::{KeyStore, Secret},
};

/// How "Test connection" talks to a provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestStyle {
    /// `GET {base}/models` with `Authorization: Bearer`.
    OpenAiModels,
    /// `GET https://api.anthropic.com/v1/models` with `x-api-key` and `anthropic-version`.
    Anthropic,
    /// `GET {base}/key` (checks the key; `/models` itself is public), then `GET {base}/models`.
    OpenRouter,
    /// SubQ: `/models` is public and accepts any key, so the key is checked on `GET {base}/files`,
    /// Savant access with a 1-token Chat Completions request, then `GET {base}/models` lists.
    Subq,
}

/// One row of the Providers page.
#[derive(Debug)]
pub struct ProviderSpec {
    /// Prime Agent's provider id (and the Credential Manager suffix).
    pub id: &'static str,
    pub name: &'static str,
    pub blurb: &'static str,
    /// The env var the Prime Agent child reads the key from.
    pub env: &'static str,
    /// API root; empty for the custom endpoint (the user sets it).
    pub base_url: &'static str,
    pub test: TestStyle,
    /// Defined by the app in `models.json` (not built into Prime Agent).
    pub models_json: bool,
    /// Its brand logo (`crate::brands`), drawn in the brand's own colours.
    pub logo: &'static str,
    /// Where to create a key.
    pub keys_url: &'static str,
    /// Models offered before a connection test has listed the real ones.
    pub suggested: &'static [&'static str],
}

pub const SUBQ: &str = "subq";
pub const CUSTOM: &str = "openai-compatible";

/// SubQ's Chat Completions root (docs.subq.ai FAQ and coding-agents cookbook).
pub const SUBQ_BASE_URL: &str = "https://api.subq.ai/v1";

pub static PROVIDERS: &[ProviderSpec] = &[
    ProviderSpec {
        id: SUBQ,
        name: "SubQ",
        blurb: "Subquadratic's SubQ Savant: 4M-token context, OpenAI-compatible Chat Completions.",
        env: "SUBQ_API_KEY",
        base_url: SUBQ_BASE_URL,
        test: TestStyle::Subq,
        models_json: true,
        logo: brands::SUBQ,
        keys_url: "https://console.subq.ai",
        suggested: &["subq-savant-latest", "subq-savant-1.4"],
    },
    ProviderSpec {
        id: "prime-inference",
        name: "Prime Inference",
        blurb: "Prime Intellect's hosted models.",
        env: "PRIME_API_KEY",
        base_url: "https://api.pinference.ai/api/v1",
        test: TestStyle::OpenAiModels,
        models_json: false,
        logo: brands::PRIME_INTELLECT,
        keys_url: "https://app.primeintellect.ai",
        suggested: &[],
    },
    ProviderSpec {
        id: "openai",
        name: "OpenAI",
        blurb: "GPT models through the OpenAI API.",
        env: "OPENAI_API_KEY",
        base_url: "https://api.openai.com/v1",
        test: TestStyle::OpenAiModels,
        models_json: false,
        logo: brands::OPENAI,
        keys_url: "https://platform.openai.com/api-keys",
        suggested: &[],
    },
    ProviderSpec {
        id: "anthropic",
        name: "Anthropic",
        blurb: "Claude models through the Anthropic API.",
        env: "ANTHROPIC_API_KEY",
        base_url: "https://api.anthropic.com/v1",
        test: TestStyle::Anthropic,
        models_json: false,
        logo: brands::ANTHROPIC,
        keys_url: "https://console.anthropic.com/settings/keys",
        suggested: &[],
    },
    ProviderSpec {
        id: "openrouter",
        name: "OpenRouter",
        blurb: "Hundreds of models behind one key.",
        env: "OPENROUTER_API_KEY",
        base_url: "https://openrouter.ai/api/v1",
        test: TestStyle::OpenRouter,
        models_json: false,
        logo: brands::OPENROUTER,
        keys_url: "https://openrouter.ai/settings/keys",
        suggested: &[],
    },
    ProviderSpec {
        id: CUSTOM,
        name: "Custom endpoint",
        blurb: "Any OpenAI-compatible Chat Completions server (vLLM, LM Studio, a gateway).",
        env: "PRIME_DESKTOP_CUSTOM_API_KEY",
        base_url: "",
        test: TestStyle::OpenAiModels,
        models_json: true,
        logo: brands::CUSTOM_ENDPOINT,
        keys_url: "",
        suggested: &[],
    },
];

pub fn spec(id: &str) -> Option<&'static ProviderSpec> {
    PROVIDERS.iter().find(|spec| spec.id == id)
}

/// Where a provider's key comes from right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyState {
    /// In Credential Manager; the hint is `••••abcd`.
    Stored(String),
    /// Not stored, but the app itself was started with the env var set (the child inherits it).
    Environment,
    Missing,
}

impl KeyState {
    pub fn connected(&self) -> bool {
        !matches!(self, KeyState::Missing)
    }
}

pub fn key_state(store: &dyn KeyStore, spec: &ProviderSpec) -> Result<KeyState, String> {
    if let Some(secret) = store.get(spec.id)? {
        return Ok(KeyState::Stored(secret.hint()));
    }
    Ok(if std::env::var_os(spec.env).is_some_and(|v| !v.is_empty()) {
        KeyState::Environment
    } else {
        KeyState::Missing
    })
}

// ── providers.json ──

/// Non-secret settings for one provider.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderSettings {
    /// API root override (the custom endpoint's only source of one).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Model ids: the custom endpoint's list, or the last list a connection test returned.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// Models the user switched away from their default (`model_catalog::default_enabled`):
    /// `true` turns one on, `false` off.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub toggles: BTreeMap<String, bool>,
}

/// The model new sessions switch to once Prime Agent offers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultModel {
    pub provider: String,
    pub model: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProvidersFile {
    pub providers: BTreeMap<String, ProviderSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_model: Option<DefaultModel>,
    /// `models.json` provider keys this app wrote (it never edits one it did not write).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub managed: Vec<String>,
}

/// Most model ids remembered per provider (OpenRouter lists hundreds).
pub const MODEL_CAP: usize = 400;

impl ProvidersFile {
    pub fn path() -> io::Result<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|dir| dir.join("Prime Agent Desktop").join("providers.json"))
            .ok_or_else(|| io::Error::other("Windows local application data is unavailable."))
    }

    pub fn load() -> io::Result<Self> {
        Self::load_from(&Self::path()?)
    }

    pub fn load_from(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_to(&Self::path()?)
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn settings(&self, id: &str) -> ProviderSettings {
        self.providers.get(id).cloned().unwrap_or_default()
    }

    pub fn settings_mut(&mut self, id: &str) -> &mut ProviderSettings {
        self.providers.entry(id.to_owned()).or_default()
    }

    /// The API root a provider is called at (`None`: the custom endpoint has none yet).
    pub fn base_url(&self, spec: &ProviderSpec) -> Option<String> {
        let configured = self.settings(spec.id).base_url.filter(|url| !url.trim().is_empty());
        configured
            .or_else(|| (!spec.base_url.is_empty()).then(|| spec.base_url.to_owned()))
            .map(|url| url.trim().trim_end_matches('/').to_owned())
    }

    /// Models to offer in the default-model picker, in order, without repeats or the ones the
    /// user switched off.
    pub fn models(&self, spec: &ProviderSpec) -> Vec<String> {
        let settings = self.settings(spec.id);
        let mut out: Vec<String> = Vec::new();
        for id in spec.suggested.iter().map(|id| (*id).to_owned()).chain(settings.models.iter().cloned()) {
            if !id.is_empty() && !out.contains(&id) && settings.toggles.get(&id) != Some(&false) {
                out.push(id);
            }
        }
        out
    }

    /// Whether `model` is switched on for `provider` (the user's choice, else its default).
    pub fn model_enabled(&self, provider: &str, model: &Model) -> bool {
        self.providers
            .get(provider)
            .and_then(|settings| settings.toggles.get(&model.id).copied())
            .unwrap_or_else(|| model_catalog::default_enabled(model))
    }

    /// Switches `model` on or off; a choice equal to the default is not stored.
    pub fn set_model_enabled(&mut self, provider: &str, model: &Model, on: bool) {
        let toggles = &mut self.settings_mut(provider).toggles;
        if on == model_catalog::default_enabled(model) {
            toggles.remove(&model.id);
        } else {
            toggles.insert(model.id.clone(), on);
        }
    }

    /// The user switched this model off (the composer's model menu leaves it out).
    pub fn model_switched_off(&self, provider: &str, model: &str) -> bool {
        self.providers.get(provider).is_some_and(|settings| settings.toggles.get(model) == Some(&false))
    }

    /// Remembers the models a test listed (the custom endpoint keeps its own typed list).
    pub fn remember_models(&mut self, id: &str, mut models: Vec<String>) {
        if id == CUSTOM {
            return;
        }
        models.truncate(MODEL_CAP);
        self.settings_mut(id).models = models;
    }
}

/// `a, b c` → `["a", "b", "c"]` (the custom endpoint's model list as typed).
pub fn parse_model_list(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for id in text.split(|c: char| c == ',' || c.is_whitespace()).filter(|id| !id.is_empty()) {
        if !out.iter().any(|seen| seen == id) {
            out.push(id.to_owned());
        }
    }
    out
}

/// Accepts `http(s)://host[...]` only.
pub fn valid_base_url(text: &str) -> bool {
    url::Url::parse(text.trim())
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temporary, bytes)?;
    fs::rename(temporary, path)
}

// ── Prime Agent's models.json ──

/// Prime Agent's agent dir: `PRIME_AGENT_CODING_AGENT_DIR`, else `~/.prime/agent`
/// (`pa-cli/src/config.rs`).
pub fn agent_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("PRIME_AGENT_CODING_AGENT_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var_os("USERPROFILE")
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var_os("HOME").filter(|h| !h.is_empty()))?;
    Some(PathBuf::from(home).join(".prime").join("agent"))
}

pub fn models_json_path() -> Option<PathBuf> {
    agent_dir().map(|dir| dir.join("models.json"))
}

/// The `models.json` provider entry for an app-defined provider, or `None` when it cannot be
/// written yet (the custom endpoint without a base URL or models).
pub fn models_json_entry(spec: &ProviderSpec, file: &ProvidersFile) -> Option<Value> {
    match spec.id {
        SUBQ => Some(subq_entry(&file.base_url(spec)?)),
        CUSTOM => {
            let base_url = file.base_url(spec).filter(|url| valid_base_url(url))?;
            let models = file.settings(CUSTOM).models;
            if models.is_empty() {
                return None;
            }
            Some(json!({
                "name": "Custom endpoint",
                "baseUrl": base_url,
                "api": "openai-completions",
                "apiKey": spec.env,
                "models": models.iter().map(|id| json!({ "id": id, "name": id })).collect::<Vec<_>>(),
            }))
        }
        _ => None,
    }
}

/// SubQ Savant over Chat Completions (docs.subq.ai: Models, Chat Completions API):
/// - 4M-token context shared by input and output; max_tokens above 16k recommended.
/// - Reasoning is always on: `reasoning_effort` takes `low`, `high` (default) or `max`; `none` is
///   a 400. The level map offers exactly Prime Agent's `low`, `high` and `max`; `null` marks the
///   rest unsupported (`pa-types` `get_supported_thinking_levels`), so `off` is never sent and
///   Prime Agent's `medium` clamps up to `high`.
/// - Roles are system/user/assistant/tool (no `developer`), `max_tokens` not
///   `max_completion_tokens`, and `store` is not a documented field.
/// - Pricing per 1M tokens: input $0.10, cached input $0.01, output $0.50.
fn subq_entry(base_url: &str) -> Value {
    let model = |id: &str, name: &str| {
        json!({
            "id": id,
            "name": name,
            "reasoning": true,
            "thinkingLevelMap": {
                "off": null,
                "minimal": null,
                "low": "low",
                "medium": null,
                "high": "high",
                "xhigh": null,
                "max": "max"
            },
            "input": ["text", "image"],
            "contextWindow": 4_000_000,
            "maxTokens": 128_000,
            "cost": { "input": 0.10, "output": 0.50, "cacheRead": 0.01, "cacheWrite": 0.0 }
        })
    };
    json!({
        "name": "SubQ",
        "baseUrl": base_url,
        "api": "openai-completions",
        "apiKey": "SUBQ_API_KEY",
        "compat": {
            "supportsStore": false,
            "supportsDeveloperRole": false,
            "supportsReasoningEffort": true,
            "maxTokensField": "max_tokens",
            "thinkingFormat": "openai"
        },
        "models": [
            model("subq-savant-latest", "SubQ Savant (latest)"),
            model("subq-savant-1.4", "SubQ Savant 1.4")
        ]
    })
}

/// Drops `//` comments and trailing commas outside strings (Prime Agent accepts both in
/// `models.json`; serde_json does not).
pub fn strip_jsonc(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let (mut in_string, mut escaped, mut i) = (false, false, 0);
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '/' if chars.get(i + 1) == Some(&'/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            ',' => {
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                if !matches!(chars.get(j), Some('}' | ']')) {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

/// The `models.json` text after setting `set` and removing `remove`, keeping every other
/// provider and top-level key. `existing` may be missing or empty.
pub fn merge_models_json(
    existing: Option<&str>,
    set: &[(&str, Value)],
    remove: &[&str],
) -> Result<String, String> {
    let mut root = match existing.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => serde_json::from_str::<Value>(&strip_jsonc(text))
            .map_err(|error| format!("models.json is not valid JSON: {error}"))?,
        None => json!({}),
    };
    let root_map = root
        .as_object_mut()
        .ok_or("models.json must hold a JSON object.")?;
    let providers = root_map
        .entry("providers")
        .or_insert_with(|| Value::Object(Map::new()));
    let providers = providers
        .as_object_mut()
        .ok_or("models.json \"providers\" must be an object.")?;
    for id in remove {
        providers.remove(*id);
    }
    for (id, entry) in set {
        providers.insert((*id).to_owned(), entry.clone());
    }
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

/// What syncing `models.json` did, for the settings page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sync {
    Unchanged,
    Written,
    /// `models.json` already defines this provider and the app did not write it: left alone.
    Foreign(String),
}

/// Brings the app-defined providers in `models.json` in line with which keys exist: an entry
/// for each one with a key (stored or in the environment), none for the rest. Only entries the
/// app wrote (`file.managed`) are ever replaced or removed. A file with comments is backed up
/// once to `models.json.desktop-backup` before the first rewrite (rewriting drops comments).
pub fn sync_models_json(
    path: &Path,
    file: &mut ProvidersFile,
    connected: &dyn Fn(&ProviderSpec) -> bool,
) -> Result<Vec<Sync>, String> {
    let existing = match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("Reading {}: {error}", path.display())),
    };
    let current: Map<String, Value> = match existing.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(text) => serde_json::from_str::<Value>(&strip_jsonc(text))
            .map_err(|error| format!("{} is not valid JSON: {error}", path.display()))?
            .get("providers")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default(),
        None => Map::new(),
    };
    let mut set: Vec<(&str, Value)> = Vec::new();
    let mut remove: Vec<&str> = Vec::new();
    let mut notes = Vec::new();
    for spec in PROVIDERS.iter().filter(|spec| spec.models_json) {
        let ours = file.managed.iter().any(|id| id == spec.id);
        let present = current.get(spec.id);
        if present.is_some() && !ours {
            notes.push(Sync::Foreign(spec.id.to_owned()));
            continue;
        }
        let wanted = connected(spec).then(|| models_json_entry(spec, file)).flatten();
        match (wanted, present) {
            (Some(entry), Some(now)) if *now == entry => {}
            (Some(entry), _) => set.push((spec.id, entry)),
            (None, Some(_)) => remove.push(spec.id),
            (None, None) => {}
        }
    }
    if set.is_empty() && remove.is_empty() {
        notes.push(Sync::Unchanged);
        return Ok(notes);
    }
    let text = merge_models_json(existing.as_deref(), &set, &remove)?;
    if let Some(old) = &existing
        && strip_jsonc(old) != *old
    {
        let backup = path.with_extension("json.desktop-backup");
        if !backup.exists() {
            fs::write(&backup, old).map_err(|e| format!("Backing up models.json: {e}"))?;
        }
    }
    write_atomic(path, text.as_bytes()).map_err(|e| format!("Writing {}: {e}", path.display()))?;
    for (id, _) in &set {
        if !file.managed.iter().any(|m| m == id) {
            file.managed.push((*id).to_owned());
        }
    }
    file.managed.retain(|id| !remove.contains(&id.as_str()));
    notes.push(Sync::Written);
    Ok(notes)
}

/// At launch: loads providers.json and brings `models.json` in line with the stored keys (a
/// key saved last time keeps its SubQ entry even if `models.json` was deleted since). Returns
/// a problem worth showing, if any.
pub fn sync_at_launch(store: &dyn KeyStore) -> Option<String> {
    let mut file = ProvidersFile::load().ok()?;
    let path = models_json_path()?;
    let before = file.managed.clone();
    let connected = |spec: &ProviderSpec| key_state(store, spec).is_ok_and(|state| state.connected());
    match sync_models_json(&path, &mut file, &connected) {
        Ok(_) if file.managed != before => file.save().err().map(|e| format!("providers.json · {e}")),
        Ok(_) => None,
        Err(error) => Some(error),
    }
}

// ── the Prime Agent child's environment ──

/// `(env var, key)` for every provider with a key in the store. Read when a session starts,
/// handed to `Command::env` and nowhere else.
pub fn agent_env(store: &dyn KeyStore) -> Vec<(&'static str, Secret)> {
    PROVIDERS
        .iter()
        .filter_map(|spec| Some((spec.env, store.get(spec.id).ok().flatten()?)))
        .collect()
}

// ── default model ──

/// Prime Agent's ACP model value: the JSON pair `["provider","model-id"]`
/// (`pa-daemon/src/acp/config_options.rs` `model_value`).
#[cfg_attr(not(test), allow(dead_code))]
pub fn model_value(provider: &str, model: &str) -> String {
    serde_json::to_string(&[provider, model]).unwrap_or_default()
}

/// The `[provider, model]` pair a model value names, if it is one.
pub fn parse_model_value(value: &str) -> Option<(String, String)> {
    let pair: Vec<String> = serde_json::from_str(value).ok()?;
    match pair.as_slice() {
        [provider, model] => Some((provider.clone(), model.clone())),
        _ => None,
    }
}

/// The offered value for `default`, matched by meaning rather than spelling.
pub fn find_model_value<'a>(values: impl IntoIterator<Item = &'a str>, default: &DefaultModel) -> Option<&'a str> {
    values.into_iter().find(|value| {
        parse_model_value(value).is_some_and(|(p, m)| p == default.provider && m == default.model)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::MemoryStore;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pad-providers-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn catalog_lists_subq_first_and_ids_are_unique() {
        assert_eq!(PROVIDERS[0].id, SUBQ);
        assert_eq!(PROVIDERS.last().unwrap().id, CUSTOM);
        let mut ids: Vec<_> = PROVIDERS.iter().map(|s| s.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), PROVIDERS.len());
        // Built-ins use Prime Agent's own env var names (pa-ai env_api_keys.rs).
        assert_eq!(spec("openai").unwrap().env, "OPENAI_API_KEY");
        assert_eq!(spec("prime-inference").unwrap().env, "PRIME_API_KEY");
        assert_eq!(spec("openrouter").unwrap().env, "OPENROUTER_API_KEY");
        assert_eq!(spec("anthropic").unwrap().env, "ANTHROPIC_API_KEY");
    }

    #[test]
    fn providers_file_round_trips_without_secrets() {
        let dir = temp("roundtrip");
        let path = dir.join("providers.json");
        assert_eq!(ProvidersFile::load_from(&path).unwrap(), ProvidersFile::default());
        let mut file = ProvidersFile::default();
        file.settings_mut(CUSTOM).base_url = Some("http://localhost:1234/v1/".into());
        file.settings_mut(CUSTOM).models = parse_model_list("qwen3, llama-4  qwen3");
        file.remember_models(SUBQ, vec!["subq-savant-1.4".into()]);
        file.default_model = Some(DefaultModel { provider: SUBQ.into(), model: "subq-savant-latest".into() });
        file.save_to(&path).unwrap();
        let back = ProvidersFile::load_from(&path).unwrap();
        assert_eq!(back, file);
        assert_eq!(back.settings(CUSTOM).models, ["qwen3", "llama-4"]);
        assert_eq!(back.base_url(spec(CUSTOM).unwrap()).as_deref(), Some("http://localhost:1234/v1"));
        assert_eq!(back.base_url(spec(SUBQ).unwrap()).as_deref(), Some(SUBQ_BASE_URL));
        assert_eq!(back.models(spec(SUBQ).unwrap()), ["subq-savant-latest", "subq-savant-1.4"]);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"defaultModel\""));
        assert!(!text.to_lowercase().contains("key\""), "no key fields in providers.json: {text}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn subq_entry_names_the_env_var_not_a_key() {
        let file = ProvidersFile::default();
        let entry = models_json_entry(spec(SUBQ).unwrap(), &file).unwrap();
        assert_eq!(entry["apiKey"], "SUBQ_API_KEY");
        assert_eq!(entry["baseUrl"], SUBQ_BASE_URL);
        assert_eq!(entry["api"], "openai-completions");
        assert_eq!(entry["compat"]["maxTokensField"], "max_tokens");
        assert_eq!(entry["compat"]["supportsDeveloperRole"], false);
        let models = entry["models"].as_array().unwrap();
        assert_eq!(models[0]["id"], "subq-savant-latest");
        assert_eq!(models[0]["contextWindow"], 4_000_000);
        let levels = models[0]["thinkingLevelMap"].as_object().unwrap();
        let mut wired: Vec<_> = levels.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.as_str(), v.as_str().unwrap())).collect();
        wired.sort_unstable();
        assert_eq!(wired, [("high", "high"), ("low", "low"), ("max", "max")]);
        assert!(levels["off"].is_null() && levels["medium"].is_null());
        // The custom endpoint needs a URL and models before it can be written.
        assert!(models_json_entry(spec(CUSTOM).unwrap(), &file).is_none());
    }

    #[test]
    fn merge_keeps_other_providers_and_tolerates_comments() {
        let existing = r#"{
          // the user's own provider
          "providers": { "ollama": { "baseUrl": "http://localhost:11434/v1", }, },
          "other": 1,
        }"#;
        let text = merge_models_json(Some(existing), &[(SUBQ, json!({"baseUrl": "x"}))], &[]).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["providers"]["ollama"]["baseUrl"], "http://localhost:11434/v1");
        assert_eq!(value["providers"][SUBQ]["baseUrl"], "x");
        assert_eq!(value["other"], 1);
        let removed = merge_models_json(Some(&text), &[], &[SUBQ]).unwrap();
        let value: Value = serde_json::from_str(&removed).unwrap();
        assert!(value["providers"].get(SUBQ).is_none());
        assert!(merge_models_json(Some("[1]"), &[], &[]).is_err());
        assert!(merge_models_json(None, &[], &[]).unwrap().contains("\"providers\""));
        // A `//` inside a string survives.
        assert_eq!(strip_jsonc(r#"{"u":"http://x",}"#), r#"{"u":"http://x"}"#);
    }

    #[test]
    fn sync_writes_removes_and_never_touches_foreign_entries() {
        let dir = temp("sync");
        let path = dir.join("models.json");
        let mut file = ProvidersFile::default();
        // Key present: SubQ is written and owned.
        let notes = sync_models_json(&path, &mut file, &|s| s.id == SUBQ).unwrap();
        assert_eq!(notes, [Sync::Written]);
        assert_eq!(file.managed, [SUBQ]);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("SUBQ_API_KEY"));
        // Same state again: nothing to do.
        assert_eq!(sync_models_json(&path, &mut file, &|s| s.id == SUBQ).unwrap(), [Sync::Unchanged]);
        // Key removed: the entry goes.
        assert_eq!(sync_models_json(&path, &mut file, &|_| false).unwrap(), [Sync::Written]);
        assert!(file.managed.is_empty());
        assert!(!fs::read_to_string(&path).unwrap().contains("\"subq\""));
        // A subq entry the user wrote is theirs.
        fs::write(&path, "{\n // mine\n \"providers\": {\"subq\": {\"baseUrl\": \"https://mine\"}}}").unwrap();
        let notes = sync_models_json(&path, &mut file, &|s| s.id == SUBQ).unwrap();
        assert_eq!(notes, [Sync::Foreign(SUBQ.into()), Sync::Unchanged]);
        assert!(fs::read_to_string(&path).unwrap().contains("https://mine"));
        // A commented file the app rewrites is backed up first.
        fs::write(&path, "{ // note\n \"providers\": {} }").unwrap();
        let mut fresh = ProvidersFile::default();
        sync_models_json(&path, &mut fresh, &|s| s.id == SUBQ).unwrap();
        assert!(dir.join("models.json.desktop-backup").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn env_carries_stored_keys_only_and_never_prints_them() {
        let store = MemoryStore::default();
        assert!(agent_env(&store).is_empty());
        let key = Secret::parse("sk-subq-abcdefghijklmnop").unwrap();
        store.set(SUBQ, &key).unwrap();
        let env = agent_env(&store);
        assert_eq!(env.len(), 1);
        assert_eq!(env[0].0, "SUBQ_API_KEY");
        assert_eq!(env[0].1.expose(), key.expose());
        let shown = format!("{env:?}");
        assert!(!shown.contains(key.expose()), "{shown}");
        assert!(shown.contains("SUBQ_API_KEY"));
    }

    #[test]
    fn default_model_matches_the_acp_value() {
        let value = model_value(SUBQ, "subq-savant-latest");
        assert_eq!(value, r#"["subq","subq-savant-latest"]"#);
        let default = DefaultModel { provider: SUBQ.into(), model: "subq-savant-latest".into() };
        let offered = [r#"["openai","gpt-5"]"#, r#"[ "subq" , "subq-savant-latest" ]"#];
        assert_eq!(find_model_value(offered, &default), Some(offered[1]));
        assert_eq!(find_model_value([r#"["subq","other"]"#, "junk"], &default), None);
    }

    #[test]
    fn model_lists_and_urls_are_checked() {
        assert_eq!(parse_model_list(" a,b  c,,a "), ["a", "b", "c"]);
        assert!(valid_base_url("https://api.subq.ai/v1"));
        assert!(valid_base_url("http://localhost:1234/v1"));
        assert!(!valid_base_url("api.subq.ai/v1"));
        assert!(!valid_base_url("file:///etc/passwd"));
        let mut file = ProvidersFile::default();
        file.remember_models("openrouter", (0..1000).map(|i| format!("m{i}")).collect());
        assert_eq!(file.settings("openrouter").models.len(), MODEL_CAP);
    }

    #[test]
    fn model_toggles_store_only_departures_from_the_default() {
        let models = model_catalog::parse(r#"{"data":[{"id":"gpt-4.1"},{"id":"whisper-1"}]}"#).unwrap();
        let (chat, audio) = (&models[0], &models[1]);
        let mut file = ProvidersFile::default();
        assert!(file.model_enabled("openai", chat) && !file.model_enabled("openai", audio));
        file.set_model_enabled("openai", chat, false);
        file.set_model_enabled("openai", audio, true);
        assert!(!file.model_enabled("openai", chat) && file.model_enabled("openai", audio));
        assert!(file.model_switched_off("openai", "gpt-4.1"));
        assert!(!file.model_switched_off("openai", "whisper-1"));
        // Switched off models leave the default-model picker.
        file.remember_models("openai", vec!["gpt-4.1".into(), "gpt-5".into()]);
        assert_eq!(file.models(spec("openai").unwrap()), ["gpt-5"]);
        // Back to the default: nothing stored.
        file.set_model_enabled("openai", chat, true);
        file.set_model_enabled("openai", audio, false);
        assert!(file.settings("openai").toggles.is_empty());
        let text = serde_json::to_string(&file).unwrap();
        assert!(!text.contains("toggles"), "{text}");
    }
}
