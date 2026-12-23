//! Typed ACP process & JSON-RPC client with request table, graceful 5 s `session/close`,
//! full `session/load` replay, paged `session/list`, config superseding, and non-blocking
//! exponential-backoff connection recovery.

use std::{
    collections::{HashMap, HashSet},
    env, io,
    io::{BufRead, BufReader, BufWriter},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver as StdReceiver, Sender as StdSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use async_channel::Receiver;
use serde_json::Value;

use crate::{
    agent::{
        Engine, NOT_FOUND, OpenToolTracker, StderrRing, command_with_engine, ensure_daemon_uv,
        executable, home, rpc_error_message, sanitize_runtime_timestamps, send,
    },
    config::ConfigOption,
    context_info,
    draft_store::canonical_workspace_key,
    secret::Secret,
    session_merge::{EngineSessionEntry, SessionListResult},
};

use super::{
    events::{AcpEnvelope, AcpEvent, AgentCaps, EventMeta, EventOrigin, StopReason},
    wire,
};

/// Default graceful `session/close` wait (docs/backend-spec.md §3.1).
pub const DEFAULT_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
pub const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
pub const DEFAULT_CANCEL_TIMEOUT: Duration = Duration::from_secs(15);
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_SESSION_LIST_PAGES: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReconnectPolicy {
    pub backoffs_ms: Vec<u64>,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        if let Ok(raw) = env::var("PAD_RECONNECT_BACKOFF_MS") {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed == "0" || trimmed.eq_ignore_ascii_case("none") {
                return Self::none();
            }
            let parsed: Vec<u64> = trimmed
                .split(',')
                .filter_map(|part| part.trim().parse::<u64>().ok())
                .collect();
            if !parsed.is_empty() {
                return Self { backoffs_ms: parsed };
            }
        }
        Self {
            backoffs_ms: vec![1_000, 2_000, 4_000, 8_000, 16_000],
        }
    }
}

impl ReconnectPolicy {
    pub fn none() -> Self {
        Self {
            backoffs_ms: Vec::new(),
        }
    }

    pub fn max_attempts(&self) -> u32 {
        u32::try_from(self.backoffs_ms.len()).unwrap_or(u32::MAX)
    }
}

#[derive(Clone, Debug)]
pub struct ClientOptions {
    pub handshake_timeout: Duration,
    pub cancel_timeout: Duration,
    pub close_timeout: Duration,
    pub request_timeout: Duration,
    pub reconnect: ReconnectPolicy,
    /// Optional explicit engine binary path (used by deterministic fake-engine tests without
    /// mutating process-wide environment variables).
    pub executable_override: Option<PathBuf>,
    /// Extra child-only environment variables (used by deterministic tests).
    pub child_env_overrides: Vec<(String, String)>,
    /// First-party HTTP MCP servers to register on `session/new` & `session/load` when
    /// `caps.mcp_http` is true.
    pub mcp_servers: Vec<wire::McpServerSpec>,
    /// Local conversation key stamped into every emitted [`AcpEnvelope`].
    pub local_session_key: String,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            handshake_timeout: DEFAULT_HANDSHAKE_TIMEOUT,
            cancel_timeout: DEFAULT_CANCEL_TIMEOUT,
            close_timeout: DEFAULT_CLOSE_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            reconnect: ReconnectPolicy::default(),
            executable_override: None,
            child_env_overrides: Vec::new(),
            mcp_servers: Vec::new(),
            local_session_key: String::new(),
        }
    }
}

static FALLBACK_ATTEMPT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Debug)]
enum Command {
    Prompt {
        attempt_id: u64,
        content: Vec<Value>,
    },
    Steer {
        message_id: String,
        text: String,
    },
    Pause,
    Resume,
    Permission(Value, Option<String>),
    Cancel,
    SetConfig(String, String),
    ListSessions {
        cwd: PathBuf,
        reply: StdSender<Result<SessionListResult, String>>,
    },
    ReconnectNow,
    Close,
}

enum ClientMsg {
    Cmd(Command),
    Frame(u64, Value),
    Closed(u64),
}

/// Handle to one typed ACP session client worker thread.
pub struct SessionHandle {
    tx: StdSender<ClientMsg>,
    embeds: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl SessionHandle {
    pub fn start(
        cwd: PathBuf,
        resume: Option<String>,
        env: Vec<(&'static str, Secret)>,
    ) -> io::Result<(Self, Receiver<AcpEnvelope>)> {
        Self::start_with_options(cwd, resume, env, ClientOptions::default())
    }

    pub fn start_with_options(
        cwd: PathBuf,
        resume: Option<String>,
        env: Vec<(&'static str, Secret)>,
        options: ClientOptions,
    ) -> io::Result<(Self, Receiver<AcpEnvelope>)> {
        let (tx, inbox) = mpsc::channel();
        let (events, view) = async_channel::unbounded();
        let worker_tx = tx.clone();
        let embeds = Arc::new(AtomicBool::new(false));
        let worker_embeds = embeds.clone();
        let worker = thread::Builder::new()
            .name("prime-agent-acp".into())
            .spawn(move || {
                run_session(cwd, resume, env, options, worker_tx, inbox, events, worker_embeds);
            })?;
        Ok((
            Self {
                tx,
                embeds,
                worker: Some(worker),
            },
            view,
        ))
    }

    pub fn embeds_context(&self) -> bool {
        self.embeds.load(Ordering::Relaxed)
    }

    pub fn prompt(&self, content: Vec<Value>) -> bool {
        let attempt_id = FALLBACK_ATTEMPT_ID.fetch_add(1, Ordering::Relaxed);
        self.prompt_attempt(attempt_id, content)
    }

    pub fn prompt_attempt(&self, attempt_id: u64, content: Vec<Value>) -> bool {
        self.tx
            .send(ClientMsg::Cmd(Command::Prompt {
                attempt_id,
                content,
            }))
            .is_ok()
    }

    pub fn steer(&self, message_id: String, text: String) -> bool {
        self.tx
            .send(ClientMsg::Cmd(Command::Steer { message_id, text }))
            .is_ok()
    }

    pub fn pause(&self) -> bool {
        self.tx.send(ClientMsg::Cmd(Command::Pause)).is_ok()
    }

    pub fn resume(&self) -> bool {
        self.tx.send(ClientMsg::Cmd(Command::Resume)).is_ok()
    }

    pub fn cancel(&self) -> bool {
        self.tx.send(ClientMsg::Cmd(Command::Cancel)).is_ok()
    }

    pub fn set_config(&self, config_id: String, value: String) -> bool {
        self.tx
            .send(ClientMsg::Cmd(Command::SetConfig(config_id, value)))
            .is_ok()
    }

    pub fn answer_permission(&self, id: Value, option: Option<String>) -> bool {
        self.tx
            .send(ClientMsg::Cmd(Command::Permission(id, option)))
            .is_ok()
    }

    pub fn list_sessions(
        &self,
        cwd: PathBuf,
        reply: StdSender<Result<SessionListResult, String>>,
    ) -> bool {
        self.tx
            .send(ClientMsg::Cmd(Command::ListSessions { cwd, reply }))
            .is_ok()
    }

    pub fn reconnect_now(&self) -> bool {
        self.tx.send(ClientMsg::Cmd(Command::ReconnectNow)).is_ok()
    }

    /// Initiates graceful `session/close` asynchronously (up to `close_timeout`, default 5 s).
    pub fn close(mut self) {
        let _ = self.tx.send(ClientMsg::Cmd(Command::Close));
        self.worker.take();
    }

    /// Sends graceful `session/close` and blocks until the client thread finishes shutting down.
    pub fn close_and_wait(mut self) {
        let _ = self.tx.send(ClientMsg::Cmd(Command::Close));
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for SessionHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(ClientMsg::Cmd(Command::Close));
    }
}

enum RequestKind {
    Initialize,
    SessionNew,
    SessionLoad {
        is_reconnect: bool,
    },
    Prompt,
    SetConfig {
        config_id: String,
    },
    SessionList {
        cwd: PathBuf,
        acc: Vec<EngineSessionEntry>,
        pages: usize,
        seen_cursors: HashSet<String>,
        reply: StdSender<Result<SessionListResult, String>>,
    },
    Steer {
        message_id: String,
        text: String,
    },
    Pause,
    Resume,
}

struct PendingRequest {
    kind: RequestKind,
    deadline: Option<Instant>,
}

struct ActiveChild {
    conn_seq: u64,
    _engine: Engine,
    input: BufWriter<std::process::ChildStdin>,
    stderr_tail: Arc<Mutex<StderrRing>>,
    stderr_thread: Option<JoinHandle<()>>,
}

struct PersistentState {
    cwd: PathBuf,
    workspace_key: String,
    local_session_key: String,
    resume: Option<String>,
    session_id: Option<String>,
    caps: AgentCaps,
    queued_prompt: Option<(u64, Vec<Value>)>,
    in_flight_prompt: Option<(u64, Vec<Value>)>,
    prompt_accepted_for_attempt: Option<u64>,
    pending_configs: Vec<(String, String)>,
    queued_configs: HashMap<String, String>,
    current_configs: HashMap<String, String>,
    pending_lists: Vec<(PathBuf, StdSender<Result<SessionListResult, String>>)>,
    open_tools: OpenToolTracker,
}

impl PersistentState {
    fn new(cwd: PathBuf, local_session_key: String, resume: Option<String>) -> Self {
        let workspace_key = canonical_workspace_key(&cwd);
        Self {
            cwd,
            workspace_key,
            local_session_key,
            resume,
            session_id: None,
            caps: AgentCaps::default(),
            queued_prompt: None,
            in_flight_prompt: None,
            prompt_accepted_for_attempt: None,
            pending_configs: Vec::new(),
            queued_configs: HashMap::new(),
            current_configs: HashMap::new(),
            pending_lists: Vec::new(),
            open_tools: OpenToolTracker::default(),
        }
    }
}

fn stamp_envelope(
    state: &PersistentState,
    conn_seq: u64,
    seq: &mut u64,
    origin: EventOrigin,
    remote_session_id: Option<String>,
    attempt_id: Option<u64>,
    request_id: Option<u64>,
    event: AcpEvent,
) -> AcpEnvelope {
    *seq = seq.saturating_add(1);
    AcpEnvelope {
        meta: EventMeta {
            workspace_key: state.workspace_key.clone(),
            local_session_key: state.local_session_key.clone(),
            connection_gen: conn_seq,
            seq: *seq,
            remote_session_id,
            attempt_id,
            request_id,
            origin,
        },
        event,
    }
}

enum ConnectionExit {
    ClosedByUser,
    Fatal {
        message: String,
        stderr_tail: Option<String>,
    },
    Recoverable {
        reason: String,
        stderr_tail: Option<String>,
    },
}

fn spawn_child(
    conn_seq: u64,
    cwd: &Path,
    env: &[(&'static str, Secret)],
    options: &ClientOptions,
    tx: &StdSender<ClientMsg>,
) -> Result<ActiveChild, (bool, String)> {
    let engine_path = options
        .executable_override
        .clone()
        .unwrap_or_else(executable);
    sanitize_runtime_timestamps(&engine_path);
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    ensure_daemon_uv(
        exe_dir.as_deref(),
        engine_path.parent(),
        home().as_deref(),
        env::var_os("PATH").as_deref(),
    );
    let mut command = command_with_engine(engine_path, cwd, env);
    for (k, v) in &options.child_env_overrides {
        command.env(k, v);
    }
    let spawned = command.spawn();
    drop(command);
    let mut engine = Engine(spawned.map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            (false, NOT_FOUND.to_owned())
        } else {
            (true, error.to_string())
        }
    })?);
    let stdin = engine.0.stdin.take().expect("piped stdin");
    let stdout = engine.0.stdout.take().expect("piped stdout");
    let stderr = engine.0.stderr.take();
    let stderr_tail = Arc::new(Mutex::new(StderrRing::default()));
    let mut stderr_thread = None;
    if let Some(stderr) = stderr {
        let tail = stderr_tail.clone();
        let secrets: Vec<Secret> = env.iter().map(|(_, s)| s.clone()).collect();
        stderr_thread = thread::Builder::new()
            .name("prime-agent-acp-stderr".into())
            .spawn(move || {
                let refs: Vec<&Secret> = secrets.iter().collect();
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Ok(mut ring) = tail.lock() {
                        ring.push_line(&line, &refs);
                    }
                }
                drop(refs);
                drop(secrets);
            })
            .ok();
    }
    let reader_tx = tx.clone();
    thread::Builder::new()
        .name("prime-agent-acp-reader".into())
        .spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str(&line)
                    && reader_tx.send(ClientMsg::Frame(conn_seq, value)).is_err()
                {
                    return;
                }
            }
            let _ = reader_tx.send(ClientMsg::Closed(conn_seq));
        })
        .map_err(|e| (true, e.to_string()))?;

    Ok(ActiveChild {
        conn_seq,
        _engine: engine,
        input: BufWriter::new(stdin),
        stderr_tail,
        stderr_thread,
    })
}

fn read_stderr_summary(child: &mut ActiveChild, force_kill: bool) -> (String, Option<String>) {
    if force_kill {
        let _ = child._engine.0.kill();
    }
    let status = child._engine.0.wait().ok().and_then(|s| s.code());
    if let Some(handle) = child.stderr_thread.take() {
        let _ = handle.join();
    }
    let (detail, full_tail) = child
        .stderr_tail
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
        (Some(code), None) if code != 0 => format!("Prime Agent disconnected (exit {code})."),
        (_, Some(tail)) => format!("Prime Agent disconnected: {tail}"),
        _ => "Prime Agent disconnected.".to_owned(),
    };
    let tail_opt = (!full_tail.is_empty()).then_some(full_tail);
    (msg, tail_opt)
}

#[allow(clippy::too_many_arguments)]
fn run_session(
    cwd: PathBuf,
    resume: Option<String>,
    env: Vec<(&'static str, Secret)>,
    options: ClientOptions,
    tx: StdSender<ClientMsg>,
    inbox: StdReceiver<ClientMsg>,
    events: async_channel::Sender<AcpEnvelope>,
    embeds: Arc<AtomicBool>,
) {
    let mut state = PersistentState::new(cwd, options.local_session_key.clone(), resume);
    let mut conn_seq: u64 = 0;
    let mut attempt: u32 = 0;
    let max_attempts = options.reconnect.max_attempts();

    loop {
        conn_seq += 1;
        let mut seq: u64 = 0;
        let is_reconnect = attempt > 0;
        let child = match spawn_child(conn_seq, &state.cwd, &env, &options, &tx) {
            Ok(child) => child,
            Err((recoverable, reason)) => {
                if !recoverable || attempt >= max_attempts {
                    let emit = |state: &PersistentState, seq: &mut u64, origin, aid, ev| {
                        events
                            .send_blocking(stamp_envelope(
                                state,
                                conn_seq,
                                seq,
                                origin,
                                state.session_id.clone(),
                                aid,
                                None,
                                ev,
                            ))
                            .is_ok()
                    };
                    fail_terminal(&mut state, &mut seq, reason, None, &emit);
                    break;
                }
                attempt += 1;
                let backoff_ms = options.reconnect.backoffs_ms[(attempt - 1) as usize];
                let env_ev = stamp_envelope(
                    &state,
                    conn_seq,
                    &mut seq,
                    EventOrigin::Reconnect,
                    state.session_id.clone(),
                    state.in_flight_prompt.as_ref().map(|(a, _)| *a),
                    None,
                    AcpEvent::Reconnecting {
                        attempt,
                        max_attempts,
                        retry_in_ms: backoff_ms,
                        reason,
                    },
                );
                if events.send_blocking(env_ev).is_err() {
                    break;
                }
                let emit = |state: &PersistentState, seq: &mut u64, origin, aid, ev| {
                    events
                        .send_blocking(stamp_envelope(
                            state,
                            conn_seq,
                            seq,
                            origin,
                            state.session_id.clone(),
                            aid,
                            None,
                            ev,
                        ))
                        .is_ok()
                };
                match wait_backoff(backoff_ms, &inbox, &mut state, &mut seq, &emit) {
                    BackoffOutcome::Retry => continue,
                    BackoffOutcome::Close => break,
                }
            }
        };

        let exit = run_connection(
            child,
            is_reconnect,
            &options,
            &inbox,
            &mut state,
            &mut seq,
            &events,
            &embeds,
            &mut attempt,
        );

        match exit {
            ConnectionExit::ClosedByUser => break,
            ConnectionExit::Fatal {
                message,
                stderr_tail,
            } => {
                let emit = |state: &PersistentState, seq: &mut u64, origin, aid, ev| {
                    events
                        .send_blocking(stamp_envelope(
                            state,
                            conn_seq,
                            seq,
                            origin,
                            state.session_id.clone(),
                            aid,
                            None,
                            ev,
                        ))
                        .is_ok()
                };
                fail_terminal(&mut state, &mut seq, message, stderr_tail, &emit);
                break;
            }
            ConnectionExit::Recoverable {
                reason,
                stderr_tail,
            } => {
                let emit = |state: &PersistentState, seq: &mut u64, origin, aid, ev| {
                    events
                        .send_blocking(stamp_envelope(
                            state,
                            conn_seq,
                            seq,
                            origin,
                            state.session_id.clone(),
                            aid,
                            None,
                            ev,
                        ))
                        .is_ok()
                };
                if attempt >= max_attempts {
                    fail_terminal(&mut state, &mut seq, reason, stderr_tail, &emit);
                    break;
                }
                attempt += 1;
                let backoff_ms = options.reconnect.backoffs_ms[(attempt - 1) as usize];
                let ev = AcpEvent::Reconnecting {
                    attempt,
                    max_attempts,
                    retry_in_ms: backoff_ms,
                    reason,
                };
                let aid = state.in_flight_prompt.as_ref().map(|(a, _)| *a);
                if !emit(&state, &mut seq, EventOrigin::Reconnect, aid, ev) {
                    break;
                }
                match wait_backoff(backoff_ms, &inbox, &mut state, &mut seq, &emit) {
                    BackoffOutcome::Retry => continue,
                    BackoffOutcome::Close => break,
                }
            }
        }
    }

    drop(env);
}

enum BackoffOutcome {
    Retry,
    Close,
}

fn wait_backoff(
    backoff_ms: u64,
    inbox: &StdReceiver<ClientMsg>,
    state: &mut PersistentState,
    seq: &mut u64,
    emit: &impl Fn(&PersistentState, &mut u64, EventOrigin, Option<u64>, AcpEvent) -> bool,
) -> BackoffOutcome {
    let deadline = Instant::now() + Duration::from_millis(backoff_ms);
    loop {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return BackoffOutcome::Retry;
        }
        match inbox.recv_timeout(rem) {
            Ok(ClientMsg::Cmd(Command::Close)) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                return BackoffOutcome::Close;
            }
            Ok(ClientMsg::Cmd(Command::ReconnectNow)) => return BackoffOutcome::Retry,
            Ok(ClientMsg::Cmd(Command::Cancel)) => {
                let queued = state.queued_prompt.take();
                if let Some((aid, _)) = state.in_flight_prompt.take().or(queued) {
                    for orphan in state.open_tools.drain_orphans(
                        "cancelled",
                        "Cancelled while reconnecting to Prime Agent.",
                    ) {
                        let _ = emit(state, seq, EventOrigin::Live, Some(aid), AcpEvent::Tool(orphan.into()));
                    }
                    let _ = emit(
                        state,
                        seq,
                        EventOrigin::Live,
                        Some(aid),
                        AcpEvent::TurnEnded {
                            stop_reason: StopReason::Cancelled,
                        },
                    );
                }
            }
            Ok(ClientMsg::Cmd(Command::Prompt {
                attempt_id,
                content,
            })) => {
                if state.in_flight_prompt.is_none() && state.queued_prompt.is_none() {
                    state.queued_prompt = Some((attempt_id, content));
                } else {
                    let _ = emit(
                        state,
                        seq,
                        EventOrigin::Live,
                        Some(attempt_id),
                        AcpEvent::TurnFailed {
                            message: "Another turn is already active.".into(),
                        },
                    );
                }
            }
            Ok(ClientMsg::Cmd(Command::SetConfig(cid, val))) => {
                upsert_pending_config(&mut state.pending_configs, cid, val);
            }
            Ok(ClientMsg::Cmd(Command::ListSessions { cwd, reply })) => {
                state.pending_lists.push((cwd, reply));
            }
            Ok(ClientMsg::Cmd(Command::Steer { message_id, .. })) => {
                let _ = emit(
                    state,
                    seq,
                    EventOrigin::Live,
                    state.in_flight_prompt.as_ref().map(|(a, _)| *a),
                    AcpEvent::SteerRejected {
                        message_id,
                        reason: "Reconnecting to Prime Agent.".into(),
                    },
                );
            }
            Ok(ClientMsg::Cmd(Command::Permission(..)))
            | Ok(ClientMsg::Cmd(Command::Pause))
            | Ok(ClientMsg::Cmd(Command::Resume))
            | Ok(ClientMsg::Frame(..))
            | Ok(ClientMsg::Closed(..)) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => return BackoffOutcome::Retry,
        }
    }
}

fn fail_terminal(
    state: &mut PersistentState,
    seq: &mut u64,
    message: String,
    stderr_tail: Option<String>,
    emit: &impl Fn(&PersistentState, &mut u64, EventOrigin, Option<u64>, AcpEvent) -> bool,
) {
    if let Some(tail) = &stderr_tail {
        crate::crash::append(&format!("{message}\n{tail}"));
    }
    let active_aid = state
        .in_flight_prompt
        .take()
        .or_else(|| state.queued_prompt.take())
        .map(|(a, _)| a);
    if let Some(aid) = active_aid {
        for orphan in state.open_tools.drain_orphans("failed", &message) {
            let _ = emit(
                state,
                seq,
                EventOrigin::Live,
                Some(aid),
                AcpEvent::Tool(orphan.into()),
            );
        }
    }
    for (_, reply) in state.pending_lists.drain(..) {
        let _ = reply.send(Err(message.clone()));
    }
    let _ = emit(
        state,
        seq,
        EventOrigin::Live,
        active_aid,
        AcpEvent::Disconnected {
            message,
            stderr_tail,
        },
    );
}

fn upsert_pending_config(list: &mut Vec<(String, String)>, cid: String, val: String) {
    if let Some(existing) = list.iter_mut().find(|(id, _)| *id == cid) {
        existing.1 = val;
    } else {
        list.push((cid, val));
    }
}

#[allow(clippy::too_many_arguments)]
fn run_connection(
    mut child: ActiveChild,
    is_reconnect: bool,
    options: &ClientOptions,
    inbox: &StdReceiver<ClientMsg>,
    state: &mut PersistentState,
    seq: &mut u64,
    events: &async_channel::Sender<AcpEnvelope>,
    embeds: &AtomicBool,
    attempt: &mut u32,
) -> ConnectionExit {
    let conn_seq = child.conn_seq;
    let emit = |state: &PersistentState,
                seq: &mut u64,
                origin: EventOrigin,
                remote_sid: Option<String>,
                attempt_id: Option<u64>,
                request_id: Option<u64>,
                event: AcpEvent| {
        events
            .send_blocking(stamp_envelope(
                state,
                conn_seq,
                seq,
                origin,
                remote_sid,
                attempt_id,
                request_id,
                event,
            ))
            .map_err(|_| ConnectionExit::ClosedByUser)
    };

    let mut next_id: u64 = 1;
    let mut alloc_id = || {
        let id = next_id;
        next_id += 1;
        id
    };

    let mut pending: HashMap<u64, PendingRequest> = HashMap::new();
    let mut session_established = false;
    let mut loading_new_open = false;
    let mut loading_reconnect = false;
    let mut active_load_req_id: Option<u64> = None;
    let mut permissions: Vec<Value> = Vec::new();
    let mut active_prompt_id: Option<u64> = None;
    let mut active_attempt_id: Option<u64> = None;

    let init_id = alloc_id();
    if let Err(err) = send(&mut child.input, &wire::initialize_request(init_id)) {
        return ConnectionExit::Recoverable {
            reason: err.to_string(),
            stderr_tail: None,
        };
    }
    pending.insert(
        init_id,
        PendingRequest {
            kind: RequestKind::Initialize,
            deadline: Some(Instant::now() + options.handshake_timeout),
        },
    );

    loop {
        let now = Instant::now();
        let next_deadline = pending.values().filter_map(|r| r.deadline).min();
        let wait = next_deadline
            .map(|d| d.saturating_duration_since(now))
            .unwrap_or_else(|| Duration::from_secs(3600));

        let msg = match inbox.recv_timeout(wait) {
            Ok(msg) => msg,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some((expired_id, reason)) = find_expired_request(&pending, Instant::now()) {
                    let removed = pending.remove(&expired_id);
                    if let Some(req) = removed {
                        match req.kind {
                            RequestKind::Initialize
                            | RequestKind::SessionNew
                            | RequestKind::SessionLoad { .. } => {
                                let (_, tail) = read_stderr_summary(&mut child, true);
                                fail_pending_lists(&mut pending, &reason);
                                return ConnectionExit::Recoverable {
                                    reason,
                                    stderr_tail: tail,
                                };
                            }
                            RequestKind::Prompt => {
                                for p in permissions.drain(..) {
                                    let _ = send(&mut child.input, &wire::permission_response(&p, None));
                                }
                                let aid = active_attempt_id.take();
                                let req_id = active_prompt_id.take();
                                state.in_flight_prompt = None;
                                state.prompt_accepted_for_attempt = None;
                                for orphan in state.open_tools.drain_orphans("cancelled", &reason) {
                                    if let Err(exit) = emit(
                                        state,
                                        seq,
                                        EventOrigin::Live,
                                        state.session_id.clone(),
                                        aid,
                                        req_id,
                                        AcpEvent::Tool(orphan.into()),
                                    ) {
                                        return exit;
                                    }
                                }
                                if let Err(exit) = emit(
                                    state,
                                    seq,
                                    EventOrigin::Live,
                                    state.session_id.clone(),
                                    aid,
                                    req_id,
                                    AcpEvent::TurnEnded {
                                        stop_reason: StopReason::Cancelled,
                                    },
                                ) {
                                    return exit;
                                }
                            }
                            RequestKind::SetConfig { config_id } => {
                                if let Err(exit) = emit(
                                    state,
                                    seq,
                                    EventOrigin::Live,
                                    state.session_id.clone(),
                                    None,
                                    Some(expired_id),
                                    AcpEvent::ConfigError {
                                        config_id,
                                        message: reason,
                                    },
                                ) {
                                    return exit;
                                }
                            }
                            RequestKind::SessionList { reply, .. } => {
                                let _ = reply.send(Err(reason));
                            }
                            RequestKind::Steer { message_id, .. } => {
                                if let Err(exit) = emit(
                                    state,
                                    seq,
                                    EventOrigin::Live,
                                    state.session_id.clone(),
                                    active_attempt_id,
                                    Some(expired_id),
                                    AcpEvent::SteerRejected {
                                        message_id,
                                        reason,
                                    },
                                ) {
                                    return exit;
                                }
                            }
                            RequestKind::Pause | RequestKind::Resume => {}
                        }
                    }
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return ConnectionExit::ClosedByUser,
        };

        match msg {
            ClientMsg::Cmd(Command::Close) => {
                if session_established && let Some(sid) = &state.session_id {
                    if active_prompt_id.is_some() {
                        let _ = send(&mut child.input, &wire::session_cancel_notification(sid));
                    }
                    let close_id = alloc_id();
                    if send(&mut child.input, &wire::session_close_request(close_id, sid)).is_ok() {
                        wait_for_close_reply(child.conn_seq, close_id, options.close_timeout, inbox);
                    }
                }
                return ConnectionExit::ClosedByUser;
            }
            ClientMsg::Closed(seq) if seq != child.conn_seq => continue,
            ClientMsg::Closed(_) => {
                let (reason, tail) = read_stderr_summary(&mut child, false);
                fail_pending_lists(&mut pending, &reason);
                return ConnectionExit::Recoverable {
                    reason,
                    stderr_tail: tail,
                };
            }
            ClientMsg::Frame(seq, _) if seq != child.conn_seq => continue,
            ClientMsg::Frame(_, frame) => {
                if let Some(method) = frame["method"].as_str() {
                    if !frame["id"].is_null() {
                        let req_id = &frame["id"];
                        if method == "session/request_permission" {
                            let expected_sid = state.session_id.as_deref();
                            if active_prompt_id.is_some()
                                && frame["params"]["sessionId"].as_str() == expected_sid
                                && let Some(approval) =
                                    crate::approval::Approval::from_request(req_id, &frame["params"])
                            {
                                permissions.push(req_id.clone());
                                if let Err(exit) = emit(
                                    state,
                                    seq,
                                    EventOrigin::Live,
                                    state.session_id.clone(),
                                    active_attempt_id,
                                    active_prompt_id,
                                    AcpEvent::PermissionRequest(approval),
                                ) {
                                    return exit;
                                }
                            } else {
                                let _ = send(&mut child.input, &wire::permission_response(req_id, None));
                            }
                        } else {
                            let _ = send(
                                &mut child.input,
                                &serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": req_id,
                                    "error": {"code": -32601, "message": "Client method is unavailable"}
                                }),
                            );
                        }
                    } else if method == "session/update" {
                        let matches_sid = state
                            .session_id
                            .as_deref()
                            .or(state.resume.as_deref())
                            .is_some_and(|expected| {
                                frame["params"]["sessionId"].as_str() == Some(expected)
                            });
                        if matches_sid {
                            let value = &frame["params"]["update"];
                            let kind = value["sessionUpdate"].as_str();
                            let session_scoped = matches!(
                                kind,
                                Some("config_option_update" | "session_info_update")
                            );
                            let allow_turn_frame =
                                active_prompt_id.is_some() || loading_new_open;
                            // On reconnect replay, avoid duplicating historical turn chunks the UI
                            // already holds while still accepting config/subagent state.
                            if (allow_turn_frame || session_scoped)
                                && !(loading_reconnect && !session_scoped)
                            {
                                let (origin, ev_attempt, ev_req_id) = if loading_new_open {
                                    (EventOrigin::HistoryReplay, None, active_load_req_id)
                                } else if loading_reconnect {
                                    (EventOrigin::Reconnect, None, active_load_req_id)
                                } else {
                                    (EventOrigin::Live, active_attempt_id, active_prompt_id)
                                };
                                for event in wire::parse_updates(value) {
                                    match &event {
                                        AcpEvent::Tool(patch) if !loading_new_open && !loading_reconnect => {
                                            state.open_tools.observe(&crate::agent::ToolPatch {
                                                id: patch.id.clone(),
                                                title: patch.title.clone(),
                                                kind: patch.kind.clone(),
                                                status: patch.status.clone(),
                                                raw_input: patch.raw_input.clone(),
                                                locations: patch
                                                    .locations
                                                    .iter()
                                                    .map(|l| l.path.clone())
                                                    .collect(),
                                                output: patch.output.clone(),
                                            });
                                        }
                                        AcpEvent::Config(opts) => {
                                            record_current_configs(&mut state.current_configs, opts);
                                        }
                                        _ => {}
                                    }
                                    if let Err(exit) = emit(
                                        state,
                                        seq,
                                        origin,
                                        state.session_id.clone(),
                                        ev_attempt,
                                        ev_req_id,
                                        event,
                                    ) {
                                        return exit;
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }

                let Some(resp_id) = frame["id"].as_u64() else {
                    continue;
                };
                let Some(req) = pending.remove(&resp_id) else {
                    continue;
                };
                let error_text = rpc_error_message(&frame["error"]);
                let error = error_text.as_deref();

                match req.kind {
                    RequestKind::Initialize => {
                        if frame["result"]["protocolVersion"].as_u64() != Some(1) {
                            let msg = error
                                .unwrap_or("Prime Agent returned an unsupported ACP version.")
                                .to_owned();
                            fail_pending_lists(&mut pending, &msg);
                            return ConnectionExit::Fatal {
                                message: msg,
                                stderr_tail: None,
                            };
                        }
                        let (info, caps) = wire::parse_initialize_result(&frame["result"]);
                        state.caps = caps.clone();
                        embeds.store(caps.embedded_context, Ordering::Relaxed);
                        if !is_reconnect
                            && let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Live,
                                state.session_id.clone(),
                                None,
                                Some(resp_id),
                                AcpEvent::Connected {
                                    agent: info,
                                    caps: caps.clone(),
                                },
                            )
                        {
                            return exit;
                        }

                        let mcp_slice: &[wire::McpServerSpec] = if caps.mcp_http {
                            &options.mcp_servers
                        } else {
                            &[]
                        };
                        let want_session = state
                            .session_id
                            .clone()
                            .or_else(|| (!is_reconnect).then(|| state.resume.clone()).flatten());
                        let next_req_id = alloc_id();
                        if let Some(target_sid) = want_session {
                            if !caps.load_session {
                                if is_reconnect {
                                    state.session_id = None;
                                    if let Err(e) = send(
                                        &mut child.input,
                                        &wire::session_new_request_with_mcp(
                                            next_req_id,
                                            &state.cwd,
                                            mcp_slice,
                                        ),
                                    ) {
                                        return ConnectionExit::Recoverable {
                                            reason: e.to_string(),
                                            stderr_tail: None,
                                        };
                                    }
                                    pending.insert(
                                        next_req_id,
                                        PendingRequest {
                                            kind: RequestKind::SessionNew,
                                            deadline: Some(Instant::now() + options.handshake_timeout),
                                        },
                                    );
                                    continue;
                                }
                                let msg = "This Prime Agent build cannot reopen sessions.".to_owned();
                                fail_pending_lists(&mut pending, &msg);
                                return ConnectionExit::Fatal {
                                    message: msg,
                                    stderr_tail: None,
                                };
                            }
                            if let Err(e) = send(
                                &mut child.input,
                                &wire::session_load_request_with_mcp(
                                    next_req_id,
                                    &state.cwd,
                                    &target_sid,
                                    mcp_slice,
                                ),
                            ) {
                                return ConnectionExit::Recoverable {
                                    reason: e.to_string(),
                                    stderr_tail: None,
                                };
                            }
                            active_load_req_id = Some(next_req_id);
                            if is_reconnect {
                                loading_reconnect = true;
                            } else {
                                loading_new_open = true;
                                state.session_id = Some(target_sid.clone());
                                if let Err(exit) = emit(
                                    state,
                                    seq,
                                    EventOrigin::HistoryReplay,
                                    Some(target_sid),
                                    None,
                                    Some(next_req_id),
                                    AcpEvent::ReplayStarted {
                                        session_id: state.session_id.clone().unwrap_or_default(),
                                    },
                                ) {
                                    return exit;
                                }
                            }
                            pending.insert(
                                next_req_id,
                                PendingRequest {
                                    kind: RequestKind::SessionLoad { is_reconnect },
                                    deadline: Some(Instant::now() + options.handshake_timeout),
                                },
                            );
                        } else {
                            if let Err(e) = send(
                                &mut child.input,
                                &wire::session_new_request_with_mcp(
                                    next_req_id,
                                    &state.cwd,
                                    mcp_slice,
                                ),
                            ) {
                                return ConnectionExit::Recoverable {
                                    reason: e.to_string(),
                                    stderr_tail: None,
                                };
                            }
                            pending.insert(
                                next_req_id,
                                PendingRequest {
                                    kind: RequestKind::SessionNew,
                                    deadline: Some(Instant::now() + options.handshake_timeout),
                                },
                            );
                        }
                    }
                    RequestKind::SessionNew => {
                        if let Some(msg) = error {
                            let (_, tail) = read_stderr_summary(&mut child, true);
                            return ConnectionExit::Fatal {
                                message: msg.to_owned(),
                                stderr_tail: tail,
                            };
                        }
                        let Some(sid) = frame["result"]["sessionId"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                        else {
                            return ConnectionExit::Fatal {
                                message: "Prime Agent returned no session ID.".into(),
                                stderr_tail: None,
                            };
                        };
                        let config = ConfigOption::parse_list(&frame["result"]["configOptions"]);
                        record_current_configs(&mut state.current_configs, &config);
                        state.session_id = Some(sid.clone());
                        session_established = true;
                        *attempt = 0;
                        let ready_origin = if is_reconnect {
                            EventOrigin::Reconnect
                        } else {
                            EventOrigin::Live
                        };
                        if let Err(exit) = emit(
                            state,
                            seq,
                            ready_origin,
                            Some(sid.clone()),
                            None,
                            Some(resp_id),
                            AcpEvent::SessionReady {
                                session_id: sid.clone(),
                                config,
                                replaying: false,
                            },
                        ) {
                            return exit;
                        }
                        if is_reconnect {
                            let inflight_aid = state.in_flight_prompt.as_ref().map(|(a, _)| *a);
                            if let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Reconnect,
                                Some(sid.clone()),
                                inflight_aid,
                                Some(resp_id),
                                AcpEvent::Reconnected,
                            ) {
                                return exit;
                            }
                            if let Some(prompt_blocks) = state.in_flight_prompt.take() {
                                state.queued_prompt = Some(prompt_blocks);
                            }
                        }
                    }
                    RequestKind::SessionLoad {
                        is_reconnect: was_reconnect,
                    } => {
                        loading_new_open = false;
                        loading_reconnect = false;
                        active_load_req_id = None;
                        if let Some(msg) = error {
                            if was_reconnect {
                                // Daemon restarted and forgot the old session ID: fall back to a
                                // fresh session cleanly so the user isn't kicked out mid-turn.
                                state.session_id = None;
                                let fallback_id = alloc_id();
                                let fallback_mcp: &[wire::McpServerSpec] = if state.caps.mcp_http {
                                    &options.mcp_servers
                                } else {
                                    &[]
                                };
                                if let Err(e) = send(
                                    &mut child.input,
                                    &wire::session_new_request_with_mcp(
                                        fallback_id,
                                        &state.cwd,
                                        fallback_mcp,
                                    ),
                                ) {
                                    return ConnectionExit::Recoverable {
                                        reason: e.to_string(),
                                        stderr_tail: None,
                                    };
                                }
                                pending.insert(
                                    fallback_id,
                                    PendingRequest {
                                        kind: RequestKind::SessionNew,
                                        deadline: Some(Instant::now() + options.handshake_timeout),
                                    },
                                );
                                continue;
                            }
                            let (_, tail) = read_stderr_summary(&mut child, true);
                            return ConnectionExit::Fatal {
                                message: msg.to_owned(),
                                stderr_tail: tail,
                            };
                        }
                        let config = ConfigOption::parse_list(&frame["result"]["configOptions"]);
                        record_current_configs(&mut state.current_configs, &config);
                        session_established = true;
                        *attempt = 0;
                        if was_reconnect {
                            let inflight_aid = state.in_flight_prompt.as_ref().map(|(a, _)| *a);
                            if !config.is_empty()
                                && let Err(exit) = emit(
                                    state,
                                    seq,
                                    EventOrigin::Reconnect,
                                    state.session_id.clone(),
                                    None,
                                    Some(resp_id),
                                    AcpEvent::Config(config),
                                )
                            {
                                return exit;
                            }
                            if let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Reconnect,
                                state.session_id.clone(),
                                inflight_aid,
                                Some(resp_id),
                                AcpEvent::Reconnected,
                            ) {
                                return exit;
                            }
                            if let Some(prompt_blocks) = state.in_flight_prompt.take() {
                                state.queued_prompt = Some(prompt_blocks);
                            }
                        } else {
                            let sid = state
                                .session_id
                                .clone()
                                .or_else(|| state.resume.clone())
                                .unwrap_or_default();
                            if let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::HistoryReplay,
                                Some(sid.clone()),
                                None,
                                Some(resp_id),
                                AcpEvent::SessionReady {
                                    session_id: sid.clone(),
                                    config,
                                    replaying: true,
                                },
                            ) {
                                return exit;
                            }
                            if let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::HistoryReplay,
                                Some(sid),
                                None,
                                Some(resp_id),
                                AcpEvent::ReplayDone,
                            ) {
                                return exit;
                            }
                        }
                    }
                    RequestKind::Prompt => {
                        for p in permissions.drain(..) {
                            let _ = send(&mut child.input, &wire::permission_response(&p, None));
                        }
                        let aid = active_attempt_id.take();
                        active_prompt_id = None;
                        state.in_flight_prompt = None;
                        state.prompt_accepted_for_attempt = None;
                        if let Some(msg) = error {
                            for orphan in state.open_tools.drain_orphans("failed", msg) {
                                if let Err(exit) = emit(
                                    state,
                                    seq,
                                    EventOrigin::Live,
                                    state.session_id.clone(),
                                    aid,
                                    Some(resp_id),
                                    AcpEvent::Tool(orphan.into()),
                                ) {
                                    return exit;
                                }
                            }
                            if let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Live,
                                state.session_id.clone(),
                                aid,
                                Some(resp_id),
                                AcpEvent::TurnFailed {
                                    message: msg.to_owned(),
                                },
                            ) {
                                return exit;
                            }
                        } else if let Some(reason) = frame["result"]["stopReason"].as_str() {
                            let orphan_status =
                                if reason == "cancelled" { "cancelled" } else { "failed" };
                            let orphan_reason = if reason == "cancelled" {
                                "Cancelled before the tool finished."
                            } else {
                                "Tool call did not finish before the turn ended."
                            };
                            for orphan in state.open_tools.drain_orphans(orphan_status, orphan_reason)
                            {
                                if let Err(exit) = emit(
                                    state,
                                    seq,
                                    EventOrigin::Live,
                                    state.session_id.clone(),
                                    aid,
                                    Some(resp_id),
                                    AcpEvent::Tool(orphan.into()),
                                ) {
                                    return exit;
                                }
                            }
                            if let Some(usage) = context_info::usage(&frame["result"])
                                && let Err(exit) = emit(
                                    state,
                                    seq,
                                    EventOrigin::Live,
                                    state.session_id.clone(),
                                    aid,
                                    Some(resp_id),
                                    AcpEvent::Usage(usage),
                                )
                            {
                                return exit;
                            }
                            if let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Live,
                                state.session_id.clone(),
                                aid,
                                Some(resp_id),
                                AcpEvent::TurnEnded {
                                    stop_reason: StopReason::from_wire(reason),
                                },
                            ) {
                                return exit;
                            }
                        } else {
                            for orphan in state.open_tools.drain_orphans(
                                "failed",
                                "Prime Agent returned no turn status.",
                            ) {
                                if let Err(exit) = emit(
                                    state,
                                    seq,
                                    EventOrigin::Live,
                                    state.session_id.clone(),
                                    aid,
                                    Some(resp_id),
                                    AcpEvent::Tool(orphan.into()),
                                ) {
                                    return exit;
                                }
                            }
                            if let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Live,
                                state.session_id.clone(),
                                aid,
                                Some(resp_id),
                                AcpEvent::TurnFailed {
                                    message: "Prime Agent returned no turn status.".into(),
                                },
                            ) {
                                return exit;
                            }
                        }
                    }
                    RequestKind::SetConfig { config_id } => {
                        if let Some(next_val) = state.queued_configs.remove(&config_id) {
                            if let Some(sid) = &state.session_id {
                                let new_id = alloc_id();
                                if let Err(e) = send(
                                    &mut child.input,
                                    &wire::session_set_config_request(
                                        new_id, sid, &config_id, &next_val,
                                    ),
                                ) {
                                    return ConnectionExit::Recoverable {
                                        reason: e.to_string(),
                                        stderr_tail: None,
                                    };
                                }
                                pending.insert(
                                    new_id,
                                    PendingRequest {
                                        kind: RequestKind::SetConfig { config_id },
                                        deadline: Some(Instant::now() + options.request_timeout),
                                    },
                                );
                            }
                        } else if let Some(msg) = error {
                            if let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Live,
                                state.session_id.clone(),
                                None,
                                Some(resp_id),
                                AcpEvent::ConfigError {
                                    config_id,
                                    message: msg.to_owned(),
                                },
                            ) {
                                return exit;
                            }
                        } else {
                            let opts = ConfigOption::parse_list(&frame["result"]["configOptions"]);
                            record_current_configs(&mut state.current_configs, &opts);
                            if let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Live,
                                state.session_id.clone(),
                                None,
                                Some(resp_id),
                                AcpEvent::Config(opts),
                            ) {
                                return exit;
                            }
                        }
                    }
                    RequestKind::SessionList {
                        cwd: list_cwd,
                        mut acc,
                        mut pages,
                        mut seen_cursors,
                        reply,
                    } => {
                        if let Some(msg) = error {
                            let _ = reply.send(Err(msg.to_owned()));
                        } else {
                            let page = wire::parse_session_list_page(&frame["result"], &list_cwd);
                            acc.extend(page.entries);
                            pages += 1;
                            if page.truncated {
                                let _ = reply.send(Ok(SessionListResult {
                                    entries: acc,
                                    complete: false,
                                }));
                            } else if let Some(next_cursor) = page.next_cursor {
                                if pages >= MAX_SESSION_LIST_PAGES
                                    || !seen_cursors.insert(next_cursor.clone())
                                {
                                    let _ = reply.send(Ok(SessionListResult {
                                        entries: acc,
                                        complete: false,
                                    }));
                                } else {
                                    let next_req_id = alloc_id();
                                    if let Err(e) = send(
                                        &mut child.input,
                                        &wire::session_list_request(
                                            next_req_id,
                                            &list_cwd,
                                            Some(&next_cursor),
                                        ),
                                    ) {
                                        let _ = reply.send(Err(e.to_string()));
                                    } else {
                                        pending.insert(
                                            next_req_id,
                                            PendingRequest {
                                                kind: RequestKind::SessionList {
                                                    cwd: list_cwd,
                                                    acc,
                                                    pages,
                                                    seen_cursors,
                                                    reply,
                                                },
                                                deadline: Some(
                                                    Instant::now() + options.request_timeout,
                                                ),
                                            },
                                        );
                                    }
                                }
                            } else {
                                let _ = reply.send(Ok(SessionListResult {
                                    entries: acc,
                                    complete: true,
                                }));
                            }
                        }
                    }
                    RequestKind::Steer { message_id, text } => {
                        if let Some(msg) = error {
                            if frame["error"]["code"].as_i64() == Some(-32601) {
                                if let Err(exit) = emit(
                                    state,
                                    seq,
                                    EventOrigin::Live,
                                    state.session_id.clone(),
                                    active_attempt_id,
                                    Some(resp_id),
                                    AcpEvent::SteerPromptRequired { message_id, text },
                                ) {
                                    return exit;
                                }
                            } else if let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Live,
                                state.session_id.clone(),
                                active_attempt_id,
                                Some(resp_id),
                                AcpEvent::SteerRejected {
                                    message_id,
                                    reason: msg.to_owned(),
                                },
                            ) {
                                return exit;
                            }
                        } else if frame["result"]["outcome"].as_str() == Some("promptRequired") {
                            if let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Live,
                                state.session_id.clone(),
                                active_attempt_id,
                                Some(resp_id),
                                AcpEvent::SteerPromptRequired { message_id, text },
                            ) {
                                return exit;
                            }
                        } else if let Err(exit) = emit(
                            state,
                            seq,
                            EventOrigin::Live,
                            state.session_id.clone(),
                            active_attempt_id,
                            Some(resp_id),
                            AcpEvent::SteerAccepted { message_id },
                        ) {
                            return exit;
                        }
                    }
                    RequestKind::Pause => {
                        if error.is_none()
                            && let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Live,
                                state.session_id.clone(),
                                active_attempt_id,
                                Some(resp_id),
                                AcpEvent::Paused,
                            )
                        {
                            return exit;
                        }
                    }
                    RequestKind::Resume => {
                        if error.is_none()
                            && let Err(exit) = emit(
                                state,
                                seq,
                                EventOrigin::Live,
                                state.session_id.clone(),
                                active_attempt_id,
                                Some(resp_id),
                                AcpEvent::Resumed,
                            )
                        {
                            return exit;
                        }
                    }
                }
            }
            ClientMsg::Cmd(Command::Prompt {
                attempt_id,
                content,
            }) => {
                if active_prompt_id.is_none()
                    && state.in_flight_prompt.is_none()
                    && state.queued_prompt.is_none()
                {
                    state.queued_prompt = Some((attempt_id, content));
                } else if let Err(exit) = emit(
                    state,
                    seq,
                    EventOrigin::Live,
                    state.session_id.clone(),
                    Some(attempt_id),
                    None,
                    AcpEvent::TurnFailed {
                        message: "Another turn is already active.".into(),
                    },
                ) {
                    return exit;
                }
            }
            ClientMsg::Cmd(Command::Steer { message_id, text }) => {
                if !state.caps.steering || active_prompt_id.is_none() {
                    if let Err(exit) = emit(
                        state,
                        seq,
                        EventOrigin::Live,
                        state.session_id.clone(),
                        active_attempt_id,
                        None,
                        AcpEvent::SteerPromptRequired { message_id, text },
                    ) {
                        return exit;
                    }
                } else if session_established
                    && let Some(sid) = &state.session_id
                {
                    let req_id = alloc_id();
                    if let Err(e) = send(
                        &mut child.input,
                        &wire::session_steering_request(req_id, sid, &message_id, &text),
                    ) {
                        return ConnectionExit::Recoverable {
                            reason: e.to_string(),
                            stderr_tail: None,
                        };
                    }
                    pending.insert(
                        req_id,
                        PendingRequest {
                            kind: RequestKind::Steer { message_id, text },
                            deadline: Some(Instant::now() + options.request_timeout),
                        },
                    );
                } else if let Err(exit) = emit(
                    state,
                    seq,
                    EventOrigin::Live,
                    state.session_id.clone(),
                    active_attempt_id,
                    None,
                    AcpEvent::SteerPromptRequired { message_id, text },
                ) {
                    return exit;
                }
            }
            ClientMsg::Cmd(Command::Pause) => {
                // Only send/report Pause when the engine actually advertises `_session/pause`.
                if session_established
                    && state.caps.pause
                    && active_prompt_id.is_some()
                    && let Some(sid) = &state.session_id
                {
                    let req_id = alloc_id();
                    if let Err(e) = send(&mut child.input, &wire::session_pause_request(req_id, sid)) {
                        return ConnectionExit::Recoverable {
                            reason: e.to_string(),
                            stderr_tail: None,
                        };
                    }
                    pending.insert(
                        req_id,
                        PendingRequest {
                            kind: RequestKind::Pause,
                            deadline: Some(Instant::now() + options.request_timeout),
                        },
                    );
                }
            }
            ClientMsg::Cmd(Command::Resume) => {
                if session_established
                    && state.caps.pause
                    && let Some(sid) = &state.session_id
                {
                    let req_id = alloc_id();
                    if let Err(e) = send(&mut child.input, &wire::session_resume_request(req_id, sid)) {
                        return ConnectionExit::Recoverable {
                            reason: e.to_string(),
                            stderr_tail: None,
                        };
                    }
                    pending.insert(
                        req_id,
                        PendingRequest {
                            kind: RequestKind::Resume,
                            deadline: Some(Instant::now() + options.request_timeout),
                        },
                    );
                }
            }
            ClientMsg::Cmd(Command::Permission(id, option)) => {
                if let Some(idx) = permissions.iter().position(|p| p == &id) {
                    permissions.remove(idx);
                    if let Err(e) = send(
                        &mut child.input,
                        &wire::permission_response(&id, option.as_deref()),
                    ) {
                        return ConnectionExit::Recoverable {
                            reason: e.to_string(),
                            stderr_tail: None,
                        };
                    }
                }
            }
            ClientMsg::Cmd(Command::SetConfig(config_id, value)) => {
                if session_established && let Some(sid) = &state.session_id {
                    let already_in_flight = pending.values().any(|r| {
                        matches!(&r.kind, RequestKind::SetConfig { config_id: cid } if cid == &config_id)
                    });
                    if already_in_flight {
                        state.queued_configs.insert(config_id, value);
                    } else {
                        let req_id = alloc_id();
                        if let Err(e) = send(
                            &mut child.input,
                            &wire::session_set_config_request(req_id, sid, &config_id, &value),
                        ) {
                            return ConnectionExit::Recoverable {
                                reason: e.to_string(),
                                stderr_tail: None,
                            };
                        }
                        pending.insert(
                            req_id,
                            PendingRequest {
                                kind: RequestKind::SetConfig { config_id },
                                deadline: Some(Instant::now() + options.request_timeout),
                            },
                        );
                    }
                } else {
                    upsert_pending_config(&mut state.pending_configs, config_id, value);
                }
            }
            ClientMsg::Cmd(Command::ListSessions { cwd: list_cwd, reply }) => {
                if session_established {
                    if !state.caps.session_list {
                        let _ = reply.send(Ok(SessionListResult {
                            entries: Vec::new(),
                            complete: false,
                        }));
                    } else {
                        let req_id = alloc_id();
                        if let Err(e) = send(
                            &mut child.input,
                            &wire::session_list_request(req_id, &list_cwd, None),
                        ) {
                            let _ = reply.send(Err(e.to_string()));
                        } else {
                            pending.insert(
                                req_id,
                                PendingRequest {
                                    kind: RequestKind::SessionList {
                                        cwd: list_cwd,
                                        acc: Vec::new(),
                                        pages: 0,
                                        seen_cursors: HashSet::new(),
                                        reply,
                                    },
                                    deadline: Some(Instant::now() + options.request_timeout),
                                },
                            );
                        }
                    }
                } else {
                    state.pending_lists.push((list_cwd, reply));
                }
            }
            ClientMsg::Cmd(Command::Cancel) => {
                for p in permissions.drain(..) {
                    let _ = send(&mut child.input, &wire::permission_response(&p, None));
                }
                if let (Some(sid), Some(prompt_id)) = (&state.session_id, active_prompt_id) {
                    if let Err(e) = send(&mut child.input, &wire::session_cancel_notification(sid)) {
                        return ConnectionExit::Recoverable {
                            reason: e.to_string(),
                            stderr_tail: None,
                        };
                    }
                    if let Some(req) = pending.get_mut(&prompt_id) {
                        req.deadline = Some(Instant::now() + options.cancel_timeout);
                    }
                } else if let Some((aid, _)) =
                    state.queued_prompt.take().or_else(|| state.in_flight_prompt.take())
                {
                    state.prompt_accepted_for_attempt = None;
                    if let Err(exit) = emit(
                        state,
                        seq,
                        EventOrigin::Live,
                        state.session_id.clone(),
                        Some(aid),
                        None,
                        AcpEvent::TurnEnded {
                            stop_reason: StopReason::Cancelled,
                        },
                    ) {
                        return exit;
                    }
                }
            }
            ClientMsg::Cmd(Command::ReconnectNow) => {}
        }

        if session_established && let Some(sid) = state.session_id.clone() {
            for (cid, val) in state.pending_configs.drain(..) {
                let req_id = alloc_id();
                if let Err(e) = send(
                    &mut child.input,
                    &wire::session_set_config_request(req_id, &sid, &cid, &val),
                ) {
                    return ConnectionExit::Recoverable {
                        reason: e.to_string(),
                        stderr_tail: None,
                    };
                }
                pending.insert(
                    req_id,
                    PendingRequest {
                        kind: RequestKind::SetConfig { config_id: cid },
                        deadline: Some(Instant::now() + options.request_timeout),
                    },
                );
            }
            for (list_cwd, reply) in state.pending_lists.drain(..) {
                if !state.caps.session_list {
                    let _ = reply.send(Ok(SessionListResult {
                        entries: Vec::new(),
                        complete: false,
                    }));
                    continue;
                }
                let req_id = alloc_id();
                if let Err(e) = send(
                    &mut child.input,
                    &wire::session_list_request(req_id, &list_cwd, None),
                ) {
                    let _ = reply.send(Err(e.to_string()));
                } else {
                    pending.insert(
                        req_id,
                        PendingRequest {
                            kind: RequestKind::SessionList {
                                cwd: list_cwd,
                                acc: Vec::new(),
                                pages: 0,
                                seen_cursors: HashSet::new(),
                                reply,
                            },
                            deadline: Some(Instant::now() + options.request_timeout),
                        },
                    );
                }
            }
            if active_prompt_id.is_none()
                && let Some((attempt_id, content)) = state.queued_prompt.take()
            {
                let unsupported = content.iter().find_map(|block| {
                    match block["type"].as_str()? {
                        "image" if !state.caps.image => Some("image attachments"),
                        "resource" if !state.caps.embedded_context => {
                            Some("embedded text attachments")
                        }
                        _ => None,
                    }
                });
                if let Some(label) = unsupported {
                    if let Err(exit) = emit(
                        state,
                        seq,
                        EventOrigin::Live,
                        Some(sid.clone()),
                        Some(attempt_id),
                        None,
                        AcpEvent::TurnFailed {
                            message: format!("Prime Agent does not support {label}."),
                        },
                    ) {
                        return exit;
                    }
                    continue;
                }
                let prompt_id = alloc_id();
                if let Err(e) = send(
                    &mut child.input,
                    &wire::session_prompt_request(prompt_id, &sid, &content),
                ) {
                    state.in_flight_prompt = Some((attempt_id, content));
                    return ConnectionExit::Recoverable {
                        reason: e.to_string(),
                        stderr_tail: None,
                    };
                }
                state.in_flight_prompt = Some((attempt_id, content));
                active_prompt_id = Some(prompt_id);
                active_attempt_id = Some(attempt_id);
                pending.insert(
                    prompt_id,
                    PendingRequest {
                        kind: RequestKind::Prompt,
                        deadline: None,
                    },
                );
                if state.prompt_accepted_for_attempt != Some(attempt_id) {
                    state.prompt_accepted_for_attempt = Some(attempt_id);
                    if let Err(exit) = emit(
                        state,
                        seq,
                        EventOrigin::Live,
                        Some(sid.clone()),
                        Some(attempt_id),
                        Some(prompt_id),
                        AcpEvent::PromptAccepted,
                    ) {
                        return exit;
                    }
                }
            }
        }
    }
}

fn find_expired_request(
    pending: &HashMap<u64, PendingRequest>,
    now: Instant,
) -> Option<(u64, String)> {
    pending
        .iter()
        .filter_map(|(&id, req)| req.deadline.filter(|&d| d <= now).map(|d| (id, d, &req.kind)))
        .min_by_key(|(_, d, _)| *d)
        .map(|(id, _, kind)| {
            let reason = match kind {
                RequestKind::Initialize | RequestKind::SessionNew | RequestKind::SessionLoad { .. } => {
                    "Prime Agent did not respond in time.".to_owned()
                }
                RequestKind::Prompt => "Prime Agent did not stop in time.".to_owned(),
                _ => "Request timed out waiting for Prime Agent.".to_owned(),
            };
            (id, reason)
        })
}

fn fail_pending_lists(pending: &mut HashMap<u64, PendingRequest>, reason: &str) {
    let keys: Vec<u64> = pending
        .iter()
        .filter_map(|(&k, r)| matches!(r.kind, RequestKind::SessionList { .. }).then_some(k))
        .collect();
    for k in keys {
        if let Some(PendingRequest {
            kind: RequestKind::SessionList { reply, .. },
            ..
        }) = pending.remove(&k)
        {
            let _ = reply.send(Err(reason.to_owned()));
        }
    }
}

fn wait_for_close_reply(
    expected_seq: u64,
    close_id: u64,
    timeout: Duration,
    inbox: &StdReceiver<ClientMsg>,
) {
    let deadline = Instant::now() + timeout;
    loop {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            break;
        }
        match inbox.recv_timeout(rem) {
            Ok(ClientMsg::Frame(seq, frame))
                if seq == expected_seq && frame["id"].as_u64() == Some(close_id) =>
            {
                break;
            }
            Ok(ClientMsg::Closed(seq)) if seq == expected_seq => break,
            Ok(_) => continue,
            Err(_) => break,
        }
    }
}

fn record_current_configs(map: &mut HashMap<String, String>, options: &[ConfigOption]) {
    for opt in options {
        map.insert(opt.id.clone(), opt.current.clone());
    }
}
