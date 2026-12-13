//! First-party loopback Streamable HTTP MCP server (`pad-core::app_mcp`,
//! `docs/backend-spec.md` §3.16) exposing governed structured tools to Prime Agent over ACP
//! (`session/new` & `session/load` `mcpServers`) while preserving `Zone 0` KV-cache prefix stability.

pub mod policy;
pub mod server;
pub mod tools;

pub use policy::{ModeEnvelope, PermissionMode, resolve_jailed_path, spill_if_large, truncate_middle};
pub use server::{AppMcpConfig, AppMcpServer, WorkspaceSnapshot};
pub use tools::{
    AppMcpEvent, PlanState, PlanStep, PlanStepStatus, ToolDef, canonical_tools_list,
};
