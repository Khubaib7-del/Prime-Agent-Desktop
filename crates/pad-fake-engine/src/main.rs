//! Test-only scripted ACP stdio engine for `pad-core` acceptance tests on Windows CI.
//! Reads directive lines from `PAD_FAKE_ENGINE_SCRIPT` (optional `;`-delimited per-run scripts or
//! `"run": N` line filter keyed by `PAD_FAKE_ENGINE_STATE`).

use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    path::Path,
    sync::mpsc,
    thread,
    time::Duration,
};

use serde_json::{Value, json};

fn send_frame(stdout: &mut io::StdoutLock<'_>, frame: &Value) {
    serde_json::to_writer(&mut *stdout, frame).expect("serialize frame");
    stdout.write_all(b"\n").expect("write newline");
    stdout.flush().expect("flush stdout");
}

fn next_run_index() -> u64 {
    let Ok(state_path) = env::var("PAD_FAKE_ENGINE_STATE") else {
        return 0;
    };
    let path = Path::new(&state_path);
    let current = fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)
    {
        let _ = write!(file, "{}", current + 1);
    }
    current
}

fn params_match(expected: &Value, actual: &Value) -> bool {
    if expected.is_null() {
        return true;
    }
    let Some(exp_obj) = expected.as_object() else {
        return expected == actual;
    };
    for (k, v) in exp_obj {
        if k == "method" {
            continue;
        }
        if actual.get(k) != Some(v) && actual["params"].get(k) != Some(v) {
            return false;
        }
    }
    true
}

fn trace_frame(trace_path: Option<&str>, run_idx: u64, msg: &Value) {
    let Some(path_str) = trace_path else {
        return;
    };
    let path = Path::new(path_str);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let entry = json!({
            "run": run_idx,
            "method": msg.get("method").cloned().unwrap_or(Value::Null),
            "id": msg.get("id").cloned().unwrap_or(Value::Null),
        });
        if let Ok(line) = serde_json::to_string(&entry) {
            let _ = writeln!(file, "{line}");
        }
    }
}

fn main() {
    let run_idx = next_run_index();
    let trace_path = env::var("PAD_FAKE_ENGINE_TRACE")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let script_spec = env::var("PAD_FAKE_ENGINE_SCRIPT")
        .expect("PAD_FAKE_ENGINE_SCRIPT must be set for pad-fake-engine");
    let parts: Vec<&str> = script_spec
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let chosen_path = parts
        .get(run_idx as usize)
        .or_else(|| parts.last())
        .expect("at least one script path");
    let raw = fs::read_to_string(chosen_path).expect("read fake engine script");

    let (rx_tx, rx) = mpsc::channel::<Value>();
    thread::spawn(move || {
        let stdin = io::stdin();
        for line in BufReader::new(stdin.lock()).lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                trace_frame(trace_path.as_deref(), run_idx, &val);
                if rx_tx.send(val).is_err() {
                    break;
                }
            }
        }
    });

    let stdout_handle = io::stdout();
    let mut stdout = stdout_handle.lock();
    let mut held_id: Option<Value> = None;

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let directive: Value = serde_json::from_str(line).expect("valid script directive JSON");
        if let Some(target_run) = directive.get("run").and_then(Value::as_u64)
            && target_run != run_idx
        {
            continue;
        }

        if let Some(err_line) = directive.get("stderr").and_then(Value::as_str) {
            eprintln!("{err_line}");
        }
        if let Some(ms) = directive.get("sleepMs").and_then(Value::as_u64) {
            thread::sleep(Duration::from_millis(ms));
        }
        if let Some(code) = directive.get("exit").and_then(Value::as_i64) {
            std::process::exit(code as i32);
        }
        if let Some(delay) = directive.get("delayMs").and_then(Value::as_u64)
            && delay > 0
        {
            thread::sleep(Duration::from_millis(delay));
        }

        if let Some(notify) = directive.get("notify") {
            send_frame(
                &mut stdout,
                &json!({
                    "jsonrpc": "2.0",
                    "method": notify["method"],
                    "params": notify["params"],
                }),
            );
            continue;
        }

        if let Some(req) = directive.get("request") {
            let req_id = req["id"].clone();
            send_frame(
                &mut stdout,
                &json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "method": req["method"],
                    "params": req["params"],
                }),
            );
            let resp = rx
                .recv_timeout(Duration::from_secs(10))
                .expect("client response to server request");
            assert_eq!(resp["id"], req["id"], "permission response id mismatch");
            if let Some(expected_outcome) = directive.get("expect_outcome").and_then(Value::as_str)
            {
                assert_eq!(
                    resp["result"]["outcome"]["outcome"].as_str(),
                    Some(expected_outcome),
                    "unexpected permission outcome: {resp}"
                );
            }
            if let Some(expected_opt) = directive.get("expect_option").and_then(Value::as_str) {
                assert_eq!(
                    resp["result"]["outcome"]["optionId"].as_str(),
                    Some(expected_opt),
                    "unexpected permission optionId: {resp}"
                );
            }
            continue;
        }

        if let Some(release) = directive.get("release") {
            let id = held_id
                .take()
                .expect("release directive requires a prior held request");
            send_frame(
                &mut stdout,
                &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": release,
                }),
            );
            continue;
        }

        if let Some(expect) = directive.get("expect") {
            let expected_method = expect["method"].as_str().expect("expect.method");
            let timeout_sec = directive
                .get("timeoutSec")
                .and_then(Value::as_u64)
                .unwrap_or(10);
            let msg = rx
                .recv_timeout(Duration::from_secs(timeout_sec))
                .unwrap_or_else(|_| panic!("timed out waiting for {expected_method}"));
            let actual_method = msg["method"].as_str().unwrap_or("");
            assert_eq!(
                actual_method, expected_method,
                "expected {expected_method}, got frame: {msg}"
            );
            assert!(
                params_match(expect, &msg),
                "params mismatch for {expected_method}: expected {expect}, got {msg}"
            );

            if directive.get("hold").and_then(Value::as_bool) == Some(true) {
                held_id = Some(msg["id"].clone());
            } else if directive
                .get("reply_echo_config")
                .and_then(Value::as_bool)
                == Some(true)
            {
                let cid = msg["params"]["configId"].as_str().unwrap_or("");
                let val = msg["params"]["value"].as_str().unwrap_or("");
                send_frame(
                    &mut stdout,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": msg["id"],
                        "result": {
                            "configOptions": [{
                                "id": cid,
                                "name": cid,
                                "category": cid,
                                "type": "select",
                                "currentValue": val,
                                "options": [{"value": val, "name": val}]
                            }]
                        }
                    }),
                );
            } else if let Some(err) = directive.get("error") {
                send_frame(
                    &mut stdout,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": msg["id"],
                        "error": err,
                    }),
                );
            } else if let Some(reply) = directive.get("reply") {
                send_frame(
                    &mut stdout,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": msg["id"],
                        "result": reply,
                    }),
                );
            }
        }
    }
}
