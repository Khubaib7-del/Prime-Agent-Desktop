//! A session's transcript, built only from ACP events (`crate::agent::Event`). Nothing here
//! invents activity: a step exists because a frame said so, and the live state ends with the
//! prompt response.

use crate::{
    agent::{Event, ToolPatch},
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
    /// The session's subagents, reduced from `session_info_update` frames (src/subagents.rs).
    pub roster: Roster,
}

#[derive(Serialize, Deserialize)]
pub struct Turn {
    pub prompt: String,
    #[serde(default)]
    pub attachments: Vec<String>,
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
    pub expanded: bool,
    /// ACP tool kind (`read`, `edit`, `execute`, `search`, `fetch`, …).
    #[serde(default)]
    pub kind: String,
    /// The command, path or query the call's `rawInput` names.
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub locations: Vec<String>,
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
            steps: Vec::new(),
            outcome: None,
            worked_ms: None,
            started_at: Some(clock::now_ms()),
        });
        self.busy = true;
        self.stopping = false;
        self.connecting = connecting;
    }

    /// The step the live row describes, from the last event that arrived.
    pub fn activity(&self) -> &'static str {
        if !self.busy {
            return "";
        }
        if self.stopping {
            return "Stopping…";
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

    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Subagents(inputs) => {
                self.apply_subagents(inputs);
                return;
            }
            Event::Disconnected(_) => self.roster.stop_clocks(clock::now_ms()),
            _ => {}
        }
        let Some(turn) = self.turns.last_mut() else {
            return;
        };
        let now = clock::now_ms();
        if !matches!(event, Event::Ready(..) | Event::Config(_) | Event::ConfigError(_)) {
            self.connecting = false;
        }
        match event {
            Event::Ready(..) if self.busy => self.connecting = false,
            Event::Thought(text) if self.busy => {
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
            Event::Text(text) if self.busy => {
                close_thought(&mut turn.steps, now);
                if let Some(Step::Text(previous)) = turn.steps.last_mut() {
                    previous.push_str(&text);
                } else {
                    turn.steps.push(Step::Text(Answer::new(text)));
                }
            }
            Event::Tool(patch) if self.busy => {
                close_thought(&mut turn.steps, now);
                apply_tool(&mut turn.steps, patch, now);
            }
            Event::Finished(reason) if self.busy => {
                close_thought(&mut turn.steps, now);
                settle_tools(
                    &mut turn.steps,
                    if reason == "cancelled" {
                        "cancelled"
                    } else {
                        "incomplete"
                    },
                    now,
                );
                turn.outcome = match reason.as_str() {
                    "end_turn" => None,
                    "cancelled" => Some("Stopped".into()),
                    "max_tokens" => Some("Output limit reached".into()),
                    "max_turn_requests" => Some("Turn request limit reached".into()),
                    "refusal" => Some("Prime Agent declined this request".into()),
                    _ => Some(format!("Turn ended ({reason})")),
                };
                turn.worked_ms = turn.started_at.map(|start| now.saturating_sub(start));
                self.busy = false;
                self.stopping = false;
            }
            Event::PromptError(message) | Event::Disconnected(message) if self.busy => {
                close_thought(&mut turn.steps, now);
                settle_tools(&mut turn.steps, "interrupted", now);
                turn.outcome = Some(message);
                turn.worked_ms = turn.started_at.map(|start| now.saturating_sub(start));
                self.busy = false;
                self.stopping = false;
                self.connecting = false;
            }
            _ => {}
        }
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
}

fn apply_tool(steps: &mut Vec<Step>, patch: ToolPatch, now: u64) {
    let index = steps
        .iter()
        .position(|step| matches!(step, Step::Tool(tool) if tool.id == patch.id));
    let index = index.unwrap_or_else(|| {
        steps.push(Step::Tool(Tool {
            id: patch.id.clone(),
            title: "Tool call".into(),
            status: "pending".into(),
            output: String::new(),
            expanded: false,
            kind: String::new(),
            target: None,
            locations: Vec::new(),
            code: None,
            started_at: Some(now),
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
        if let Some(code) = raw["code"].as_str() {
            tool.code = Some(code.to_owned());
        }
    }
    if !patch.locations.is_empty() {
        tool.locations = patch.locations;
    }
    if let Some(status) = patch.status {
        tool.status = status;
        if !tool.live() && tool.ended_at.is_none() {
            tool.ended_at = Some(now);
        }
    }
    if !patch.output.is_empty() {
        if !tool.output.is_empty() {
            tool.output.push('\n');
        }
        tool.output.push_str(&patch.output);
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
    use crate::agent::updates;
    use serde_json::json;

    fn tool(id: &str, title: Option<&str>, status: Option<&str>, output: &str) -> Event {
        Event::Tool(ToolPatch {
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
        conversation.apply(Event::Text("Part".into()));
        conversation.apply(Event::Text("ial".into()));
        conversation.apply(tool("a", Some("Read"), Some("in_progress"), ""));
        conversation.apply(tool("a", None, Some("completed"), "Hello"));
        conversation.apply(tool("b", Some("Check"), Some("in_progress"), "Started"));
        conversation.apply(Event::Finished("cancelled".into()));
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
        conversation.apply(Event::Ready("s1".into(), Vec::new()));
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
        conversation.apply(Event::Finished("end_turn".into()));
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
        conversation.apply(Event::Finished("end_turn".into()));
        conversation.apply(Event::Text("late".into()));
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
            for event in crate::agent::replay_events(&frame) {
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
}
