//! Typed ACP client, wire codecs, session merge, export helpers, and lossless coalescing.

pub mod client;
pub mod events;
pub mod wire;

pub use client::{ClientOptions, ReconnectPolicy, SessionHandle};
pub use events::{
    AcpEvent, AgentCaps, AgentInfo, StopReason, ToolContent, ToolLocation, ToolPatch,
    coalesce_events,
};
