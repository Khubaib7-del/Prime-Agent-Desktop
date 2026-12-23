//! Zero-network, zero-API-key acceptance tests for `pad-core::acp` driven by `pad-fake-engine`.

use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

use pad_core::{
    acp::{
        AcpEnvelope, AcpEvent, ClientOptions, EventOrigin, ReconnectPolicy, SessionHandle,
        StopReason, ToolContent, coalesce_events,
    },
    session_merge::{LocalSessionEntry, SessionOrigin, merge_sessions},
};
use serde_json::json;

fn fake_engine_exe() -> PathBuf {
    let exe_name = if cfg!(windows) {
        "pad-fake-engine.exe"
    } else {
        "pad-fake-engine"
    };
    if let Ok(cur) = env::current_exe()
        && let Some(deps_dir) = cur.parent()
    {
        let direct = deps_dir.join(exe_name);
        if direct.is_file() {
            return direct;
        }
        if let Some(target_dir) = deps_dir.parent() {
            let sibling = target_dir.join(exe_name);
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/debug")
        .join(exe_name)
}

fn scratch(name: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("pad-fake-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_script(dir: &Path, name: &str, lines: &[serde_json::Value]) -> PathBuf {
    let path = dir.join(format!("{name}.jsonl"));
    let body: String = lines
        .iter()
        .map(|v| format!("{v}\n"))
        .collect();
    fs::write(&path, body).unwrap();
    path
}

fn test_options(script_spec: String, state_file: Option<PathBuf>, reconnect: ReconnectPolicy) -> ClientOptions {
    let mut env_overrides = vec![("PAD_FAKE_ENGINE_SCRIPT".to_owned(), script_spec)];
    if let Some(state) = state_file {
        env_overrides.push((
            "PAD_FAKE_ENGINE_STATE".to_owned(),
            state.display().to_string(),
        ));
    }
    ClientOptions {
        handshake_timeout: Duration::from_secs(5),
        cancel_timeout: Duration::from_secs(5),
        close_timeout: Duration::from_secs(5),
        request_timeout: Duration::from_secs(5),
        reconnect,
        executable_override: Some(fake_engine_exe()),
        child_env_overrides: env_overrides,
        mcp_servers: Vec::new(),
        local_session_key: String::new(),
    }
}

fn init_line() -> serde_json::Value {
    json!({
        "expect": {"method": "initialize"},
        "reply": {
            "protocolVersion": 1,
            "agentCapabilities": {
                "loadSession": true,
                "promptCapabilities": {"image": true, "embeddedContext": true},
                "sessionCapabilities": {"close": {}, "list": {}}
            },
            "agentInfo": {"name": "prime-agent", "title": "Prime Agent", "version": "fake"},
            "_meta": {"steering": {"supported": true}}
        }
    })
}

fn recv_envelopes_until(
    rx: &async_channel::Receiver<AcpEnvelope>,
    timeout: Duration,
    mut pred: impl FnMut(&AcpEnvelope) -> bool,
) -> Vec<AcpEnvelope> {
    let deadline = Instant::now() + timeout;
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(env) => {
                let done = pred(&env);
                seen.push(env);
                if done {
                    return seen;
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    panic!("timed out waiting for expected ACP envelope; saw: {seen:#?}");
}

fn recv_until(
    rx: &async_channel::Receiver<AcpEnvelope>,
    timeout: Duration,
    mut pred: impl FnMut(&AcpEvent) -> bool,
) -> Vec<AcpEvent> {
    recv_envelopes_until(rx, timeout, |env| pred(&env.event))
        .into_iter()
        .map(|env| env.event)
        .collect()
}

#[test]
fn lifecycle_new_prompt_close() {
    let dir = scratch("lifecycle");
    let script = write_script(
        &dir,
        "script",
        &[
            init_line(),
            json!({"expect": {"method": "session/new"}, "reply": {"sessionId": "acp-1", "configOptions": []}}),
            json!({"expect": {"method": "session/prompt"}, "hold": true}),
            json!({"notify": {"method": "session/update", "params": {"sessionId": "acp-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Hello"}}}}, "delayMs": 15}),
            json!({"release": {"stopReason": "end_turn"}}),
            json!({"expect": {"method": "session/close"}, "reply": {}}),
        ],
    );
    let opts = test_options(script.display().to_string(), None, ReconnectPolicy::none());
    let (handle, rx) = SessionHandle::start_with_options(dir.clone(), None, Vec::new(), opts).unwrap();
    let ready = recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::SessionReady { .. }));
    assert!(matches!(ready[0], AcpEvent::Connected { .. }));
    assert!(!ready.iter().any(|e| matches!(e, AcpEvent::PromptAccepted)));
    assert!(handle.prompt(vec![json!({"type": "text", "text": "Hi"})]));

    let turn = recv_until(&rx, Duration::from_secs(5), |e| {
        matches!(e, AcpEvent::TurnEnded { stop_reason: StopReason::EndTurn })
    });
    assert!(turn.iter().any(|e| matches!(e, AcpEvent::PromptAccepted)));
    assert!(turn.iter().any(|e| matches!(e, AcpEvent::Text { text, .. } if text == "Hello")));

    let t0 = Instant::now();
    handle.close_and_wait();
    assert!(t0.elapsed() < Duration::from_secs(6));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn load_replays_without_live_state() {
    let dir = scratch("load_replay");
    let script = write_script(
        &dir,
        "script",
        &[
            init_line(),
            json!({"expect": {"method": "session/load", "sessionId": "acp-load-1"}, "hold": true}),
            json!({"notify": {"method": "session/update", "params": {"sessionId": "acp-load-1", "update": {"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "Q1"}}}}}),
            json!({"notify": {"method": "session/update", "params": {"sessionId": "acp-load-1", "update": {"sessionUpdate": "tool_call_update", "toolCallId": "t1", "title": "Read file", "status": "completed"}}}}),
            json!({"notify": {"method": "session/update", "params": {"sessionId": "acp-load-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "A1"}}}}}),
            json!({"release": {"configOptions": []}}),
            json!({"expect": {"method": "session/close"}, "reply": {}}),
        ],
    );
    let opts = test_options(script.display().to_string(), None, ReconnectPolicy::none());
    let (handle, rx) = SessionHandle::start_with_options(
        dir.clone(),
        Some("acp-load-1".into()),
        Vec::new(),
        opts,
    )
    .unwrap();
    let envelopes =
        recv_envelopes_until(&rx, Duration::from_secs(5), |e| matches!(e.event, AcpEvent::ReplayDone));
    let started_pos = envelopes
        .iter()
        .position(|e| matches!(&e.event, AcpEvent::ReplayStarted { session_id } if session_id == "acp-load-1"))
        .expect("ReplayStarted must precede replayed chunks");
    let first_chunk_pos = envelopes
        .iter()
        .position(|e| matches!(&e.event, AcpEvent::UserChunk { text, .. } if text == "Q1"))
        .expect("UserChunk Q1");
    let ready_pos = envelopes
        .iter()
        .position(|e| matches!(e.event, AcpEvent::SessionReady { replaying: true, .. }))
        .expect("SessionReady");
    assert!(started_pos < first_chunk_pos && first_chunk_pos < ready_pos);
    assert!(envelopes.iter().all(|e| matches!(e.meta.origin, EventOrigin::Live | EventOrigin::HistoryReplay)));
    assert!(envelopes[started_pos..].iter().all(|e| e.meta.origin == EventOrigin::HistoryReplay));
    let events: Vec<AcpEvent> = envelopes.into_iter().map(|e| e.event).collect();
    assert!(events.iter().any(|e| matches!(e, AcpEvent::Tool(t) if t.status.as_deref() == Some("completed"))));
    assert!(events.iter().any(|e| matches!(e, AcpEvent::Text { text, .. } if text == "A1")));
    handle.close_and_wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn list_merges_local_and_engine() {
    let dir = scratch("list_merge");
    let script = write_script(
        &dir,
        "script",
        &[
            init_line(),
            json!({"expect": {"method": "session/new"}, "reply": {"sessionId": "acp-1", "configOptions": []}}),
            json!({"expect": {"method": "session/list", "cursor": null}, "reply": {"sessions": [{"sessionId": "acp-shared", "title": "Shared"}], "nextCursor": "p2"}}),
            json!({"expect": {"method": "session/list", "cursor": "p2"}, "reply": {"sessions": [{"sessionId": "acp-eng", "title": "From CLI"}], "nextCursor": null}}),
            json!({"expect": {"method": "session/close"}, "reply": {}}),
        ],
    );
    let opts = test_options(script.display().to_string(), None, ReconnectPolicy::none());
    let (handle, rx) = SessionHandle::start_with_options(dir.clone(), None, Vec::new(), opts).unwrap();
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::SessionReady { .. }));

    let (tx, reply_rx) = mpsc::channel();
    assert!(handle.list_sessions(dir.clone(), tx));
    let engine = reply_rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    assert!(engine.complete);
    assert_eq!(engine.entries.len(), 2);

    let local = vec![
        LocalSessionEntry {
            local_key: "loc-1".into(),
            session_id: Some("acp-shared".into()),
            cwd: dir.clone(),
            title: Some("Shared".into()),
            updated_at: Some(10),
            has_turns: true,
            is_live: false,
        },
        LocalSessionEntry {
            local_key: "loc-2".into(),
            session_id: Some("acp-gone".into()),
            cwd: dir.clone(),
            title: Some("Missing".into()),
            updated_at: Some(5),
            has_turns: true,
            is_live: false,
        },
    ];
    let merged = merge_sessions(&local, &engine.entries);
    assert_eq!(merged.len(), 3);
    assert_eq!(merged[0].origin, SessionOrigin::Both);
    assert_eq!(merged[1].origin, SessionOrigin::LocalOnly);
    assert_eq!(merged[2].origin, SessionOrigin::Engine);
    assert_eq!(merged[2].session_id.as_deref(), Some("acp-eng"));

    handle.close_and_wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn list_sessions_detects_cursor_cycle_and_marks_incomplete() {
    let dir = scratch("list_cycle");
    let script = write_script(
        &dir,
        "script",
        &[
            init_line(),
            json!({"expect": {"method": "session/new"}, "reply": {"sessionId": "acp-1", "configOptions": []}}),
            json!({"expect": {"method": "session/list", "cursor": null}, "reply": {"sessions": [{"sessionId": "acp-a"}], "nextCursor": "loop"}}),
            json!({"expect": {"method": "session/list", "cursor": "loop"}, "reply": {"sessions": [{"sessionId": "acp-b"}], "nextCursor": "loop"}}),
            json!({"expect": {"method": "session/close"}, "reply": {}}),
        ],
    );
    let opts = test_options(script.display().to_string(), None, ReconnectPolicy::none());
    let (handle, rx) = SessionHandle::start_with_options(dir.clone(), None, Vec::new(), opts).unwrap();
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::SessionReady { .. }));

    let (tx, reply_rx) = mpsc::channel();
    assert!(handle.list_sessions(dir.clone(), tx));
    let res = reply_rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    assert!(!res.complete, "repeated cursor must return incomplete list");
    assert_eq!(res.entries.len(), 2);

    handle.close_and_wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn config_supersedes_pending() {
    let dir = scratch("config_supersede");
    let script = write_script(
        &dir,
        "script",
        &[
            init_line(),
            json!({"expect": {"method": "session/new"}, "reply": {"sessionId": "acp-1", "configOptions": [{"id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "m0", "options": [{"value": "m0", "name": "M0"}, {"value": "m1", "name": "M1"}, {"value": "m2", "name": "M2"}]}]}}),
            json!({"expect": {"method": "session/set_config_option", "value": "m1"}, "delayMs": 80, "reply_echo_config": true}),
            json!({"expect": {"method": "session/set_config_option", "value": "m2"}, "reply_echo_config": true}),
            json!({"expect": {"method": "session/set_config_option", "value": "bad"}, "error": {"code": -32000, "message": "Model unavailable"}}),
            json!({"expect": {"method": "session/close"}, "reply": {}}),
        ],
    );
    let opts = test_options(script.display().to_string(), None, ReconnectPolicy::none());
    let (handle, rx) = SessionHandle::start_with_options(dir.clone(), None, Vec::new(), opts).unwrap();
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::SessionReady { .. }));

    // Rapidly set m1 then m2 before m1 settles -> m2 supersedes intermediate state and runs next.
    assert!(handle.set_config("model".into(), "m1".into()));
    assert!(handle.set_config("model".into(), "m2".into()));
    let events = recv_until(&rx, Duration::from_secs(5), |e| {
        matches!(e, AcpEvent::Config(opts) if opts.iter().any(|o| o.current == "m2"))
    });
    assert!(!events.iter().any(|e| matches!(e, AcpEvent::ConfigError { .. })));

    assert!(handle.set_config("model".into(), "bad".into()));
    let err_events = recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::ConfigError { .. }));
    assert!(err_events.iter().any(|e| matches!(e, AcpEvent::ConfigError { message, .. } if message.contains("unavailable"))));

    handle.close_and_wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn handshake_timeout_attaches_stderr_tail() {
    let dir = scratch("handshake_timeout");
    let script = write_script(
        &dir,
        "script",
        &[
            json!({"stderr": "fatal: kernel boot stalled"}),
            json!({"sleepMs": 1200}),
        ],
    );
    let mut opts = test_options(script.display().to_string(), None, ReconnectPolicy::none());
    opts.handshake_timeout = Duration::from_millis(500);
    let (_handle, rx) = SessionHandle::start_with_options(dir.clone(), None, Vec::new(), opts).unwrap();
    let events = recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::Disconnected { .. }));
    let Some(AcpEvent::Disconnected { message, stderr_tail }) = events.last() else {
        panic!("expected Disconnected");
    };
    assert!(message.contains("in time"));
    assert!(stderr_tail.as_deref().is_some_and(|t| t.contains("kernel boot stalled")));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cancel_settles_permissions_then_turn() {
    let dir = scratch("cancel_perms");
    let script = write_script(
        &dir,
        "script",
        &[
            init_line(),
            json!({"expect": {"method": "session/new"}, "reply": {"sessionId": "acp-1", "configOptions": []}}),
            json!({"expect": {"method": "session/prompt"}, "hold": true}),
            json!({"request": {"id": "perm-9", "method": "session/request_permission", "params": {"sessionId": "acp-1", "toolCall": {"toolCallId": "t1", "kind": "execute", "rawInput": {"command": "ls"}}, "options": [{"optionId": "allow_once", "name": "Allow", "kind": "allow_once"}]}}, "expect_outcome": "cancelled"}),
            json!({"expect": {"method": "session/cancel"}}),
            json!({"release": {"stopReason": "cancelled"}}),
            json!({"expect": {"method": "session/close"}, "reply": {}}),
        ],
    );
    let opts = test_options(script.display().to_string(), None, ReconnectPolicy::none());
    let (handle, rx) = SessionHandle::start_with_options(dir.clone(), None, Vec::new(), opts).unwrap();
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::SessionReady { .. }));
    assert!(handle.prompt(vec![json!({"type": "text", "text": "Run"})]));
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::PermissionRequest(_)));
    assert!(handle.cancel());
    recv_until(&rx, Duration::from_secs(5), |e| {
        matches!(e, AcpEvent::TurnEnded { stop_reason: StopReason::Cancelled })
    });
    handle.close_and_wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn diff_content_survives_and_diff_count_is_not_expanded_over_wire() {
    let dir = scratch("diffs");
    let script = write_script(
        &dir,
        "script",
        &[
            init_line(),
            json!({"expect": {"method": "session/new"}, "reply": {"sessionId": "acp-1", "configOptions": []}}),
            json!({"expect": {"method": "session/prompt"}, "hold": true}),
            json!({"notify": {"method": "session/update", "params": {"sessionId": "acp-1", "update": {"sessionUpdate": "tool_call_update", "toolCallId": "td", "status": "completed", "content": [{"type": "diff", "path": "src/main.rs", "oldText": "a", "newText": "b"}]}}}}),
            json!({"notify": {"method": "session/update", "params": {"sessionId": "acp-1", "update": {"sessionUpdate": "tool_call_update", "toolCallId": "tc", "status": "completed", "_meta": {"ai.primeintellect.prime-agent": {"diffCount": 4}}}}}}),
            json!({"release": {"stopReason": "end_turn"}}),
            json!({"expect": {"method": "session/close"}, "reply": {}}),
        ],
    );
    let opts = test_options(script.display().to_string(), None, ReconnectPolicy::none());
    let (handle, rx) = SessionHandle::start_with_options(dir.clone(), None, Vec::new(), opts).unwrap();
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::SessionReady { .. }));
    assert!(handle.prompt(vec![json!({"type": "text", "text": "Diffs"})]));
    let events = recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::TurnEnded { .. }));

    let diff_tool = events.iter().find_map(|e| match e {
        AcpEvent::Tool(t) if t.id == "td" => Some(t),
        _ => None,
    }).unwrap();
    assert_eq!(
        diff_tool.content,
        vec![ToolContent::Diff { path: "src/main.rs".into(), old_text: Some("a".into()), new_text: "b".into() }]
    );

    let count_tool = events.iter().find_map(|e| match e {
        AcpEvent::Tool(t) if t.id == "tc" => Some(t),
        _ => None,
    }).unwrap();
    assert_eq!(count_tool.diff_count(), Some(4));
    assert!(count_tool.content.is_empty());

    handle.close_and_wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn permission_round_trip_and_turn_end_cancellation() {
    let dir = scratch("perm_rt");
    let script = write_script(
        &dir,
        "script",
        &[
            init_line(),
            json!({"expect": {"method": "session/new"}, "reply": {"sessionId": "acp-1", "configOptions": []}}),
            json!({"expect": {"method": "session/prompt"}, "hold": true}),
            json!({"request": {"id": "p1", "method": "session/request_permission", "params": {"sessionId": "acp-1", "toolCall": {"toolCallId": "t1", "kind": "execute", "rawInput": {"command": "cargo test"}}, "options": [{"optionId": "allow_once", "name": "Allow", "kind": "allow_once"}]}}, "expect_outcome": "selected", "option_id": "allow_once"}),
            json!({"notify": {"method": "session/update", "params": {"sessionId": "acp-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Done"}}}}}),
            json!({"release": {"stopReason": "end_turn"}}),
            json!({"expect": {"method": "session/close"}, "reply": {}}),
        ],
    );
    let opts = test_options(script.display().to_string(), None, ReconnectPolicy::none());
    let (handle, rx) = SessionHandle::start_with_options(dir.clone(), None, Vec::new(), opts).unwrap();
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::SessionReady { .. }));
    assert!(handle.prompt(vec![json!({"type": "text", "text": "Run"})]));
    let evs = recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::PermissionRequest(_)));
    let req_id = evs.iter().find_map(|e| match e {
        AcpEvent::PermissionRequest(p) => Some(p.id.clone()),
        _ => None,
    }).unwrap();
    assert!(handle.answer_permission(req_id, Some("allow_once".into())));
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::TurnEnded { .. }));
    handle.close_and_wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stream_order_is_preserved_across_10000_chunks() {
    let mut chunks = Vec::with_capacity(10_000);
    for i in 0..10_000 {
        let ch = char::from_u32(('a' as u32) + (i % 26)).unwrap().to_string();
        chunks.push(AcpEvent::Text { message_id: None, text: ch });
    }
    let out = coalesce_events(chunks);
    assert_eq!(out.len(), 1);
    let AcpEvent::Text { text, .. } = &out[0] else { panic!("expected Text"); };
    assert_eq!(text.len(), 10_000);
    for (i, ch) in text.chars().enumerate() {
        let expected = char::from_u32(('a' as u32) + ((i as u32) % 26)).unwrap();
        assert_eq!(ch, expected);
    }
}

#[test]
fn reconnect_recovers_mid_turn_without_terminating() {
    let dir = scratch("reconnect_ok");
    let state = dir.join("run.state");
    let s0 = write_script(
        &dir,
        "run0",
        &[
            init_line(),
            json!({"expect": {"method": "session/new"}, "reply": {"sessionId": "acp-re", "configOptions": []}}),
            json!({"expect": {"method": "session/prompt"}, "hold": true}),
            json!({"notify": {"method": "session/update", "params": {"sessionId": "acp-re", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Part 1 "}}}}}),
            json!({"stderr": "transient broken pipe", "delayMs": 20, "exit": 1}),
        ],
    );
    let s1 = write_script(
        &dir,
        "run1",
        &[
            init_line(),
            json!({"expect": {"method": "session/load", "sessionId": "acp-re"}, "reply": {"configOptions": []}}),
            json!({"expect": {"method": "session/prompt"}, "hold": true}),
            json!({"notify": {"method": "session/update", "params": {"sessionId": "acp-re", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Part 2"}}}}}),
            json!({"release": {"stopReason": "end_turn"}}),
            json!({"expect": {"method": "session/close"}, "reply": {}}),
        ],
    );
    let opts = test_options(
        format!("{};{}", s0.display(), s1.display()),
        Some(state),
        ReconnectPolicy { backoffs_ms: vec![30, 30] },
    );
    let (handle, rx) = SessionHandle::start_with_options(dir.clone(), None, Vec::new(), opts).unwrap();
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::SessionReady { .. }));
    assert!(handle.prompt(vec![json!({"type": "text", "text": "Go"})]));

    let envelopes = recv_envelopes_until(&rx, Duration::from_secs(5), |e| {
        matches!(e.event, AcpEvent::TurnEnded { stop_reason: StopReason::EndTurn })
    });
    assert!(envelopes.iter().any(|e| matches!(e.event, AcpEvent::Reconnecting { attempt: 1, max_attempts: 2, .. })));
    assert!(envelopes.iter().any(|e| matches!(e.event, AcpEvent::Reconnected)));
    assert!(!envelopes.iter().any(|e| matches!(e.event, AcpEvent::Disconnected { .. })));
    let accepted_count = envelopes.iter().filter(|e| matches!(e.event, AcpEvent::PromptAccepted)).count();
    assert_eq!(accepted_count, 1, "reconnect must not emit duplicate PromptAccepted");
    let reconnected = envelopes.iter().find(|e| matches!(e.event, AcpEvent::Reconnected)).unwrap();
    assert!(reconnected.meta.connection_gen >= 2);
    assert_eq!(reconnected.meta.origin, EventOrigin::Reconnect);

    let combined: String = envelopes.iter().filter_map(|e| match &e.event {
        AcpEvent::Text { text, .. } => Some(text.as_str()),
        _ => None,
    }).collect();
    assert_eq!(combined, "Part 1 Part 2");
    handle.close_and_wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reconnect_exhausted_reports_disconnected_with_stderr() {
    let dir = scratch("reconnect_exhausted");
    let state = dir.join("run.state");
    let s0 = write_script(
        &dir,
        "crash0",
        &[
            init_line(),
            json!({"expect": {"method": "session/new"}, "reply": {"sessionId": "acp-dead", "configOptions": []}}),
            json!({"expect": {"method": "session/prompt"}, "hold": true}),
            json!({"stderr": "upstream outage 503", "exit": 1}),
        ],
    );
    let s_retry = write_script(
        &dir,
        "crash_retry",
        &[
            init_line(),
            json!({"expect": {"method": "session/load", "sessionId": "acp-dead"}}),
            json!({"stderr": "upstream outage 503", "exit": 1}),
        ],
    );
    let opts = test_options(
        format!("{};{}", s0.display(), s_retry.display()),
        Some(state),
        ReconnectPolicy { backoffs_ms: vec![20, 20] },
    );
    let (handle, rx) = SessionHandle::start_with_options(dir.clone(), None, Vec::new(), opts).unwrap();
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::SessionReady { .. }));
    assert!(handle.prompt(vec![json!({"type": "text", "text": "Go"})]));
    let events = recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::Disconnected { .. }));
    let reconnecting_attempts: Vec<u32> = events.iter().filter_map(|e| match e {
        AcpEvent::Reconnecting { attempt, .. } => Some(*attempt),
        _ => None,
    }).collect();
    assert_eq!(reconnecting_attempts, vec![1, 2]);
    let Some(AcpEvent::Disconnected { stderr_tail, .. }) = events.last() else {
        panic!("expected Disconnected");
    };
    assert!(stderr_tail.as_deref().is_some_and(|t| t.contains("503")));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn turn_changes_include_python_cell_edits() {
    use pad_core::checkpoints::{ChangeKind, CheckpointLabel, Phase, ShadowStore, UndoResult};

    let dir = scratch("python_cell_cp");
    let ws = dir.join("workspace");
    let store_root = dir.join("cp_store");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("data.csv"), b"id,val\r\n1,10\r\n").unwrap();

    let script = write_script(
        &dir,
        "script",
        &[
            init_line(),
            json!({"expect": {"method": "session/new"}, "reply": {"sessionId": "acp-py", "configOptions": []}}),
            json!({"expect": {"method": "session/prompt"}, "emit": [
                {"sessionUpdate": "tool_call", "toolCallId": "py1", "title": "Python cell", "kind": "execute", "status": "in_progress", "rawInput": {"code": "open('data.csv','a').write('2,20\\n')"}},
                {"sessionUpdate": "tool_call_update", "toolCallId": "py1", "status": "completed", "_meta": {"ai.primeintellect.prime-agent": {"diffCount": 1}}},
                {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Updated data.csv."}}
            ], "reply": {"stopReason": "end_turn"}}),
            json!({"expect": {"method": "session/close"}, "reply": {}}),
        ],
    );

    let store = ShadowStore::open_at(ws.clone(), store_root);
    let before = store
        .snapshot(CheckpointLabel {
            session_id: "acp-py".into(),
            turn: 0,
            phase: Phase::TurnStart,
        })
        .unwrap();

    let opts = test_options(script.display().to_string(), None, ReconnectPolicy::none());
    let (handle, rx) = SessionHandle::start_with_options(ws.clone(), None, Vec::new(), opts).unwrap();
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::SessionReady { .. }));
    assert!(handle.prompt(vec![json!({"type": "text", "text": "Append row to data.csv"})]));
    // Simulate side-effect file write from Python cell outside any ACP edit tool frame.
    fs::write(ws.join("data.csv"), b"id,val\r\n1,10\r\n2,20\r\n").unwrap();
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::TurnEnded { .. }));

    let after = store
        .snapshot(CheckpointLabel {
            session_id: "acp-py".into(),
            turn: 0,
            phase: Phase::TurnEnd,
        })
        .unwrap();
    let changes = store.diff(&before.id, &after.id).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "data.csv");
    assert_eq!(changes[0].status, ChangeKind::Modified);
    assert_eq!(changes[0].additions, 1);

    let undo = store.restore(&after.id, &before.id, None, "acp-py", 0).unwrap();
    assert!(matches!(undo, UndoResult::Applied { .. }));
    assert_eq!(fs::read(ws.join("data.csv")).unwrap(), b"id,val\r\n1,10\r\n");

    handle.close_and_wait();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cancel_attempt_then_retry_isolates_attempt_ids() {
    let dir = scratch("cancel_retry_attempts");
    let script = write_script(
        &dir,
        "script",
        &[
            init_line(),
            json!({"expect": {"method": "session/new"}, "reply": {"sessionId": "acp-retry", "configOptions": []}}),
            json!({"expect": {"method": "session/prompt"}, "hold": true}),
            json!({"notify": {"method": "session/update", "params": {"sessionId": "acp-retry", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Partial 1"}}}}}),
            json!({"expect": {"method": "session/cancel"}}),
            json!({"release": {"stopReason": "cancelled"}}),
            json!({"expect": {"method": "session/prompt"}, "hold": true}),
            json!({"notify": {"method": "session/update", "params": {"sessionId": "acp-retry", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Fresh 2"}}}}}),
            json!({"release": {"stopReason": "end_turn"}}),
            json!({"expect": {"method": "session/close"}, "reply": {}}),
        ],
    );
    let mut opts = test_options(script.display().to_string(), None, ReconnectPolicy::none());
    opts.local_session_key = "local-retry".into();
    let (handle, rx) = SessionHandle::start_with_options(dir.clone(), None, Vec::new(), opts).unwrap();
    recv_until(&rx, Duration::from_secs(5), |e| matches!(e, AcpEvent::SessionReady { .. }));

    assert!(handle.prompt_attempt(101, vec![json!({"type": "text", "text": "First"})]));
    let part1 = recv_envelopes_until(&rx, Duration::from_secs(5), |e| {
        matches!(&e.event, AcpEvent::Text { text, .. } if text == "Partial 1")
    });
    assert!(part1.iter().any(|e| matches!(e.event, AcpEvent::Text { .. }) && e.meta.attempt_id == Some(101)));
    assert!(handle.cancel());
    let stop1 = recv_envelopes_until(&rx, Duration::from_secs(5), |e| {
        matches!(e.event, AcpEvent::TurnEnded { stop_reason: StopReason::Cancelled })
    });
    assert_eq!(stop1.last().unwrap().meta.attempt_id, Some(101));

    assert!(handle.prompt_attempt(202, vec![json!({"type": "text", "text": "Second"})]));
    let done2 = recv_envelopes_until(&rx, Duration::from_secs(5), |e| {
        matches!(e.event, AcpEvent::TurnEnded { stop_reason: StopReason::EndTurn })
    });
    assert!(done2.iter().any(|e| matches!(&e.event, AcpEvent::Text { text, .. } if text == "Fresh 2") && e.meta.attempt_id == Some(202)));
    assert_eq!(done2.last().unwrap().meta.attempt_id, Some(202));
    assert!(done2.iter().all(|e| e.meta.local_session_key == "local-retry"));

    handle.close_and_wait();
    let _ = fs::remove_dir_all(&dir);
}
