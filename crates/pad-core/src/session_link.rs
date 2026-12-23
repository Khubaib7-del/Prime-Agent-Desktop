//! Linked-session edges and lightweight continuation draft builders.
//!
//! Enables long-horizon multi-PR work to split into clean independent sessions that stay linked
//! back to their parent/root project chain without carrying bloated raw transcript histories.

use serde::{Deserialize, Serialize};

use crate::app_mcp::PlanState;

/// How a child session relates to its parent session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionLinkKind {
    /// Clean phase continuation ("PRs 1-5" -> "PRs 6-10") with a fresh context window.
    Handoff,
    /// Branched exploration from a specific turn or checkpoint.
    Fork,
    /// Parallel workstream under the same parent/project initiative.
    Subtask,
}

/// Parent/root linkage metadata stored on a child session's history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionLink {
    pub parent_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
    pub root_key: String,
    pub kind: SessionLinkKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_turn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_git_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_label: Option<String>,
    pub created_at_ms: u64,
}

/// Builds an editable starter draft for `"Continue in linked session"` using deterministic state
/// from the parent session (title, git branch, active Plan/Todo steps, and recent modified files).
pub fn build_handoff_draft(
    parent_title: &str,
    branch: Option<&str>,
    plan: Option<&PlanState>,
    modified_files: &[String],
) -> String {
    let mut out = format!("Continuing from session: \"{parent_title}\"\n");
    if let Some(b) = branch.filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("Branch: {b}\n"));
    }
    if let Some(plan) = plan
        && !plan.steps.is_empty()
    {
        if let Some(title) = plan.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            out.push_str(&format!("\nGoal: {title}\n"));
        }
        out.push_str("\nCarryover checklist:\n");
        for step in &plan.steps {
            let mark = match step.status {
                crate::app_mcp::PlanStepStatus::Done => "[x]",
                crate::app_mcp::PlanStepStatus::InProgress => "[>]",
                crate::app_mcp::PlanStepStatus::Pending => "[ ]",
                crate::app_mcp::PlanStepStatus::Skipped => "[-]",
            };
            out.push_str(&format!("- {mark} {}\n", step.title));
        }
    }
    if !modified_files.is_empty() {
        out.push_str("\nRecent workspace files:\n");
        for f in modified_files.iter().take(12) {
            out.push_str(&format!("- `{f}`\n"));
        }
    }
    out.push_str("\nNext step: ");
    out
}

fn truncate_excerpt(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    let head: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{head}…")
}

/// Builds an explicit, user-editable starter draft for continuing a read-only `LocalOnly`
/// multi-turn conversation in a fresh writable engine session. Never includes hidden thoughts and
/// makes every line of copied context visible in the composer before sending.
pub fn build_local_only_continuation_draft(
    parent_title: &str,
    parent_session_id: Option<&str>,
    branch: Option<&str>,
    plan: Option<&PlanState>,
    modified_files: &[String],
    recent_turns: &[(String, String)],
    total_turns: usize,
) -> String {
    let mut out = build_handoff_draft(parent_title, branch, plan, modified_files);
    if let Some(next_pos) = out.rfind("\nNext step: ") {
        out.truncate(next_pos);
    }
    if let Some(sid) = parent_session_id.filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("\nPrevious engine session (unavailable): {sid}\n"));
    }
    if !recent_turns.is_empty() {
        out.push_str(&format!(
            "\nCopied context from \"{parent_title}\" (last {} of {total_turns} turns):\n",
            recent_turns.len()
        ));
        for (i, (prompt, answer)) in recent_turns.iter().enumerate() {
            out.push_str(&format!(
                "- User {}: {}\n",
                i + 1,
                truncate_excerpt(prompt, 240)
            ));
            if !answer.trim().is_empty() {
                out.push_str(&format!(
                    "  Assistant {}: {}\n",
                    i + 1,
                    truncate_excerpt(answer, 360)
                ));
            }
        }
    }
    out.push_str("\nNext step: ");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_mcp::{PlanStep, PlanStepStatus};

    #[test]
    fn handoff_draft_includes_goal_steps_and_files() {
        let plan = PlanState {
            title: Some("Ship PR #25".into()),
            steps: vec![
                PlanStep {
                    id: "1".into(),
                    title: "Wire steering".into(),
                    status: PlanStepStatus::Done,
                    note: None,
                },
                PlanStep {
                    id: "2".into(),
                    title: "Add file preview".into(),
                    status: PlanStepStatus::Pending,
                    note: None,
                },
            ],
        };
        let draft = build_handoff_draft(
            "PR #24 work",
            Some("feat/pr-25"),
            Some(&plan),
            &["src/shell.rs".into(), "src/pane_tabs.rs".into()],
        );
        assert!(draft.contains("PR #24 work"));
        assert!(draft.contains("feat/pr-25"));
        assert!(draft.contains("- [x] Wire steering"));
        assert!(draft.contains("- [ ] Add file preview"));
        assert!(draft.contains("- `src/shell.rs`"));
    }

    #[test]
    fn local_only_continuation_draft_makes_copied_context_explicit() {
        let draft = build_local_only_continuation_draft(
            "Old audit",
            Some("acp-dead-1"),
            None,
            None,
            &["src/main.rs".into()],
            &[("Find bug".into(), "Found missing guard.".into())],
            4,
        );
        assert!(draft.contains("Copied context from \"Old audit\" (last 1 of 4 turns):"));
        assert!(draft.contains("acp-dead-1"));
        assert!(draft.contains("Find bug"));
        assert!(draft.contains("Found missing guard."));
        assert!(draft.ends_with("\nNext step: "));
    }
}
