use std::{
    env,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use async_channel::Receiver;
use serde_json::{Value, json};

use crate::{config::ConfigOption, context_info, secret::Secret, subagents};

/// What the ACP connection reports to the UI. Every variant maps to a real ACP frame; nothing
/// here is synthesised by the app.
pub enum Event {
    /// `session/new` (or `session/load`) answered: the session id and its `configOptions`.
    Ready(String, Vec<ConfigOption>),
    Permission(Permission),
    /// `agent_thought_chunk` text.
    Thought(String),
    /// `agent_message_chunk` text.
    Text(String),
    /// `tool_call` / `tool_call_update`: omitted fields stay `None` (a patch).
    Tool(ToolPatch),
    /// `config_option_update`, or the answer to `session/set_config_option`.
    Config(Vec<ConfigOption>),
    /// `session/set_config_option` failed.
    ConfigError(String),
    /// `session_info_update` with prime-agent subagent roster rows, a parent-to-child message
    /// or the outstanding-subagent count (src/subagents.rs).
    Subagents(Vec<subagents::Input>),
    /// `session_info_update` with a prime-agent `compaction` (src/context_info.rs).
    Compaction(context_info::Compaction),
    /// Usage on the `session/prompt` result's `_meta`, when the engine sends it (U10; Prime Agent
    /// does not yet).
    Usage(context_info::Usage),
    Finished(String),
    PromptError(String),
    Disconnected(String),
}

/// One `tool_call` / `tool_call_update`, as a patch over the call with that id.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ToolPatch {
    pub id: String,
    pub title: Option<String>,
    pub kind: Option<String>,
    pub status: Option<String>,
    pub raw_input: Option<Value>,
    pub locations: Vec<String>,
    pub output: String,
}

/// A `session/request_permission` request, read into a tool card (src/approval.rs).
pub use crate::approval::Approval as Permission;

enum Message {
    Prompt(Vec<Value>),
    Permission(Value, Option<String>),
    Cancel,
    SetConfig(String, String),
    Close,
    Frame(Value),
    Closed,
}

pub struct Agent(Sender<Message>, Arc<AtomicBool>);

impl Agent {
    /// Starts `prime-agent --mode acp` in `cwd`. `env` holds the provider keys (env var, key)
    /// the child gets; they are set on the child only, never on this process, and are dropped
    /// (wiped) once the child is spawned.
    pub fn start(
        cwd: PathBuf,
        resume: Option<String>,
        env: Vec<(&'static str, Secret)>,
    ) -> io::Result<(Self, Receiver<Event>)> {
        let (commands, inbox) = mpsc::channel();
        let (events, view) = async_channel::unbounded();
        let reader_commands = commands.clone();
        let embeds = Arc::new(AtomicBool::new(false));
        let reader_embeds = embeds.clone();
        thread::Builder::new()
            .name("prime-agent-acp".into())
            .spawn(move || {
                if let Err(error) = run(&cwd, resume, env, &reader_commands, inbox, &events, &reader_embeds) {
                    let _ = events.send_blocking(Event::Disconnected(error.to_string()));
                }
            })?;
        Ok((Self(commands, embeds), view))
    }

    /// The agent advertised `promptCapabilities.embeddedContext` (false until `initialize`
    /// answers): mentioned files may be embedded as `resource` blocks rather than linked.
    pub fn embeds_context(&self) -> bool {
        self.1.load(Ordering::Relaxed)
    }

    pub fn prompt(&self, content: Vec<Value>) -> bool {
        self.0.send(Message::Prompt(content)).is_ok()
    }

    pub fn cancel(&self) -> bool {
        self.0.send(Message::Cancel).is_ok()
    }

    pub fn permission(&self, id: Value, option: Option<String>) -> bool {
        self.0.send(Message::Permission(id, option)).is_ok()
    }

    /// `session/set_config_option` with an opaque value from the option's own list.
    pub fn set_config(&self, config_id: String, value: String) -> bool {
        self.0.send(Message::SetConfig(config_id, value)).is_ok()
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.0.send(Message::Close);
    }
}

struct Engine(Child);

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The Prime Agent executable the app starts (see [`executable`] for the lookup order);
/// Settings > Connection shows it.
pub fn executable_path() -> PathBuf {
    executable()
}

/// The Prime Agent executable, first match wins:
/// 1. `PRIME_AGENT_PATH` (an explicit override, for development and CI);
/// 2. `prime-agent.exe` beside `prime-agent-desktop.exe`;
/// 3. the engine bundled with the release, `prime-agent\prime-agent.exe` beside this exe;
/// 4. a separate Prime Agent install from Prime Intellect's installer,
///    `%PRIME_AGENT_RUST_PREFIX%` (default `%USERPROFILE%\.local`) `\share\prime-agent\prime-agent.exe`
///    (that installer puts only a `prime-agent.cmd` launcher on PATH, which `Command` does not
///    resolve, so its payload is looked up directly);
/// 5. `prime-agent.exe` on PATH.
///
/// The bundled engine wins over any other install, so the version the app was tested with runs.
/// With no match the bare name is returned and the spawn reports [`NOT_FOUND`].
fn executable() -> PathBuf {
    let override_path = env::var_os("PRIME_AGENT_PATH").filter(|path| !path.is_empty());
    let exe_dir = env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    let prefix = env::var_os("PRIME_AGENT_RUST_PREFIX")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| home().map(|home| home.join(".local")));
    let path_var = env::var_os("PATH");
    resolve_executable(
        override_path.map(PathBuf::from),
        exe_dir.as_deref(),
        prefix.as_deref(),
        path_var.as_deref(),
    )
    .unwrap_or_else(|| AGENT_EXE.into())
}

const AGENT_EXE: &str = if cfg!(windows) { "prime-agent.exe" } else { "prime-agent" };
const UV_EXE: &str = if cfg!(windows) { "uv.exe" } else { "uv" };

/// The error shown when no Prime Agent executable is found.
const NOT_FOUND: &str = "Prime Agent was not found. The release download bundles it in \
    prime-agent\\ beside the app; reinstall Prime Agent Desktop, or install Prime Agent with \
    `irm https://app.primeintellect.ai/prime-agent/install.ps1 | iex` in PowerShell, \
    then start a new session.";

fn home() -> Option<PathBuf> {
    env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The lookup behind [`executable`], on explicit inputs (no I/O besides `is_file`; tested).
fn resolve_executable(
    override_path: Option<PathBuf>,
    exe_dir: Option<&Path>,
    prefix: Option<&Path>,
    path_var: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    if let Some(path) = override_path {
        return Some(path);
    }
    let on_path = || {
        path_var.and_then(|value| {
            env::split_paths(value)
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join(AGENT_EXE))
                .find(|candidate| candidate.is_file())
        })
    };
    exe_dir
        .map(|dir| dir.join(AGENT_EXE))
        .filter(|p| p.is_file())
        .or_else(|| exe_dir.map(|dir| bundled_dir(dir).join(AGENT_EXE)).filter(|p| p.is_file()))
        .or_else(|| {
            prefix
                .map(|prefix| prefix.join("share").join("prime-agent").join(AGENT_EXE))
                .filter(|p| p.is_file())
        })
        .or_else(on_path)
}

/// Where the release zip and installer put Prime Agent: `prime-agent\` beside the desktop exe.
fn bundled_dir(exe_dir: &Path) -> PathBuf {
    exe_dir.join("prime-agent")
}

/// Prime Agent needs `uv` to set up its Python kernel and looks for it only on PATH and in
/// `~/.local/bin`. The release bundles `uv\uv.exe` beside the desktop exe; when the user has no uv
/// of their own, that directory is appended to the child's PATH. `None` leaves PATH untouched.
fn child_path_with_bundled_uv(
    exe_dir: Option<&Path>,
    home: Option<&Path>,
    path_var: Option<&std::ffi::OsStr>,
) -> Option<std::ffi::OsString> {
    let bundled = exe_dir?.join("uv");
    if !bundled.join(UV_EXE).is_file() {
        return None;
    }
    let paths: Vec<PathBuf> = path_var.map(|v| env::split_paths(v).collect()).unwrap_or_default();
    let has_own = paths.iter().any(|dir| dir.join(UV_EXE).is_file())
        || home.is_some_and(|home| home.join(".local").join("bin").join(UV_EXE).is_file());
    if has_own {
        return None;
    }
    env::join_paths(paths.into_iter().chain([bundled])).ok()
}

fn send(input: &mut impl Write, message: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *input, message)?;
    input.write_all(b"\n")?;
    input.flush()
}

/// The child's command line and environment (no I/O; tested).
fn command(cwd: &Path, env: &[(&'static str, Secret)]) -> Command {
    let mut command = Command::new(executable());
    command
        .args(["--mode", "acp"])
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (name, key) in env {
        command.env(name, key.expose());
    }
    let exe_dir = env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    if let Some(path) =
        child_path_with_bundled_uv(exe_dir.as_deref(), home().as_deref(), env::var_os("PATH").as_deref())
    {
        command.env("PATH", path);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

fn run(
    cwd: &Path,
    resume: Option<String>,
    env: Vec<(&'static str, Secret)>,
    commands: &Sender<Message>,
    inbox: mpsc::Receiver<Message>,
    events: &async_channel::Sender<Event>,
    embeds: &AtomicBool,
) -> io::Result<()> {
    let mut command = command(cwd, &env);
    let spawned = command.spawn();
    // The keys now live only in the child; drop (wipe) this side's copies.
    drop(command);
    drop(env);
    let mut engine = Engine(spawned.map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            io::Error::new(error.kind(), NOT_FOUND)
        } else {
            error
        }
    })?);
    let mut input = engine.0.stdin.take().expect("piped stdin");
    let output = engine.0.stdout.take().expect("piped stdout");
    let commands = commands.clone();
    thread::Builder::new()
        .name("prime-agent-acp-reader".into())
        .spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str(&line) {
                    if commands.send(Message::Frame(value)).is_err() {
                        return;
                    }
                }
            }
            let _ = commands.send(Message::Closed);
        })?;

    let emit = |event| {
        events
            .send_blocking(event)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "Preview closed."))
    };
    send(
        &mut input,
        &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":1,"clientCapabilities":{},
            "clientInfo":{"name":"prime-agent-desktop","version":env!("CARGO_PKG_VERSION")}
        }}),
    )?;
    let mut deadline = Some(Instant::now() + Duration::from_secs(30));
    let mut next_id = 3_u64;
    let mut session = None::<String>;
    let mut queued = None;
    let mut active = None;
    let mut prompt_capabilities = Value::Null;
    let mut permissions = Vec::new();
    let mut config_requests = Vec::new();

    loop {
        let wait = deadline.map_or(Duration::from_secs(3600), |deadline| {
            deadline.saturating_duration_since(Instant::now())
        });
        let message = match inbox.recv_timeout(wait) {
            Ok(message) => message,
            Err(mpsc::RecvTimeoutError::Timeout) if deadline.is_none() => continue,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Prime Agent did not respond in time.",
                ));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };

        match message {
            Message::Close => {
                if let Some(id) = &session {
                    if active.is_some() {
                        let _ = send(&mut input, &cancel(id));
                    }
                    let _ = send(
                        &mut input,
                        &json!({"jsonrpc":"2.0","id":next_id,
                        "method":"session/close","params":{"sessionId":id}}),
                    );
                }
                break;
            }
            Message::Closed => {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "Prime Agent disconnected.",
                ));
            }
            Message::Prompt(content) if active.is_none() && queued.is_none() => {
                queued = Some(content)
            }
            Message::Prompt(_) => continue,
            Message::Permission(id, option) => {
                if let Some(index) = permissions.iter().position(|pending| pending == &id) {
                    permissions.remove(index);
                    send(&mut input, &permission_response(&id, option.as_deref()))?;
                }
            }
            Message::SetConfig(config_id, value) => {
                if let Some(id) = &session {
                    send(
                        &mut input,
                        &json!({"jsonrpc":"2.0","id":next_id,"method":"session/set_config_option",
                        "params":{"sessionId":id,"configId":config_id,"value":value}}),
                    )?;
                    config_requests.push(next_id);
                    next_id += 1;
                }
                continue;
            }
            Message::Cancel => {
                for permission in permissions.drain(..) {
                    send(&mut input, &permission_response(&permission, None))?;
                }
                if let (Some(id), Some(_)) = (&session, active) {
                    send(&mut input, &cancel(id))?;
                    deadline = Some(Instant::now() + Duration::from_secs(15));
                } else if queued.take().is_some() {
                    emit(Event::Finished("cancelled".into()))?;
                }
            }
            Message::Frame(frame) => {
                if let Some(method) = frame["method"].as_str() {
                    if !frame["id"].is_null() {
                        let id = &frame["id"];
                        if method == "session/request_permission" {
                            if active.is_some()
                                && deadline.is_none()
                                && frame["params"]["sessionId"].as_str() == session.as_deref()
                                && let Some(permission) =
                                    Permission::from_request(id, &frame["params"])
                            {
                                permissions.push(id.clone());
                                emit(Event::Permission(permission))?;
                            } else {
                                send(&mut input, &permission_response(id, None))?;
                            }
                        } else {
                            send(
                                &mut input,
                                &json!({"jsonrpc":"2.0","id":id,
                                "error":{"code":-32601,"message":"Client method is unavailable"}}),
                            )?;
                        }
                    } else if method == "session/update"
                        && frame["params"]["sessionId"].as_str() == session.as_deref()
                        && session.is_some()
                    {
                        let value = &frame["params"]["update"];
                        // Turn output only while a prompt runs; session-scoped updates (pickers,
                        // subagent roster) at any time.
                        let session_scoped = matches!(
                            value["sessionUpdate"].as_str(),
                            Some("config_option_update" | "session_info_update")
                        );
                        if active.is_some() || session_scoped {
                            for event in updates(value) {
                                emit(event)?;
                            }
                        }
                    }
                    continue;
                }
                let id = frame["id"].as_u64();
                let error = frame["error"]["message"].as_str();
                match id {
                    Some(1) => {
                        if frame["result"]["protocolVersion"].as_u64() != Some(1) {
                            return Err(io::Error::other(
                                error.unwrap_or("Prime Agent returned an unsupported ACP version."),
                            ));
                        }
                        let capabilities = &frame["result"]["agentCapabilities"];
                        prompt_capabilities = capabilities["promptCapabilities"].clone();
                        embeds.store(
                            prompt_capabilities["embeddedContext"].as_bool() == Some(true),
                            Ordering::Relaxed,
                        );
                        let mut request = json!({"jsonrpc":"2.0","id":2,"method":"session/new",
                            "params":{"cwd":cwd,"mcpServers":[]}});
                        if let Some(resume) = &resume {
                            if capabilities["loadSession"].as_bool() != Some(true) {
                                return Err(io::Error::other(
                                    "This Prime Agent build cannot reopen sessions.",
                                ));
                            }
                            request["method"] = json!("session/load");
                            request["params"]["sessionId"] = json!(resume);
                        }
                        send(&mut input, &request)?;
                        deadline = Some(Instant::now() + Duration::from_secs(30));
                    }
                    Some(2) => {
                        if let Some(error) = error {
                            return Err(io::Error::other(error.to_owned()));
                        }
                        let id = match &resume {
                            Some(id) => id.clone(),
                            None => frame["result"]["sessionId"]
                                .as_str()
                                .filter(|id| !id.is_empty())
                                .ok_or_else(|| {
                                    io::Error::other(
                                        error.unwrap_or("Prime Agent returned no session ID."),
                                    )
                                })?
                                .to_owned(),
                        };
                        session = Some(id.clone());
                        deadline = None;
                        let config = ConfigOption::parse_list(&frame["result"]["configOptions"]);
                        emit(Event::Ready(id, config))?;
                    }
                    Some(id) if config_requests.contains(&id) => {
                        config_requests.retain(|pending| *pending != id);
                        if let Some(message) = error {
                            emit(Event::ConfigError(message.into()))?;
                        } else {
                            emit(Event::Config(ConfigOption::parse_list(
                                &frame["result"]["configOptions"],
                            )))?;
                        }
                    }
                    Some(id) if active == Some(id) => {
                        for permission in permissions.drain(..) {
                            send(&mut input, &permission_response(&permission, None))?;
                        }
                        active = None;
                        deadline = None;
                        if let Some(message) = error {
                            emit(Event::PromptError(message.into()))?;
                        } else if let Some(reason) = frame["result"]["stopReason"].as_str() {
                            if let Some(usage) = context_info::usage(&frame["result"]) {
                                emit(Event::Usage(usage))?;
                            }
                            emit(Event::Finished(reason.into()))?;
                        } else {
                            emit(Event::PromptError(
                                "Prime Agent returned no turn status.".into(),
                            ))?;
                        }
                    }
                    _ => continue,
                }
            }
        }
        if let Some(id) = &session
            && let Some(content) = queued.take()
        {
            let unsupported = content.iter().find_map(|block| {
                let (capability, label) = match block["type"].as_str()? {
                    "image" => ("image", "image attachments"),
                    "resource" => ("embeddedContext", "embedded text attachments"),
                    _ => return None,
                };
                (prompt_capabilities[capability].as_bool() != Some(true)).then_some(label)
            });
            if let Some(label) = unsupported {
                emit(Event::PromptError(format!(
                    "Prime Agent does not support {label}."
                )))?;
                continue;
            }
            send(
                &mut input,
                &json!({"jsonrpc":"2.0","id":next_id,"method":"session/prompt",
                "params":{"sessionId":id,"prompt":content}}),
            )?;
            active = Some(next_id);
            next_id += 1;
        }
    }
    Ok(())
}

fn cancel(id: &str) -> Value {
    json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":id}})
}

fn permission_response(id: &Value, option: Option<&str>) -> Value {
    let outcome = match option {
        Some(option) => json!({"outcome":"selected","optionId":option}),
        None => json!({"outcome":"cancelled"}),
    };
    json!({"jsonrpc":"2.0","id":id,"result":{"outcome":outcome}})
}

#[cfg(test)]
fn update(value: &Value) -> Option<Event> {
    updates(value).into_iter().next()
}

/// Maps one `session/update` payload to UI events (a `session_info_update` can carry several).
pub fn updates(value: &Value) -> Vec<Event> {
    let text = |key: &str| value[key].as_str().map(str::to_owned);
    let Some(kind) = value["sessionUpdate"].as_str() else {
        return Vec::new();
    };
    match kind {
        "agent_thought_chunk" => value["content"]["text"]
            .as_str()
            .map(|text| Event::Thought(text.into()))
            .into_iter()
            .collect(),
        "agent_message_chunk" => value["content"]["text"]
            .as_str()
            .map(|text| Event::Text(text.into()))
            .into_iter()
            .collect(),
        "tool_call" | "tool_call_update" => {
            let Some(id) = text("toolCallId") else {
                return Vec::new();
            };
            vec![Event::Tool(ToolPatch {
                id,
                title: text("title"),
                kind: text("kind"),
                status: text("status"),
                raw_input: value.get("rawInput").filter(|v| !v.is_null()).cloned(),
                locations: value["locations"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|location| location["path"].as_str().map(str::to_owned))
                    .collect(),
                output: value["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|part| part["content"]["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            })]
        }
        "config_option_update" => vec![Event::Config(ConfigOption::parse_list(
            &value["configOptions"],
        ))],
        "session_info_update" => {
            let mut events = Vec::new();
            let inputs = subagents::inputs(value);
            if !inputs.is_empty() {
                events.push(Event::Subagents(inputs));
            }
            if let Some(compaction) = context_info::compaction(value) {
                events.push(Event::Compaction(compaction));
            }
            events
        }
        _ => Vec::new(),
    }
}

/// The JSON-RPC frames of a replay fixture (tests/fixtures/acp/*.jsonl): one per line, `//`
/// lines are comments. Requests and notifications, plus the `session/prompt` result that ends
/// the turn.
pub fn fixture_frames(jsonl: &str) -> Vec<Value> {
    jsonl
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|frame| frame["method"].is_string() || frame["result"]["stopReason"].is_string())
        .collect()
}

/// What one fixture frame shows, read by the same code a live connection uses: `session/update`
/// payloads, `session/request_permission` requests and the `session/prompt` result that ends the
/// turn (`PRIME_DESKTOP_REPLAY`).
pub fn replay_events(frame: &Value) -> Vec<Event> {
    match frame["method"].as_str() {
        Some("session/update") => updates(&frame["params"]["update"]),
        Some("session/request_permission") => Permission::from_request(&frame["id"], &frame["params"])
            .map(Event::Permission)
            .into_iter()
            .collect(),
        None => match frame["result"]["stopReason"].as_str() {
            Some(reason) => context_info::usage(&frame["result"])
                .map(Event::Usage)
                .into_iter()
                .chain([Event::Finished(reason.into())])
                .collect(),
            None => Vec::new(),
        },
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_keys_ride_the_child_env_not_its_arguments() {
        let key = Secret::parse("sk-subq-envtest-0123456789").unwrap();
        let command = command(Path::new("."), &[("SUBQ_API_KEY", key.clone())]);
        let envs: Vec<_> = command.get_envs().collect();
        assert_eq!(envs.len(), 1);
        assert_eq!(envs[0].0, "SUBQ_API_KEY");
        assert_eq!(envs[0].1.and_then(|v| v.to_str()), Some(key.expose()));
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["--mode", "acp"]);
        // The rendered command (what a debug log would show) does not carry the key.
        let shown = format!("{:?}", command.get_args().collect::<Vec<_>>());
        assert!(!shown.contains(key.expose()));
        // Nothing leaks into this process's own environment.
        assert!(std::env::var("SUBQ_API_KEY").map_or(true, |v| v != key.expose()));
    }

    #[test]
    fn tool_patch_keeps_omitted_fields_distinct() {
        let frame = json!({"sessionUpdate":"tool_call_update","toolCallId":"1",
            "content":[{"type":"content","content":{"type":"text","text":"result"}}]});
        assert!(
            matches!(update(&frame), Some(Event::Tool(ToolPatch { id, title: None, status: None, output, .. }))
            if id == "1" && output == "result")
        );
    }

    /// A fresh empty directory under the temp dir.
    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("pad-agent-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }

    #[test]
    fn executable_lookup_prefers_the_bundled_engine() {
        let root = scratch("lookup");
        let app = root.join("app");
        let prefix = root.join("prefix");
        let path_dir = root.join("path");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&path_dir).unwrap();
        let path_var = env::join_paths([&path_dir]).unwrap();
        let resolve = |over: Option<PathBuf>| {
            resolve_executable(over, Some(&app), Some(&prefix), Some(&path_var))
        };

        assert_eq!(resolve(None), None);
        let on_path = path_dir.join(AGENT_EXE);
        touch(&on_path);
        assert_eq!(resolve(None), Some(on_path.clone()));
        let installed = prefix.join("share").join("prime-agent").join(AGENT_EXE);
        touch(&installed);
        assert_eq!(resolve(None), Some(installed.clone()));
        let bundled = app.join("prime-agent").join(AGENT_EXE);
        touch(&bundled);
        assert_eq!(resolve(None), Some(bundled.clone()), "the bundled engine beats other installs");
        let sibling = app.join(AGENT_EXE);
        touch(&sibling);
        assert_eq!(resolve(None), Some(sibling));
        assert_eq!(resolve(Some("custom.exe".into())), Some(PathBuf::from("custom.exe")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bundled_uv_joins_the_child_path_only_without_an_own_uv() {
        let root = scratch("uv");
        let app = root.join("app");
        let home = root.join("home");
        let path_dir = root.join("path");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&path_dir).unwrap();
        let path_var = env::join_paths([&path_dir]).unwrap();
        let child = || child_path_with_bundled_uv(Some(&app), Some(&home), Some(&path_var));

        assert_eq!(child(), None, "nothing bundled");
        touch(&app.join("uv").join(UV_EXE));
        let joined = child().expect("bundled uv appended");
        let dirs: Vec<PathBuf> = env::split_paths(&joined).collect();
        assert_eq!(dirs, [path_dir.clone(), app.join("uv")]);
        touch(&home.join(".local").join("bin").join(UV_EXE));
        assert_eq!(child(), None, "the user's ~/.local/bin uv wins");
        std::fs::remove_file(home.join(".local").join("bin").join(UV_EXE)).unwrap();
        touch(&path_dir.join(UV_EXE));
        assert_eq!(child(), None, "the user's PATH uv wins");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_is_an_acp_notification() {
        let frame = cancel("session");
        assert!(frame.get("id").is_none());
        assert_eq!(frame["params"]["sessionId"], "session");
    }

    #[test]
    fn compaction_rides_session_info_update() {
        let frame = json!({"sessionUpdate":"session_info_update",
            "_meta":{"ai.primeintellect.prime-agent":{"compaction":{"tokensBefore":9000}}}});
        assert!(matches!(updates(&frame).as_slice(), [Event::Compaction(c)] if c.tokens_before == Some(9000)));
    }

    #[test]
    fn replay_reads_updates_permission_requests_and_the_result() {
        let jsonl = "// comment\n\
            {\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"s\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"hi\"}}}}\n\
            {\"jsonrpc\":\"2.0\",\"id\":\"perm-1\",\"method\":\"session/request_permission\",\"params\":{\"sessionId\":\"s\",\"toolCall\":{\"toolCallId\":\"t\",\"kind\":\"execute\",\"rawInput\":{\"command\":\"ls\"}},\"options\":[{\"optionId\":\"a\",\"name\":\"Allow\",\"kind\":\"allow_once\"}]}}\n\
            {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{}}\n\
            {\"jsonrpc\":\"2.0\",\"id\":4,\"result\":{\"stopReason\":\"end_turn\"}}";
        let frames = fixture_frames(jsonl);
        assert_eq!(frames.len(), 3, "a result without a stop reason is not a frame to replay");
        assert!(matches!(replay_events(&frames[0]).as_slice(), [Event::Text(t)] if t == "hi"));
        assert!(matches!(replay_events(&frames[1]).as_slice(), [Event::Permission(p)] if p.title == "Run command" && p.id == json!("perm-1")));
        assert!(matches!(replay_events(&frames[2]).as_slice(), [Event::Finished(r)] if r == "end_turn"));
    }

    #[test]
    fn every_replay_fixture_parses() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp");
        let mut permissions = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            for frame in fixture_frames(&text) {
                permissions += replay_events(&frame).iter().filter(|e| matches!(e, Event::Permission(_))).count();
            }
        }
        // approvals.jsonl carries the screenshot's requests.
        assert!(permissions >= 2);
        let models = std::fs::read_to_string(dir.join("models.jsonl")).unwrap();
        let events: Vec<Event> = fixture_frames(&models).iter().flat_map(replay_events).collect();
        assert!(matches!(events.first(), Some(Event::Config(options)) if options.len() == 2));
        assert!(matches!(events.last(), Some(Event::Finished(reason)) if reason == "end_turn"));
    }
}
