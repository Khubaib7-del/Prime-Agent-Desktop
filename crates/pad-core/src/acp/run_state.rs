//! Single authoritative owner of run phase, elapsed time, cancellation, and terminal state
//! for one local conversation. Rejects stale, misrouted, duplicate, or out-of-order envelopes
//! before they can mutate transcript state, drafts, or side effects.

use std::collections::{HashMap, HashSet};

use super::events::{AcpEnvelope, AcpEvent, EventOrigin, StopReason, ToolLocation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveActivity {
    Working,
    Thinking,
    RunningTool,
    Writing,
    WaitingForApproval,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalState {
    Completed,
    Stopped,
    Failed(String),
    Disconnected(String),
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Other(String),
}

impl TerminalState {
    pub fn from_stop_reason(reason: &StopReason) -> Self {
        match reason {
            StopReason::EndTurn => Self::Completed,
            StopReason::Cancelled => Self::Stopped,
            StopReason::MaxTokens => Self::MaxTokens,
            StopReason::MaxTurnRequests => Self::MaxTurnRequests,
            StopReason::Refusal => Self::Refusal,
            StopReason::Other(s) => Self::Other(s.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunPhase {
    Idle,
    Connecting,
    ReplayingHistory,
    Running(LiveActivity),
    Stopping,
    Reconnecting { attempt: u32, max_attempts: u32 },
    Paused,
    Settled(TerminalState),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunClock {
    pub started_at_ms: u64,
    pub ended_at_ms: Option<u64>,
}

impl RunClock {
    pub fn new(started_at_ms: u64) -> Self {
        Self {
            started_at_ms,
            ended_at_ms: None,
        }
    }

    pub fn freeze(&mut self, ended_at_ms: u64) {
        if self.ended_at_ms.is_none() {
            self.ended_at_ms = Some(ended_at_ms.max(self.started_at_ms));
        }
    }

    pub fn elapsed_ms(&self, now_ms: u64) -> u64 {
        self.ended_at_ms
            .unwrap_or(now_ms)
            .saturating_sub(self.started_at_ms)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectReason {
    WorkspaceMismatch,
    LocalSessionMismatch,
    StaleGeneration,
    OutOfOrderSeq,
    StaleRemoteSession,
    StaleAttempt,
    DuplicateTerminal,
    UnexpectedReplay,
    LateToolUpdate,
    LateAck,
    UnsupportedPause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvelopeVerdict {
    Accept(EventOrigin),
    Reject(RejectReason),
}

/// Authoritative per-conversation run-state machine.
#[derive(Clone, Debug)]
pub struct RunState {
    pub workspace_key: String,
    pub local_session_key: String,
    pub connection_gen: u64,
    pub last_seq: u64,
    pub remote_session_id: Option<String>,
    pub active_attempt_id: Option<u64>,
    next_attempt_id: u64,
    settled_attempts: HashSet<u64>,
    pub replay_request_id: Option<u64>,
    pub phase: RunPhase,
    pub clock: Option<RunClock>,
    pub cancellation_requested: bool,
    pub pending_approval_count: usize,
    settled_tool_ids: HashMap<u64, HashSet<String>>,
    active_tool_ids: HashSet<String>,
    activity_hint: LiveActivity,
    inspected_locations: HashMap<u64, Vec<ToolLocation>>,
}

impl RunState {
    pub fn new(workspace_key: String, local_session_key: String) -> Self {
        Self {
            workspace_key,
            local_session_key,
            connection_gen: 0,
            last_seq: 0,
            remote_session_id: None,
            active_attempt_id: None,
            next_attempt_id: 1,
            settled_attempts: HashSet::new(),
            replay_request_id: None,
            phase: RunPhase::Idle,
            clock: None,
            cancellation_requested: false,
            pending_approval_count: 0,
            settled_tool_ids: HashMap::new(),
            active_tool_ids: HashSet::new(),
            activity_hint: LiveActivity::Working,
            inspected_locations: HashMap::new(),
        }
    }

    /// Resets per-handle transport sequence counters when spawning a new `SessionHandle`.
    pub fn reset_connection(&mut self) {
        self.connection_gen = 0;
        self.last_seq = 0;
        self.replay_request_id = None;
        if matches!(self.phase, RunPhase::ReplayingHistory) {
            self.phase = RunPhase::Idle;
        }
    }

    /// Starts a new attempt with a fresh monotonic ID and clock.
    pub fn begin_attempt(&mut self, now_ms: u64, connecting: bool) -> u64 {
        let id = self.next_attempt_id;
        self.next_attempt_id = self.next_attempt_id.saturating_add(1);
        self.active_attempt_id = Some(id);
        self.cancellation_requested = false;
        self.pending_approval_count = 0;
        self.active_tool_ids.clear();
        self.activity_hint = LiveActivity::Working;
        self.replay_request_id = None;
        self.clock = Some(RunClock::new(now_ms));
        self.phase = if connecting {
            RunPhase::Connecting
        } else {
            RunPhase::Running(LiveActivity::Working)
        };
        id
    }

    /// Requests cancellation of the active attempt without inventing completion.
    pub fn request_stop(&mut self) -> Option<u64> {
        let aid = self.active_attempt_id?;
        self.cancellation_requested = true;
        self.phase = RunPhase::Stopping;
        Some(aid)
    }

    /// Updates pending approval count for the active attempt.
    pub fn set_waiting_for_approval(&mut self, count: usize) {
        self.pending_approval_count = count;
        if self.active_attempt_id.is_none() || self.cancellation_requested {
            return;
        }
        if matches!(self.phase, RunPhase::Running(_)) {
            self.phase = if count > 0 {
                RunPhase::Running(LiveActivity::WaitingForApproval)
            } else {
                RunPhase::Running(self.activity_hint)
            };
        }
    }

    pub fn settle_local_disconnect(&mut self, message: String, now_ms: u64) {
        self.replay_request_id = None;
        self.pending_approval_count = 0;
        self.active_tool_ids.clear();
        self.cancellation_requested = false;
        if let Some(aid) = self.active_attempt_id.take() {
            self.settled_attempts.insert(aid);
            if let Some(clock) = self.clock.as_mut() {
                clock.freeze(now_ms);
            }
            self.phase = RunPhase::Settled(TerminalState::Disconnected(message));
        } else {
            self.phase = RunPhase::Idle;
        }
    }

    pub fn settle_local_cancelled(&mut self, now_ms: u64) {
        self.replay_request_id = None;
        self.pending_approval_count = 0;
        self.active_tool_ids.clear();
        self.cancellation_requested = false;
        if let Some(aid) = self.active_attempt_id.take() {
            self.settled_attempts.insert(aid);
            if let Some(clock) = self.clock.as_mut() {
                clock.freeze(now_ms);
            }
            self.phase = RunPhase::Settled(TerminalState::Stopped);
        } else {
            self.phase = RunPhase::Idle;
        }
    }

    pub fn is_busy(&self) -> bool {
        self.active_attempt_id.is_some()
            && matches!(
                self.phase,
                RunPhase::Connecting
                    | RunPhase::Running(_)
                    | RunPhase::Stopping
                    | RunPhase::Reconnecting { .. }
                    | RunPhase::Paused
            )
    }

    pub fn is_stopping(&self) -> bool {
        matches!(self.phase, RunPhase::Stopping)
    }

    pub fn is_connecting(&self) -> bool {
        matches!(self.phase, RunPhase::Connecting)
    }

    pub fn is_replaying(&self) -> bool {
        matches!(self.phase, RunPhase::ReplayingHistory)
    }

    pub fn is_paused(&self) -> bool {
        matches!(self.phase, RunPhase::Paused)
    }

    pub fn reconnecting_progress(&self) -> Option<(u32, u32)> {
        match self.phase {
            RunPhase::Reconnecting {
                attempt,
                max_attempts,
            } => Some((attempt, max_attempts)),
            _ => None,
        }
    }

    pub fn elapsed_ms(&self, now_ms: u64) -> Option<u64> {
        self.clock.as_ref().map(|c| c.elapsed_ms(now_ms))
    }

    pub fn inspected_locations_for(&self, attempt_id: u64) -> &[ToolLocation] {
        self.inspected_locations
            .get(&attempt_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn activity_label(&self) -> &'static str {
        match self.phase {
            RunPhase::Idle | RunPhase::Settled(_) => "",
            RunPhase::ReplayingHistory => "Loading history…",
            RunPhase::Stopping => "Stopping…",
            RunPhase::Reconnecting { .. } => "Reconnecting…",
            RunPhase::Connecting => "Connecting to Prime Agent…",
            RunPhase::Paused => "Paused",
            RunPhase::Running(LiveActivity::WaitingForApproval) => "Waiting for approval…",
            RunPhase::Running(LiveActivity::Thinking) => "Thinking…",
            RunPhase::Running(LiveActivity::RunningTool) => "Running…",
            RunPhase::Running(LiveActivity::Writing) => "Writing…",
            RunPhase::Running(LiveActivity::Working) => "Working…",
        }
    }

    pub fn ingest(&mut self, env: &AcpEnvelope, now_ms: u64) -> EnvelopeVerdict {
        // 1. Workspace and local conversation ownership.
        if env.meta.workspace_key != self.workspace_key {
            return EnvelopeVerdict::Reject(RejectReason::WorkspaceMismatch);
        }
        if env.meta.local_session_key != self.local_session_key {
            return EnvelopeVerdict::Reject(RejectReason::LocalSessionMismatch);
        }

        // 2. Engine connection generation ownership.
        if env.meta.connection_gen < self.connection_gen {
            return EnvelopeVerdict::Reject(RejectReason::StaleGeneration);
        }
        if env.meta.connection_gen > self.connection_gen {
            self.connection_gen = env.meta.connection_gen;
            self.last_seq = 0;
            if matches!(self.phase, RunPhase::ReplayingHistory) {
                self.replay_request_id = None;
                self.phase = RunPhase::Idle;
            }
        }

        // 3. Monotonic per-connection sequence check.
        if env.meta.seq > 0 {
            if env.meta.seq <= self.last_seq {
                return EnvelopeVerdict::Reject(RejectReason::OutOfOrderSeq);
            }
            self.last_seq = env.meta.seq;
        }

        // 4. Route strictly by declared origin.
        match env.meta.origin {
            EventOrigin::HistoryReplay => self.ingest_replay(env),
            EventOrigin::Reconnect => self.ingest_reconnect(env),
            EventOrigin::Live => self.ingest_live(env, now_ms),
        }
    }

    fn ingest_replay(&mut self, env: &AcpEnvelope) -> EnvelopeVerdict {
        match &env.event {
            AcpEvent::ReplayStarted { session_id } => {
                if self.active_attempt_id.is_some() {
                    return EnvelopeVerdict::Reject(RejectReason::UnexpectedReplay);
                }
                self.replay_request_id = env.meta.request_id;
                self.remote_session_id = Some(session_id.clone());
                self.phase = RunPhase::ReplayingHistory;
                EnvelopeVerdict::Accept(EventOrigin::HistoryReplay)
            }
            AcpEvent::ReplayDone => {
                if self.phase != RunPhase::ReplayingHistory
                    || self.replay_request_id != env.meta.request_id
                {
                    return EnvelopeVerdict::Reject(RejectReason::UnexpectedReplay);
                }
                if let (Some(expected), Some(got)) = (
                    self.remote_session_id.as_deref(),
                    env.meta.remote_session_id.as_deref(),
                ) && expected != got
                {
                    return EnvelopeVerdict::Reject(RejectReason::StaleRemoteSession);
                }
                self.replay_request_id = None;
                self.phase = RunPhase::Idle;
                EnvelopeVerdict::Accept(EventOrigin::HistoryReplay)
            }
            // Replay can never emit live turn control or permission side effects.
            AcpEvent::PromptAccepted
            | AcpEvent::PermissionRequest(_)
            | AcpEvent::SteerAccepted { .. }
            | AcpEvent::SteerPromptRequired { .. }
            | AcpEvent::SteerRejected { .. }
            | AcpEvent::TurnEnded { .. }
            | AcpEvent::TurnFailed { .. }
            | AcpEvent::Paused
            | AcpEvent::Resumed => EnvelopeVerdict::Reject(RejectReason::UnexpectedReplay),
            AcpEvent::SessionReady { session_id, .. } => {
                if self.phase != RunPhase::ReplayingHistory
                    || self.replay_request_id != env.meta.request_id
                {
                    return EnvelopeVerdict::Reject(RejectReason::UnexpectedReplay);
                }
                self.remote_session_id = Some(session_id.clone());
                EnvelopeVerdict::Accept(EventOrigin::HistoryReplay)
            }
            _ => {
                if self.phase != RunPhase::ReplayingHistory
                    || self.replay_request_id != env.meta.request_id
                {
                    return EnvelopeVerdict::Reject(RejectReason::UnexpectedReplay);
                }
                if let (Some(expected), Some(got)) = (
                    self.remote_session_id.as_deref(),
                    env.meta.remote_session_id.as_deref(),
                ) && expected != got
                {
                    return EnvelopeVerdict::Reject(RejectReason::StaleRemoteSession);
                }
                EnvelopeVerdict::Accept(EventOrigin::HistoryReplay)
            }
        }
    }

    fn ingest_reconnect(&mut self, env: &AcpEnvelope) -> EnvelopeVerdict {
        match &env.event {
            AcpEvent::Reconnecting {
                attempt,
                max_attempts,
                ..
            } => {
                self.phase = RunPhase::Reconnecting {
                    attempt: *attempt,
                    max_attempts: *max_attempts,
                };
                EnvelopeVerdict::Accept(EventOrigin::Reconnect)
            }
            AcpEvent::Reconnected => {
                if let Some(sid) = &env.meta.remote_session_id {
                    self.remote_session_id = Some(sid.clone());
                }
                self.phase = if self.active_attempt_id.is_some() {
                    if self.cancellation_requested {
                        RunPhase::Stopping
                    } else if self.pending_approval_count > 0 {
                        RunPhase::Running(LiveActivity::WaitingForApproval)
                    } else {
                        RunPhase::Running(self.activity_hint)
                    }
                } else {
                    RunPhase::Idle
                };
                EnvelopeVerdict::Accept(EventOrigin::Reconnect)
            }
            AcpEvent::SessionReady { session_id, .. } => {
                self.remote_session_id = Some(session_id.clone());
                EnvelopeVerdict::Accept(EventOrigin::Reconnect)
            }
            AcpEvent::Config(_)
            | AcpEvent::ConfigError { .. }
            | AcpEvent::Subagents(_)
            | AcpEvent::Compaction(_) => EnvelopeVerdict::Accept(EventOrigin::Reconnect),
            AcpEvent::PromptAccepted => EnvelopeVerdict::Reject(RejectReason::LateAck),
            _ => EnvelopeVerdict::Reject(RejectReason::UnexpectedReplay),
        }
    }

    fn ingest_live(&mut self, env: &AcpEnvelope, now_ms: u64) -> EnvelopeVerdict {
        // Check remote session ID consistency for non-SessionReady events.
        if !matches!(env.event, AcpEvent::SessionReady { .. } | AcpEvent::Connected { .. })
            && let (Some(expected), Some(got)) = (
                self.remote_session_id.as_deref(),
                env.meta.remote_session_id.as_deref(),
            )
            && expected != got
        {
            return EnvelopeVerdict::Reject(RejectReason::StaleRemoteSession);
        }

        match &env.event {
            AcpEvent::Connected { .. }
            | AcpEvent::Config(_)
            | AcpEvent::ConfigError { .. }
            | AcpEvent::Plan(_)
            | AcpEvent::Subagents(_)
            | AcpEvent::Compaction(_)
            | AcpEvent::SteerAccepted { .. }
            | AcpEvent::SteerPromptRequired { .. }
            | AcpEvent::SteerRejected { .. } => EnvelopeVerdict::Accept(EventOrigin::Live),

            AcpEvent::SessionReady { session_id, .. } => {
                self.remote_session_id = Some(session_id.clone());
                if self.active_attempt_id.is_some() {
                    if !self.cancellation_requested {
                        self.phase = RunPhase::Running(self.activity_hint);
                    }
                } else if !matches!(self.phase, RunPhase::ReplayingHistory) {
                    self.phase = RunPhase::Idle;
                }
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }

            AcpEvent::ReplayStarted { .. } | AcpEvent::ReplayDone => {
                EnvelopeVerdict::Reject(RejectReason::UnexpectedReplay)
            }

            AcpEvent::Disconnected { message, .. } => {
                self.settle_local_disconnect(message.clone(), now_ms);
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }

            AcpEvent::Reconnecting {
                attempt,
                max_attempts,
                ..
            } => {
                self.phase = RunPhase::Reconnecting {
                    attempt: *attempt,
                    max_attempts: *max_attempts,
                };
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }
            AcpEvent::Reconnected => self.ingest_reconnect(env),

            AcpEvent::Paused => {
                if self.active_attempt_id.is_none() {
                    return EnvelopeVerdict::Reject(RejectReason::UnsupportedPause);
                }
                self.phase = RunPhase::Paused;
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }
            AcpEvent::Resumed => {
                if self.active_attempt_id.is_none() {
                    return EnvelopeVerdict::Reject(RejectReason::UnsupportedPause);
                }
                if !self.cancellation_requested {
                    self.phase = RunPhase::Running(self.activity_hint);
                }
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }

            // Turn-scoped events require an active attempt matching `env.meta.attempt_id`.
            AcpEvent::PromptAccepted => {
                let Some(aid) = self.validate_attempt(env.meta.attempt_id, RejectReason::LateAck)
                else {
                    return EnvelopeVerdict::Reject(RejectReason::LateAck);
                };
                let _ = aid;
                if !self.cancellation_requested && !self.is_paused() {
                    self.phase = RunPhase::Running(self.activity_hint);
                }
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }

            AcpEvent::Thought { .. } => {
                if self
                    .validate_attempt(env.meta.attempt_id, RejectReason::StaleAttempt)
                    .is_none()
                {
                    return EnvelopeVerdict::Reject(RejectReason::StaleAttempt);
                }
                self.activity_hint = LiveActivity::Thinking;
                if !self.cancellation_requested
                    && !self.is_paused()
                    && self.pending_approval_count == 0
                {
                    self.phase = RunPhase::Running(LiveActivity::Thinking);
                }
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }

            AcpEvent::Text { .. } => {
                if self
                    .validate_attempt(env.meta.attempt_id, RejectReason::StaleAttempt)
                    .is_none()
                {
                    return EnvelopeVerdict::Reject(RejectReason::StaleAttempt);
                }
                self.activity_hint = LiveActivity::Writing;
                if !self.cancellation_requested
                    && !self.is_paused()
                    && self.pending_approval_count == 0
                {
                    self.phase = RunPhase::Running(LiveActivity::Writing);
                }
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }

            AcpEvent::Tool(patch) => {
                let Some(aid) =
                    self.validate_attempt(env.meta.attempt_id, RejectReason::LateToolUpdate)
                else {
                    return EnvelopeVerdict::Reject(RejectReason::LateToolUpdate);
                };
                let settled = self.settled_tool_ids.entry(aid).or_default();
                if settled.contains(&patch.id) {
                    return EnvelopeVerdict::Reject(RejectReason::LateToolUpdate);
                }
                if patch.is_terminal_status() {
                    settled.insert(patch.id.clone());
                    self.active_tool_ids.remove(&patch.id);
                } else {
                    self.active_tool_ids.insert(patch.id.clone());
                }
                if !patch.locations.is_empty() {
                    let locs = self.inspected_locations.entry(aid).or_default();
                    for loc in &patch.locations {
                        if !locs.contains(loc) {
                            locs.push(loc.clone());
                        }
                    }
                }
                self.activity_hint = if self.active_tool_ids.is_empty() {
                    LiveActivity::Working
                } else {
                    LiveActivity::RunningTool
                };
                if !self.cancellation_requested
                    && !self.is_paused()
                    && self.pending_approval_count == 0
                {
                    self.phase = RunPhase::Running(self.activity_hint);
                }
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }

            AcpEvent::PermissionRequest(_) => {
                if self
                    .validate_attempt(env.meta.attempt_id, RejectReason::StaleAttempt)
                    .is_none()
                {
                    return EnvelopeVerdict::Reject(RejectReason::StaleAttempt);
                }
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }

            AcpEvent::Usage(_) => {
                if let Some(got) = env.meta.attempt_id
                    && self.active_attempt_id != Some(got)
                {
                    return EnvelopeVerdict::Reject(RejectReason::StaleAttempt);
                }
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }

            AcpEvent::TurnEnded { stop_reason } => {
                let Some(aid) =
                    self.validate_attempt(env.meta.attempt_id, RejectReason::DuplicateTerminal)
                else {
                    return EnvelopeVerdict::Reject(RejectReason::DuplicateTerminal);
                };
                self.settled_attempts.insert(aid);
                self.active_attempt_id = None;
                self.cancellation_requested = false;
                self.pending_approval_count = 0;
                self.active_tool_ids.clear();
                if let Some(clock) = self.clock.as_mut() {
                    clock.freeze(now_ms);
                }
                self.phase = RunPhase::Settled(TerminalState::from_stop_reason(stop_reason));
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }

            AcpEvent::TurnFailed { message } => {
                let Some(aid) =
                    self.validate_attempt(env.meta.attempt_id, RejectReason::DuplicateTerminal)
                else {
                    return EnvelopeVerdict::Reject(RejectReason::DuplicateTerminal);
                };
                self.settled_attempts.insert(aid);
                self.active_attempt_id = None;
                self.cancellation_requested = false;
                self.pending_approval_count = 0;
                self.active_tool_ids.clear();
                if let Some(clock) = self.clock.as_mut() {
                    clock.freeze(now_ms);
                }
                self.phase = RunPhase::Settled(TerminalState::Failed(message.clone()));
                EnvelopeVerdict::Accept(EventOrigin::Live)
            }

            AcpEvent::UserChunk { .. } => EnvelopeVerdict::Reject(RejectReason::UnexpectedReplay),
        }
    }

    fn validate_attempt(&self, env_attempt: Option<u64>, _fallback: RejectReason) -> Option<u64> {
        let active = self.active_attempt_id?;
        match env_attempt {
            Some(got) if got == active && !self.settled_attempts.contains(&got) => Some(active),
            Some(_) => None,
            // Reject untagged turn events whenever an attempt is active so stale frames
            // cannot bypass attempt ownership.
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::{EventMeta, ToolPatch};

    fn env(
        ws: &str,
        key: &str,
        conn_gen: u64,
        seq: u64,
        sid: Option<&str>,
        attempt: Option<u64>,
        req: Option<u64>,
        origin: EventOrigin,
        event: AcpEvent,
    ) -> AcpEnvelope {
        AcpEnvelope {
            meta: EventMeta {
                workspace_key: ws.into(),
                local_session_key: key.into(),
                connection_gen: conn_gen,
                seq,
                remote_session_id: sid.map(str::to_owned),
                attempt_id: attempt,
                request_id: req,
                origin,
            },
            event,
        }
    }

    #[test]
    fn switching_a_b_a_isolates_delayed_events() {
        let mut a = RunState::new("ws-a".into(), "conv-a".into());
        let mut b = RunState::new("ws-b".into(), "conv-b".into());
        let a_attempt = a.begin_attempt(100, false);
        let b_attempt = b.begin_attempt(200, false);

        assert_eq!(
            a.ingest(
                &env(
                    "ws-a",
                    "conv-a",
                    1,
                    1,
                    Some("sid-a"),
                    Some(a_attempt),
                    Some(10),
                    EventOrigin::Live,
                    AcpEvent::SessionReady {
                        session_id: "sid-a".into(),
                        config: vec![],
                        replaying: false
                    }
                ),
                110
            ),
            EnvelopeVerdict::Accept(EventOrigin::Live)
        );
        let delayed_from_a = env(
            "ws-a",
            "conv-a",
            1,
            2,
            Some("sid-a"),
            Some(a_attempt),
            Some(10),
            EventOrigin::Live,
            AcpEvent::Tool(ToolPatch {
                id: "t-a".into(),
                status: Some("completed".into()),
                ..ToolPatch::default()
            }),
        );
        assert_eq!(
            b.ingest(&delayed_from_a, 250),
            EnvelopeVerdict::Reject(RejectReason::WorkspaceMismatch)
        );
        assert!(b.is_busy());
        assert_eq!(b.active_attempt_id, Some(b_attempt));

        // Returning to A accepts its valid background tool update.
        assert_eq!(
            a.ingest(&delayed_from_a, 300),
            EnvelopeVerdict::Accept(EventOrigin::Live)
        );
    }

    #[test]
    fn same_remote_session_id_on_reconnect_rejects_stale_generation() {
        let mut s = RunState::new("ws".into(), "k".into());
        let aid = s.begin_attempt(100, false);
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    1,
                    Some("same-sid"),
                    Some(aid),
                    Some(1),
                    EventOrigin::Live,
                    AcpEvent::SessionReady {
                        session_id: "same-sid".into(),
                        config: vec![],
                        replaying: false
                    }
                ),
                110
            ),
            EnvelopeVerdict::Accept(EventOrigin::Live)
        );
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    2,
                    1,
                    Some("same-sid"),
                    Some(aid),
                    Some(1),
                    EventOrigin::Reconnect,
                    AcpEvent::Reconnected
                ),
                200
            ),
            EnvelopeVerdict::Accept(EventOrigin::Reconnect)
        );
        // Late frame from generation 1 with identical remote_session_id must be rejected.
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    2,
                    Some("same-sid"),
                    Some(aid),
                    Some(1),
                    EventOrigin::Live,
                    AcpEvent::Text {
                        message_id: None,
                        text: "stale".into()
                    }
                ),
                210
            ),
            EnvelopeVerdict::Reject(RejectReason::StaleGeneration)
        );
        // Duplicate PromptAccepted on reconnect must be rejected.
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    2,
                    2,
                    Some("same-sid"),
                    Some(aid),
                    Some(1),
                    EventOrigin::Reconnect,
                    AcpEvent::PromptAccepted
                ),
                220
            ),
            EnvelopeVerdict::Reject(RejectReason::LateAck)
        );
    }

    #[test]
    fn delayed_replay_done_and_interrupted_replay_are_rejected() {
        let mut s = RunState::new("ws".into(), "k".into());
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    1,
                    Some("sid-1"),
                    None,
                    Some(5),
                    EventOrigin::HistoryReplay,
                    AcpEvent::ReplayStarted {
                        session_id: "sid-1".into()
                    }
                ),
                100
            ),
            EnvelopeVerdict::Accept(EventOrigin::HistoryReplay)
        );
        assert!(s.is_replaying());
        // Replay cannot emit PromptAccepted or TurnEnded.
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    2,
                    Some("sid-1"),
                    None,
                    Some(5),
                    EventOrigin::HistoryReplay,
                    AcpEvent::PromptAccepted
                ),
                110
            ),
            EnvelopeVerdict::Reject(RejectReason::UnexpectedReplay)
        );
        // Mismatched ReplayDone request_id is rejected.
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    3,
                    Some("sid-1"),
                    None,
                    Some(999),
                    EventOrigin::HistoryReplay,
                    AcpEvent::ReplayDone
                ),
                120
            ),
            EnvelopeVerdict::Reject(RejectReason::UnexpectedReplay)
        );
        assert!(s.is_replaying());
        // Matching ReplayDone finishes cleanly.
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    4,
                    Some("sid-1"),
                    None,
                    Some(5),
                    EventOrigin::HistoryReplay,
                    AcpEvent::ReplayDone
                ),
                130
            ),
            EnvelopeVerdict::Accept(EventOrigin::HistoryReplay)
        );
        assert_eq!(s.phase, RunPhase::Idle);
        // Late duplicate ReplayDone rejected.
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    5,
                    Some("sid-1"),
                    None,
                    Some(5),
                    EventOrigin::HistoryReplay,
                    AcpEvent::ReplayDone
                ),
                140
            ),
            EnvelopeVerdict::Reject(RejectReason::UnexpectedReplay)
        );
    }

    #[test]
    fn cancellation_retry_duplicate_completion_and_single_clock() {
        let mut s = RunState::new("ws".into(), "k".into());
        let a1 = s.begin_attempt(1_000, false);
        assert_eq!(s.request_stop(), Some(a1));
        assert!(s.is_stopping());
        assert_eq!(s.activity_label(), "Stopping…");

        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    1,
                    Some("s1"),
                    Some(a1),
                    Some(1),
                    EventOrigin::Live,
                    AcpEvent::TurnEnded {
                        stop_reason: StopReason::Cancelled
                    }
                ),
                3_500
            ),
            EnvelopeVerdict::Accept(EventOrigin::Live)
        );
        assert_eq!(s.phase, RunPhase::Settled(TerminalState::Stopped));
        assert_eq!(s.elapsed_ms(9_999), Some(2_500), "settled clock stays frozen");

        // Duplicate completion rejected.
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    2,
                    Some("s1"),
                    Some(a1),
                    Some(1),
                    EventOrigin::Live,
                    AcpEvent::TurnEnded {
                        stop_reason: StopReason::EndTurn
                    }
                ),
                4_000
            ),
            EnvelopeVerdict::Reject(RejectReason::DuplicateTerminal)
        );

        // Start retry attempt a2 with fresh clock.
        let a2 = s.begin_attempt(5_000, false);
        assert_ne!(a1, a2);
        assert_eq!(s.elapsed_ms(6_200), Some(1_200));

        // Late tool/text/ack from cancelled attempt a1 cannot touch a2.
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    3,
                    Some("s1"),
                    Some(a1),
                    Some(1),
                    EventOrigin::Live,
                    AcpEvent::Tool(ToolPatch {
                        id: "late-t1".into(),
                        status: Some("in_progress".into()),
                        ..ToolPatch::default()
                    })
                ),
                6_300
            ),
            EnvelopeVerdict::Reject(RejectReason::LateToolUpdate)
        );
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    4,
                    Some("s1"),
                    Some(a1),
                    Some(1),
                    EventOrigin::Live,
                    AcpEvent::PromptAccepted
                ),
                6_310
            ),
            EnvelopeVerdict::Reject(RejectReason::LateAck)
        );

        // Synthetic tool + inspection location strictly bound to a2.
        let mut tool = ToolPatch {
            id: "t-a2".into(),
            status: Some("in_progress".into()),
            locations: vec![ToolLocation {
                path: "src/main.rs".into(),
                line: Some(42),
            }],
            ..ToolPatch::default()
        };
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    5,
                    Some("s1"),
                    Some(a2),
                    Some(2),
                    EventOrigin::Live,
                    AcpEvent::Tool(tool.clone())
                ),
                6_400
            ),
            EnvelopeVerdict::Accept(EventOrigin::Live)
        );
        assert_eq!(s.activity_label(), "Running…");
        assert_eq!(s.inspected_locations_for(a2).len(), 1);
        assert!(s.inspected_locations_for(a1).is_empty());

        // Settle tool, then reject late regression.
        tool.status = Some("completed".into());
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    6,
                    Some("s1"),
                    Some(a2),
                    Some(2),
                    EventOrigin::Live,
                    AcpEvent::Tool(tool.clone())
                ),
                6_500
            ),
            EnvelopeVerdict::Accept(EventOrigin::Live)
        );
        tool.status = Some("in_progress".into());
        assert_eq!(
            s.ingest(
                &env(
                    "ws",
                    "k",
                    1,
                    7,
                    Some("s1"),
                    Some(a2),
                    Some(2),
                    EventOrigin::Live,
                    AcpEvent::Tool(tool)
                ),
                6_600
            ),
            EnvelopeVerdict::Reject(RejectReason::LateToolUpdate)
        );
    }
}
