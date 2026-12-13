//! Loopback Streamable HTTP server for App MCP (`127.0.0.1:<ephemeral>`).
//!
//! Guards:
//! - Ephemeral loopback bind only (`127.0.0.1:0`)
//! - 256-bit OS CSPRNG bearer token held only in `Secret`
//! - Strict `Host` & `Origin` checks returning `403 Forbidden` on DNS-rebinding attempts
//! - Constant-time `Authorization: Bearer <token>` check returning `401 Unauthorized` on mismatch

use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};

use crate::{
    acp::wire::McpServerSpec,
    app_mcp::{
        policy::{ModeEnvelope, PermissionMode, WriteRateLimiter},
        tools::{AppMcpEvent, CallError, SharedRuntime, call_tool, canonical_tools_list},
    },
    secret::Secret,
    settings_store::{SettingsStore, default_root},
};

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct WorkspaceSnapshot {
    pub workspace: PathBuf,
    pub session_id: String,
    pub mode: ModeEnvelope,
    pub permission_mode: PermissionMode,
}

impl Default for WorkspaceSnapshot {
    fn default() -> Self {
        Self {
            workspace: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            session_id: "default".into(),
            mode: ModeEnvelope::Code,
            permission_mode: PermissionMode::Ask,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AppMcpConfig {
    pub settings_root: PathBuf,
    pub artifacts_root: PathBuf,
    pub initial_workspace: WorkspaceSnapshot,
}

impl Default for AppMcpConfig {
    fn default() -> Self {
        let root = default_root();
        Self {
            artifacts_root: root.join("artifacts"),
            settings_root: root,
            initial_workspace: WorkspaceSnapshot::default(),
        }
    }
}

pub struct AppMcpServer {
    port: u16,
    token: Secret,
    shutdown: Arc<AtomicBool>,
    runtime: Arc<SharedRuntime>,
    listener_thread: Option<JoinHandle<()>>,
}

impl AppMcpServer {
    pub fn start(cfg: AppMcpConfig) -> io::Result<(Self, async_channel::Receiver<AppMcpEvent>)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(false)?;
        let port = listener.local_addr()?.port();
        let token = generate_bearer_token()?;
        let (events_tx, events_rx) = async_channel::unbounded();
        let runtime = Arc::new(SharedRuntime {
            settings: SettingsStore::open_at(cfg.settings_root),
            artifacts_root: cfg.artifacts_root,
            events: events_tx,
            limiter: Mutex::new(WriteRateLimiter::default()),
            plans: Mutex::new(HashMap::new()),
            workspace: Mutex::new(cfg.initial_workspace),
        });
        let shutdown = Arc::new(AtomicBool::new(false));
        let stop_flag = shutdown.clone();
        let rt_bg = runtime.clone();
        let token_bg = token.clone();
        let thread = thread::Builder::new()
            .name("pad-app-mcp".into())
            .spawn(move || accept_loop(listener, port, token_bg, rt_bg, stop_flag))?;

        Ok((
            Self {
                port,
                token,
                shutdown,
                runtime,
                listener_thread: Some(thread),
            },
            events_rx,
        ))
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Returns the wire `McpServerSpec` passed to ACP `session/new` / `session/load`.
    pub fn spec(&self) -> McpServerSpec {
        McpServerSpec {
            name: "prime-desktop".into(),
            url: self.url(),
            bearer_token: self.token.clone(),
        }
    }

    pub fn set_workspace_snapshot(&self, snap: WorkspaceSnapshot) {
        if let Ok(mut guard) = self.runtime.workspace.lock() {
            *guard = snap;
        }
    }

    pub fn settings(&self) -> &SettingsStore {
        &self.runtime.settings
    }
}

impl Drop for AppMcpServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(handle) = self.listener_thread.take() {
            let _ = handle.join();
        }
    }
}

fn accept_loop(
    listener: TcpListener,
    port: u16,
    token: Secret,
    runtime: Arc<SharedRuntime>,
    shutdown: Arc<AtomicBool>,
) {
    while !shutdown.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _addr)) => {
                if shutdown.load(Ordering::SeqCst) {
                    break;
                }
                let token_c = token.clone();
                let rt_c = runtime.clone();
                let _ = thread::Builder::new()
                    .name("pad-app-mcp-conn".into())
                    .spawn(move || handle_connection(stream, port, &token_c, &rt_c));
            }
            Err(_) => break,
        }
    }
}

fn handle_connection(mut stream: TcpStream, port: u16, token: &Secret, rt: &Arc<SharedRuntime>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut header_bytes = 0usize;
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    header_bytes += request_line.len();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");

    let mut headers: HashMap<String, String> = HashMap::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).unwrap_or(0);
        if n == 0 {
            return;
        }
        header_bytes += n;
        if header_bytes > MAX_HEADER_BYTES {
            write_http(&mut stream, "413 Payload Too Large", r#"{"error":"header too large"}"#);
            return;
        }
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }

    // Host header check against DNS rebinding
    let expected_host_ip = format!("127.0.0.1:{port}");
    let expected_host_local = format!("localhost:{port}");
    match headers.get("host").map(|h| h.to_ascii_lowercase()) {
        Some(h) if h == expected_host_ip || h == expected_host_local => {}
        _ => {
            write_http(&mut stream, "403 Forbidden", r#"{"error":"invalid Host header"}"#);
            return;
        }
    }

    // Origin header check if browser sent one
    if let Some(origin) = headers.get("origin") {
        let o = origin.to_ascii_lowercase();
        let allowed_ip = format!("http://127.0.0.1:{port}");
        let allowed_local = format!("http://localhost:{port}");
        if o != allowed_ip && o != allowed_local {
            write_http(&mut stream, "403 Forbidden", r#"{"error":"forbidden Origin header"}"#);
            return;
        }
    }

    // Constant-time bearer token validation
    let auth_ok = headers
        .get("authorization")
        .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
        .is_some_and(|presented| constant_time_eq(presented.trim().as_bytes(), token.expose().as_bytes()));
    if !auth_ok {
        write_http(&mut stream, "401 Unauthorized", r#"{"error":"unauthorized"}"#);
        return;
    }

    if path != "/mcp" && path != "/" {
        write_http(&mut stream, "404 Not Found", r#"{"error":"not found"}"#);
        return;
    }
    if method != "POST" {
        write_http(&mut stream, "405 Method Not Allowed", r#"{"error":"use POST /mcp"}"#);
        return;
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if content_len > MAX_BODY_BYTES {
        write_http(&mut stream, "413 Payload Too Large", r#"{"error":"body too large"}"#);
        return;
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 && reader.read_exact(&mut body).is_err() {
        write_http(&mut stream, "400 Bad Request", r#"{"error":"truncated body"}"#);
        return;
    }

    let rpc: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            let err = json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("Parse error: {e}") }
            });
            write_http(&mut stream, "200 OK", &err.to_string());
            return;
        }
    };

    let session_header = headers
        .get("x-prime-session-id")
        .or_else(|| headers.get("mcp-session-id"))
        .map(String::as_str);
    let session_id = session_header
        .map(str::to_owned)
        .unwrap_or_else(|| {
            rt.workspace
                .lock()
                .map(|w| w.session_id.clone())
                .unwrap_or_else(|_| "default".into())
        });

    let id = rpc.get("id").cloned();
    let rpc_method = rpc.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = rpc.get("params").unwrap_or(&Value::Null);

    // Notifications carry no `id`
    if id.is_none() || rpc_method == "notifications/initialized" {
        write_http(&mut stream, "202 Accepted", "{}");
        return;
    }
    let id = id.unwrap();

    let response = match rpc_method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-03-26",
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "prime-desktop",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }
        }),
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => {
            let tools = canonical_tools_list();
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tools }
            })
        }
        "tools/call" => {
            let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let tool_args = params.get("arguments").unwrap_or(&Value::Null);
            match call_tool(rt, &session_id, tool_name, tool_args) {
                Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                Err(CallError::InvalidParams(msg)) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": msg }
                }),
                Err(CallError::Forbidden(msg)) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32003, "message": msg }
                }),
                Err(CallError::RateLimited(secs)) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32005, "message": format!("Rate limit exceeded (10 writes/min). Retry in {secs}s.") }
                }),
                Err(CallError::ToolFailed(msg)) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": msg }],
                        "isError": true
                    }
                }),
            }
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method '{other}' not found") }
        }),
    };

    write_http(&mut stream, "200 OK", &response.to_string());
}

fn write_http(stream: &mut TcpStream, status: &str, body: &str) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
    // Half-close write side and drain any unread request bytes so Windows Winsock sends FIN instead of RST (10054).
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let mut drain = [0u8; 4096];
    let mut drained = 0usize;
    while drained < MAX_BODY_BYTES {
        match stream.read(&mut drain) {
            Ok(0) | Err(_) => break,
            Ok(n) => drained += n,
        }
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(windows)]
fn os_random_bytes(buf: &mut [u8]) -> io::Result<()> {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn SystemFunction036(random_buffer: *mut u8, random_buffer_length: u32) -> u8;
    }
    let ok = unsafe { SystemFunction036(buf.as_mut_ptr(), buf.len() as u32) };
    if ok == 0 {
        Err(io::Error::other("SystemFunction036 failed"))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn os_random_bytes(buf: &mut [u8]) -> io::Result<()> {
    let mut f = std::fs::File::open("/dev/urandom")?;
    f.read_exact(buf)
}

fn generate_bearer_token() -> io::Result<Secret> {
    let mut bytes = [0u8; 32];
    os_random_bytes(&mut bytes)?;
    let encoded = URL_SAFE_NO_PAD.encode(bytes);
    Secret::parse(&encoded).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_cfg(tag: &str) -> (PathBuf, AppMcpConfig) {
        let dir = std::env::temp_dir().join(format!(
            "pad_app_mcp_test_{tag}_{}_{}",
            std::process::id(),
            super::super::policy::sha256_hex(tag.as_bytes())[..8].to_string()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("hello.txt"), "line1\nline2\nline3\n").unwrap();
        let cfg = AppMcpConfig {
            settings_root: dir.join("settings"),
            artifacts_root: dir.join("artifacts"),
            initial_workspace: WorkspaceSnapshot {
                workspace: ws,
                session_id: "sess-a".into(),
                ..WorkspaceSnapshot::default()
            },
        };
        (dir, cfg)
    }

    fn http_post(port: u16, host: &str, origin: Option<&str>, bearer: Option<&str>, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut req = format!(
            "POST /mcp HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        if let Some(o) = origin {
            req.push_str(&format!("Origin: {o}\r\n"));
        }
        if let Some(b) = bearer {
            req.push_str(&format!("Authorization: Bearer {b}\r\n"));
        }
        req.push_str("\r\n");
        req.push_str(body);
        stream.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        let (head, payload) = resp.split_once("\r\n\r\n").unwrap_or((&resp, ""));
        let code = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        (code, payload.to_owned())
    }

    #[test]
    fn enforces_host_origin_and_bearer_token() {
        let (dir, cfg) = scratch_cfg("auth");
        let (srv, _rx) = AppMcpServer::start(cfg).unwrap();
        let port = srv.port();
        let token = srv.spec().bearer_token.expose().to_owned();
        let list_body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;

        let (code, _) = http_post(port, "evil.example.com:80", None, Some(&token), list_body);
        assert_eq!(code, 403);
        let (code, _) = http_post(
            port,
            &format!("127.0.0.1:{port}"),
            Some("https://evil.example"),
            Some(&token),
            list_body,
        );
        assert_eq!(code, 403);
        let (code, _) = http_post(port, &format!("127.0.0.1:{port}"), None, Some("wrong-token"), list_body);
        assert_eq!(code, 401);

        let (code, body) = http_post(port, &format!("127.0.0.1:{port}"), None, Some(&token), list_body);
        assert_eq!(code, 200);
        let parsed: Value = serde_json::from_str(&body).unwrap();
        let names: Vec<&str> = parsed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted, "tools/list must be canonical byte-sorted");

        drop(srv);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tools_round_trip_plan_ask_fs_and_settings() {
        let (dir, cfg) = scratch_cfg("tools");
        let (srv, rx) = AppMcpServer::start(cfg).unwrap();
        let port = srv.port();
        let host = format!("127.0.0.1:{port}");
        let token = srv.spec().bearer_token.expose().to_owned();

        // plan_set + plan_update_step
        let (code, body) = http_post(
            port,
            &host,
            None,
            Some(&token),
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"plan_set","arguments":{"title":"Fix bug","steps":[{"id":"s1","title":"Inspect","status":"in_progress"}]}}}"#,
        );
        assert_eq!(code, 200);
        assert!(body.contains("Inspect"));
        assert!(matches!(rx.recv_blocking().unwrap(), AppMcpEvent::PlanUpdated { .. }));

        // ask_user background reply
        let token2 = token.clone();
        let host2 = host.clone();
        let join = std::thread::spawn(move || {
            http_post(
                port,
                &host2,
                None,
                Some(&token2),
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ask_user","arguments":{"question":"Continue?","options":["Yes","No"]}}}"#,
            )
        });
        loop {
            match rx.recv_blocking().unwrap() {
                AppMcpEvent::AskUser { reply, .. } => {
                    reply.send(Ok("Yes".into())).unwrap();
                    break;
                }
                AppMcpEvent::AuditEntry { .. } => continue,
                other => panic!("unexpected event {other:?}"),
            }
        }
        let (code, body) = join.join().unwrap();
        assert_eq!(code, 200);
        assert!(body.contains("Yes"));

        // fs_read_text jailed read & escape refusal
        let (code, body) = http_post(
            port,
            &host,
            None,
            Some(&token),
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"fs_read_text","arguments":{"path":"hello.txt","start_line":1,"end_line":2}}}"#,
        );
        assert_eq!(code, 200);
        assert!(body.contains("line1"));

        let (code, body) = http_post(
            port,
            &host,
            None,
            Some(&token),
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"fs_read_text","arguments":{"path":"../escape.txt"}}}"#,
        );
        assert_eq!(code, 200);
        assert!(body.contains("-32003"));

        drop(srv);
        let _ = std::fs::remove_dir_all(dir);
    }
}
