//! Dynamic, workspace-aware composer placeholder prompts with smooth typewriter motion.

use std::path::Path;

/// Lightweight local facts used to generate grounded placeholder suggestions without any LLM call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceHints {
    pub folder_name: String,
    pub stack_hint: Option<String>,
    pub dirty_count: usize,
    pub dirty_sample: Option<String>,
}

/// Inspects a workspace folder's manifest files and optional dirty file list to build hints.
pub fn inspect_workspace(workspace: &Path, dirty_files: &[String]) -> WorkspaceHints {
    let folder_name = workspace
        .file_name()
        .map(|s| s.to_string_lossy().trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "this folder".to_owned());

    let stack_hint = if workspace.join("Cargo.toml").is_file() {
        Some("Rust".to_owned())
    } else if workspace.join("tsconfig.json").is_file() {
        Some("TypeScript".to_owned())
    } else if workspace.join("package.json").is_file() {
        Some("JavaScript".to_owned())
    } else if workspace.join("pyproject.toml").is_file()
        || workspace.join("requirements.txt").is_file()
    {
        Some("Python".to_owned())
    } else if workspace.join("go.mod").is_file() {
        Some("Go".to_owned())
    } else {
        None
    };

    let dirty_count = dirty_files.len();
    let dirty_sample = dirty_files.first().and_then(|rel| {
        Path::new(rel)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
    });

    WorkspaceHints {
        folder_name,
        stack_hint,
        dirty_count,
        dirty_sample,
    }
}

/// Generates concise, workspace-grounded composer prompts from local hints.
pub fn build_prompts(hints: &WorkspaceHints) -> Vec<String> {
    let mut prompts = Vec::with_capacity(5);
    let target = if hints.folder_name == "this folder" {
        "this folder".to_owned()
    } else {
        hints.folder_name.clone()
    };

    if hints.dirty_count > 0 {
        if let Some(sample) = &hints.dirty_sample {
            if hints.dirty_count == 1 {
                prompts.push(format!("Review my uncommitted change in {sample}"));
            } else {
                prompts.push(format!(
                    "Review {} modified files starting with {sample}",
                    hints.dirty_count
                ));
            }
        } else {
            prompts.push(format!(
                "Summarize {} uncommitted changes",
                hints.dirty_count
            ));
        }
    }

    match hints.stack_hint.as_deref() {
        Some("Rust") => {
            prompts.push(format!("Check {target} for panics or failing cargo tests"));
            prompts.push(format!("Explain the module layout in {target}"));
            prompts.push("Trace a bug across Rust modules and propose a minimal fix".to_owned());
        }
        Some(lang) => {
            prompts.push(format!("Find and fix a bug in this {lang} project"));
            prompts.push(format!("Explain how {target} is structured"));
            prompts.push(format!("Add tests for recent {lang} changes"));
        }
        None => {
            prompts.push(format!("Ask Prime Agent to work on {target}"));
            prompts.push(format!("Summarize the files inside {target}"));
            prompts.push("Trace a bug or failing test across files".to_owned());
        }
    }

    prompts.push("Plan a new feature step by step before editing".to_owned());
    prompts
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypePhase {
    Hold,
    Erasing,
    Gap,
    Typing,
}

/// Smooth UTF-8-safe hold -> erase -> gap -> type state machine for rotating composer hints.
#[derive(Clone, Debug)]
pub struct GhostTypewriter {
    prompts: Vec<String>,
    index: usize,
    visible_chars: usize,
    phase: TypePhase,
    elapsed_ms: u64,
}

impl GhostTypewriter {
    pub const HOLD_MS: u64 = 4200;
    pub const ERASE_CHAR_MS: u64 = 26;
    pub const GAP_MS: u64 = 280;
    pub const TYPE_CHAR_MS: u64 = 36;

    pub fn new(prompts: Vec<String>) -> Self {
        let prompts = normalize_prompts(prompts);
        let initial_len = char_len(&prompts[0]);
        Self {
            prompts,
            index: 0,
            visible_chars: initial_len,
            phase: TypePhase::Hold,
            elapsed_ms: 0,
        }
    }

    #[cfg(test)]
    pub fn phase(&self) -> TypePhase {
        self.phase
    }

    /// Replaces the prompt list if it differs from the current one. Returns `true` if updated.
    pub fn set_prompts(&mut self, prompts: Vec<String>) -> bool {
        let prompts = normalize_prompts(prompts);
        if self.prompts == prompts {
            return false;
        }
        self.prompts = prompts;
        self.index = 0;
        self.visible_chars = char_len(&self.prompts[0]);
        self.phase = TypePhase::Hold;
        self.elapsed_ms = 0;
        true
    }

    /// Current displayed slice, always valid UTF-8.
    pub fn visible_text(&self) -> String {
        let full = &self.prompts[self.index % self.prompts.len()];
        full.chars().take(self.visible_chars).collect()
    }

    /// Advances the animation clock. Returns `true` when the displayed string changed.
    pub fn advance(&mut self, delta_ms: u64, reduced_motion: bool) -> bool {
        if reduced_motion || self.prompts.len() <= 1 {
            let full_len = char_len(&self.prompts[self.index]);
            let changed = self.visible_chars != full_len || self.phase != TypePhase::Hold;
            self.visible_chars = full_len;
            self.phase = TypePhase::Hold;
            self.elapsed_ms = 0;
            return changed;
        }

        let before = (self.index, self.visible_chars);
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms);

        loop {
            match self.phase {
                TypePhase::Hold => {
                    if self.elapsed_ms >= Self::HOLD_MS {
                        self.elapsed_ms -= Self::HOLD_MS;
                        self.phase = TypePhase::Erasing;
                    } else {
                        break;
                    }
                }
                TypePhase::Erasing => {
                    if self.visible_chars == 0 {
                        self.phase = TypePhase::Gap;
                    } else if self.elapsed_ms >= Self::ERASE_CHAR_MS {
                        self.elapsed_ms -= Self::ERASE_CHAR_MS;
                        self.visible_chars -= 1;
                    } else {
                        break;
                    }
                }
                TypePhase::Gap => {
                    if self.elapsed_ms >= Self::GAP_MS {
                        self.elapsed_ms -= Self::GAP_MS;
                        self.index = (self.index + 1) % self.prompts.len();
                        self.visible_chars = 0;
                        self.phase = TypePhase::Typing;
                    } else {
                        break;
                    }
                }
                TypePhase::Typing => {
                    let target_len = char_len(&self.prompts[self.index]);
                    if self.visible_chars >= target_len {
                        self.phase = TypePhase::Hold;
                    } else if self.elapsed_ms >= Self::TYPE_CHAR_MS {
                        self.elapsed_ms -= Self::TYPE_CHAR_MS;
                        self.visible_chars += 1;
                    } else {
                        break;
                    }
                }
            }
        }

        before != (self.index, self.visible_chars)
    }

    /// Suggested delay until the next meaningful state change.
    pub fn next_tick_ms(&self, reduced_motion: bool) -> u64 {
        if reduced_motion || self.prompts.len() <= 1 {
            return 2500;
        }
        match self.phase {
            TypePhase::Hold => Self::HOLD_MS.saturating_sub(self.elapsed_ms).clamp(30, 500),
            TypePhase::Erasing => Self::ERASE_CHAR_MS,
            TypePhase::Gap => Self::GAP_MS.saturating_sub(self.elapsed_ms).clamp(30, 280),
            TypePhase::Typing => Self::TYPE_CHAR_MS,
        }
    }
}

fn normalize_prompts(prompts: Vec<String>) -> Vec<String> {
    let filtered: Vec<String> = prompts
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    if filtered.is_empty() {
        vec!["Ask Prime Agent to work on this folder".to_owned()]
    } else {
        filtered
    }
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typewriter_starts_full_then_erases_gaps_types_and_wraps() {
        let mut tw = GhostTypewriter::new(vec!["Hi!".into(), "Ok".into()]);
        assert_eq!(tw.visible_text(), "Hi!");
        assert_eq!(tw.phase(), TypePhase::Hold);

        assert!(!tw.advance(GhostTypewriter::HOLD_MS - 1, false));
        assert!(tw.advance(1 + GhostTypewriter::ERASE_CHAR_MS, false));
        assert_eq!(tw.phase(), TypePhase::Erasing);
        assert_eq!(tw.visible_text(), "Hi");

        tw.advance(GhostTypewriter::ERASE_CHAR_MS * 2, false);
        assert_eq!(tw.visible_text(), "");
        assert_eq!(tw.phase(), TypePhase::Gap);

        tw.advance(
            GhostTypewriter::GAP_MS + GhostTypewriter::TYPE_CHAR_MS,
            false,
        );
        assert_eq!(tw.phase(), TypePhase::Typing);
        assert_eq!(tw.visible_text(), "O");

        tw.advance(GhostTypewriter::TYPE_CHAR_MS, false);
        assert_eq!(tw.visible_text(), "Ok");
        assert_eq!(tw.phase(), TypePhase::Hold);

        // Next cycle wraps cleanly back to prompt 0.
        tw.advance(
            GhostTypewriter::HOLD_MS
                + GhostTypewriter::ERASE_CHAR_MS * 2
                + GhostTypewriter::GAP_MS
                + GhostTypewriter::TYPE_CHAR_MS * 3,
            false,
        );
        assert_eq!(tw.visible_text(), "Hi!");
    }

    #[test]
    fn unicode_and_reduced_motion_are_safe() {
        let mut tw = GhostTypewriter::new(vec!["café — Rust".into(), "🚀 ship".into()]);
        assert_eq!(tw.visible_text(), "café — Rust");

        assert!(!tw.advance(10_000, true));
        assert_eq!(tw.visible_text(), "café — Rust");

        tw.advance(
            GhostTypewriter::HOLD_MS + GhostTypewriter::ERASE_CHAR_MS * 5,
            false,
        );
        let mid = tw.visible_text();
        assert_eq!(mid, "café —");
        assert!(tw.advance(
            GhostTypewriter::ERASE_CHAR_MS * 6
                + GhostTypewriter::GAP_MS
                + GhostTypewriter::TYPE_CHAR_MS,
            false
        ));
        assert_eq!(tw.visible_text(), "🚀");
    }

    #[test]
    fn build_prompts_uses_folder_stack_and_dirty_files() {
        let prompts = build_prompts(&WorkspaceHints {
            folder_name: "prime-desktop".into(),
            stack_hint: Some("Rust".into()),
            dirty_count: 2,
            dirty_sample: Some("shell.rs".into()),
        });
        assert!(
            prompts
                .iter()
                .any(|p| p.contains("shell.rs") && p.contains("2"))
        );
        assert!(
            prompts
                .iter()
                .any(|p| p.contains("prime-desktop") && p.contains("cargo"))
        );
    }
}
