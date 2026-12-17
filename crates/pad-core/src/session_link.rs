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
}
