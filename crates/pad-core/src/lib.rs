//! GPUI-free backend core for Prime Agent Desktop.
//!
//! Keeping engine process management, ACP framing, approvals, secrets, mentions,
//! subagent state, and kernel diagnostics outside the GPUI binary lets backend
//! tests run fast and headless on Windows CI without compiling the UI crate.

pub mod acp;
pub mod agent;
pub mod app_mcp;
pub mod approval;
pub mod checkpoints;
pub mod config;
pub mod context_info;
pub mod crash;
pub mod doctor;
pub mod draft_store;
pub mod export;
pub mod mention;
pub mod model_catalog;
pub mod project;
pub mod secret;
pub mod session_link;
pub mod session_merge;
pub mod settings_store;
pub mod stuck;
pub mod subagents;
pub mod viewport_store;
pub mod workspace;
