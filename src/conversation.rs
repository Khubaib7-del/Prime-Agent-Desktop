//! A session's transcript, built only from ACP events (`crate::acp::AcpEvent`). Nothing here
//! invents activity: a step exists because a frame said so, and the live state ends with the
//! prompt response.

use crate::{
    acp::{AcpEvent, StopReason, ToolContent, ToolPatch},
    checkpoints::FileChange,
    clock,
    stream::StreamDoc,
    subagents::{self, LiveTool, Roster},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Default)]
pub struct Conversation {
    pub turns: Vec<Turn>,
    pub busy: bool,
    pub stopping: bool,
    pub connecting: bool,
    /// Non-blocking mid-turn/idle connection recovery attempt `(attempt, max_attempts)`.
    pub reconnecting: Option<(u32, u32)>,
    /// The session's subagents, reduced from `session_info_update` frames (src/subagents.rs).
    pub roster: Roster,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnChangesRecord {
    pub before: String,
    pub after: String,
    #[serde(default)]
    pub files: Vec<FileChange>,
    #[serde(default)]
    pub skipped: Vec<String>,
    #[serde(default)]
    pub undone: bool,
    #[serde(default)]
    pub before_undo: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Turn {
    pub prompt: String,
    #[serde(default)]
    pub attachments: Vec<String>,
    /// Optional WhatsApp-style quoted message reference attached when sending.
    #[serde(default)]
    pub reply_to: Option<crate::export::QuotedReply>,
    /// True once the user edited and re-ran this turn's prompt.
    #[serde(default)]
    pub edited: bool,
    /// Steps preserved from before the latest prompt edit (rendered above the `Prompt edited` divider).
    #[serde(default)]
    pub prior_steps: Vec<Step>,
    /// Shadow-Git per-turn checkpoint diff and undo state (PR #23).
    #[serde(default)]
    pub changes: Option<TurnChangesRecord>,
    pub steps: Vec<Step>,
    pub outcome: Option<String>,
    /// Wall time from submit to the prompt response, once it arrived.
    #[serde(default)]
    pub worked_ms: Option<u64>,
    /// When the turn was submitted on this run's clock (not stored).
    #[serde(skip)]
    pub started_at: Option<u64>,
}

#[derive(Serialize, Deserialize)]
pub enum Step {
    Text(Answer),
    Tool(Tool),
    Thought(Thought),
}

/// Answer text with its markdown parsed incrementally as chunks arrive. Stored as a plain string
/// (history files keep `{"Text":"..."}`).
#[derive(Default)]
pub struct Answer {
    pub text: String,
    pub doc: StreamDoc,
}

impl Answer {
    pub fn new(text: String) -> Self {
        let doc = StreamDoc::new(&text);
        Self { text, doc }
    }

    pub fn push_str(&mut self, chunk: &str) {
        self.text.push_str(chunk);
        self.doc.update(&self.text);
    }
}

impl Serialize for Answer {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text)
    }
}

impl<'de> Deserialize<'de> for Answer {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Answer::new)
    }
}

#[derive(Serialize, Deserialize)]
pub struct Tool {
    pub id: String,
    pub title: String,
    pub status: String,
    pub output: String,
    /// Standard error captured from `rawOutput.stderr` when provided.
    #[serde(default)]
    pub stderr: String,
    /// Process exit code captured from `rawOutput` when provided.
    #[serde(default)]
    pub exit_code: Option<i32>,
    pub expanded: bool,
    /// ACP tool kind (`read`, `edit`, `execute`, `search`, `fetch`, …).
    #[serde(default)]
    pub kind: String,
    /// The command, path or query the call's `rawInput` names.
    #[serde(default)]
    pub target: Option<String>,
    /// Full command / script captured from `rawInput` (`command`, `cmd`, `argv`, `script`, `code`).
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub locations: Vec<String>,
    /// Python-cell diff count reported via `_meta["ai.primeintellect.prime-agent"].diffCount`.
    #[serde(default)]
    pub diff_count: Option<u64>,
    /// Real structured diffs emitted via ACP `ToolContent::Diff` (not serialised in compact summary).
    #[serde(skip)]
    pub diffs: Vec<(String, Option<String>, String)>,
    /// A Python cell's whole `rawInput.code` (not stored): the Subagents pane reads the
    /// `rlm.spawn(…)` calls in it.
    #[serde(skip)]
    pub code: Option<String>,
    #[serde(skip)]
    pub started_at: Option<u64>,
    #[serde(skip)]
    pub ended_at: Option<u64>,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Thought {
    pub text: String,
    #[serde(default)]
    pub expanded: bool,
    #[serde(default)]
    pub seconds: Option<u64>,
    #[serde(skip)]
    pub started_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThoughtDisplay {
    Empty,
    EncryptedOnly,
    Readable(String),
}

/// Separates readable Markdown reasoning from encrypted `#1.0.<base64>` reasoning blocks.
pub fn classify_thought(text: &str) -> ThoughtDisplay {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return ThoughtDisplay::Empty;
    }
    if !trimmed.contains("#1.0.") {
        return ThoughtDisplay::Readable(trimmed.to_owned());
    }
    let mut stripped = String::with_capacity(trimmed.len());
    let mut rest = trimmed;
    let mut saw_encrypted = false;
    while let Some(idx) = rest.find("#1.0.") {
        stripped.push_str(&rest[..idx]);
        let after = &rest[idx + "#1.0.".len()..];
        let b64_len = after
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_'))
            .count();
        if b64_len >= 12 {
            saw_encrypted = true;
            rest = &after[b64_len..];
        } else {
            stripped.push_str("#1.0.");
            rest = after;
        }
    }
    stripped.push_str(rest);
    let mut cleaned = String::new();
    let mut blank_run = 0usize;
    for line in stripped.lines() {
        if line.trim().is_empty() {
            if !cleaned.is_empty() {
                blank_run += 1;
            }
        } else {
            if !cleaned.is_empty() {
                cleaned.push_str(if blank_run > 0 { "\n\n" } else { "\n" });
            }
            blank_run = 0;
            cleaned.push_str(line.trim_end());
        }
    }
    if cleaned.is_empty() {
        if saw_encrypted {
            ThoughtDisplay::EncryptedOnly
        } else {
            ThoughtDisplay::Empty
        }
    } else {
        ThoughtDisplay::Readable(cleaned)
    }
}

/// Single-line label summarising a tool invocation's path, command, target, or title.
pub fn tool_row_label(tool: &Tool) -> String {
    let raw = tool
        .locations
        .first()
        .or(tool.target.as_ref())
        .or(tool.command.as_ref())
        .unwrap_or(&tool.title);
    let first_line = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_else(|| tool.title.trim());
    let single = if first_line.is_empty() {
        tool.title.trim()
    } else {
        first_line
    };
    const MAX_CHARS: usize = 84;
    if single.chars().count() <= MAX_CHARS {
        single.to_owned()
    } else {
        let head: String = single.chars().take(MAX_CHARS - 1).collect();
        format!("{head}…")
    }
}

impl Tool {
    pub fn live(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "in_progress")
    }

    pub fn failed(&self) -> bool {
        matches!(self.status.as_str(), "failed" | "error")
    }
}

/// Concise single-line summary of a failed tool's output for the inline error pill; the full
/// output stays intact in `Tool::output` and shows when the row is expanded.
pub fn tool_error_summary(output: &str) -> Option<String> {
    let mut lines = output
        .lines()
        .map(|l| l.trim().replace(r"\\?\", ""))
        .filter(|l| !l.is_empty());
    let first = lines.next()?;
    let cause = lines.find(|l| {
        let lower = l.to_ascii_lowercase();
        lower.starts_with("cause:") || lower.starts_with("error:")
    });
    let combined = match cause {
        Some(c) if !first.contains(&c) => format!("{c} · {first}"),
        _ => first,
    };
    let max = 240;
    if combined.chars().count() <= max {
        Some(combined)
    } else {
        let head: String = combined.chars().take(max.saturating_sub(1)).collect();
        Some(format!("{head}…"))
    }
}

impl Conversation {
    pub fn submit(&mut self, prompt: String, attachments: Vec<String>, connecting: bool) {
        self.turns.push(Turn {
            prompt,
            attachments,
            reply_to: None,
            edited: false,
            prior_steps: Vec::new(),
            changes: None,
            steps: Vec::new(),
            outcome: None,
            worked_ms: None,
            started_at: Some(clock::now_ms()),
        });
        self.busy = true;
        self.stopping = false;
        self.connecting = connecting;
        self.reconnecting = None;
    }

    /// Re-runs turn `turn_index` with `new_prompt`, preserving its previous partial/completed
    /// steps in `prior_steps`, marking `edited = true`, and dropping any subsequent turns so the
    /// transcript stays coherent. Returns `false` if busy or `turn_index` is out of bounds.
    pub fn begin_edit_turn(
        &mut self,
        turn_index: usize,
        new_prompt: String,
        connecting: bool,
    ) -> bool {
        if self.busy || turn_index >= self.turns.len() {
            return false;
        }
        self.turns.truncate(turn_index + 1);
        let turn = &mut self.turns[turn_index];
        let old_steps = std::mem::take(&mut turn.steps);
        if turn.prior_steps.is_empty() {
            turn.prior_steps = old_steps;
        } else {
            turn.prior_steps.extend(old_steps);
        }
        turn.prompt = new_prompt;
        turn.edited = true;
        turn.changes = None;
        turn.outcome = None;
        turn.worked_ms = None;
        turn.started_at = Some(clock::now_ms());
        self.busy = true;
        self.stopping = false;
        self.connecting = connecting;
        self.reconnecting = None;
        true
    }

    /// The step the live row describes, from the last event that arrived.
    pub fn activity(&self) -> &'static str {
        if !self.busy {
            return "";
        }
        if self.stopping {
            return "Stopping…";
        }
        if self.reconnecting.is_some() {
            return "Reconnecting…";
        }
        if self.connecting {
            return "Connecting to Prime Agent…";
        }
        match self.turns.last().and_then(|turn| turn.steps.last()) {
            Some(Step::Thought(_)) => "Thinking…",
            Some(Step::Tool(tool)) if tool.live() => "Running…",
            Some(Step::Text(_)) => "Writing…",
            _ => "Working…",
        }
    }

    /// Feeds subagent frames to the roster, with the parent's tool calls in flight right now
    /// (only while a prompt runs) so a new child can be tied to the cell that spawned it.
    fn apply_subagents(&mut self, inputs: Vec<subagents::Input>) {
        let turn = self.turns.len().saturating_sub(1);
        let live: Vec<LiveTool<'_>> = match self.turns.last().filter(|_| self.busy) {
            Some(last) => last
                .steps
                .iter()
                .filter_map(|step| match step {
                    Step::Tool(tool) if tool.live() => Some(LiveTool {
                        turn,
                        id: &tool.id,
                        title: &tool.title,
                        code: tool.code.as_deref(),
                    }),
                    _ => None,
                })
                .collect(),
            None => Vec::new(),
        };
        let cx = subagents::Context {
            now_ms: clock::now_ms(),
            prompting: self.busy,
            live_tools: &live,
        };
        for input in inputs {
            self.roster.apply(input, cx);
        }
    }

    /// The transcript position (turn, step) of a tool call.
    pub fn find_tool(&self, turn: usize, id: &str) -> Option<usize> {
        self.turns
            .get(turn)?
            .steps
            .iter()
            .position(|step| matches!(step, Step::Tool(tool) if tool.id == id))
    }

    pub fn apply(&mut self, event: AcpEvent) {
        match &event {
            AcpEvent::Reconnecting {
                attempt,
                max_attempts,
                ..
            } => {
                // Keep `busy` and live tools intact while transport reconnects in the background.
                self.reconnecting = Some((*attempt, *max_attempts));
                return;
            }
            AcpEvent::Reconnected => {
                self.reconnecting = None;
                return;
            }
            _ => {}
        }
        match event {
            AcpEvent::Subagents(inputs) => {
                self.apply_subagents(inputs);
                return;
            }
            AcpEvent::Disconnected { .. } => {
                self.reconnecting = None;
                self.roster.stop_clocks(clock::now_ms());
            }
            _ => {}
        }
        let Some(turn) = self.turns.last_mut() else {
            return;
        };
        let now = clock::now_ms();
        if !matches!(
            event,
            AcpEvent::Connected { .. }
                | AcpEvent::SessionReady { .. }
                | AcpEvent::ReplayDone
                | AcpEvent::Config(_)
                | AcpEvent::ConfigError { .. }
        ) {
            self.connecting = false;
        }
        match event {
            AcpEvent::SessionReady { .. } if self.busy => {
                self.connecting = false;
                self.reconnecting = None;
            }
            AcpEvent::Thought { text, .. } if self.busy => {
                if let Some(Step::Thought(previous)) = turn.steps.last_mut() {
                    previous.text.push_str(&text);
                } else {
                    turn.steps.push(Step::Thought(Thought {
                        text,
                        started_at: Some(now),
                        ..Thought::default()
                    }));
                }
            }
            AcpEvent::Text { text, .. } if self.busy => {
                close_thought(&mut turn.steps, now);
                if let Some(Step::Text(previous)) = turn.steps.last_mut() {
                    previous.push_str(&text);
                } else {
                    turn.steps.push(Step::Text(Answer::new(text)));
                }
            }
            AcpEvent::Tool(patch) if self.busy => {
                close_thought(&mut turn.steps, now);
                apply_tool(&mut turn.steps, patch, Some(now));
            }
            AcpEvent::TurnEnded { stop_reason } if self.busy => {
                close_thought(&mut turn.steps, now);
                settle_tools(
                    &mut turn.steps,
                    if stop_reason == StopReason::Cancelled {
                        "cancelled"
                    } else {
                        "incomplete"
                    },
                    now,
                );
                turn.outcome = match stop_reason {
                    StopReason::EndTurn => None,
                    StopReason::Cancelled => Some("Stopped".into()),
                    StopReason::MaxTokens => Some("Output limit reached".into()),
                    StopReason::MaxTurnRequests => Some("Turn request limit reached".into()),
                    StopReason::Refusal => Some("Prime Agent declined this request".into()),
                    StopReason::Other(reason) => Some(format!("Turn ended ({reason})")),
                };
                turn.worked_ms = turn.started_at.map(|start| now.saturating_sub(start));
                self.busy = false;
                self.stopping = false;
                self.reconnecting = None;
            }
            AcpEvent::TurnFailed { message }
            | AcpEvent::Disconnected { message, .. }
                if self.busy =>
            {
                close_thought(&mut turn.steps, now);
                settle_tools(&mut turn.steps, "interrupted", now);
                turn.outcome = Some(message);
                turn.worked_ms = turn.started_at.map(|start| now.saturating_sub(start));
                self.busy = false;
                self.stopping = false;
                self.connecting = false;
                self.reconnecting = None;
            }
            _ => {}
        }
    }

    /// Replays a `session/load` history event into a non-live turn (never starts clocks, timers, or
    /// running rows).
    pub fn apply_replay(&mut self, event: AcpEvent) {
        match event {
            AcpEvent::Subagents(inputs) => {
                let cx = subagents::Context {
                    now_ms: clock::now_ms(),
                    prompting: false,
                    live_tools: &[],
                };
                for input in inputs {
                    self.roster.apply(input, cx);
                }
            }
            AcpEvent::UserChunk { text, .. } => {
                if let Some(last) = self.turns.last_mut()
                    && last.steps.is_empty()
                    && last.outcome.is_none()
                {
                    last.prompt.push_str(&text);
                } else {
                    self.turns.push(Turn {
                        prompt: text,
                        attachments: Vec::new(),
                        reply_to: None,
                        edited: false,
                        prior_steps: Vec::new(),
                        changes: None,
                        steps: Vec::new(),
                        outcome: None,
                        worked_ms: None,
                        started_at: None,
                    });
                }
            }
            AcpEvent::Thought { text, .. } => {
                let turn = self.ensure_replay_turn();
                if let Some(Step::Thought(prev)) = turn.steps.last_mut() {
                    prev.text.push_str(&text);
                } else {
                    turn.steps.push(Step::Thought(Thought {
                        text,
                        ..Thought::default()
                    }));
                }
            }
            AcpEvent::Text { text, .. } => {
                let turn = self.ensure_replay_turn();
                if let Some(Step::Text(prev)) = turn.steps.last_mut() {
                    prev.push_str(&text);
                } else {
                    turn.steps.push(Step::Text(Answer::new(text)));
                }
            }
            AcpEvent::Tool(patch) => {
                let turn = self.ensure_replay_turn();
                apply_tool(&mut turn.steps, patch, None);
            }
            _ => {}
        }
    }

    fn ensure_replay_turn(&mut self) -> &mut Turn {
        if self.turns.is_empty() {
            self.turns.push(Turn {
                prompt: "Resumed session".into(),
                attachments: Vec::new(),
                reply_to: None,
                edited: false,
                prior_steps: Vec::new(),
                changes: None,
                steps: Vec::new(),
                outcome: None,
                worked_ms: None,
                started_at: None,
            });
        }
        self.turns.last_mut().expect("at least one replay turn")
    }
}

fn close_thought(steps: &mut [Step], now: u64) {
    if let Some(Step::Thought(thought)) = steps.last_mut()
        && thought.seconds.is_none()
    {
        thought.seconds = thought
            .started_at
            .map(|start| now.saturating_sub(start).div_ceil(1000));
    }
}

/// The command, path or query a tool's `rawInput` names, if it names one.
pub fn input_target(raw: &Value) -> Option<String> {
    ["command", "cmd", "path", "file_path", "filePath", "file", "pattern", "query", "url", "code"]
        .iter()
        .find_map(|key| raw[*key].as_str())
        .map(|value| value.lines().next().unwrap_or_default().trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            raw["argv"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .filter(|s| !s.is_empty())
        })
}

/// Full multi-line command, argv string, or script captured from `rawInput` for expandable inspection.
pub fn input_command(raw: &Value) -> Option<String> {
    if let Some(s) = ["command", "cmd", "script", "code"]
        .iter()
        .find_map(|k| raw[*k].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(s.to_owned());
    }
    raw["argv"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|s| !s.trim().is_empty())
}

fn apply_tool(steps: &mut Vec<Step>, patch: ToolPatch, now: Option<u64>) {
    let diff_count = patch.diff_count();
    let index = steps
        .iter()
        .position(|step| matches!(step, Step::Tool(tool) if tool.id == patch.id));
    let index = index.unwrap_or_else(|| {
        steps.push(Step::Tool(Tool {
            id: patch.id.clone(),
            title: "Tool call".into(),
            status: if now.is_some() { "pending" } else { "completed" }.into(),
            output: String::new(),
            stderr: String::new(),
            exit_code: None,
            expanded: false,
            kind: String::new(),
            target: None,
            command: None,
            locations: Vec::new(),
            diff_count: None,
            diffs: Vec::new(),
            code: None,
            started_at: now,
            ended_at: None,
        }));
        steps.len() - 1
    });
    let Step::Tool(tool) = &mut steps[index] else {
        return;
    };
    if let Some(title) = patch.title {
        tool.title = title;
    }
    if let Some(kind) = patch.kind {
        tool.kind = kind;
    }
    if let Some(raw) = &patch.raw_input {
        if let Some(target) = input_target(raw) {
            tool.target = Some(target);
        }
        if let Some(cmd) = input_command(raw) {
            tool.command = Some(cmd);
        }
        if let Some(code) = raw["code"].as_str() {
            tool.code = Some(code.to_owned());
        }
    }
    if !patch.locations.is_empty() {
        tool.locations = patch.locations.into_iter().map(|l| l.path).collect();
    }
    if let Some(count) = diff_count {
        tool.diff_count = Some(count);
    }
    for item in patch.content {
        if let ToolContent::Diff {
            path,
            old_text,
            new_text,
        } = item
        {
            tool.diffs.push((path, old_text, new_text));
        }
    }
    if let Some(status) = patch.status {
        tool.status = status;
        if let Some(now) = now
            && !tool.live()
            && tool.ended_at.is_none()
        {
            tool.ended_at = Some(now);
        }
    }
    if !patch.output.is_empty() {
        if !tool.output.is_empty() {
            tool.output.push('\n');
        }
        tool.output.push_str(&patch.output);
    }
    if let Some(raw_out) = &patch.raw_output {
        if let Some(err) = raw_out["stderr"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !tool.stderr.is_empty() {
                tool.stderr.push('\n');
            }
            tool.stderr.push_str(err);
        }
        if let Some(code) = ["exitCode", "exit_code", "code"]
            .iter()
            .find_map(|key| raw_out[*key].as_i64())
            .and_then(|v| i32::try_from(v).ok())
        {
            tool.exit_code = Some(code);
        }
    }
}

fn settle_tools(steps: &mut [Step], status: &str, now: u64) {
    for step in steps {
        if let Step::Tool(tool) = step
            && tool.live()
        {
            tool.status = status.into();
            tool.ended_at.get_or_insert(now);
        }
    }
}

/// A trail group: a run of consecutive non-answer steps between answer text.
pub struct Group {
    pub range: std::ops::Range<usize>,
}

/// Splits steps into answer text and activity groups, in order.
pub fn groups(steps: &[Step]) -> Vec<Result<usize, Group>> {
    let mut out = Vec::new();
    let mut start = None;
    for (index, step) in steps.iter().enumerate() {
        match step {
            Step::Text(_) => {
                if let Some(begin) = start.take() {
                    out.push(Err(Group { range: begin..index }));
                }
                out.push(Ok(index));
            }
            _ => {
                start.get_or_insert(index);
            }
        }
    }
    if let Some(begin) = start {
        out.push(Err(Group {
            range: begin..steps.len(),
        }));
    }
    out
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// One summary line for a run of activity: "Thought 2 times, read 3 files, ran 1 command".
pub fn summary(steps: &[Step]) -> String {
    let (mut thought, mut read, mut ran, mut edited, mut searched, mut fetched, mut other) =
        (0, 0, 0, 0, 0, 0, 0);
    for step in steps {
        match step {
            Step::Thought(_) => thought += 1,
            Step::Tool(tool) => match tool.kind.as_str() {
                "read" => read += 1,
                "execute" => ran += 1,
                "edit" | "delete" | "move" => edited += 1,
                "search" => searched += 1,
                "fetch" => fetched += 1,
                _ => other += 1,
            },
            Step::Text(_) => {}
        }
    }
    let mut parts = Vec::new();
    if thought > 0 {
        parts.push(format!(
            "thought {}",
            if thought == 1 { "once".into() } else { format!("{thought} times") }
        ));
    }
    if read > 0 {
        parts.push(format!("read {}", plural(read, "file", "files")));
    }
    if edited > 0 {
        parts.push(format!("edited {}", plural(edited, "file", "files")));
    }
    if searched > 0 {
        parts.push(format!("searched {}", plural(searched, "time", "times")));
    }
    if ran > 0 {
        parts.push(format!("ran {}", plural(ran, "command", "commands")));
    }
    if fetched > 0 {
        parts.push(format!("fetched {}", plural(fetched, "page", "pages")));
    }
    if other > 0 {
        parts.push(format!("used {}", plural(other, "tool", "tools")));
    }
    let mut line = parts.join(", ");
    if let Some(first) = line.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::wire::{parse_updates as updates, replay_events};
    use serde_json::json;

    fn tool(id: &str, title: Option<&str>, status: Option<&str>, output: &str) -> AcpEvent {
        AcpEvent::Tool(ToolPatch {
            id: id.into(),
            title: title.map(Into::into),
            status: status.map(Into::into),
            output: output.into(),
            ..ToolPatch::default()
        })
    }

    #[test]
    fn partial_output_and_tool_result_survive_stop() {
        let mut conversation = Conversation::default();
        conversation.submit("Inspect".into(), vec![], false);
        conversation.apply(AcpEvent::Text { message_id: None, text: "Part".into() });
        conversation.apply(AcpEvent::Text { message_id: None, text: "ial".into() });
        conversation.apply(tool("a", Some("Read"), Some("in_progress"), ""));
        conversation.apply(tool("a", None, Some("completed"), "Hello"));
        conversation.apply(tool("b", Some("Check"), Some("in_progress"), "Started"));
        conversation.apply(AcpEvent::TurnEnded { stop_reason: StopReason::Cancelled });
        let turn = &conversation.turns[0];
        assert!(matches!(&turn.steps[0], Step::Text(value) if value.text=="Partial"));
        assert!(
            matches!(&turn.steps[1], Step::Tool(tool) if tool.title=="Read" && tool.output=="Hello")
        );
        assert!(
            matches!(&turn.steps[2], Step::Tool(tool) if tool.status=="cancelled" && tool.output=="Started")
        );
        assert_eq!(turn.steps.len(), 3);
        assert_eq!(turn.outcome.as_deref(), Some("Stopped"));
        assert!(!conversation.busy);
    }

    /// A captured Prime Agent turn (frame shapes from crates/pa-daemon/src/acp/wire_events.rs):
    /// thinking, a read, a synthetic bash call streaming output, then the answer.
    fn captured_turn() -> Vec<serde_json::Value> {
        vec![
            json!({"sessionUpdate":"agent_thought_chunk","messageId":"m1","content":{"type":"text","text":"Look at the "}}),
            json!({"sessionUpdate":"agent_thought_chunk","messageId":"m1","content":{"type":"text","text":"cache first."}}),
            json!({"sessionUpdate":"tool_call","toolCallId":"t1","title":"read","kind":"read","status":"in_progress","rawInput":{"path":"src/cache.rs"}}),
            json!({"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed","content":[{"type":"content","content":{"type":"text","text":"fn get()"}}]}),
            json!({"sessionUpdate":"tool_call","toolCallId":"bash:r1","title":"cargo test cache","kind":"execute","status":"in_progress","rawInput":{"command":"cargo test cache"}}),
            json!({"sessionUpdate":"tool_call_update","toolCallId":"bash:r1","status":"in_progress","content":[{"type":"content","content":{"type":"text","text":"running 3 tests"}}]}),
            json!({"sessionUpdate":"tool_call_update","toolCallId":"bash:r1","status":"completed"}),
            json!({"sessionUpdate":"agent_message_chunk","messageId":"m2","content":{"type":"text","text":"## Fixed\nCache entries "}}),
            json!({"sessionUpdate":"agent_message_chunk","messageId":"m2","content":{"type":"text","text":"now invalidate."}}),
            json!({"sessionUpdate":"session_info_update","_meta":{"ai.primeintellect.prime-agent":{"subagents":[{"id":"child-1","sessionName":"worker-a","status":"running"}]}}}),
            json!({"sessionUpdate":"session_info_update","_meta":{"ai.primeintellect.prime-agent":{"subagents":[{"id":"child-1","status":"completed","tokenCount":1200}]}}}),
            json!({"sessionUpdate":"session_info_update","_meta":{"ai.primeintellect.prime-agent":{"phase":"terminalQuiescence","quiescence":{"outstandingSubagents":0,"remainingAutonomousContinuations":0,"outstandingBackgroundJobs":0}}}}),
        ]
    }

    #[test]
    fn captured_acp_turn_maps_to_the_trail() {
        let mut conversation = Conversation::default();
        conversation.submit("Fix stale reads".into(), vec![], true);
        assert_eq!(conversation.activity(), "Connecting to Prime Agent…");
        conversation.apply(AcpEvent::SessionReady {
            session_id: "s1".into(),
            config: Vec::new(),
            replaying: false,
        });
        assert_eq!(conversation.activity(), "Working…");
        for frame in captured_turn() {
            for event in updates(&frame) {
                conversation.apply(event);
            }
        }
        let turn = &conversation.turns[0];
        assert_eq!(turn.steps.len(), 4);
        assert!(
            matches!(&turn.steps[0], Step::Thought(t) if t.text == "Look at the cache first." && t.seconds.is_some())
        );
        assert!(
            matches!(&turn.steps[1], Step::Tool(t) if t.kind == "read" && t.target.as_deref() == Some("src/cache.rs") && t.status == "completed")
        );
        assert!(
            matches!(&turn.steps[2], Step::Tool(t) if t.kind == "execute" && t.output == "running 3 tests" && t.ended_at.is_some())
        );
        assert!(matches!(&turn.steps[3], Step::Text(t) if t.text == "## Fixed\nCache entries now invalidate."));
        let Step::Text(answer) = &turn.steps[3] else { unreachable!() };
        assert_eq!(
            answer.doc.blocks().cloned().collect::<Vec<_>>(),
            prime_ui_core::chat::markdown::parse(&answer.text),
            "the streamed answer's blocks match a full parse"
        );
        let grouped = groups(&turn.steps);
        assert_eq!(grouped.len(), 2);
        let Err(group) = &grouped[0] else { panic!("activity first") };
        assert_eq!(
            summary(&turn.steps[group.range.clone()]),
            "Thought once, read 1 file, ran 1 command"
        );
        let roster = &conversation.roster;
        assert_eq!(roster.agents.len(), 1);
        assert_eq!(roster.agents[0].status, "completed");
        assert_eq!(roster.agents[0].phase, crate::subagents::Phase::Done);
        assert_eq!(roster.agents[0].name.as_deref(), Some("worker-a"));
        assert_eq!(roster.agents[0].tokens, Some(1200));
        // Seen running during the prompt, so the client timed it.
        assert!(roster.agents[0].started_ms.is_some() && roster.agents[0].ended_ms.is_some());
        assert_eq!(roster.outstanding, Some(0));
        assert!(conversation.busy, "only the prompt response ends the turn");
        conversation.apply(AcpEvent::TurnEnded { stop_reason: StopReason::EndTurn });
        assert!(!conversation.busy);
        assert!(conversation.turns[0].worked_ms.is_some());
        assert_eq!(conversation.activity(), "");
    }

    #[test]
    fn no_activity_without_events() {
        let mut conversation = Conversation::default();
        conversation.submit("Hi".into(), vec![], false);
        assert!(conversation.turns[0].steps.is_empty());
        // Events after the turn ended are not drawn into it.
        conversation.apply(AcpEvent::TurnEnded { stop_reason: StopReason::EndTurn });
        conversation.apply(AcpEvent::Text { message_id: None, text: "late".into() });
        conversation.apply(tool("x", Some("late"), Some("in_progress"), ""));
        assert!(conversation.turns[0].steps.is_empty());
    }

    #[test]
    fn old_history_still_loads() {
        let turn: Turn = serde_json::from_value(json!({
            "prompt":"p","steps":[{"Text":"a"},{"Tool":{"id":"1","title":"Read","status":"completed","output":"","expanded":false}}],
            "outcome":null
        }))
        .unwrap();
        assert_eq!(turn.steps.len(), 2);
        assert!(matches!(&turn.steps[0], Step::Text(a) if a.text == "a" && a.doc.blocks().count() == 1));
        let saved = serde_json::to_value(&turn).unwrap();
        assert_eq!(saved["steps"][0], json!({"Text":"a"}), "answers are stored as plain strings");
    }

    #[test]
    fn tool_error_summary_picks_cause_and_caps_cleanly() {
        assert_eq!(tool_error_summary("   \n  "), None);
        assert_eq!(
            tool_error_summary("kernel failed\ncause: SystemTime must be later than UNIX_EPOCH").as_deref(),
            Some("cause: SystemTime must be later than UNIX_EPOCH · kernel failed")
        );
        let long = "x".repeat(300);
        let capped = tool_error_summary(&long).unwrap();
        assert_eq!(capped.chars().count(), 240);
        assert!(capped.ends_with('…'));
    }

    #[test]
    fn tool_error_fixture_preserves_real_error_text() {
        let fixture = include_str!("../tests/fixtures/acp/tool-error.jsonl");
        let mut conversation = Conversation::default();
        conversation.submit("write Python code for Johnson's algorithm".into(), vec![], false);
        for frame in crate::agent::fixture_frames(fixture) {
            for event in replay_events(&frame) {
                conversation.apply(event);
            }
        }
        let turn = &conversation.turns[0];
        assert!(!conversation.busy);
        assert_eq!(turn.outcome, None);
        let Step::Tool(tool) = &turn.steps[0] else {
            panic!("expected tool step first");
        };
        assert!(tool.failed());
        assert_eq!(tool.title, "Python cell");
        assert!(tool.output.contains("SystemTime must be later than UNIX_EPOCH"));
        let summary = tool_error_summary(&tool.output).unwrap();
        assert!(summary.contains("kernel startup failed"));
        assert!(summary.contains("SystemTime must be later than UNIX_EPOCH"));
    }

    #[test]
    fn mid_turn_reconnect_keeps_busy_and_completes_cleanly() {
        let mut conversation = Conversation::default();
        conversation.submit("Continue analysis".into(), vec![], false);
        conversation.apply(AcpEvent::Text {
            message_id: None,
            text: "First part. ".into(),
        });
        assert!(conversation.busy);

        conversation.apply(AcpEvent::Reconnecting {
            attempt: 1,
            max_attempts: 4,
            retry_in_ms: 400,
            reason: "connection reset".into(),
        });
        assert!(conversation.busy, "reconnecting must keep turn alive");
        assert_eq!(conversation.reconnecting, Some((1, 4)));
        assert_eq!(conversation.activity(), "Reconnecting…");
        assert_eq!(conversation.turns[0].outcome, None);

        conversation.apply(AcpEvent::Reconnected);
        assert!(conversation.busy);
        assert_eq!(conversation.reconnecting, None);

        conversation.apply(AcpEvent::Text {
            message_id: None,
            text: "Second part.".into(),
        });
        conversation.apply(AcpEvent::TurnEnded {
            stop_reason: StopReason::EndTurn,
        });
        assert!(!conversation.busy);
        assert_eq!(conversation.reconnecting, None);
        assert_eq!(conversation.turns[0].outcome, None);
        assert!(matches!(
            &conversation.turns[0].steps[0],
            Step::Text(answer) if answer.text == "First part. Second part."
        ));
    }

    #[test]
    fn begin_edit_turn_preserves_prior_steps_and_sets_edited() {
        let mut conversation = Conversation::default();
        conversation.submit("First version".into(), vec![], false);
        conversation.apply(AcpEvent::Text {
            message_id: None,
            text: "Initial output".into(),
        });
        conversation.apply(AcpEvent::TurnEnded {
            stop_reason: StopReason::EndTurn,
        });
        conversation.submit("Second turn".into(), vec![], false);
        conversation.apply(AcpEvent::TurnEnded {
            stop_reason: StopReason::EndTurn,
        });

        assert!(conversation.begin_edit_turn(0, "Edited version".into(), false));
        assert!(conversation.busy);
        assert_eq!(conversation.turns.len(), 1);
        let edited = &conversation.turns[0];
        assert!(edited.edited);
        assert_eq!(edited.prompt, "Edited version");
        assert_eq!(edited.prior_steps.len(), 1);
        assert!(edited.steps.is_empty());

        conversation.apply(AcpEvent::Text {
            message_id: None,
            text: "Regenerated output".into(),
        });
        conversation.apply(AcpEvent::TurnEnded {
            stop_reason: StopReason::EndTurn,
        });
        assert!(!conversation.busy);
        assert_eq!(conversation.turns[0].prior_steps.len(), 1);
        assert!(matches!(
            &conversation.turns[0].steps[0],
            Step::Text(answer) if answer.text == "Regenerated output"
        ));
    }

    #[test]
    fn old_history_without_edit_and_reply_fields_still_loads() {
        let turn: Turn = serde_json::from_value(json!({
            "prompt": "legacy",
            "steps": [{"Text": "ok"}],
            "outcome": null
        }))
        .unwrap();
        assert!(!turn.edited);
        assert!(turn.reply_to.is_none());
        assert!(turn.prior_steps.is_empty());
        assert!(turn.changes.is_none());
        assert_eq!(turn.steps.len(), 1);
        if let Step::Tool(tool) = &turn.steps[0] {
            assert!(tool.stderr.is_empty());
            assert_eq!(tool.exit_code, None);
        }
    }

    #[test]
    fn classify_thought_separates_encrypted_blobs_from_markdown() {
        assert_eq!(classify_thought("   \n "), ThoughtDisplay::Empty);
        assert_eq!(
            classify_thought("#1.0.QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo=="),
            ThoughtDisplay::EncryptedOnly
        );
        assert_eq!(
            classify_thought("## Checking files\n#1.0.QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo==\nLooks good."),
            ThoughtDisplay::Readable("## Checking files\n\nLooks good.".into())
        );
    }

    #[test]
    fn apply_tool_captures_stderr_and_exit_code_from_raw_output() {
        let mut conversation = Conversation::default();
        conversation.submit("Run".into(), vec![], false);
        conversation.apply(AcpEvent::Tool(ToolPatch {
            id: "sh-1".into(),
            title: Some("cargo check".into()),
            kind: Some("execute".into()),
            status: Some("failed".into()),
            raw_output: Some(json!({"stderr": "error[E0425]: missing", "exitCode": 101})),
            ..ToolPatch::default()
        }));
        let Step::Tool(tool) = &conversation.turns[0].steps[0] else {
            panic!("expected tool");
        };
        assert_eq!(tool.stderr, "error[E0425]: missing");
        assert_eq!(tool.exit_code, Some(101));
        assert_eq!(tool_row_label(tool), "cargo check");
    }
}
