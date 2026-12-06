//! The Subagents pane's state, reduced only from what Prime Agent sends over ACP.
//!
//! Prime Agent's subagents are RLM children (`rlm.spawn(prompt, name=…)` in a Python cell).
//! Its ACP transport (`pa-daemon` `acp/wire_events.rs`) turns each child status change into a
//! `session_info_update` whose `_meta["ai.primeintellect.prime-agent"].subagents` holds one
//! roster row: `id`, `status` and, when known, `sessionName`, `model`, `tokenCount`, `error`.
//! A row is sent when the child's status changes (`running`, then `done` / `error` /
//! `cancelled`) and the live roster is replayed once on `session/load`. Messages the parent
//! sends to a child from a cell arrive as `_meta…agentMessage` (`toolCallId`, `target`,
//! `deliveryStatus`), and the settled turn reports `quiescence.outstandingSubagents`.
//!
//! That is everything ACP carries about subagents. A child's own tool calls, progress notes,
//! tool-call count, label, depth and duration stay inside the daemon, so nothing here shows
//! them. What the pane adds is only what the client itself observed:
//!
//! - **Elapsed**: the wall time between the `running` row and the row that ended it, measured on
//!   this app's clock, and only for a child first seen running during a live prompt (a child
//!   replayed by `session/load` has no start the client saw, so it has no elapsed time).
//! - **Spawned in**: the parent's Python cell that was running when the `running` row arrived.
//!   Matched by name when the cell's code calls `rlm.spawn(…, name="<sessionName>")`, which
//!   also gives the task text when the prompt is a string literal; otherwise taken only when
//!   exactly one tool call was in flight.
//!
//! Nothing here depends on GPUI, so the reducer is unit-tested against recorded frames
//! (`tests/fixtures/acp/`).

use serde_json::Value;

/// The namespace of prime-agent's `_meta` payloads.
pub const META: &str = "ai.primeintellect.prime-agent";

/// One `subagents` roster row, as sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: Option<String>,
    pub status: String,
    pub model: Option<String>,
    pub tokens: Option<u64>,
    pub error: Option<String>,
}

impl Row {
    /// Parses one roster row; a row without an id is dropped.
    pub fn parse(value: &Value) -> Option<Self> {
        let id = value["id"].as_str().filter(|id| !id.is_empty())?.to_owned();
        let text = |key: &str| value[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        Some(Self {
            id,
            name: text("sessionName"),
            status: text("status").unwrap_or_default(),
            model: text("model"),
            tokens: value["tokenCount"].as_u64(),
            error: text("error"),
        })
    }
}

/// `_meta…agentMessage`: the parent sent a message from a cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentMessage {
    pub tool_call_id: String,
    /// The target's session name (or session id) as sent.
    pub target: Option<String>,
    pub delivery: Option<String>,
}

impl AgentMessage {
    pub fn parse(value: &Value) -> Option<Self> {
        let tool_call_id = value["toolCallId"].as_str()?.to_owned();
        Some(Self {
            tool_call_id,
            target: value["target"].as_str().map(str::to_owned),
            delivery: value["deliveryStatus"].as_str().map(str::to_owned),
        })
    }
}

/// What one `session_info_update` says about subagents (one frame can say several things).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Rows(Vec<Row>),
    Message(AgentMessage),
    /// `quiescence.outstandingSubagents` at a completion point.
    Outstanding(u64),
}

/// Reads the subagent parts of a `session_info_update` body (`params.update`).
pub fn inputs(update: &Value) -> Vec<Input> {
    if update["sessionUpdate"].as_str() != Some("session_info_update") {
        return Vec::new();
    }
    let meta = &update["_meta"][META];
    let mut out = Vec::new();
    if let Some(rows) = meta["subagents"].as_array() {
        let rows: Vec<Row> = rows.iter().filter_map(Row::parse).collect();
        if !rows.is_empty() {
            out.push(Input::Rows(rows));
        }
    }
    if let Some(message) = AgentMessage::parse(&meta["agentMessage"]) {
        out.push(Input::Message(message));
    }
    if let Some(n) = meta["quiescence"]["outstandingSubagents"].as_u64() {
        out.push(Input::Outstanding(n));
    }
    out
}

/// A child's state by its own status word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Running,
    Done,
    Failed,
    Cancelled,
    /// A status this app doesn't know; shown verbatim.
    Other,
}

impl Phase {
    /// Prime Agent sends `running` / `done` / `error` / `cancelled` (its kernel roster says
    /// `completed` for done; its quiescence count also treats `queued` as live).
    pub fn of(status: &str) -> Phase {
        match status {
            "running" | "queued" | "pending" | "starting" => Phase::Running,
            "done" | "completed" | "succeeded" => Phase::Done,
            "error" | "failed" => Phase::Failed,
            "cancelled" | "canceled" | "aborted" => Phase::Cancelled,
            _ => Phase::Other,
        }
    }

    pub fn live(self) -> bool {
        self == Phase::Running
    }

    pub fn label(self) -> &'static str {
        match self {
            Phase::Running => "Running",
            Phase::Done => "Done",
            Phase::Failed => "Failed",
            Phase::Cancelled => "Cancelled",
            Phase::Other => "",
        }
    }
}

/// The parent tool call a child was spawned in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnRef {
    /// Transcript turn holding the call.
    pub turn: usize,
    pub tool_call_id: String,
    pub title: String,
}

/// One line of a child's trail: something a frame said, at the time it arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub at_ms: u64,
    pub kind: EntryKind,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A status row (first sight or a change).
    Status(Phase),
    /// The parent messaged it.
    Message,
}

/// One subagent as the pane shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subagent {
    pub id: String,
    pub name: Option<String>,
    /// The status word as sent.
    pub status: String,
    pub phase: Phase,
    pub model: Option<String>,
    pub tokens: Option<u64>,
    pub error: Option<String>,
    /// The `rlm.spawn` prompt, when the spawning cell passes it as a string literal.
    pub task: Option<String>,
    pub spawned_in: Option<SpawnRef>,
    /// When the client saw it start (only for a child first seen running during a prompt).
    pub started_ms: Option<u64>,
    /// When the client saw it stop running (only with `started_ms`).
    pub ended_ms: Option<u64>,
    pub trail: Vec<Entry>,
}

impl Subagent {
    pub fn title(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    /// Wall time the client saw it run, if it saw the start.
    pub fn elapsed_ms(&self, now_ms: u64) -> Option<u64> {
        self.started_ms
            .map(|start| self.ended_ms.unwrap_or(now_ms).saturating_sub(start))
    }

    /// The newest trail line.
    pub fn last_activity(&self) -> Option<&str> {
        self.trail.last().map(|entry| entry.text.as_str())
    }

    fn answers_to(&self, target: &str) -> bool {
        self.id == target || self.name.as_deref() == Some(target)
    }
}

/// A tool call of the parent that is in flight when a frame arrives.
#[derive(Clone, Copy, Debug)]
pub struct LiveTool<'a> {
    pub turn: usize,
    pub id: &'a str,
    pub title: &'a str,
    /// A Python cell's code (`rawInput.code`).
    pub code: Option<&'a str>,
}

/// What the conversation knew when a frame arrived.
#[derive(Clone, Copy, Debug, Default)]
pub struct Context<'a> {
    pub now_ms: u64,
    /// A prompt is in flight (not a `session/load` replay or an idle-time frame).
    pub prompting: bool,
    pub live_tools: &'a [LiveTool<'a>],
}

/// The session's subagents, in the order they first appeared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roster {
    pub agents: Vec<Subagent>,
    /// The last `outstandingSubagents` count a completion point reported.
    pub outstanding: Option<u64>,
}

impl Roster {
    pub fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }

    pub fn running(&self) -> usize {
        self.agents.iter().filter(|agent| agent.phase.live()).count()
    }

    pub fn apply(&mut self, input: Input, cx: Context<'_>) {
        match input {
            Input::Rows(rows) => {
                for row in rows {
                    self.apply_row(row, cx);
                }
            }
            Input::Message(message) => self.apply_message(message, cx),
            Input::Outstanding(n) => self.outstanding = Some(n),
        }
    }

    /// Marks every child still running as no longer observed (the connection ended): its
    /// clock stops, its status is left as last sent.
    pub fn stop_clocks(&mut self, now_ms: u64) {
        for agent in &mut self.agents {
            if agent.started_ms.is_some() && agent.ended_ms.is_none() {
                agent.ended_ms = Some(now_ms);
            }
        }
    }

    fn apply_row(&mut self, row: Row, cx: Context<'_>) {
        let phase = Phase::of(&row.status);
        let line = status_line(phase, &row);
        if let Some(agent) = self.agents.iter_mut().find(|agent| agent.id == row.id) {
            let changed = agent.status != row.status;
            if row.name.is_some() {
                agent.name = row.name;
            }
            if row.model.is_some() {
                agent.model = row.model;
            }
            if row.tokens.is_some() {
                agent.tokens = row.tokens;
            }
            if row.error.is_some() || changed {
                agent.error = row.error;
            }
            if changed {
                agent.status = row.status;
                agent.phase = phase;
                if !phase.live() && agent.started_ms.is_some() && agent.ended_ms.is_none() {
                    agent.ended_ms = Some(cx.now_ms);
                }
                if phase.live() && agent.ended_ms.is_some() {
                    // Running again (a resident child's next task): its clock restarts.
                    agent.started_ms = cx.prompting.then_some(cx.now_ms);
                    agent.ended_ms = None;
                }
                agent.trail.push(Entry {
                    at_ms: cx.now_ms,
                    kind: EntryKind::Status(phase),
                    text: line,
                });
            }
            return;
        }
        let (spawned_in, task) = if phase.live() && cx.prompting {
            spawn_site(row.name.as_deref(), cx)
        } else {
            (None, None)
        };
        self.agents.push(Subagent {
            started_ms: (phase.live() && cx.prompting).then_some(cx.now_ms),
            ended_ms: None,
            trail: vec![Entry {
                at_ms: cx.now_ms,
                kind: EntryKind::Status(phase),
                text: line,
            }],
            id: row.id,
            name: row.name,
            status: row.status,
            phase,
            model: row.model,
            tokens: row.tokens,
            error: row.error,
            task,
            spawned_in,
        });
    }

    fn apply_message(&mut self, message: AgentMessage, cx: Context<'_>) {
        let Some(target) = message.target.as_deref() else {
            return;
        };
        // Only a message to a child this roster knows; a message to another session is not a
        // subagent event.
        let Some(agent) = self.agents.iter_mut().find(|agent| agent.answers_to(target)) else {
            return;
        };
        let text = match message.delivery.as_deref() {
            Some(delivery) if !delivery.is_empty() => format!("Message from Prime Agent · {delivery}"),
            _ => "Message from Prime Agent".to_owned(),
        };
        agent.trail.push(Entry {
            at_ms: cx.now_ms,
            kind: EntryKind::Message,
            text,
        });
    }
}

/// The trail line for a status row.
fn status_line(phase: Phase, row: &Row) -> String {
    let error = row.error.as_deref().filter(|e| !e.trim().is_empty());
    match (phase, error) {
        (Phase::Running, _) => match &row.model {
            Some(model) => format!("Running on {model}"),
            None => "Running".to_owned(),
        },
        (Phase::Other, Some(error)) => format!("{}: {error}", row.status),
        (Phase::Other, None) => row.status.clone(),
        (phase, Some(error)) => format!("{}: {error}", phase.label()),
        (phase, None) => phase.label().to_owned(),
    }
}

/// The parent call a new child was spawned in, and its task text when the call names it.
fn spawn_site(name: Option<&str>, cx: Context<'_>) -> (Option<SpawnRef>, Option<String>) {
    let to_ref = |tool: &LiveTool<'_>| SpawnRef {
        turn: tool.turn,
        tool_call_id: tool.id.to_owned(),
        title: tool.title.to_owned(),
    };
    if let Some(name) = name {
        for tool in cx.live_tools {
            if let Some(spawn) = tool
                .code
                .and_then(|code| spawn_calls(code).into_iter().find(|s| s.name.as_deref() == Some(name)))
            {
                return (Some(to_ref(tool)), spawn.prompt);
            }
        }
    }
    match cx.live_tools {
        [only] => (Some(to_ref(only)), None),
        _ => (None, None),
    }
}

/// One `rlm.spawn(…)` call found in a cell, with its string-literal arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpawnCall {
    pub prompt: Option<String>,
    pub name: Option<String>,
}

/// Finds `rlm.spawn(prompt, *, name=…)` calls in Python source and reads the prompt and name
/// when they are plain string literals (anything computed is left out).
pub fn spawn_calls(code: &str) -> Vec<SpawnCall> {
    const CALL: &str = "rlm.spawn(";
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' | b'"' => i = skip_string(code, i),
            b'#' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            _ if code[i..].starts_with(CALL)
                && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_' || bytes[i - 1] == b'.')) =>
            {
                let start = i + CALL.len();
                let (call, used) = parse_args(&code[start..]);
                out.push(call);
                i = start + used;
            }
            _ => i += 1,
        }
    }
    out
}

/// Reads one call's arguments up to its closing parenthesis; returns the call and the bytes
/// consumed.
fn parse_args(src: &str) -> (SpawnCall, usize) {
    let mut call = SpawnCall::default();
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut depth = 0usize;
    let mut positional = 0usize;
    let mut arg_start = 0usize;
    let finish_arg = |arg: &str, positional: &mut usize, call: &mut SpawnCall| {
        let arg = arg.trim();
        if arg.is_empty() {
            return;
        }
        if let Some((key, value)) = split_kwarg(arg) {
            match key {
                "name" => call.name = string_literal(value),
                "prompt" => call.prompt = string_literal(value),
                _ => {}
            }
        } else {
            if *positional == 0 {
                call.prompt = string_literal(arg);
            }
            *positional += 1;
        }
    };
    while i < bytes.len() {
        match bytes[i] {
            b'\'' | b'"' => i = skip_string(src, i),
            b'#' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' if depth > 0 => {
                depth -= 1;
                i += 1;
            }
            b')' => {
                finish_arg(&src[arg_start..i], &mut positional, &mut call);
                return (call, i + 1);
            }
            b',' if depth == 0 => {
                finish_arg(&src[arg_start..i], &mut positional, &mut call);
                i += 1;
                arg_start = i;
            }
            _ => i += 1,
        }
    }
    (call, src.len())
}

/// `key=value` at the top level of one argument (not `==`).
fn split_kwarg(arg: &str) -> Option<(&str, &str)> {
    let eq = arg.find('=')?;
    let key = arg[..eq].trim();
    let after = &arg[eq + 1..];
    if after.starts_with('=') || key.is_empty() || !key.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    Some((key, after.trim()))
}

/// Index just past the string literal starting at `start` (a quote).
fn skip_string(src: &str, start: usize) -> usize {
    let bytes = src.as_bytes();
    let quote = bytes[start];
    let triple = bytes.get(start..start + 3) == Some(&[quote, quote, quote][..]);
    let mut i = start + if triple { 3 } else { 1 };
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            if !triple {
                return i + 1;
            }
            if bytes.get(i..i + 3) == Some(&[quote, quote, quote][..]) {
                return i + 3;
            }
        }
        if bytes[i] == b'\n' && !triple {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

/// The value of a whole-argument string literal (optionally `r`-prefixed; no f-strings, no
/// concatenation).
fn string_literal(arg: &str) -> Option<String> {
    let arg = arg.trim();
    let (raw, body) = match arg.as_bytes().first()? {
        b'r' | b'R' => (true, &arg[1..]),
        b'\'' | b'"' => (false, arg),
        _ => return None,
    };
    let quote = *body.as_bytes().first()?;
    if quote != b'\'' && quote != b'"' {
        return None;
    }
    if skip_string(body, 0) != body.len() {
        return None;
    }
    let q = quote as char;
    let triple: String = [q, q, q].iter().collect();
    let inner = if body.len() >= 6 && body.starts_with(&triple) && body.ends_with(&triple) {
        &body[3..body.len() - 3]
    } else if body.len() >= 2 && body.ends_with(q) {
        &body[1..body.len() - 1]
    } else {
        return None;
    };
    let text = if raw { inner.to_owned() } else { unescape(inner) };
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\n') => {}
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// Replays a recorded ACP stream (one JSON-RPC frame per line, `//` lines are comments) through
/// the same parsing the live connection uses: the `session/update` bodies, in order.
#[cfg(test)]
pub fn fixture_updates(jsonl: &str) -> Vec<Value> {
    jsonl
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|frame| frame["method"].as_str() == Some("session/update"))
        .map(|frame| frame["params"]["update"].clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A tiny model of the parent's transcript for the reducer: which tool calls are in flight.
    #[derive(Default)]
    struct Parent {
        live: Vec<(String, String, Option<String>)>,
        prompting: bool,
    }

    impl Parent {
        fn feed(&mut self, update: &Value) {
            let id = update["toolCallId"].as_str().unwrap_or_default().to_owned();
            match update["sessionUpdate"].as_str() {
                Some("tool_call") => self.live.push((
                    id,
                    update["title"].as_str().unwrap_or_default().to_owned(),
                    update["rawInput"]["code"].as_str().map(str::to_owned),
                )),
                Some("tool_call_update")
                    if matches!(update["status"].as_str(), Some("completed" | "failed")) =>
                {
                    self.live.retain(|(live, ..)| *live != id);
                }
                _ => {}
            }
        }
    }

    /// Drives a fixture through the reducer, advancing the clock 1 s per frame. Frames before
    /// the first `tool_call` are treated as a `session/load` replay (no prompt in flight).
    fn replay(jsonl: &str, prompting_from_start: bool) -> Roster {
        let mut roster = Roster::default();
        let mut parent = Parent {
            prompting: prompting_from_start,
            ..Parent::default()
        };
        for (i, update) in fixture_updates(jsonl).iter().enumerate() {
            if update["sessionUpdate"] == "tool_call" {
                parent.prompting = true;
            }
            parent.feed(update);
            let live: Vec<LiveTool<'_>> = parent
                .live
                .iter()
                .map(|(id, title, code)| LiveTool {
                    turn: 0,
                    id,
                    title,
                    code: code.as_deref(),
                })
                .collect();
            for input in inputs(update) {
                roster.apply(
                    input,
                    Context {
                        now_ms: (i as u64 + 1) * 1000,
                        prompting: parent.prompting,
                        live_tools: &live,
                    },
                );
            }
        }
        roster
    }

    const RUN: &str = include_str!("../../../tests/fixtures/acp/subagents-run.jsonl");
    const LOAD: &str = include_str!("../../../tests/fixtures/acp/subagents-load.jsonl");
    const LIVE: &str = include_str!("../../../tests/fixtures/acp/subagents-live.jsonl");

    #[test]
    fn rows_parse_exactly_what_prime_agent_sends() {
        // pa-daemon wire_events.rs `rlm_child_update_maps_to_the_subagents_meta`.
        let update = json!({"sessionUpdate":"session_info_update","_meta":{META:{
            "subagents":[{"id":"child-1","sessionName":"worker-a","status":"running","model":"z-ai/glm-5.3-flash"}],
            "promptTurnId":1,"eventSequence":7,"phase":"event"}}});
        assert_eq!(
            inputs(&update),
            vec![Input::Rows(vec![Row {
                id: "child-1".into(),
                name: Some("worker-a".into()),
                status: "running".into(),
                model: Some("z-ai/glm-5.3-flash".into()),
                tokens: None,
                error: None,
            }])]
        );
        let cancelled = json!({"sessionUpdate":"session_info_update","_meta":{META:{
            "subagents":[{"id":"child-2","status":"cancelled","error":"Deleted by parent orchestrator"}]}}});
        assert!(matches!(&inputs(&cancelled)[0], Input::Rows(rows) if rows[0].error.as_deref() == Some("Deleted by parent orchestrator")));
        // A row without an id, and frames of other kinds, say nothing.
        assert!(inputs(&json!({"sessionUpdate":"session_info_update","_meta":{META:{"subagents":[{"status":"running"}]}}})).is_empty());
        assert!(inputs(&json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hi"}})).is_empty());
    }

    #[test]
    fn a_recorded_run_reduces_to_its_children() {
        let roster = replay(RUN, false);
        let names: Vec<_> = roster.agents.iter().map(Subagent::title).collect();
        assert_eq!(names, ["survey-callers", "check-tests", "bench-cache"]);

        let survey = &roster.agents[0];
        assert_eq!(survey.phase, Phase::Done);
        assert_eq!(survey.model.as_deref(), Some("z-ai/glm-5.3-flash"));
        assert_eq!(
            survey.task.as_deref(),
            Some("Find every caller of Cache::get and say which ones hold the lock")
        );
        let spawn = survey.spawned_in.as_ref().unwrap();
        assert_eq!((spawn.tool_call_id.as_str(), spawn.title.as_str()), ("call-cell-1", "Python cell"));
        // Seen running at frame 3 and done at frame 9 on the client's clock.
        assert_eq!(survey.elapsed_ms(99_000), Some(6_000));
        let trail: Vec<_> = survey.trail.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(
            trail,
            ["Running on z-ai/glm-5.3-flash", "Message from Prime Agent · delivered", "Done"]
        );
        assert_eq!(survey.last_activity(), Some("Done"));

        let tests = &roster.agents[1];
        assert_eq!(tests.phase, Phase::Failed);
        assert_eq!(tests.error.as_deref(), Some("cargo test exited with code 101"));
        assert_eq!(tests.last_activity(), Some("Failed: cargo test exited with code 101"));
        // Its prompt is a variable, so no task text, but the name still matches the cell.
        assert_eq!(tests.task, None);
        assert_eq!(tests.spawned_in.as_ref().unwrap().tool_call_id, "call-cell-1");

        let bench = &roster.agents[2];
        assert_eq!(bench.phase, Phase::Cancelled);
        assert_eq!(bench.last_activity(), Some("Cancelled: Deleted by parent orchestrator"));
        assert_eq!(bench.spawned_in.as_ref().unwrap().tool_call_id, "call-cell-2");

        assert_eq!(roster.running(), 0);
        assert_eq!(roster.outstanding, Some(0));
    }

    #[test]
    fn a_running_child_keeps_its_clock_open() {
        // Cut the recording before anything settles.
        let cut: String = RUN.lines().take_while(|l| !l.contains("\"done\"")).map(|l| format!("{l}\n")).collect();
        let roster = replay(&cut, false);
        let survey = &roster.agents[0];
        assert_eq!(survey.phase, Phase::Running);
        assert!(survey.phase.live());
        let at = survey.started_ms.unwrap();
        assert_eq!(survey.elapsed_ms(at + 4_200), Some(4_200));
        assert_eq!(roster.running(), 3);
    }

    #[test]
    fn the_screenshot_fixture_stops_mid_run() {
        // PRIME_DESKTOP_REPLAY feeds this one to the CI screenshot.
        let roster = replay(LIVE, false);
        let phases: Vec<_> = roster.agents.iter().map(|a| a.phase).collect();
        assert_eq!(phases, [Phase::Done, Phase::Failed, Phase::Running]);
        assert!(LIVE.lines().any(|l| l.starts_with("// prompt:")));
    }

    #[test]
    fn a_load_replay_has_no_invented_start_or_spawn_site() {
        let roster = replay(LOAD, false);
        assert_eq!(roster.agents.len(), 2);
        for agent in &roster.agents {
            assert_eq!(agent.started_ms, None, "{}", agent.id);
            assert_eq!(agent.elapsed_ms(10_000), None);
            assert_eq!(agent.spawned_in, None);
            assert_eq!(agent.task, None);
        }
        assert_eq!(roster.agents[0].phase, Phase::Done);
        assert_eq!(roster.agents[1].phase, Phase::Running);
    }

    #[test]
    fn repeated_rows_do_not_grow_the_trail() {
        let mut roster = Roster::default();
        let row = |status: &str| Input::Rows(vec![Row { id: "c".into(), status: status.into(), ..Row::default() }]);
        let cx = |now_ms| Context { now_ms, prompting: true, live_tools: &[] };
        roster.apply(row("running"), cx(1));
        roster.apply(row("running"), cx(2));
        roster.apply(row("done"), cx(5));
        roster.apply(row("done"), cx(9));
        let agent = &roster.agents[0];
        assert_eq!(agent.trail.len(), 2);
        assert_eq!(agent.elapsed_ms(100), Some(4));
        // No name and no model: the id stands in, nothing else is made up.
        assert_eq!(agent.title(), "c");
        assert_eq!(agent.trail[0].text, "Running");
    }

    #[test]
    fn messages_to_unknown_sessions_are_ignored() {
        let mut roster = Roster::default();
        let cx = Context { now_ms: 1, prompting: true, live_tools: &[] };
        roster.apply(
            Input::Rows(vec![Row { id: "c1".into(), name: Some("a".into()), status: "running".into(), ..Row::default() }]),
            cx,
        );
        roster.apply(
            Input::Message(AgentMessage { tool_call_id: "t".into(), target: Some("someone-else".into()), delivery: Some("delivered".into()) }),
            cx,
        );
        assert_eq!(roster.agents[0].trail.len(), 1);
    }

    #[test]
    fn spawn_site_needs_a_name_match_or_a_single_live_call() {
        let tools = [
            LiveTool { turn: 2, id: "a", title: "Python cell", code: Some("x = 1") },
            LiveTool { turn: 2, id: "b", title: "read", code: None },
        ];
        let mut roster = Roster::default();
        roster.apply(
            Input::Rows(vec![Row { id: "c".into(), name: Some("w".into()), status: "running".into(), ..Row::default() }]),
            Context { now_ms: 1, prompting: true, live_tools: &tools },
        );
        assert_eq!(roster.agents[0].spawned_in, None);
    }

    #[test]
    fn spawn_calls_read_string_literals_only() {
        let code = r#"
a = rlm.spawn("Summarise the README", name="readme")
b = rlm.spawn(task_text, name='tests', model="openai/gpt-5.2")
c = rlm.spawn(prompt="""Two
lines""", name=f"w-{i}")
d = rlm.spawn("has, comma (and parens)", name="tricky")  # rlm.spawn("not", name="this")
"#;
        let calls = spawn_calls(code);
        assert_eq!(
            calls,
            vec![
                SpawnCall { prompt: Some("Summarise the README".into()), name: Some("readme".into()) },
                SpawnCall { prompt: None, name: Some("tests".into()) },
                SpawnCall { prompt: Some("Two\nlines".into()), name: None },
                SpawnCall { prompt: Some("has, comma (and parens)".into()), name: Some("tricky".into()) },
            ]
        );
    }

    #[test]
    fn statuses_map_to_phases() {
        assert_eq!(Phase::of("running"), Phase::Running);
        assert_eq!(Phase::of("queued"), Phase::Running);
        assert_eq!(Phase::of("done"), Phase::Done);
        assert_eq!(Phase::of("completed"), Phase::Done);
        assert_eq!(Phase::of("error"), Phase::Failed);
        assert_eq!(Phase::of("cancelled"), Phase::Cancelled);
        assert_eq!(Phase::of("hibernating"), Phase::Other);
    }
}
