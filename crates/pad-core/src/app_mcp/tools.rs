//! Canonical byte-sorted App MCP tool registry (`BTreeMap`) and tool dispatchers.

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex, mpsc::SyncSender},
    time::Instant,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    app_mcp::{
        policy::{
            DEFAULT_SPILL_LIMIT_BYTES, ModeEnvelope, PermissionMode, WriteRateLimiter,
            resolve_artifact_path, resolve_jailed_path, spill_if_large,
        },
        server::WorkspaceSnapshot,
    },
    settings_store::{AppliedSetting, SensitiveProposal, SetOutcome, SettingsStore},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStepStatus {
    Pending,
    InProgress,
    Done,
    Skipped,
}

impl PlanStepStatus {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pending" => Some(Self::Pending),
            "in_progress" | "in-progress" => Some(Self::InProgress),
            "done" | "completed" => Some(Self::Done),
            "skipped" => Some(Self::Skipped),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InProgress => "in_progress",
            Self::Done => "done",
            Self::Skipped => "skipped",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStep {
    pub id: String,
    pub title: String,
    pub status: PlanStepStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub steps: Vec<PlanStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

#[derive(Debug)]
pub enum AppMcpEvent {
    PlanUpdated {
        session_id: String,
        plan: PlanState,
    },
    AskUser {
        session_id: String,
        question: String,
        options: Vec<String>,
        allow_free_text: bool,
        reply: SyncSender<Result<String, String>>,
    },
    SettingApplied {
        session_id: String,
        applied: AppliedSetting,
    },
    SettingApprovalRequested {
        session_id: String,
        proposal: SensitiveProposal,
        reply: SyncSender<bool>,
    },
    AuditEntry {
        session_id: String,
        tool: String,
        ok: bool,
        detail: String,
    },
}

#[derive(Debug)]
pub(crate) struct SharedRuntime {
    pub settings: SettingsStore,
    pub artifacts_root: PathBuf,
    pub events: async_channel::Sender<AppMcpEvent>,
    pub limiter: Mutex<WriteRateLimiter>,
    pub plans: Mutex<HashMap<String, PlanState>>,
    pub workspace: Mutex<WorkspaceSnapshot>,
}

/// Returns every App MCP tool definition in canonical ascending byte order by tool name.
pub fn canonical_tools_list() -> Vec<ToolDef> {
    registry().into_values().collect()
}

/// Canonical `BTreeMap` tool registry preserving byte-exact order across turns & restarts.
pub fn registry() -> BTreeMap<&'static str, ToolDef> {
    let mut map = BTreeMap::new();
    let defs = [
        ToolDef {
            name: "artifact_read",
            description: "Read a slice of an oversized tool output spilled to artifact://sha256/<hex> or _last_stdout.",
            input_schema: json!({
                "additionalProperties": false,
                "properties": {
                    "artifact_uri": { "type": "string", "description": "Either '_last_stdout' or 'artifact://sha256/<hex>'." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 500, "description": "Maximum lines to return (default 200)." },
                    "start_line": { "type": "integer", "minimum": 1, "description": "1-based line offset (default 1)." }
                },
                "required": ["artifact_uri"],
                "type": "object"
            }),
        },
        ToolDef {
            name: "ask_user",
            description: "Ask the user a clarifying question in the desktop dock UI and wait for their answer.",
            input_schema: json!({
                "additionalProperties": false,
                "properties": {
                    "allow_free_text": { "type": "boolean", "description": "Allow typing a custom response in addition to preset options (default true)." },
                    "options": { "type": "array", "items": { "type": "string" }, "description": "Optional clickable choice labels." },
                    "question": { "type": "string", "description": "Clear, concise question for the user." }
                },
                "required": ["question"],
                "type": "object"
            }),
        },
        ToolDef {
            name: "fs_list_dir",
            description: "List files and subdirectories inside the active workspace (path-jailed; skips .git internals).",
            input_schema: json!({
                "additionalProperties": false,
                "properties": {
                    "max_entries": { "type": "integer", "minimum": 1, "maximum": 500, "description": "Maximum entries to return (default 200)." },
                    "path": { "type": "string", "description": "Relative path inside workspace (default '.')." }
                },
                "required": [],
                "type": "object"
            }),
        },
        ToolDef {
            name: "fs_read_text",
            description: "Safely read a bounded UTF-8 text file slice inside the workspace with 1-based line bounds.",
            input_schema: json!({
                "additionalProperties": false,
                "properties": {
                    "end_line": { "type": "integer", "minimum": 1, "description": "Inclusive 1-based end line." },
                    "max_bytes": { "type": "integer", "minimum": 256, "maximum": 65536, "description": "Inline cap before artifact spill (default 4096)." },
                    "path": { "type": "string", "description": "Workspace-relative file path." },
                    "start_line": { "type": "integer", "minimum": 1, "description": "Inclusive 1-based start line (default 1)." }
                },
                "required": ["path"],
                "type": "object"
            }),
        },
        ToolDef {
            name: "plan_set",
            description: "Publish or replace an ordered multi-step execution plan shown live in the desktop UI.",
            input_schema: json!({
                "additionalProperties": false,
                "properties": {
                    "steps": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "properties": {
                                "id": { "type": "string" },
                                "note": { "type": "string" },
                                "status": { "type": "string", "enum": ["pending", "in_progress", "done", "skipped"] },
                                "title": { "type": "string" }
                            },
                            "required": ["id", "title", "status"]
                        }
                    },
                    "title": { "type": "string", "description": "Optional short plan title." }
                },
                "required": ["steps"],
                "type": "object"
            }),
        },
        ToolDef {
            name: "plan_update_step",
            description: "Update the status or note of one step in the active plan.",
            input_schema: json!({
                "additionalProperties": false,
                "properties": {
                    "id": { "type": "string" },
                    "note": { "type": "string" },
                    "status": { "type": "string", "enum": ["pending", "in_progress", "done", "skipped"] }
                },
                "required": ["id", "status"],
                "type": "object"
            }),
        },
        ToolDef {
            name: "settings_get",
            description: "Inspect one non-secret application setting and its sensitivity tier.",
            input_schema: json!({
                "additionalProperties": false,
                "properties": {
                    "key": { "type": "string" }
                },
                "required": ["key"],
                "type": "object"
            }),
        },
        ToolDef {
            name: "settings_list",
            description: "List non-secret application settings, allowed values, and sensitivity classifications.",
            input_schema: json!({
                "additionalProperties": false,
                "properties": {},
                "required": [],
                "type": "object"
            }),
        },
        ToolDef {
            name: "settings_set",
            description: "Update an application setting cleanly (Safe applies with Undo; Sensitive asks approval; Secrets forbidden).",
            input_schema: json!({
                "additionalProperties": false,
                "properties": {
                    "key": { "type": "string" },
                    "value": {}
                },
                "required": ["key", "value"],
                "type": "object"
            }),
        },
        ToolDef {
            name: "settings_undo",
            description: "Revert the latest or a specified application setting change using settings-undo.jsonl.",
            input_schema: json!({
                "additionalProperties": false,
                "properties": {
                    "id": { "type": "string", "description": "Optional undo entry id; omits to undo latest change." }
                },
                "required": [],
                "type": "object"
            }),
        },
        ToolDef {
            name: "workspace_info",
            description: "Read the active workspace path, Git branch (if any), ModeEnvelope, and PermissionMode.",
            input_schema: json!({
                "additionalProperties": false,
                "properties": {},
                "required": [],
                "type": "object"
            }),
        },
    ];
    for def in defs {
        map.insert(def.name, def);
    }
    map
}

pub(crate) enum CallError {
    InvalidParams(String),
    Forbidden(String),
    RateLimited(u64),
    ToolFailed(String),
}

pub(crate) fn call_tool(
    rt: &Arc<SharedRuntime>,
    session_id: &str,
    name: &str,
    args: &Value,
) -> Result<Value, CallError> {
    if !registry().contains_key(name) {
        return Err(CallError::InvalidParams(format!("Unknown tool '{name}'.")));
    }

    let result = match name {
        "workspace_info" => call_workspace_info(rt),
        "settings_list" => rt
            .settings
            .list()
            .map(|items| json!({ "settings": items }))
            .map_err(CallError::ToolFailed),
        "settings_get" => {
            let key = req_str(args, "key")?;
            match crate::settings_store::classify_key(key) {
                crate::settings_store::KeyClass::Forbidden(r) => Err(CallError::Forbidden(r.to_owned())),
                _ => rt
                    .settings
                    .get(key)
                    .map(|snap| json!(snap))
                    .map_err(CallError::InvalidParams),
            }
        }
        "settings_set" => {
            check_write_rate(rt, session_id)?;
            call_settings_set(rt, session_id, args)
        }
        "settings_undo" => {
            check_write_rate(rt, session_id)?;
            let id = args.get("id").and_then(|v| v.as_str());
            match rt.settings.undo(session_id, id) {
                Ok(applied) => {
                    let _ = rt.events.send_blocking(AppMcpEvent::SettingApplied {
                        session_id: session_id.to_owned(),
                        applied: applied.clone(),
                    });
                    Ok(json!({
                        "status": "undone",
                        "undo_id": applied.undo_id,
                        "key": applied.key,
                        "value": applied.new_value,
                    }))
                }
                Err(e) => Err(CallError::ToolFailed(e)),
            }
        }
        "plan_set" => {
            check_write_rate(rt, session_id)?;
            call_plan_set(rt, session_id, args)
        }
        "plan_update_step" => {
            check_write_rate(rt, session_id)?;
            call_plan_update_step(rt, session_id, args)
        }
        "ask_user" => call_ask_user(rt, session_id, args),
        "fs_list_dir" => call_fs_list_dir(rt, args),
        "fs_read_text" => call_fs_read_text(rt, args),
        "artifact_read" => call_artifact_read(rt, args),
        _ => Err(CallError::InvalidParams(format!("Unknown tool '{name}'."))),
    };

    let _ = rt.events.send_blocking(AppMcpEvent::AuditEntry {
        session_id: session_id.to_owned(),
        tool: name.to_owned(),
        ok: result.is_ok(),
        detail: match &result {
            Ok(_) => "ok".into(),
            Err(CallError::InvalidParams(m))
            | Err(CallError::Forbidden(m))
            | Err(CallError::ToolFailed(m)) => m.clone(),
            Err(CallError::RateLimited(s)) => format!("rate_limited ({s}s)"),
        },
    });

    result.map(|payload| format_mcp_content(rt, payload))
}

fn format_mcp_content(rt: &Arc<SharedRuntime>, payload: Value) -> Value {
    let raw = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
    let text = match spill_if_large(&rt.artifacts_root, &raw, DEFAULT_SPILL_LIMIT_BYTES) {
        Ok(outcome) => outcome.shown,
        Err(_) => raw,
    };
    json!({
        "content": [{
            "type": "text",
            "text": text,
        }],
        "structuredContent": payload,
    })
}

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, CallError> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CallError::InvalidParams(format!("Missing or empty string argument '{key}'.")))
}

fn check_write_rate(rt: &Arc<SharedRuntime>, session_id: &str) -> Result<(), CallError> {
    rt.limiter
        .lock()
        .map_err(|_| CallError::ToolFailed("Limiter lock poisoned.".into()))?
        .check_and_record(session_id, Instant::now())
        .map_err(CallError::RateLimited)
}

fn call_workspace_info(rt: &Arc<SharedRuntime>) -> Result<Value, CallError> {
    let snap = rt
        .workspace
        .lock()
        .map_err(|_| CallError::ToolFailed("Workspace lock poisoned.".into()))?
        .clone();
    let git_branch = if snap.workspace.join(".git").exists() {
        Command::new("git")
            .args(["-C"])
            .arg(&snap.workspace)
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    Ok(json!({
        "workspace": snap.workspace,
        "git_branch": git_branch,
        "mode": ModeEnvelope::as_str(snap.mode),
        "mode_allows_write": snap.mode.allows_write(),
        "permission_mode": PermissionMode::as_str(snap.permission_mode),
        "session_id": snap.session_id,
    }))
}

fn call_settings_set(
    rt: &Arc<SharedRuntime>,
    session_id: &str,
    args: &Value,
) -> Result<Value, CallError> {
    let key = req_str(args, "key")?;
    let value = args
        .get("value")
        .cloned()
        .ok_or_else(|| CallError::InvalidParams("Missing 'value' argument.".into()))?;
    match rt.settings.evaluate_set(session_id, key, value) {
        Ok(SetOutcome::Forbidden(reason)) => Err(CallError::Forbidden(reason)),
        Ok(SetOutcome::Applied(applied)) => {
            let _ = rt.events.send_blocking(AppMcpEvent::SettingApplied {
                session_id: session_id.to_owned(),
                applied: applied.clone(),
            });
            Ok(json!({
                "status": "applied",
                "undo_id": applied.undo_id,
                "key": applied.key,
                "old_value": applied.old_value,
                "value": applied.new_value,
            }))
        }
        Ok(SetOutcome::NeedsApproval(proposal)) => {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            rt.events
                .send_blocking(AppMcpEvent::SettingApprovalRequested {
                    session_id: session_id.to_owned(),
                    proposal: proposal.clone(),
                    reply: tx,
                })
                .map_err(|_| CallError::ToolFailed("Desktop UI unavailable to approve sensitive setting.".into()))?;
            let approved = rx
                .recv_timeout(std::time::Duration::from_secs(300))
                .map_err(|_| CallError::ToolFailed("Setting approval cancelled or timed out.".into()))?;
            if !approved {
                return Ok(json!({
                    "status": "denied",
                    "key": proposal.key,
                    "reason": "Denied by user",
                }));
            }
            let applied = rt
                .settings
                .commit_proposal(&proposal)
                .map_err(CallError::ToolFailed)?;
            let _ = rt.events.send_blocking(AppMcpEvent::SettingApplied {
                session_id: session_id.to_owned(),
                applied: applied.clone(),
            });
            Ok(json!({
                "status": "applied",
                "undo_id": applied.undo_id,
                "key": applied.key,
                "old_value": applied.old_value,
                "value": applied.new_value,
            }))
        }
        Err(e) => Err(CallError::InvalidParams(e)),
    }
}

fn call_plan_set(
    rt: &Arc<SharedRuntime>,
    session_id: &str,
    args: &Value,
) -> Result<Value, CallError> {
    let title = args
        .get("title")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let raw_steps = args
        .get("steps")
        .and_then(|v| v.as_array())
        .ok_or_else(|| CallError::InvalidParams("'steps' must be an array.".into()))?;
    if raw_steps.len() > 24 {
        return Err(CallError::InvalidParams("Plan is limited to 24 steps.".into()));
    }
    let mut steps = Vec::with_capacity(raw_steps.len());
    for item in raw_steps {
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CallError::InvalidParams("Every step requires a non-empty 'id'.".into()))?
            .to_owned();
        let step_title = item
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CallError::InvalidParams("Every step requires a non-empty 'title'.".into()))?
            .to_owned();
        let status_raw = item
            .get("status")
            .and_then(|v| v.as_str())
            .ok_or_else(|| CallError::InvalidParams("Every step requires 'status'.".into()))?;
        let status = PlanStepStatus::parse(status_raw).ok_or_else(|| {
            CallError::InvalidParams(format!("Invalid step status '{status_raw}'."))
        })?;
        let note = item
            .get("note")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        steps.push(PlanStep {
            id,
            title: step_title,
            status,
            note,
        });
    }
    let plan = PlanState { title, steps };
    {
        let mut guard = rt
            .plans
            .lock()
            .map_err(|_| CallError::ToolFailed("Plans lock poisoned.".into()))?;
        guard.insert(session_id.to_owned(), plan.clone());
    }
    let _ = rt.events.send_blocking(AppMcpEvent::PlanUpdated {
        session_id: session_id.to_owned(),
        plan: plan.clone(),
    });
    Ok(json!({ "ok": true, "step_count": plan.steps.len(), "plan": plan }))
}

fn call_plan_update_step(
    rt: &Arc<SharedRuntime>,
    session_id: &str,
    args: &Value,
) -> Result<Value, CallError> {
    let id = req_str(args, "id")?;
    let status_raw = req_str(args, "status")?;
    let status = PlanStepStatus::parse(status_raw)
        .ok_or_else(|| CallError::InvalidParams(format!("Invalid step status '{status_raw}'.")))?;
    let note = args
        .get("note")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let updated = {
        let mut guard = rt
            .plans
            .lock()
            .map_err(|_| CallError::ToolFailed("Plans lock poisoned.".into()))?;
        let plan = guard
            .get_mut(session_id)
            .ok_or_else(|| CallError::InvalidParams("No active plan exists yet; call plan_set first.".into()))?;
        let step = plan
            .steps
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| CallError::InvalidParams(format!("Plan step '{id}' not found.")))?;
        step.status = status;
        if let Some(n) = note {
            step.note = Some(n);
        }
        plan.clone()
    };
    let _ = rt.events.send_blocking(AppMcpEvent::PlanUpdated {
        session_id: session_id.to_owned(),
        plan: updated.clone(),
    });
    Ok(json!({ "ok": true, "id": id, "status": status.label(), "plan": updated }))
}

fn call_ask_user(
    rt: &Arc<SharedRuntime>,
    session_id: &str,
    args: &Value,
) -> Result<Value, CallError> {
    let question = req_str(args, "question")?.to_owned();
    let options: Vec<String> = args
        .get("options")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned))
        .take(8)
        .collect();
    let allow_free_text = args
        .get("allow_free_text")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    rt.events
        .send_blocking(AppMcpEvent::AskUser {
            session_id: session_id.to_owned(),
            question: question.clone(),
            options,
            allow_free_text,
            reply: tx,
        })
        .map_err(|_| CallError::ToolFailed("Desktop UI unavailable for ask_user.".into()))?;
    match rx.recv_timeout(std::time::Duration::from_secs(300)) {
        Ok(Ok(answer)) => Ok(json!({ "question": question, "answer": answer })),
        Ok(Err(reason)) => Err(CallError::ToolFailed(reason)),
        Err(_) => Err(CallError::ToolFailed("ask_user timed out or was cancelled.".into())),
    }
}

fn call_fs_list_dir(rt: &Arc<SharedRuntime>, args: &Value) -> Result<Value, CallError> {
    let workspace = rt
        .workspace
        .lock()
        .map_err(|_| CallError::ToolFailed("Workspace lock poisoned.".into()))?
        .workspace
        .clone();
    let rel = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
    let max_entries = args
        .get("max_entries")
        .and_then(|v| v.as_u64())
        .unwrap_or(200)
        .clamp(1, 500) as usize;
    let target = resolve_jailed_path(&workspace, rel).map_err(CallError::Forbidden)?;
    let read = fs::read_dir(&target).map_err(|e| CallError::ToolFailed(e.to_string()))?;
    let mut entries = Vec::new();
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let kind = if meta.is_dir() { "dir" } else { "file" };
        entries.push(json!({
            "name": name,
            "kind": kind,
            "size_bytes": meta.len(),
        }));
        if entries.len() >= max_entries {
            break;
        }
    }
    Ok(json!({ "path": rel, "entries": entries }))
}

fn call_fs_read_text(rt: &Arc<SharedRuntime>, args: &Value) -> Result<Value, CallError> {
    let workspace = rt
        .workspace
        .lock()
        .map_err(|_| CallError::ToolFailed("Workspace lock poisoned.".into()))?
        .workspace
        .clone();
    let rel = req_str(args, "path")?;
    let start_line = args
        .get("start_line")
        .and_then(|v| v.as_u64())
        .unwrap_or(1)
        .max(1) as usize;
    let end_line = args
        .get("end_line")
        .and_then(|v| v.as_u64())
        .map(|n| n.max(1) as usize);
    let max_bytes = args
        .get("max_bytes")
        .and_then(|v| v.as_u64())
        .unwrap_or(DEFAULT_SPILL_LIMIT_BYTES as u64)
        .clamp(256, 65536) as usize;

    let path = resolve_jailed_path(&workspace, rel).map_err(CallError::Forbidden)?;
    let bytes = fs::read(&path).map_err(|e| CallError::ToolFailed(e.to_string()))?;
    if bytes.contains(&0) {
        return Err(CallError::InvalidParams(format!("'{rel}' appears to be a binary file.")));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| CallError::InvalidParams(format!("'{rel}' is not valid UTF-8.")))?;
    let all_lines: Vec<&str> = text.lines().collect();
    let total_lines = all_lines.len();
    let s_idx = (start_line - 1).min(total_lines);
    let e_idx = end_line
        .map(|e| e.min(total_lines).max(s_idx))
        .unwrap_or(total_lines);
    let slice_text = all_lines[s_idx..e_idx].join("\n");
    let spill = spill_if_large(&rt.artifacts_root, &slice_text, max_bytes)
        .map_err(CallError::ToolFailed)?;
    Ok(json!({
        "path": rel,
        "total_lines": total_lines,
        "start_line": start_line,
        "end_line": e_idx,
        "truncated": spill.spilled,
        "artifact_uri": spill.artifact_uri,
        "content": spill.shown,
    }))
}

fn call_artifact_read(rt: &Arc<SharedRuntime>, args: &Value) -> Result<Value, CallError> {
    let uri = req_str(args, "artifact_uri")?;
    let start_line = args
        .get("start_line")
        .and_then(|v| v.as_u64())
        .unwrap_or(1)
        .max(1) as usize;
    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(200)
        .clamp(1, 500) as usize;
    let path = resolve_artifact_path(&rt.artifacts_root, uri).map_err(CallError::InvalidParams)?;
    let raw = fs::read_to_string(&path).map_err(|e| CallError::ToolFailed(e.to_string()))?;
    let lines: Vec<&str> = raw.lines().collect();
    let total_lines = lines.len();
    let s_idx = (start_line - 1).min(total_lines);
    let e_idx = (s_idx + limit).min(total_lines);
    Ok(json!({
        "artifact_uri": uri,
        "total_lines": total_lines,
        "start_line": start_line,
        "end_line": e_idx,
        "content": lines[s_idx..e_idx].join("\n"),
    }))
}
