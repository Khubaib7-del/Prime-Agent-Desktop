//! What the sidebar keeps about each thread besides its transcript: a name the user gave it,
//! pinned, archived, unread. Stored in the session's own history file (src/session.rs), so it
//! survives restarts. Plus how the sidebar groups threads and the Markdown "Copy" produces.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::conversation::{Step, Turn};

/// Longest name a rename keeps.
pub const MAX_TITLE: usize = 120;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    /// The user's name for it; `None` shows the first prompt.
    pub title: Option<String>,
    pub pinned: bool,
    pub archived: bool,
    pub unread: bool,
}

impl Meta {
    /// A rename: trimmed, on one line, at most [`MAX_TITLE`] characters; empty goes back to the
    /// first prompt. Returns whether anything changed.
    pub fn rename(&mut self, text: &str) -> bool {
        let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = (!one_line.is_empty()).then(|| one_line.chars().take(MAX_TITLE).collect::<String>());
        let changed = self.title != title;
        self.title = title;
        changed
    }

    pub fn title_or(&self, fallback: String) -> String {
        self.title.clone().unwrap_or(fallback)
    }

    /// Pin or unpin. A pinned thread is never archived.
    pub fn toggle_pin(&mut self) {
        self.pinned = !self.pinned;
        if self.pinned {
            self.archived = false;
        }
    }

    /// Archive or unarchive. Archiving unpins.
    pub fn set_archived(&mut self, on: bool) {
        self.archived = on;
        if on {
            self.pinned = false;
        }
    }

    pub fn set_unread(&mut self, on: bool) {
        self.unread = on;
    }
}

/// The sidebar's sections, as session indexes (newest first within each).
#[derive(Debug, Default, PartialEq)]
pub struct Sections {
    pub pinned: Vec<usize>,
    /// Folders in the order they first appear, each with its unpinned, unarchived threads.
    pub projects: Vec<(PathBuf, Vec<usize>)>,
    pub archived: Vec<usize>,
}

pub fn normalize_folder_key(folder: &Path) -> String {
    let raw = folder.to_string_lossy();
    let trimmed = if cfg!(windows) {
        let unified = raw.replace('/', "\\");
        let s = unified.trim_end_matches('\\');
        if s.len() == 2 && s.ends_with(':') {
            format!("{s}\\")
        } else if s.is_empty() && unified.starts_with('\\') {
            "\\".to_owned()
        } else {
            s.to_owned()
        }
    } else {
        let s = raw.trim_end_matches('/');
        if s.is_empty() && raw.starts_with('/') {
            "/".to_owned()
        } else {
            s.to_owned()
        }
    };
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed
    }
}

/// Groups threads given oldest first as (index, meta, folder, shown). Hidden ones (deleted) are
/// left out; a folder stays listed while it has any thread, so an empty new session still shows
/// its folder.
pub fn sections<'a>(threads: impl IntoIterator<Item = (usize, &'a Meta, &'a Path, bool)>) -> Sections {
    let mut out = Sections::default();
    let threads: Vec<_> = threads.into_iter().filter(|t| t.3).collect();
    let mut keys: Vec<String> = Vec::new();
    for (_, meta, folder, _) in &threads {
        if !meta.archived && !meta.pinned {
            let key = normalize_folder_key(folder);
            if !keys.contains(&key) {
                keys.push(key);
                out.projects.push((folder.to_path_buf(), Vec::new()));
            }
        }
    }
    for (index, meta, folder, _) in threads.iter().rev() {
        if meta.archived {
            out.archived.push(*index);
        } else if meta.pinned {
            out.pinned.push(*index);
        } else {
            let key = normalize_folder_key(folder);
            if let Some(pos) = keys.iter().position(|k| *k == key) {
                out.projects[pos].1.push(*index);
            }
        }
    }
    out
}

/// The transcript as Markdown: the title, then each prompt and the answer that followed (tool
/// calls as one line each).
pub fn transcript_markdown(title: &str, turns: &[Turn]) -> String {
    let mut out = format!("# {title}\n");
    for turn in turns {
        out.push_str("\n## You\n\n");
        out.push_str(turn.prompt.trim());
        out.push('\n');
        for name in &turn.attachments {
            out.push_str(&format!("\n- Attached: `{name}`"));
        }
        if !turn.attachments.is_empty() {
            out.push('\n');
        }
        let mut answer = String::new();
        for step in &turn.steps {
            match step {
                Step::Text(text) if !text.text.trim().is_empty() => {
                    answer.push('\n');
                    answer.push_str(text.text.trim());
                    answer.push('\n');
                }
                Step::Tool(tool) => answer.push_str(&format!("\n> {} · {}\n", tool.title.trim(), tool.status)),
                _ => {}
            }
        }
        if !answer.is_empty() {
            out.push_str("\n## Prime Agent\n");
            out.push_str(&answer);
        }
        if let Some(outcome) = turn.outcome.as_deref().filter(|o| !o.is_empty() && *o != "end_turn") {
            out.push_str(&format!("\n_{outcome}_\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::Answer;

    #[test]
    fn rename_trims_joins_caps_and_reverts() {
        let mut m = Meta::default();
        assert!(m.rename("  Fix the\n  build  "));
        assert_eq!(m.title.as_deref(), Some("Fix the build"));
        assert!(!m.rename("Fix the build"), "same name: no change");
        assert_eq!(m.title_or("first prompt".into()), "Fix the build");
        m.rename(&"x".repeat(500));
        assert_eq!(m.title.as_ref().unwrap().chars().count(), MAX_TITLE);
        assert!(m.rename("   "));
        assert_eq!(m.title, None);
        assert_eq!(m.title_or("first prompt".into()), "first prompt");
    }

    #[test]
    fn pin_and_archive_exclude_each_other() {
        let mut m = Meta::default();
        m.toggle_pin();
        assert!(m.pinned);
        m.set_archived(true);
        assert!(m.archived && !m.pinned, "archiving unpins");
        m.toggle_pin();
        assert!(m.pinned && !m.archived, "pinning unarchives");
        m.toggle_pin();
        assert!(!m.pinned);
        m.set_unread(true);
        assert!(m.unread);
        m.set_unread(false);
        assert!(!m.unread);
    }

    #[test]
    fn meta_round_trips_and_old_files_default() {
        let m = Meta { title: Some("A".into()), pinned: true, archived: false, unread: true };
        let back: Meta = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
        let old: Meta = serde_json::from_str("{}").unwrap();
        assert_eq!(old, Meta::default());
    }

    #[test]
    fn sections_group_pinned_projects_and_archived() {
        let (a, b) = (Path::new("C:/a"), Path::new("C:/b"));
        let plain = Meta::default();
        let pinned = Meta { pinned: true, ..Meta::default() };
        let archived = Meta { archived: true, ..Meta::default() };
        let s = sections(vec![
            (0, &plain, a, true),
            (1, &pinned, b, true),
            (2, &archived, a, true),
            (3, &plain, b, true),
            (4, &plain, a, true),
            (5, &plain, a, false),
        ]);
        assert_eq!(s.pinned, vec![1]);
        assert_eq!(s.projects, vec![(a.to_path_buf(), vec![4, 0]), (b.to_path_buf(), vec![3])]);
        assert_eq!(s.archived, vec![2]);
        // Equivalent casing / slashes on Windows collapse into one project group.
        #[cfg(windows)]
        {
            let s2 = sections(vec![
                (0, &plain, Path::new(r"D:\Work\App"), true),
                (1, &plain, Path::new("d:/work/app/"), true),
            ]);
            assert_eq!(s2.projects.len(), 1);
            assert_eq!(s2.projects[0].1, vec![1, 0]);
        }
        // A folder whose only thread is pinned is not listed as a project.
        let s = sections(vec![(0, &pinned, a, true)]);
        assert!(s.projects.is_empty() && s.pinned == vec![0]);
    }

    #[test]
    fn markdown_has_prompts_answers_and_tools() {
        let turn = Turn {
            prompt: "Explain main.rs".into(),
            attachments: vec!["notes.md".into()],
            reply_to: None,
            edited: false,
            prior_steps: Vec::new(),
            changes: None,
            steps: vec![Step::Text(Answer::new("It starts the app.".into()))],
            outcome: Some("end_turn".into()),
            worked_ms: None,
            started_at: None,
        };
        let md = transcript_markdown("Explain", &[turn]);
        assert!(md.starts_with("# Explain\n"));
        assert!(md.contains("## You\n\nExplain main.rs\n"));
        assert!(md.contains("- Attached: `notes.md`"));
        assert!(md.contains("## Prime Agent\n\nIt starts the app.\n"));
        assert!(!md.contains("end_turn"));
    }
}
