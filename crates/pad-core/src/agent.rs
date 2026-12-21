use std::{
    collections::VecDeque,
    env,
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant, SystemTime},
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

pub(crate) struct Engine(pub(crate) Child);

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
pub(crate) fn executable() -> PathBuf {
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
pub(crate) const NOT_FOUND: &str = "Prime Agent was not found. The release download bundles it in \
    prime-agent\\ beside the app; reinstall Prime Agent Desktop, or install Prime Agent with \
    `irm https://app.primeintellect.ai/prime-agent/install.ps1 | iex` in PowerShell, \
    then start a new session.";

pub(crate) fn home() -> Option<PathBuf> {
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
                .find_map(|dir| {
                    let direct = dir.join(AGENT_EXE);
                    if direct.is_file() {
                        return Some(direct);
                    }
                    #[cfg(windows)]
                    {
                        let cmd = dir.join("prime-agent.cmd");
                        if cmd.is_file()
                            && let Ok(text) = fs::read_to_string(&cmd)
                            && let Some(target) = parse_cmd_launcher_target(&cmd, &text)
                            && target.is_file()
                        {
                            return Some(target);
                        }
                    }
                    None
                })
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

/// Parses a Windows `.cmd` shim (from Prime Intellect's installer) to locate the underlying
/// `prime-agent.exe` payload without spawning `cmd.exe`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn parse_cmd_launcher_target(cmd_path: &Path, content: &str) -> Option<PathBuf> {
    let cmd_dir = cmd_path.parent();
    for line in content.lines() {
        let trimmed = line.trim().trim_start_matches('@');
        if trimmed.is_empty() || trimmed.to_ascii_lowercase().starts_with("rem ") || trimmed.starts_with("::") {
            continue;
        }
        // Check quoted segments first, then whitespace tokens.
        let mut candidates: Vec<&str> = Vec::new();
        let mut rest = trimmed;
        while let Some(start) = rest.find('"') {
            let after = &rest[start + 1..];
            if let Some(end) = after.find('"') {
                candidates.push(&after[..end]);
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
        candidates.extend(trimmed.split_whitespace().map(|s| s.trim_matches('"')));
        for raw in candidates {
            if !raw.to_ascii_lowercase().ends_with("prime-agent.exe") {
                continue;
            }
            if let Some(rel) = raw
                .strip_prefix("%~dp0")
                .or_else(|| raw.strip_prefix("%~DP0"))
            {
                let rel = rel.trim_start_matches(['\\', '/']);
                if let Some(dir) = cmd_dir {
                    return Some(dir.join(rel));
                }
            }
            let path = PathBuf::from(raw);
            if path.is_absolute() {
                return Some(path);
            }
            if let Some(dir) = cmd_dir {
                return Some(dir.join(path));
            }
        }
    }
    None
}

/// Default Prime Agent state directory shared between the desktop app and the spawned engine
/// (`PRIME_AGENT_CODING_AGENT_DIR`), respecting an existing override if set.
pub fn default_agent_dir() -> Option<PathBuf> {
    env::var_os("PRIME_AGENT_CODING_AGENT_DIR")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| home().map(|h| h.join(".prime").join("agent")))
}

/// Returns `true` if the current Windows process has `ProcessRedirectionTrustPolicy`
/// (`EnforceRedirectionTrust`) enabled — typically inherited from an unelevated Inno Setup
/// 6.7+ launcher — which rejects `uv`'s user-owned Python NTFS junctions with `os error 448`.
pub fn redirection_guard_enforced() -> bool {
    #[cfg(windows)]
    {
        use std::mem::size_of;
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, GetProcessMitigationPolicy, ProcessRedirectionTrustPolicy,
        };
        #[repr(C)]
        struct RedirectionTrustPolicy {
            flags: u32,
        }
        let mut policy = RedirectionTrustPolicy { flags: 0 };
        let ok = unsafe {
            GetProcessMitigationPolicy(
                GetCurrentProcess(),
                ProcessRedirectionTrustPolicy,
                (&raw mut policy).cast(),
                size_of::<RedirectionTrustPolicy>(),
            )
        };
        ok != 0 && (policy.flags & 1) != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Appends an actionable recovery hint when a Python kernel tool failure matches a Windows `uv`
/// trampoline / NTFS junction error (`os error 448` or `uv trampoline failed`).
pub(crate) fn annotate_kernel_error(output: String, redirection_guard: bool) -> String {
    let lower = output.to_ascii_lowercase();
    let is_trampoline_error = lower.contains("uv trampoline failed to spawn python child process")
        || lower.contains("untrusted mount point")
        || lower.contains("os error 448");
    if !is_trampoline_error || output.contains("\n\nHint:") {
        return output;
    }
    let hint = if redirection_guard {
        "Hint: Prime Agent Desktop inherited Windows RedirectionGuard (typically from an installer auto-launch), which blocks uv's Python junction. Close the app completely and reopen it from the Start Menu."
    } else {
        "Hint: Open Settings > Connection and click Repair kernel to rebuild the Python kernel environment."
    };
    if output.is_empty() {
        hint.to_owned()
    } else {
        format!("{output}\n\n{hint}")
    }
}

/// Where the release zip and installer put Prime Agent: `prime-agent\` beside the desktop exe.
fn bundled_dir(exe_dir: &Path) -> PathBuf {
    exe_dir.join("prime-agent")
}

/// Locates the bundled `uv.exe` beside the desktop exe or engine directory.
pub fn find_bundled_uv(exe_dir: Option<&Path>, engine_dir: Option<&Path>) -> Option<PathBuf> {
    [
        exe_dir.map(|d| d.join("uv").join(UV_EXE)),
        engine_dir.map(|d| d.join("uv").join(UV_EXE)),
        engine_dir.and_then(Path::parent).map(|d| d.join("uv").join(UV_EXE)),
    ]
    .into_iter()
    .flatten()
    .find(|file| file.is_file())
}

/// Returns `true` if `PATH` already contains a directory holding `uv.exe`.
pub fn has_uv_on_path(path_var: Option<&OsStr>) -> bool {
    path_var.is_some_and(|value| env::split_paths(value).any(|dir| dir.join(UV_EXE).is_file()))
}

/// Returns `<home>/.local/bin/uv.exe` if already present.
pub fn local_bin_uv(home_dir: Option<&Path>) -> Option<PathBuf> {
    home_dir
        .map(|h| h.join(".local").join("bin").join(UV_EXE))
        .filter(|p| p.is_file())
}

/// Ensures detached `prime-agent` daemon workers can find `uv` even if a background daemon
/// supervisor started without the app's appended `PATH`: when neither `PATH` nor
/// `~/.local/bin/uv.exe` exists, atomically copies the bundled `uv.exe` into `~/.local/bin/`.
/// Never overwrites an existing user `uv.exe`.
pub fn ensure_daemon_uv(
    exe_dir: Option<&Path>,
    engine_dir: Option<&Path>,
    home_dir: Option<&Path>,
    path_var: Option<&OsStr>,
) -> Option<PathBuf> {
    if has_uv_on_path(path_var) {
        return None;
    }
    if let Some(existing) = local_bin_uv(home_dir) {
        return Some(existing);
    }
    let home_dir = home_dir?;
    let bundled = find_bundled_uv(exe_dir, engine_dir)?;
    let bin_dir = home_dir.join(".local").join("bin");
    if fs::create_dir_all(&bin_dir).is_err() {
        return None;
    }
    let dest = bin_dir.join(UV_EXE);
    let tmp = bin_dir.join(format!(".uv.tmp.{}", std::process::id()));
    if fs::copy(&bundled, &tmp).is_err() {
        let _ = fs::remove_file(&tmp);
        return None;
    }
    if fs::rename(&tmp, &dest).is_err() {
        let _ = fs::remove_file(&tmp);
    }
    dest.is_file().then_some(dest)
}

/// Prime Agent needs `uv` to set up its Python kernel and looks for it only on PATH and in
/// `~/.local/bin`. The release bundles `uv\uv.exe` beside the desktop exe; during development
/// `PRIME_AGENT_PATH` may also point inside an installed bundle (`...\prime-agent\prime-agent.exe`
/// with `...\uv\uv.exe` beside `prime-agent\`). When the user has no uv of their own, the first
/// matching bundled `uv\` directory is appended to the child's PATH. `None` leaves PATH untouched.
fn child_path_with_bundled_uv(
    exe_dir: Option<&Path>,
    engine_dir: Option<&Path>,
    home_dir: Option<&Path>,
    path_var: Option<&OsStr>,
) -> Option<std::ffi::OsString> {
    let bundled_dir = find_bundled_uv(exe_dir, engine_dir)?.parent()?.to_path_buf();
    if has_uv_on_path(path_var) || local_bin_uv(home_dir).is_some() {
        return None;
    }
    let paths: Vec<PathBuf> = path_var.map(|v| env::split_paths(v).collect()).unwrap_or_default();
    env::join_paths(paths.into_iter().chain([bundled_dir])).ok()
}

/// Minimum valid timestamp for runtime/skills files (1970-01-02 UTC). Files extracted on
/// Windows east of UTC from an epoch-0 archive land in 1969, which breaks `uv`'s cache serializer
/// with `SystemTime must be later than UNIX_EPOCH`.
pub(crate) fn min_runtime_mtime() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(86_400)
}

const RUNTIME_SUBDIRS: [&str; 2] = ["prime-agent-runtime", "skills"];

fn walk_stale_runtime_files(engine: &Path, repair_with: Option<SystemTime>) -> usize {
    let Some(engine_dir) = engine.parent() else {
        return 0;
    };
    let cutoff = min_runtime_mtime();
    let mut stack: Vec<PathBuf> = RUNTIME_SUBDIRS
        .iter()
        .map(|sub| engine_dir.join(sub))
        .filter(|dir| dir.is_dir())
        .collect();
    let mut count = 0;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                let stale = meta.modified().map_or(true, |t| t < cutoff);
                if stale {
                    if let Some(time) = repair_with {
                        if set_file_mtime(&path, time).is_ok() {
                            count += 1;
                        }
                    } else {
                        count += 1;
                    }
                }
            }
        }
    }
    count
}

/// Counts files with pre-epoch modification times in `prime-agent-runtime` and `skills` beside `engine`.
pub fn count_stale_runtime_timestamps(engine: &Path) -> usize {
    walk_stale_runtime_files(engine, None)
}

/// Repairs pre-epoch modification times in both `prime-agent-runtime` and `skills` beside
/// `engine` (best-effort; never panics or aborts launch if permissions disallow touching files).
pub fn sanitize_runtime_timestamps(engine: &Path) -> usize {
    walk_stale_runtime_files(engine, Some(SystemTime::now()))
}

fn set_file_mtime(path: &Path, time: SystemTime) -> io::Result<()> {
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
        OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .open(path)
            .or_else(|_| OpenOptions::new().write(true).open(path))?
    };
    #[cfg(not(windows))]
    let file = OpenOptions::new().write(true).open(path)?;
    file.set_modified(time)
}

pub(crate) fn send(input: &mut impl Write, message: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *input, message)?;
    input.write_all(b"\n")?;
    input.flush()
}

/// Tracks in-flight ACP tool calls so an abrupt turn end or disconnect never leaves dangling
/// "running" rows in the transcript (DeerFlow `DanglingToolCall` hygiene pattern).
#[derive(Debug, Default)]
pub struct OpenToolTracker {
    open_ids: Vec<String>,
}

impl OpenToolTracker {
    pub fn observe(&mut self, patch: &ToolPatch) {
        let terminal = matches!(
            patch.status.as_deref(),
            Some("completed" | "failed" | "cancelled" | "error")
        );
        if terminal {
            self.open_ids.retain(|id| id != &patch.id);
        } else if !self.open_ids.iter().any(|id| id == &patch.id) {
            self.open_ids.push(patch.id.clone());
        }
    }

    pub fn drain_orphans(&mut self, status: &str, reason: &str) -> Vec<ToolPatch> {
        self.open_ids
            .drain(..)
            .map(|id| ToolPatch {
                id,
                title: None,
                kind: None,
                status: Some(status.to_owned()),
                raw_input: None,
                locations: Vec::new(),
                output: reason.to_owned(),
            })
            .collect()
    }
}

/// The child's command line and environment (no I/O; tested).
pub(crate) fn command_with_engine(engine: PathBuf, cwd: &Path, env: &[(&'static str, Secret)]) -> Command {
    let exe_dir = env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    command_with_inputs(
        engine,
        cwd,
        env,
        exe_dir.as_deref(),
        home().as_deref(),
        env::var_os("PATH").as_deref(),
        default_agent_dir().as_deref(),
    )
}

fn command_with_inputs(
    engine: PathBuf,
    cwd: &Path,
    env: &[(&'static str, Secret)],
    exe_dir: Option<&Path>,
    home_dir: Option<&Path>,
    path_var: Option<&OsStr>,
    agent_dir: Option<&Path>,
) -> Command {
    let engine_dir = engine.parent().map(Path::to_path_buf);
    let mut command = Command::new(engine);
    command
        .args(["--mode", "acp"])
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, key) in env {
        command.env(name, key.expose());
    }
    if let Some(dir) = agent_dir {
        command.env("PRIME_AGENT_CODING_AGENT_DIR", dir);
    }
    if let Some(path) = child_path_with_bundled_uv(exe_dir, engine_dir.as_deref(), home_dir, path_var) {
        command.env("PATH", path);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

const STDERR_RING_BYTES: usize = 65_536;

/// Byte-bounded ring buffer storing sanitized ACP child stderr lines (64 KB cap).
#[derive(Debug)]
pub struct StderrRing {
    max_bytes: usize,
    total_bytes: usize,
    lines: VecDeque<String>,
}

impl Default for StderrRing {
    fn default() -> Self {
        Self::with_capacity(STDERR_RING_BYTES)
    }
}

impl StderrRing {
    pub fn with_capacity(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            total_bytes: 0,
            lines: VecDeque::new(),
        }
    }

    pub fn push_line(&mut self, raw: &str, secrets: &[&Secret]) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || self.max_bytes == 0 {
            return;
        }
        let exact_redacted = crate::secret::redact(trimmed, secrets);
        let mut safe = sanitize_stderr_line(&exact_redacted);
        if safe.is_empty() {
            return;
        }
        if safe.len() > self.max_bytes {
            let mut cut = safe.len() - self.max_bytes;
            while !safe.is_char_boundary(cut) {
                cut += 1;
            }
            safe = safe[cut..].to_owned();
        }
        let add_bytes = safe.len() + usize::from(!self.lines.is_empty());
        while self.total_bytes + add_bytes > self.max_bytes {
            let Some(oldest) = self.lines.pop_front() else {
                self.total_bytes = 0;
                break;
            };
            let drop_bytes = oldest.len() + usize::from(!self.lines.is_empty());
            self.total_bytes = self.total_bytes.saturating_sub(drop_bytes);
        }
        let sep = usize::from(!self.lines.is_empty());
        self.total_bytes += safe.len() + sep;
        self.lines.push_back(safe);
    }

    pub fn last_line(&self) -> Option<&str> {
        self.lines.back().map(String::as_str)
    }

    pub fn tail_excerpt(&self, max_bytes: usize) -> String {
        if self.lines.is_empty() || max_bytes == 0 {
            return String::new();
        }
        let mut selected = Vec::new();
        let mut used = 0usize;
        for line in self.lines.iter().rev() {
            let extra = line.len() + usize::from(!selected.is_empty());
            if used + extra > max_bytes && !selected.is_empty() {
                break;
            }
            if line.len() > max_bytes && selected.is_empty() {
                let mut start = line.len() - max_bytes;
                while !line.is_char_boundary(start) {
                    start += 1;
                }
                selected.push(&line[start..]);
                break;
            }
            selected.push(line.as_str());
            used += extra;
        }
        selected.reverse();
        selected.join("\n")
    }

    #[cfg(test)]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }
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
    let engine_path = executable();
    sanitize_runtime_timestamps(&engine_path);
    let exe_dir = env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    ensure_daemon_uv(
        exe_dir.as_deref(),
        engine_path.parent(),
        home().as_deref(),
        env::var_os("PATH").as_deref(),
    );
    let mut command = command_with_engine(engine_path, cwd, &env);
    let spawned = command.spawn();
    let stderr_secrets: Vec<Secret> = env.iter().map(|(_, s)| s.clone()).collect();
    // The keys now live only in the child (and briefly in the stderr redactor); drop this side's command.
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
    let stderr = engine.0.stderr.take();
    let stderr_tail = Arc::new(Mutex::new(StderrRing::default()));
    if let Some(stderr) = stderr {
        let tail = stderr_tail.clone();
        let _ = thread::Builder::new()
            .name("prime-agent-acp-stderr".into())
            .spawn(move || {
                let refs: Vec<&Secret> = stderr_secrets.iter().collect();
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Ok(mut ring) = tail.lock() {
                        ring.push_line(&line, &refs);
                    }
                }
                drop(refs);
                drop(stderr_secrets);
            });
    } else {
        drop(stderr_secrets);
    }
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
    let mut pending_configs: Vec<(String, String)> = Vec::new();
    let mut open_tools = OpenToolTracker::default();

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
                    let close_id = next_id;
                    if send(
                        &mut input,
                        &json!({"jsonrpc":"2.0","id":close_id,
                        "method":"session/close","params":{"sessionId":id}}),
                    )
                    .is_ok()
                    {
                        let close_deadline = Instant::now() + Duration::from_secs(2);
                        loop {
                            let rem = close_deadline.saturating_duration_since(Instant::now());
                            if rem.is_zero() {
                                break;
                            }
                            match inbox.recv_timeout(rem) {
                                Ok(Message::Frame(frame))
                                    if frame["id"].as_u64() == Some(close_id) =>
                                {
                                    break;
                                }
                                Ok(Message::Closed) | Err(_) => break,
                                Ok(_) => continue,
                            }
                        }
                    }
                }
                break;
            }
            Message::Closed => {
                let status = engine.0.try_wait().ok().flatten().and_then(|s| s.code());
                let (detail, full_tail) = stderr_tail
                    .lock()
                    .ok()
                    .map(|ring| {
                        (
                            ring.last_line().filter(|s| !s.is_empty()).map(str::to_owned),
                            ring.tail_excerpt(4096),
                        )
                    })
                    .unwrap_or((None, String::new()));
                let msg = match (status, detail) {
                    (Some(code), Some(tail)) if code != 0 => {
                        format!("Prime Agent disconnected (exit {code}): {tail}")
                    }
                    (Some(code), None) if code != 0 => {
                        format!("Prime Agent disconnected (exit {code}).")
                    }
                    (_, Some(tail)) => format!("Prime Agent disconnected: {tail}"),
                    _ => "Prime Agent disconnected.".to_owned(),
                };
                if !full_tail.is_empty() {
                    crate::crash::append(&format!("{msg}\n{full_tail}"));
                }
                for orphan in open_tools.drain_orphans("failed", &msg) {
                    let _ = emit(Event::Tool(orphan));
                }
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, msg));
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
                } else if let Some(existing) =
                    pending_configs.iter_mut().find(|(id, _)| *id == config_id)
                {
                    existing.1 = value;
                } else {
                    pending_configs.push((config_id, value));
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
                        && session
                            .as_deref()
                            .or(resume.as_deref())
                            .is_some_and(|expected| {
                                frame["params"]["sessionId"].as_str() == Some(expected)
                            })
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
                                if let Event::Tool(patch) = &event {
                                    open_tools.observe(patch);
                                }
                                emit(event)?;
                            }
                        }
                    }
                    continue;
                }
                let id = frame["id"].as_u64();
                let error_text = rpc_error_message(&frame["error"]);
                let error = error_text.as_deref();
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
                        emit(Event::Ready(id.clone(), config))?;
                        for (config_id, value) in pending_configs.drain(..) {
                            send(
                                &mut input,
                                &json!({"jsonrpc":"2.0","id":next_id,"method":"session/set_config_option",
                                "params":{"sessionId":id,"configId":config_id,"value":value}}),
                            )?;
                            config_requests.push(next_id);
                            next_id += 1;
                        }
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
                            for orphan in open_tools.drain_orphans("failed", message) {
                                emit(Event::Tool(orphan))?;
                            }
                            emit(Event::PromptError(message.into()))?;
                        } else if let Some(reason) = frame["result"]["stopReason"].as_str() {
                            let orphan_status = if reason == "cancelled" { "cancelled" } else { "failed" };
                            let orphan_reason = if reason == "cancelled" {
                                "Cancelled before the tool finished."
                            } else {
                                "Tool call did not finish before the turn ended."
                            };
                            for orphan in open_tools.drain_orphans(orphan_status, orphan_reason) {
                                emit(Event::Tool(orphan))?;
                            }
                            if let Some(usage) = context_info::usage(&frame["result"]) {
                                emit(Event::Usage(usage))?;
                            }
                            emit(Event::Finished(reason.into()))?;
                        } else {
                            for orphan in open_tools.drain_orphans(
                                "failed",
                                "Prime Agent returned no turn status.",
                            ) {
                                emit(Event::Tool(orphan))?;
                            }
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
                output: annotate_kernel_error(
                    extract_tool_output(value),
                    redirection_guard_enforced(),
                ),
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
        "usage_update" => context_info::usage_update(value)
            .map(Event::Usage)
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// Combines JSON-RPC `error.message` with any non-empty `error.data` detail so generic
/// `-32603` ("Internal error") replies preserve their underlying cause.
pub(crate) fn rpc_error_message(error: &Value) -> Option<String> {
    let message = error["message"].as_str().map(str::trim).filter(|s| !s.is_empty())?;
    let data = &error["data"];
    let detail = data
        .as_str()
        .or_else(|| data["message"].as_str())
        .or_else(|| data["error"].as_str())
        .or_else(|| data["detail"].as_str())
        .or_else(|| data["details"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !message.contains(*s));
    Some(match detail {
        Some(detail) => format!("{message}: {detail}"),
        None => message.to_owned(),
    })
}

/// Extracts text output or error details from an ACP `tool_call` / `tool_call_update` payload.
pub(crate) fn extract_tool_output(value: &Value) -> String {
    let mut parts: Vec<String> = value["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| {
            part["content"]["text"]
                .as_str()
                .or_else(|| part["text"].as_str())
                .map(str::to_owned)
        })
        .collect();
    if parts.is_empty() {
        if let Some(err) = value["error"]
            .as_str()
            .or_else(|| value["error"]["message"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(err.to_owned());
        }
    }
    if parts.is_empty() {
        let raw = &value["rawOutput"];
        if let Some(text) = raw.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(text.to_owned());
        } else if raw.is_object() {
            for key in ["error", "stderr", "message", "output", "stdout"] {
                if let Some(text) = raw[key].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    parts.push(text.to_owned());
                }
            }
            if parts.is_empty()
                && matches!(value["status"].as_str(), Some("failed" | "error"))
                && let Ok(json) = serde_json::to_string(raw)
                && json != "{}"
            {
                parts.push(json);
            }
        }
    }
    parts.join("\n")
}

/// Masks common key/bearer-token patterns in child stderr before surfacing diagnostics.
fn sanitize_stderr_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len().min(512));
    let mut redact_next = false;
    for word in line.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        let lower = word.to_ascii_lowercase();
        if redact_next {
            out.push_str("[redacted]");
            redact_next = false;
        } else if lower == "bearer" {
            out.push_str(word);
            redact_next = true;
        } else if lower.starts_with("sk-")
            || lower.contains("api_key=")
            || lower.contains("token=")
            || lower.contains("secret=")
            || lower.contains("#1.0.")
            || lower.contains("rt1.")
        {
            out.push_str("[redacted]");
        } else {
            out.push_str(word);
        }
        if out.chars().count() >= 512 {
            out.push('…');
            break;
        }
    }
    out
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
        let agent_dir = PathBuf::from(r"C:\Users\example\.prime\agent");
        let command = command_with_inputs(
            PathBuf::from("prime-agent.exe"),
            Path::new("."),
            &[("SUBQ_API_KEY", key.clone())],
            None,
            None,
            None,
            Some(&agent_dir),
        );
        let envs: Vec<_> = command.get_envs().collect();
        assert_eq!(envs.len(), 2);
        assert!(envs.contains(&(OsStr::new("SUBQ_API_KEY"), Some(OsStr::new(key.expose())))));
        assert!(envs.contains(&(
            OsStr::new("PRIME_AGENT_CODING_AGENT_DIR"),
            Some(agent_dir.as_os_str()),
        )));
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
        let engine = root.join("bundle").join("prime-agent");
        let home = root.join("home");
        let path_dir = root.join("path");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&engine).unwrap();
        std::fs::create_dir_all(&path_dir).unwrap();
        let path_var = env::join_paths([&path_dir]).unwrap();
        let child = || {
            child_path_with_bundled_uv(
                Some(&app),
                Some(&engine),
                Some(&home),
                Some(&path_var),
            )
        };

        assert_eq!(child(), None, "nothing bundled");
        let engine_parent_uv = root.join("bundle").join("uv");
        touch(&engine_parent_uv.join(UV_EXE));
        let joined_engine = child().expect("engine-adjacent uv appended");
        let dirs: Vec<PathBuf> = env::split_paths(&joined_engine).collect();
        assert_eq!(dirs, [path_dir.clone(), engine_parent_uv]);

        touch(&app.join("uv").join(UV_EXE));
        let joined = child().expect("bundled uv next to app wins");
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
    fn sanitize_runtime_timestamps_advances_pre_epoch_files() {
        let root = scratch("mtime");
        let engine = root.join("prime-agent").join(AGENT_EXE);
        let runtime_file = root.join("prime-agent").join("prime-agent-runtime").join("pyproject.toml");
        let skill_file = root.join("prime-agent").join("skills").join("compact").join("pyproject.toml");
        let modern_file = root.join("prime-agent").join("prime-agent-runtime").join("modern.py");
        touch(&engine);
        touch(&runtime_file);
        touch(&skill_file);
        touch(&modern_file);

        let modern_before = fs::metadata(&modern_file).unwrap().modified().unwrap();
        let stale_time = SystemTime::UNIX_EPOCH
            .checked_sub(Duration::from_secs(5 * 3600))
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if set_file_mtime(&runtime_file, stale_time).is_ok()
            && set_file_mtime(&skill_file, stale_time).is_ok()
        {
            assert_eq!(count_stale_runtime_timestamps(&engine), 2);
            let repaired_count = sanitize_runtime_timestamps(&engine);
            assert_eq!(repaired_count, 2);
            assert_eq!(count_stale_runtime_timestamps(&engine), 0);
            assert!(fs::metadata(&runtime_file).unwrap().modified().unwrap() >= min_runtime_mtime());
            assert!(fs::metadata(&skill_file).unwrap().modified().unwrap() >= min_runtime_mtime());
            let modern_after = fs::metadata(&modern_file).unwrap().modified().unwrap();
            assert_eq!(modern_before, modern_after);
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ensure_daemon_uv_bootstraps_local_bin_without_overwriting_existing() {
        let root = scratch("daemon-uv");
        let app = root.join("app");
        let bundled = app.join("uv").join(UV_EXE);
        let home = root.join("home");
        let path_dir = root.join("path");
        std::fs::create_dir_all(&path_dir).unwrap();
        std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        std::fs::write(&bundled, b"bundled-uv").unwrap();
        let path_var = env::join_paths([&path_dir]).unwrap();

        let copied = ensure_daemon_uv(Some(&app), None, Some(&home), Some(&path_var))
            .expect("bootstraps bundled uv into ~/.local/bin");
        let expected = home.join(".local").join("bin").join(UV_EXE);
        assert_eq!(copied, expected);
        assert_eq!(fs::read(&expected).unwrap(), b"bundled-uv");

        // Never overwrites a user-installed ~/.local/bin/uv.
        fs::write(&expected, b"custom-uv").unwrap();
        let kept = ensure_daemon_uv(Some(&app), None, Some(&home), Some(&path_var));
        assert_eq!(kept, Some(expected.clone()));
        assert_eq!(fs::read(&expected).unwrap(), b"custom-uv");

        // Skips bootstrapping completely if uv is already on PATH.
        let home2 = root.join("home2");
        touch(&path_dir.join(UV_EXE));
        assert_eq!(ensure_daemon_uv(Some(&app), None, Some(&home2), Some(&path_var)), None);
        assert!(!home2.join(".local").join("bin").join(UV_EXE).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_executable_parses_cmd_launcher_on_path() {
        let root = scratch("cmd-shim");
        let bin = root.join("bin");
        let target = root.join("share").join("prime-agent").join("prime-agent.exe");
        touch(&target);
        let cmd = bin.join("prime-agent.cmd");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(
            &cmd,
            "@echo off\r\n\"%~dp0..\\share\\prime-agent\\prime-agent.exe\" %*\r\n",
        )
        .unwrap();

        let parsed = parse_cmd_launcher_target(&cmd, &fs::read_to_string(&cmd).unwrap()).unwrap();
        assert!(parsed.is_file());
        #[cfg(windows)]
        {
            let path_var = env::join_paths([&bin]).unwrap();
            let resolved = resolve_executable(None, None, None, Some(&path_var)).unwrap();
            assert_eq!(fs::canonicalize(resolved).unwrap(), fs::canonicalize(&target).unwrap());
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn open_tool_tracker_closes_orphans_on_abrupt_end() {
        let mut tracker = OpenToolTracker::default();
        tracker.observe(&ToolPatch {
            id: "t1".into(),
            status: Some("in_progress".into()),
            ..Default::default()
        });
        tracker.observe(&ToolPatch {
            id: "t2".into(),
            status: Some("pending".into()),
            ..Default::default()
        });
        tracker.observe(&ToolPatch {
            id: "t1".into(),
            status: Some("completed".into()),
            ..Default::default()
        });

        let orphans = tracker.drain_orphans("failed", "disconnected");
        assert_eq!(orphans.len(), 1);
        assert_eq!(orphans[0].id, "t2");
        assert_eq!(orphans[0].status.as_deref(), Some("failed"));
        assert_eq!(orphans[0].output, "disconnected");
        assert!(tracker.drain_orphans("failed", "again").is_empty());
    }

    #[test]
    fn stderr_ring_caps_at_64kb_and_drops_oldest() {
        let mut ring = StderrRing::default();
        let line = "x".repeat(400);
        for i in 0..300 {
            ring.push_line(&format!("line-{i:03} {line}"), &[]);
        }
        assert!(ring.total_bytes() <= STDERR_RING_BYTES);
        let tail = ring.tail_excerpt(STDERR_RING_BYTES);
        assert!(tail.contains("line-299"));
        assert!(!tail.contains("line-000"));
        assert!(ring.last_line().is_some_and(|l| l.starts_with("line-299")));
    }

    #[test]
    fn stderr_ring_redacts_exact_secrets_and_bearer_tokens() {
        let mut ring = StderrRing::default();
        let s = Secret::parse("custom-secret-value-98765").unwrap();
        ring.push_line(
            "auth failed Authorization: Bearer supersecrettoken sk-abc123 MY_API_KEY=xyz key=custom-secret-value-98765",
            &[&s],
        );
        let out = ring.last_line().unwrap();
        assert!(!out.contains("supersecrettoken"));
        assert!(!out.contains("sk-abc123"));
        assert!(!out.contains("xyz"));
        assert!(!out.contains(s.expose()));
        assert!(out.contains("[redacted]"));
    }

    #[test]
    fn rpc_error_message_includes_data_detail() {
        let err = json!({"code": -32603, "message": "Internal error", "data": "401 Unauthorized"});
        assert_eq!(
            rpc_error_message(&err).as_deref(),
            Some("Internal error: 401 Unauthorized")
        );
        let nested = json!({"code": -32603, "message": "Internal error", "data": {"detail": "upstream timeout"}});
        assert_eq!(
            rpc_error_message(&nested).as_deref(),
            Some("Internal error: upstream timeout")
        );
    }

    #[test]
    fn tool_call_update_reads_error_from_content_or_raw_output() {
        let raw_err = json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "c1",
            "status": "failed",
            "rawOutput": {"stderr": "uv pip install failed with exit code 2"}
        });
        assert!(matches!(
            update(&raw_err),
            Some(Event::Tool(ToolPatch { id, status: Some(s), output, .. }))
            if id == "c1" && s == "failed" && output == "uv pip install failed with exit code 2"
        ));

        let direct_text = json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "c2",
            "status": "failed",
            "content": [{"type": "text", "text": "Direct error line"}]
        });
        assert!(matches!(
            update(&direct_text),
            Some(Event::Tool(ToolPatch { id, output, .. }))
            if id == "c2" && output == "Direct error line"
        ));
    }

    #[test]
    fn kernel_error_annotation_guides_recovery() {
        let raw = "error: uv trampoline failed to spawn Python child process\n  Caused by: entity not found (os error 2)".to_owned();
        let guarded = annotate_kernel_error(raw.clone(), true);
        assert!(guarded.contains("RedirectionGuard"));
        assert!(guarded.contains("Start Menu"));
        // Calling twice does not duplicate the hint.
        assert_eq!(annotate_kernel_error(guarded.clone(), true), guarded);

        let normal = annotate_kernel_error(raw, false);
        assert!(normal.contains("Repair kernel"));
        assert_eq!(annotate_kernel_error("ok output".into(), true), "ok output");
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
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/acp");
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

    #[test]
    fn sanitize_stderr_redacts_opaque_thought_envelopes() {
        let line = "debug rt1.eyJhbGciOiJkaXIifQ.SECRET_BODY and #1.0.QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo== ok";
        let safe = sanitize_stderr_line(line);
        assert!(!safe.contains("SECRET_BODY"), "rt1. leaked in stderr: {safe}");
        assert!(
            !safe.contains("QUJDREVGR0hJSktM"),
            "#1.0. leaked in stderr: {safe}"
        );
        assert!(safe.contains("[redacted]"));
    }
}
