//! ACP JSON-RPC frame builders and typed frame parsers.

use std::{fmt, path::{Path, PathBuf}};

use serde_json::{Value, json};

use crate::{
    agent::{annotate_kernel_error, extract_tool_output, redirection_guard_enforced},
    approval,
    config::ConfigOption,
    context_info,
    secret::Secret,
    session_merge::EngineSessionEntry,
    subagents,
};

#[derive(Clone)]
pub struct McpServerSpec {
    pub name: String,
    pub url: String,
    pub bearer_token: Secret,
}

impl fmt::Debug for McpServerSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("McpServerSpec")
            .field("name", &self.name)
            .field("url", &self.url)
            .field("bearer_token", &"Secret(redacted)")
            .finish()
    }
}

fn serialize_mcp_servers(servers: &[McpServerSpec]) -> Vec<Value> {
    servers
        .iter()
        .map(|s| {
            json!({
                "type": "http",
                "name": s.name,
                "url": s.url,
                "headers": [
                    {
                        "name": "Authorization",
                        "value": format!("Bearer {}", s.bearer_token.expose()),
                    }
                ]
            })
        })
        .collect()
}

use super::events::{
    AcpEvent, AgentCaps, AgentInfo, StopReason, ToolContent, ToolLocation, ToolPatch,
};

pub fn initialize_request(id: u64) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientCapabilities": {},
            "clientInfo": {
                "name": "prime-agent-desktop",
                "version": env!("CARGO_PKG_VERSION"),
            }
        }
    })
}

pub fn session_new_request(id: u64, cwd: &Path) -> Value {
    session_new_request_with_mcp(id, cwd, &[])
}

pub fn session_new_request_with_mcp(id: u64, cwd: &Path, mcp_servers: &[McpServerSpec]) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "session/new",
        "params": {
            "cwd": cwd,
            "mcpServers": serialize_mcp_servers(mcp_servers)
        }
    })
}

pub fn session_load_request(id: u64, cwd: &Path, session_id: &str) -> Value {
    session_load_request_with_mcp(id, cwd, session_id, &[])
}

pub fn session_load_request_with_mcp(
    id: u64,
    cwd: &Path,
    session_id: &str,
    mcp_servers: &[McpServerSpec],
) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "session/load",
        "params": {
            "cwd": cwd,
            "sessionId": session_id,
            "mcpServers": serialize_mcp_servers(mcp_servers)
        }
    })
}

pub fn session_list_request(id: u64, cwd: &Path, cursor: Option<&str>) -> Value {
    let mut params = json!({ "cwd": cwd });
    if let Some(cursor) = cursor {
        params["cursor"] = json!(cursor);
    } else {
        params["cursor"] = Value::Null;
    }
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "session/list",
        "params": params
    })
}

pub fn session_close_request(id: u64, session_id: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "session/close",
        "params": { "sessionId": session_id }
    })
}

pub fn session_prompt_request(id: u64, session_id: &str, content: &[Value]) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "session/prompt",
        "params": {
            "sessionId": session_id,
            "prompt": content
        }
    })
}

pub fn session_steering_request(id: u64, session_id: &str, message_id: &str, text: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "_session/steering",
        "params": {
            "sessionId": session_id,
            "messageId": message_id,
            "prompt": [{"type": "text", "text": text}],
            "_meta": {
                "steering": {
                    "idleBehavior": "promptRequired"
                }
            }
        }
    })
}

pub fn session_pause_request(id: u64, session_id: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "_session/pause",
        "params": { "sessionId": session_id }
    })
}

pub fn session_resume_request(id: u64, session_id: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "_session/resume",
        "params": { "sessionId": session_id }
    })
}

pub fn session_set_config_request(
    id: u64,
    session_id: &str,
    config_id: &str,
    value: &str,
) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "session/set_config_option",
        "params": {
            "sessionId": session_id,
            "configId": config_id,
            "value": value
        }
    })
}

pub fn session_cancel_notification(session_id: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "session/cancel",
        "params": { "sessionId": session_id }
    })
}

pub fn permission_response(id: &Value, option: Option<&str>) -> Value {
    let outcome = match option {
        Some(option) => json!({"outcome": "selected", "optionId": option}),
        None => json!({"outcome": "cancelled"}),
    };
    json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}})
}

pub fn parse_initialize_result(result: &Value) -> (AgentInfo, AgentCaps) {
    let info = &result["agentInfo"];
    let agent = AgentInfo {
        name: info["name"].as_str().unwrap_or("prime-agent").to_owned(),
        title: info["title"].as_str().map(str::to_owned),
        version: info["version"].as_str().map(str::to_owned),
    };
    let cap_root = &result["agentCapabilities"];
    let caps = AgentCaps {
        load_session: cap_root["loadSession"].as_bool() == Some(true),
        image: cap_root["promptCapabilities"]["image"].as_bool() == Some(true),
        embedded_context: cap_root["promptCapabilities"]["embeddedContext"].as_bool() == Some(true),
        mcp_http: cap_root["mcpCapabilities"]["http"].as_bool() == Some(true),
        session_close: cap_root["sessionCapabilities"]["close"].is_object(),
        session_list: cap_root["sessionCapabilities"]["list"].is_object(),
        steering: result["_meta"]["steering"]["supported"].as_bool() == Some(true),
        permissions: result["_meta"]["permissions"]["supported"].as_bool() == Some(true)
            || cap_root["permissions"].is_object(),
        pause: result["_meta"]["pause"]["supported"].as_bool() == Some(true),
    };
    (agent, caps)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionListPage {
    pub entries: Vec<EngineSessionEntry>,
    pub next_cursor: Option<String>,
    pub truncated: bool,
}

pub fn parse_session_list_page(result: &Value, default_cwd: &Path) -> SessionListPage {
    let entries = result["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let session_id = item["sessionId"]
                .as_str()
                .or_else(|| item["id"].as_str())
                .filter(|s| !s.is_empty())?
                .to_owned();
            let cwd = item["cwd"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| default_cwd.to_path_buf());
            let title = item["title"]
                .as_str()
                .or_else(|| item["name"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let updated_at = item["updatedAt"]
                .as_u64()
                .or_else(|| item["updatedAtMs"].as_u64());
            Some(EngineSessionEntry {
                session_id,
                cwd,
                title,
                updated_at,
            })
        })
        .collect();
    let next_cursor = result["nextCursor"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let truncated = result["truncated"].as_bool() == Some(true)
        || (next_cursor.is_none() && result["hasMore"].as_bool() == Some(true));
    SessionListPage {
        entries,
        next_cursor,
        truncated,
    }
}

pub fn parse_session_list_result(
    result: &Value,
    default_cwd: &Path,
) -> (Vec<EngineSessionEntry>, Option<String>) {
    let page = parse_session_list_page(result, default_cwd);
    (page.entries, page.next_cursor)
}

pub fn parse_tool_contents(value: &Value) -> Vec<ToolContent> {
    let Some(items) = value["content"].as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let kind = item["type"].as_str().unwrap_or("");
        match kind {
            "diff" => {
                if let (Some(path), Some(new_text)) = (
                    item["path"].as_str(),
                    item["newText"].as_str(),
                ) {
                    out.push(ToolContent::Diff {
                        path: path.to_owned(),
                        old_text: item["oldText"].as_str().map(str::to_owned),
                        new_text: new_text.to_owned(),
                    });
                }
            }
            "terminal" => {
                if let Some(tid) = item["terminalId"].as_str() {
                    out.push(ToolContent::Terminal {
                        terminal_id: tid.to_owned(),
                    });
                }
            }
            _ => {
                if let Some(text) = item["content"]["text"]
                    .as_str()
                    .or_else(|| item["text"].as_str())
                {
                    out.push(ToolContent::Text(text.to_owned()));
                }
            }
        }
    }
    out
}

pub fn parse_tool_locations(value: &Value) -> Vec<ToolLocation> {
    value["locations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|loc| {
            let path = loc["path"].as_str()?.to_owned();
            let line = loc["line"].as_u64().and_then(|n| u32::try_from(n).ok());
            Some(ToolLocation { path, line })
        })
        .collect()
}

pub fn parse_updates(value: &Value) -> Vec<AcpEvent> {
    let text_field = |key: &str| value[key].as_str().map(str::to_owned);
    let message_id = text_field("messageId");
    let Some(kind) = value["sessionUpdate"].as_str() else {
        return Vec::new();
    };
    match kind {
        "user_message_chunk" => value["content"]["text"]
            .as_str()
            .map(|text| AcpEvent::UserChunk {
                message_id,
                text: text.to_owned(),
            })
            .into_iter()
            .collect(),
        "agent_thought_chunk" => value["content"]["text"]
            .as_str()
            .map(|text| AcpEvent::Thought {
                message_id,
                text: text.to_owned(),
            })
            .into_iter()
            .collect(),
        "agent_message_chunk" => value["content"]["text"]
            .as_str()
            .map(|text| AcpEvent::Text {
                message_id,
                text: text.to_owned(),
            })
            .into_iter()
            .collect(),
        "tool_call" | "tool_call_update" => {
            let Some(id) = text_field("toolCallId") else {
                return Vec::new();
            };
            let content = parse_tool_contents(value);
            let output = annotate_kernel_error(
                extract_tool_output(value),
                redirection_guard_enforced(),
            );
            vec![AcpEvent::Tool(ToolPatch {
                id,
                title: text_field("title"),
                kind: text_field("kind"),
                status: text_field("status"),
                raw_input: value.get("rawInput").filter(|v| !v.is_null()).cloned(),
                raw_output: value.get("rawOutput").filter(|v| !v.is_null()).cloned(),
                locations: parse_tool_locations(value),
                content,
                meta: value.get("_meta").filter(|v| !v.is_null()).cloned(),
                output,
            })]
        }
        "plan" => value["entries"]
            .as_array()
            .map(|entries| vec![AcpEvent::Plan(entries.clone())])
            .unwrap_or_default(),
        "config_option_update" => vec![AcpEvent::Config(ConfigOption::parse_list(
            &value["configOptions"],
        ))],
        "session_info_update" => {
            let mut events = Vec::new();
            let inputs = subagents::inputs(value);
            if !inputs.is_empty() {
                events.push(AcpEvent::Subagents(inputs));
            }
            if let Some(compaction) = context_info::compaction(value) {
                events.push(AcpEvent::Compaction(compaction));
            }
            events
        }
        "usage_update" => context_info::usage_update(value)
            .map(AcpEvent::Usage)
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// Converts a single replay fixture frame (or live update) to typed `AcpEvent`s for tests and
/// developer fixture replay (`PRIME_DESKTOP_REPLAY`).
pub fn replay_events(frame: &Value) -> Vec<AcpEvent> {
    match frame["method"].as_str() {
        Some("session/update") => parse_updates(&frame["params"]["update"]),
        Some("session/request_permission") => {
            approval::Approval::from_request(&frame["id"], &frame["params"])
                .map(AcpEvent::PermissionRequest)
                .into_iter()
                .collect()
        }
        None => match frame["result"]["stopReason"].as_str() {
            Some(reason) => context_info::usage(&frame["result"])
                .map(AcpEvent::Usage)
                .into_iter()
                .chain([AcpEvent::TurnEnded {
                    stop_reason: StopReason::from_wire(reason),
                }])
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
    fn diff_content_survives_and_diff_count_is_not_expanded() {
        let diff_frame = json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "d1",
            "content": [{"type": "diff", "path": "a.rs", "oldText": "x", "newText": "y"}],
            "locations": [{"path": "a.rs", "line": 12}]
        });
        let events = parse_updates(&diff_frame);
        assert_eq!(events.len(), 1);
        if let AcpEvent::Tool(patch) = &events[0] {
            assert_eq!(
                patch.content,
                vec![ToolContent::Diff {
                    path: "a.rs".into(),
                    old_text: Some("x".into()),
                    new_text: "y".into(),
                }]
            );
            assert_eq!(
                patch.locations,
                vec![ToolLocation {
                    path: "a.rs".into(),
                    line: Some(12),
                }]
            );
        } else {
            panic!("expected Tool event");
        }

        let cell_frame = json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "c1",
            "_meta": {"ai.primeintellect.prime-agent": {"diffCount": 3}}
        });
        let events = parse_updates(&cell_frame);
        if let AcpEvent::Tool(patch) = &events[0] {
            assert_eq!(patch.diff_count(), Some(3));
            assert!(
                !patch
                    .content
                    .iter()
                    .any(|c| matches!(c, ToolContent::Diff { .. }))
            );
        } else {
            panic!("expected Tool event");
        }
    }

    #[test]
    fn usage_update_frame_maps_to_acp_usage_event() {
        let upd = json!({
            "sessionUpdate": "usage_update",
            "used": 180,
            "size": 128_000,
            "cost": {"amount": 0.0025, "currency": "USD"}
        });
        let events = parse_updates(&upd);
        assert_eq!(events.len(), 1);
        match &events[0] {
            AcpEvent::Usage(u) => {
                assert_eq!(u.input, 180);
                assert_eq!(u.window, Some(128_000));
                assert_eq!(u.cost_micros, Some(2_500));
            }
            other => panic!("expected Usage event, got {other:?}"),
        }
    }

    #[test]
    fn mcp_servers_wire_encoding_redacts_debug_and_serializes_http_headers() {
        let spec = McpServerSpec {
            name: "prime-desktop".into(),
            url: "http://127.0.0.1:43210/mcp".into(),
            bearer_token: Secret::parse("tok-secret-value-123456").unwrap(),
        };
        assert!(!format!("{spec:?}").contains("tok-secret-value-123456"));
        let req = session_new_request_with_mcp(7, Path::new("."), &[spec]);
        assert_eq!(req["params"]["mcpServers"][0]["type"], "http");
        assert_eq!(req["params"]["mcpServers"][0]["name"], "prime-desktop");
        assert_eq!(
            req["params"]["mcpServers"][0]["headers"][0]["value"],
            "Bearer tok-secret-value-123456"
        );
        let empty = session_new_request(8, Path::new("."));
        assert_eq!(empty["params"]["mcpServers"], json!([]));
    }
}
