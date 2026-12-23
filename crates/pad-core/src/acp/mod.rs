//! Typed ACP client, wire codecs, session merge, export helpers, and lossless coalescing.

pub mod client;
pub mod events;
pub mod run_state;
pub mod wire;

pub use client::{ClientOptions, ReconnectPolicy, SessionHandle};
pub use events::{
    AcpEnvelope, AcpEvent, AgentCaps, AgentInfo, EventMeta, EventOrigin, StopReason, ToolContent,
    ToolLocation, ToolPatch, coalesce_envelopes, coalesce_events,
};
pub use run_state::{
    EnvelopeVerdict, LiveActivity, RejectReason, RunClock, RunPhase, RunState, TerminalState,
};
pub use crate::session_merge::SessionListResult;
