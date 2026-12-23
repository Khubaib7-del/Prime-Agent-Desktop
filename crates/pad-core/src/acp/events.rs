//! Typed event contract between the ACP client (`pad-core::acp`) and callers.
//! Every variant maps to a real ACP frame or measured transport recovery state; nothing here
//! fabricates agent activity, diffs, or token counts.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{approval, config::ConfigOption, context_info, subagents};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentInfo {
    pub name: String,
    pub title: Option<String>,
    pub version: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentCaps {
    pub load_session: bool,
    pub image: bool,
    pub embedded_context: bool,
    pub mcp_http: bool,
    pub session_close: bool,
    pub session_list: bool,
    pub steering: bool,
    pub permissions: bool,
    pub pause: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
    Other(String),
}

impl StopReason {
    pub fn from_wire(raw: &str) -> Self {
        match raw {
            "end_turn" => Self::EndTurn,
            "max_tokens" => Self::MaxTokens,
            "max_turn_requests" => Self::MaxTurnRequests,
            "refusal" => Self::Refusal,
            "cancelled" => Self::Cancelled,
            other => Self::Other(other.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::EndTurn => "end_turn",
            Self::MaxTokens => "max_tokens",
            Self::MaxTurnRequests => "max_turn_requests",
            Self::Refusal => "refusal",
            Self::Cancelled => "cancelled",
            Self::Other(s) => s.as_str(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolLocation {
    pub path: String,
    pub line: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolContent {
    Text(String),
    Diff {
        path: String,
        old_text: Option<String>,
        new_text: String,
    },
    Terminal {
        terminal_id: String,
    },
}

/// One `tool_call` / `tool_call_update` frame parsed into typed fields + full `ToolContent`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolPatch {
    pub id: String,
    pub title: Option<String>,
    pub kind: Option<String>,
    pub status: Option<String>,
    pub raw_input: Option<Value>,
    pub raw_output: Option<Value>,
    pub locations: Vec<ToolLocation>,
    pub content: Vec<ToolContent>,
    pub meta: Option<Value>,
    /// Pre-extracted text/error summary for compact inline views.
    pub output: String,
}

impl ToolPatch {
    /// Returns `_meta["ai.primeintellect.prime-agent"].diffCount` when present. Never synthesises
    /// synthetic diffs from a count alone.
    pub fn diff_count(&self) -> Option<u64> {
        self.meta
            .as_ref()
            .and_then(|m| m[context_info::NAMESPACE]["diffCount"].as_u64())
    }

    /// Returns `_meta["ai.primeintellect.prime-agent"].attachments` when present on supported
    /// ACP tool frames. Never synthesises inspection metadata absent from the wire.
    pub fn attachments_meta(&self) -> Option<&Value> {
        self.meta
            .as_ref()
            .and_then(|m| m[context_info::NAMESPACE].get("attachments"))
            .filter(|v| !v.is_null())
    }

    pub fn is_terminal_status(&self) -> bool {
        matches!(
            self.status.as_deref(),
            Some("completed" | "failed" | "error" | "cancelled" | "interrupted")
        )
    }
}

impl From<crate::agent::ToolPatch> for ToolPatch {
    fn from(patch: crate::agent::ToolPatch) -> Self {
        let content = if patch.output.is_empty() {
            Vec::new()
        } else {
            vec![ToolContent::Text(patch.output.clone())]
        };
        let locations = patch
            .locations
            .into_iter()
            .map(|path| ToolLocation { path, line: None })
            .collect();
        Self {
            id: patch.id,
            title: patch.title,
            kind: patch.kind,
            status: patch.status,
            raw_input: patch.raw_input,
            raw_output: None,
            locations,
            content,
            meta: None,
            output: patch.output,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventOrigin {
    Live,
    HistoryReplay,
    Reconnect,
}

/// Authoritative local ownership envelope stamped at the ACP adapter boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventMeta {
    pub workspace_key: String,
    pub local_session_key: String,
    pub connection_gen: u64,
    pub seq: u64,
    pub remote_session_id: Option<String>,
    pub attempt_id: Option<u64>,
    pub request_id: Option<u64>,
    pub origin: EventOrigin,
}

/// An [`AcpEvent`] bound to its owning workspace, conversation, connection generation,
/// remote session, attempt, and origin.
#[derive(Clone, Debug, PartialEq)]
pub struct AcpEnvelope {
    pub meta: EventMeta,
    pub event: AcpEvent,
}

#[derive(Clone, PartialEq)]
pub enum AcpEvent {
    Connected {
        agent: AgentInfo,
        caps: AgentCaps,
    },
    SessionReady {
        session_id: String,
        config: Vec<ConfigOption>,
        replaying: bool,
    },
    ReplayStarted {
        session_id: String,
    },
    ReplayDone,
    UserChunk {
        message_id: Option<String>,
        text: String,
    },
    Thought {
        message_id: Option<String>,
        text: String,
    },
    Text {
        message_id: Option<String>,
        text: String,
    },
    Tool(ToolPatch),
    Plan(Vec<Value>),
    Config(Vec<ConfigOption>),
    ConfigError {
        config_id: String,
        message: String,
    },
    Subagents(Vec<subagents::Input>),
    Compaction(context_info::Compaction),
    Usage(context_info::Usage),
    PermissionRequest(approval::Approval),
    PromptAccepted,
    SteerAccepted {
        message_id: String,
    },
    SteerPromptRequired {
        message_id: String,
        text: String,
    },
    SteerRejected {
        message_id: String,
        reason: String,
    },
    Paused,
    Resumed,
    Reconnecting {
        attempt: u32,
        max_attempts: u32,
        retry_in_ms: u64,
        reason: String,
    },
    Reconnected,
    TurnEnded {
        stop_reason: StopReason,
    },
    TurnFailed {
        message: String,
    },
    Disconnected {
        message: String,
        stderr_tail: Option<String>,
    },
}

impl fmt::Debug for AcpEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connected { agent, caps } => f
                .debug_struct("Connected")
                .field("agent", agent)
                .field("caps", caps)
                .finish(),
            Self::SessionReady {
                session_id,
                config,
                replaying,
            } => f
                .debug_struct("SessionReady")
                .field("session_id", session_id)
                .field("config", config)
                .field("replaying", replaying)
                .finish(),
            Self::ReplayStarted { session_id } => f
                .debug_struct("ReplayStarted")
                .field("session_id", session_id)
                .finish(),
            Self::ReplayDone => f.write_str("ReplayDone"),
            Self::UserChunk { message_id, text } => f
                .debug_struct("UserChunk")
                .field("message_id", message_id)
                .field("text", text)
                .finish(),
            Self::Thought { message_id, text } => f
                .debug_struct("Thought")
                .field("message_id", message_id)
                .field("text", &format!("<redacted: {} bytes>", text.len()))
                .finish(),
            Self::Text { message_id, text } => f
                .debug_struct("Text")
                .field("message_id", message_id)
                .field("text", text)
                .finish(),
            Self::Tool(patch) => f.debug_tuple("Tool").field(patch).finish(),
            Self::Plan(items) => f.debug_tuple("Plan").field(items).finish(),
            Self::Config(options) => f.debug_tuple("Config").field(options).finish(),
            Self::ConfigError { config_id, message } => f
                .debug_struct("ConfigError")
                .field("config_id", config_id)
                .field("message", message)
                .finish(),
            Self::Subagents(items) => f.debug_tuple("Subagents").field(items).finish(),
            Self::Compaction(c) => f.debug_tuple("Compaction").field(c).finish(),
            Self::Usage(u) => f.debug_tuple("Usage").field(u).finish(),
            Self::PermissionRequest(a) => f.debug_tuple("PermissionRequest").field(a).finish(),
            Self::PromptAccepted => f.write_str("PromptAccepted"),
            Self::SteerAccepted { message_id } => f
                .debug_struct("SteerAccepted")
                .field("message_id", message_id)
                .finish(),
            Self::SteerPromptRequired { message_id, text } => f
                .debug_struct("SteerPromptRequired")
                .field("message_id", message_id)
                .field("text", text)
                .finish(),
            Self::SteerRejected { message_id, reason } => f
                .debug_struct("SteerRejected")
                .field("message_id", message_id)
                .field("reason", reason)
                .finish(),
            Self::Paused => f.write_str("Paused"),
            Self::Resumed => f.write_str("Resumed"),
            Self::Reconnecting {
                attempt,
                max_attempts,
                retry_in_ms,
                reason,
            } => f
                .debug_struct("Reconnecting")
                .field("attempt", attempt)
                .field("max_attempts", max_attempts)
                .field("retry_in_ms", retry_in_ms)
                .field("reason", reason)
                .finish(),
            Self::Reconnected => f.write_str("Reconnected"),
            Self::TurnEnded { stop_reason } => f
                .debug_struct("TurnEnded")
                .field("stop_reason", stop_reason)
                .finish(),
            Self::TurnFailed { message } => f
                .debug_struct("TurnFailed")
                .field("message", message)
                .finish(),
            Self::Disconnected {
                message,
                stderr_tail,
            } => f
                .debug_struct("Disconnected")
                .field("message", message)
                .field("stderr_tail", stderr_tail)
                .finish(),
        }
    }
}

/// Coalesces consecutive `Text` chunks (with matching optional `message_id`) and consecutive
/// `Thought` chunks while preserving the exact order of all other events.
pub fn coalesce_events(events: impl IntoIterator<Item = AcpEvent>) -> Vec<AcpEvent> {
    let mut out: Vec<AcpEvent> = Vec::new();
    for event in events {
        match (out.last_mut(), event) {
            (
                Some(AcpEvent::Text {
                    message_id: prev_id,
                    text: prev,
                }),
                AcpEvent::Text { message_id, text },
            ) if *prev_id == message_id => {
                prev.push_str(&text);
            }
            (
                Some(AcpEvent::Thought {
                    message_id: prev_id,
                    text: prev,
                }),
                AcpEvent::Thought { message_id, text },
            ) if *prev_id == message_id => {
                prev.push_str(&text);
            }
            (_, event) => out.push(event),
        }
    }
    out
}

/// Coalesces consecutive `Text` or `Thought` envelopes only when both `message_id` and all
/// owning identity fields match, preserving order and advancing `seq` to the latest merged frame.
pub fn coalesce_envelopes(envelopes: impl IntoIterator<Item = AcpEnvelope>) -> Vec<AcpEnvelope> {
    let mut out: Vec<AcpEnvelope> = Vec::new();
    for env in envelopes {
        let same_owner = out.last().is_some_and(|prev| {
            prev.meta.workspace_key == env.meta.workspace_key
                && prev.meta.local_session_key == env.meta.local_session_key
                && prev.meta.connection_gen == env.meta.connection_gen
                && prev.meta.remote_session_id == env.meta.remote_session_id
                && prev.meta.attempt_id == env.meta.attempt_id
                && prev.meta.origin == env.meta.origin
        });
        if same_owner
            && let Some(prev) = out.last_mut()
        {
            match (&mut prev.event, &env.event) {
                (
                    AcpEvent::Text {
                        message_id: prev_id,
                        text: prev_text,
                    },
                    AcpEvent::Text { message_id, text },
                ) if *prev_id == *message_id => {
                    prev_text.push_str(text);
                    prev.meta.seq = env.meta.seq;
                    continue;
                }
                (
                    AcpEvent::Thought {
                        message_id: prev_id,
                        text: prev_text,
                    },
                    AcpEvent::Thought { message_id, text },
                ) if *prev_id == *message_id => {
                    prev_text.push_str(text);
                    prev.meta.seq = env.meta.seq;
                    continue;
                }
                _ => {}
            }
        }
        out.push(env);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesce_preserves_order_of_10000_single_char_chunks() {
        let mut events = Vec::with_capacity(10_002);
        events.push(AcpEvent::Thought {
            message_id: None,
            text: "a".into(),
        });
        events.push(AcpEvent::Thought {
            message_id: None,
            text: "b".into(),
        });
        for i in 0..10_000 {
            let ch = char::from_u32(('a' as u32) + (i % 26)).unwrap();
            events.push(AcpEvent::Text {
                message_id: None,
                text: ch.to_string(),
            });
        }
        events.push(AcpEvent::TurnEnded {
            stop_reason: StopReason::EndTurn,
        });
        let merged = coalesce_events(events);
        assert_eq!(merged.len(), 3);
        assert!(matches!(&merged[0], AcpEvent::Thought { text, .. } if text == "ab"));
        if let AcpEvent::Text { text, .. } = &merged[1] {
            assert_eq!(text.len(), 10_000);
            assert!(text.starts_with("abcdefghijklmnopqrstuvwxyz"));
        } else {
            panic!("expected merged Text event");
        }
        assert!(matches!(
            &merged[2],
            AcpEvent::TurnEnded {
                stop_reason: StopReason::EndTurn
            }
        ));
    }

    #[test]
    fn thought_debug_redacts_payload() {
        let ev = AcpEvent::Thought {
            message_id: Some("m1".into()),
            text: "rt1.SECRET_PAYLOAD_SHOULD_NOT_APPEAR".into(),
        };
        let dbg = format!("{ev:?}");
        assert!(
            !dbg.contains("SECRET_PAYLOAD_SHOULD_NOT_APPEAR"),
            "AcpEvent::Thought Debug leaked payload: {dbg}"
        );
    }

    #[test]
    fn coalesce_envelopes_never_merges_across_owner_or_origin() {
        let make = |conn_gen: u64, seq: u64, attempt: Option<u64>, origin, text: &str| AcpEnvelope {
            meta: EventMeta {
                workspace_key: "ws".into(),
                local_session_key: "k1".into(),
                connection_gen: conn_gen,
                seq,
                remote_session_id: Some("s1".into()),
                attempt_id: attempt,
                request_id: Some(1),
                origin,
            },
            event: AcpEvent::Text {
                message_id: Some("m1".into()),
                text: text.into(),
            },
        };
        let merged = coalesce_envelopes([
            make(1, 1, Some(1), EventOrigin::Live, "a"),
            make(1, 2, Some(1), EventOrigin::Live, "b"),
            make(1, 3, Some(2), EventOrigin::Live, "c"),
            make(2, 1, Some(2), EventOrigin::Live, "d"),
            make(2, 2, Some(2), EventOrigin::HistoryReplay, "e"),
        ]);
        assert_eq!(merged.len(), 4);
        assert!(matches!(&merged[0].event, AcpEvent::Text { text, .. } if text == "ab"));
        assert_eq!(merged[0].meta.seq, 2);
        assert!(matches!(&merged[1].event, AcpEvent::Text { text, .. } if text == "c"));
        assert!(matches!(&merged[2].event, AcpEvent::Text { text, .. } if text == "d"));
        assert!(matches!(&merged[3].event, AcpEvent::Text { text, .. } if text == "e"));
    }
}
