//! OpenHands-style loop & stall detection over terminal ACP tool events.

use std::{
    collections::VecDeque,
    hash::{Hash, Hasher},
};

use crate::acp::events::ToolPatch;

const WINDOW: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StuckKind {
    RepeatedToolError,
    RepeatedToolOutput,
    Oscillation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Observation {
    action_hash: u64,
    failed: bool,
    output_hash: u64,
}

#[derive(Debug, Default)]
pub struct StuckDetector {
    history: VecDeque<Observation>,
}

impl StuckDetector {
    pub fn observe(&mut self, patch: &ToolPatch) -> Option<StuckKind> {
        let status = patch.status.as_deref()?;
        if !matches!(status, "completed" | "failed" | "error") {
            return None;
        }
        let failed = matches!(status, "failed" | "error");
        let action_hash = hash_parts(
            patch.title.as_deref().or(patch.kind.as_deref()).unwrap_or(""),
            patch.raw_input.as_ref().map(|v| v.to_string()).as_deref().unwrap_or(""),
        );
        let output_hash = hash_parts(status, &patch.output);
        if self.history.len() == WINDOW {
            self.history.pop_front();
        }
        self.history.push_back(Observation {
            action_hash,
            failed,
            output_hash,
        });
        self.detect()
    }

    pub fn clear(&mut self) {
        self.history.clear();
    }

    fn detect(&self) -> Option<StuckKind> {
        let n = self.history.len();
        if n >= 3 {
            let tail: Vec<_> = self.history.iter().rev().take(3).collect();
            if tail.iter().all(|o| o.failed && o.action_hash == tail[0].action_hash && o.output_hash == tail[0].output_hash) {
                return Some(StuckKind::RepeatedToolError);
            }
        }
        if n >= 4 {
            let tail: Vec<_> = self.history.iter().rev().take(4).collect();
            if tail.iter().all(|o| o.action_hash == tail[0].action_hash && o.output_hash == tail[0].output_hash) {
                return Some(StuckKind::RepeatedToolOutput);
            }
            if tail[0] == tail[2] && tail[1] == tail[3] && tail[0] != tail[1] {
                return Some(StuckKind::Oscillation);
            }
        }
        None
    }
}

fn hash_parts(a: &str, b: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    a.hash(&mut hasher);
    0xffu8.hash(&mut hasher);
    b.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn patch(id: &str, cmd: &str, status: &str, output: &str) -> ToolPatch {
        ToolPatch {
            id: id.into(),
            title: Some("python_repl".into()),
            status: Some(status.into()),
            raw_input: Some(json!({"code": cmd})),
            output: output.into(),
            ..Default::default()
        }
    }

    #[test]
    fn detects_repeated_errors_repeated_outputs_and_oscillation() {
        let mut d = StuckDetector::default();
        assert_eq!(d.observe(&patch("1", "x()", "failed", "ImportError")), None);
        assert_eq!(d.observe(&patch("2", "x()", "failed", "ImportError")), None);
        assert_eq!(
            d.observe(&patch("3", "x()", "failed", "ImportError")),
            Some(StuckKind::RepeatedToolError)
        );

        d.clear();
        for i in 0..3 {
            assert_eq!(d.observe(&patch(&i.to_string(), "poll()", "completed", "waiting")), None);
        }
        assert_eq!(
            d.observe(&patch("4", "poll()", "completed", "waiting")),
            Some(StuckKind::RepeatedToolOutput)
        );

        d.clear();
        assert_eq!(d.observe(&patch("1", "a()", "completed", "1")), None);
        assert_eq!(d.observe(&patch("2", "b()", "completed", "2")), None);
        assert_eq!(d.observe(&patch("3", "a()", "completed", "1")), None);
        assert_eq!(
            d.observe(&patch("4", "b()", "completed", "2")),
            Some(StuckKind::Oscillation)
        );
    }
}
