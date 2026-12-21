use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    app_mcp::tools::PlanState,
    config::Pickers,
    context_info::Ledger,
    conversation::Turn,
    pane_tabs::PaneTabs,
    session_link::SessionLink,
    threads::Meta,
};

static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize, Deserialize)]
pub struct History {
    pub key: String,
    pub workspace: PathBuf,
    pub resume: Option<String>,
    pub turns: Vec<Turn>,
    /// The right pane's tabs for this session (files from before tabs get the default).
    #[serde(default)]
    pub pane: PaneTabs,
    /// The sidebar's name, pin, archive and unread marks (src/threads.rs).
    #[serde(default)]
    pub meta: Meta,
    /// Cached model and effort options so reopened sessions never open with an empty picker.
    #[serde(default)]
    pub pickers: Pickers,
    /// Cached context window usage and compactions for this session.
    #[serde(default)]
    pub ledger: Ledger,
    /// Unsent composer draft text saved per session.
    #[serde(default)]
    pub draft: String,
    /// User-selected permission mode (`ask` / `auto_edit` / `plan_only` / `full_auto`).
    #[serde(default)]
    pub permission_mode: Option<String>,
    /// Live interactive task checklist for this session.
    #[serde(default)]
    pub plan: Option<PlanState>,
    /// Associated project identifier / workspace key.
    #[serde(default)]
    pub project_id: Option<String>,
    /// Parent/child continuity metadata when started from "Continue in linked session".
    #[serde(default)]
    pub link: Option<SessionLink>,
}

impl History {
    pub fn new(workspace: PathBuf) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
        Self {
            key: format!("{timestamp:020}-{}-{seq}", std::process::id()),
            workspace,
            resume: None,
            turns: Vec::new(),
            pane: PaneTabs::default(),
            meta: Meta::default(),
            pickers: Pickers::default(),
            ledger: Ledger::default(),
            draft: String::new(),
            permission_mode: None,
            plan: None,
            project_id: None,
            link: None,
        }
    }

    /// True when the session holds user-meaningful state that should survive restarts. Untouched
    /// empty 0-turn shells and unsent drafts never create empty session files in `sessions/`.
    pub fn should_persist(&self, turns: &[Turn], _draft: &str) -> bool {
        !turns.is_empty()
            || self.meta.title.is_some()
            || self.meta.pinned
            || self.meta.archived
            || self.plan.is_some()
            || self.link.is_some()
    }

    /// Reads all readable sessions from `%LOCALAPPDATA%\Prime Agent Desktop\sessions`, isolating
    /// individual corrupt files instead of discarding healthy history.
    pub fn read_all_lenient() -> io::Result<(Vec<Self>, Vec<String>)> {
        Self::read_all_from(&directory()?)
    }

    pub fn read_all_from(dir: &Path) -> io::Result<(Vec<Self>, Vec<String>)> {
        let mut entries = match fs::read_dir(dir) {
            Ok(entries) => entries.collect::<io::Result<Vec<_>>>()?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), Vec::new())),
            Err(error) => return Err(error),
        };
        entries.sort_unstable_by_key(|entry| entry.file_name());
        let mut sessions = Vec::new();
        let mut skipped = Vec::new();
        for entry in entries {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let bytes = match fs::read(&path) {
                Ok(b) => b,
                Err(error) => {
                    skipped.push(format!("{name}: {error}"));
                    continue;
                }
            };
            match serde_json::from_slice::<Self>(&bytes) {
                Ok(mut history) => {
                    history.key = path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    sessions.push(history);
                }
                Err(error) => skipped.push(format!("{name}: {error}")),
            }
        }
        Ok((sessions, skipped))
    }

    pub fn save(&self, turns: &[Turn], pickers: &Pickers, ledger: &Ledger, draft: &str) -> io::Result<()> {
        self.save_to(&directory()?, turns, pickers, ledger, draft)
    }

    pub fn save_to(
        &self,
        dir: &Path,
        turns: &[Turn],
        pickers: &Pickers,
        ledger: &Ledger,
        draft: &str,
    ) -> io::Result<()> {
        #[derive(Serialize)]
        struct Stored<'a> {
            key: &'a str,
            workspace: &'a PathBuf,
            resume: &'a Option<String>,
            turns: &'a [Turn],
            pane: &'a PaneTabs,
            meta: &'a Meta,
            pickers: &'a Pickers,
            ledger: &'a Ledger,
            draft: &'a str,
            permission_mode: &'a Option<String>,
            plan: &'a Option<PlanState>,
            project_id: &'a Option<String>,
            link: &'a Option<SessionLink>,
        }
        fs::create_dir_all(dir)?;
        let target = dir.join(format!("{}.json", self.key));
        let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
        let temporary = dir.join(format!("{}.{}.{seq}.tmp", self.key, std::process::id()));
        let data = serde_json::to_vec(&Stored {
            key: &self.key,
            workspace: &self.workspace,
            resume: &self.resume,
            turns,
            pane: &self.pane,
            meta: &self.meta,
            pickers,
            ledger,
            draft,
            permission_mode: &self.permission_mode,
            plan: &self.plan,
            project_id: &self.project_id,
            link: &self.link,
        })?;
        let res = (|| -> io::Result<()> {
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary)?;
            file.write_all(&data)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, &target)
        })();
        if res.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        res
    }
}

impl History {
    /// Deletes this session's history file (nothing to do when it was never saved).
    pub fn delete(&self) -> io::Result<()> {
        match fs::remove_file(directory()?.join(format!("{}.json", self.key))) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

fn directory() -> io::Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|dir| dir.join("Prime Agent Desktop").join("sessions"))
        .ok_or_else(|| io::Error::other("Windows local application data is unavailable."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ConfigOption, context_info::Compaction};

    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("pad-session-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unique_keys_and_should_persist_guards_empty_sessions() {
        let dir = PathBuf::from(r"D:\repo");
        let a = History::new(dir.clone());
        let b = History::new(dir);
        assert_ne!(a.key, b.key);
        assert!(!a.should_persist(&[], ""));
        assert!(!a.should_persist(&[], "   \n"));
        assert!(!a.should_persist(&[], "draft note"), "unsent draft must not create an empty 0-turn session");

        let mut titled = History::new(PathBuf::from(r"D:\repo"));
        titled.meta.rename("Custom");
        assert!(titled.should_persist(&[], ""));
    }

    #[test]
    fn corrupt_session_file_does_not_wipe_healthy_history() {
        let dir = scratch("corrupt");
        let mut h = History::new(PathBuf::from(r"D:\repo"));
        h.resume = Some("sess-1".into());
        h.permission_mode = Some("auto_edit".into());
        h.project_id = Some("d:\\repo".into());
        let pickers = Pickers {
            options: vec![ConfigOption {
                id: "model".into(),
                name: "Model".into(),
                category: "model".into(),
                current: "m1".into(),
                options: vec![("m1".into(), "Model One (subq)".into())],
            }],
        };
        let ledger = Ledger {
            compactions: vec![Compaction { tokens_before: Some(12000), summary: Some("ok".into()) }],
            usage: None,
        };
        h.save_to(&dir, &[], &pickers, &ledger, "work in progress").unwrap();
        fs::write(dir.join("00000000000000000001-broken.json"), b"{not valid json").unwrap();

        let (loaded, skipped) = History::read_all_from(&dir).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(skipped.len(), 1);
        assert!(skipped[0].contains("broken.json"));
        assert_eq!(loaded[0].pickers, pickers);
        assert_eq!(loaded[0].ledger, ledger);
        assert_eq!(loaded[0].draft, "work in progress");
        assert_eq!(loaded[0].permission_mode.as_deref(), Some("auto_edit"));
        assert_eq!(loaded[0].project_id.as_deref(), Some("d:\\repo"));

        // Legacy session JSON without new fields still deserializes cleanly.
        fs::write(
            dir.join("legacy.json"),
            r#"{"key":"legacy","workspace":"D:\\repo","resume":null,"turns":[]}"#,
        )
        .unwrap();
        let (loaded2, _) = History::read_all_from(&dir).unwrap();
        assert_eq!(loaded2.len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
