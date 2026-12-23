use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use pad_core::draft_store::canonical_workspace_key;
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
const LOCK_MAX_ATTEMPTS: usize = 100;
const LOCK_RETRY_SLEEP: Duration = Duration::from_millis(5);
const LOCK_STALE_AGE: Duration = Duration::from_secs(5);
const FS_RETRY_MAX_ATTEMPTS: usize = 20;
const FS_RETRY_SLEEP: Duration = Duration::from_millis(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetireOutcome {
    Retired,
    AlreadyAbsent,
    SkippedNewerOnDisk,
}

fn fingerprint_bytes(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

struct HistoryLock {
    path: PathBuf,
}

impl Drop for HistoryLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn acquire_lock(dir: &Path, key: &str) -> io::Result<HistoryLock> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{key}.lock"));
    for attempt in 0..LOCK_MAX_ATTEMPTS {
        match OpenOptions::new().create_new(true).write(true).open(&path) {
            Ok(mut file) => {
                let _ = write!(file, "{}", std::process::id());
                return Ok(HistoryLock { path });
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                if let Ok(meta) = fs::metadata(&path)
                    && let Ok(modified) = meta.modified()
                    && modified.elapsed().unwrap_or_default() > LOCK_STALE_AGE
                {
                    let _ = fs::remove_file(&path);
                    continue;
                }
                if attempt + 1 < LOCK_MAX_ATTEMPTS {
                    thread::sleep(LOCK_RETRY_SLEEP);
                }
            }
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "timed out acquiring session history lock",
    ))
}

fn rename_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    for attempt in 0..FS_RETRY_MAX_ATTEMPTS {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(err)
                if cfg!(windows)
                    && matches!(
                        err.kind(),
                        io::ErrorKind::PermissionDenied | io::ErrorKind::AlreadyExists
                    )
                    && attempt + 1 < FS_RETRY_MAX_ATTEMPTS =>
            {
                let _ = File::open(to);
                thread::sleep(FS_RETRY_SLEEP);
            }
            Err(err) => return Err(err),
        }
    }
    fs::rename(from, to)
}

fn remove_with_retry(path: &Path) -> io::Result<()> {
    for attempt in 0..FS_RETRY_MAX_ATTEMPTS {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err)
                if cfg!(windows)
                    && err.kind() == io::ErrorKind::PermissionDenied
                    && attempt + 1 < FS_RETRY_MAX_ATTEMPTS =>
            {
                thread::sleep(FS_RETRY_SLEEP);
            }
            Err(err) => return Err(err),
        }
    }
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

#[derive(Serialize, Deserialize)]
pub struct History {
    pub key: String,
    pub workspace: PathBuf,
    pub resume: Option<String>,
    pub turns: Vec<Turn>,
    /// Monotonic local revision incremented on every save for cross-window CAS retirement.
    #[serde(default)]
    pub revision: u64,
    /// True when this record is known to have been loaded from or saved to disk (not serialized).
    #[serde(skip)]
    pub loaded_from_disk: bool,
    /// FNV-1a fingerprint of the raw JSON bytes last loaded or written (not serialized).
    #[serde(skip)]
    pub disk_fingerprint: Option<u64>,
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
            revision: 0,
            loaded_from_disk: false,
            disk_fingerprint: None,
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
                    history.loaded_from_disk = true;
                    history.disk_fingerprint = Some(fingerprint_bytes(&bytes));
                    sessions.push(history);
                }
                Err(error) => skipped.push(format!("{name}: {error}")),
            }
        }
        Ok((sessions, skipped))
    }

    pub fn save(&mut self, turns: &[Turn], pickers: &Pickers, ledger: &Ledger, draft: &str) -> io::Result<()> {
        self.save_to(&directory()?, turns, pickers, ledger, draft)
    }

    pub fn save_to(
        &mut self,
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
            revision: u64,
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
        let _lock = acquire_lock(dir, &self.key)?;
        let target = dir.join(format!("{}.json", self.key));
        let disk_rev = match fs::read(&target) {
            Ok(bytes) => serde_json::from_slice::<Self>(&bytes).map_or(0, |h| h.revision),
            Err(err) if err.kind() == io::ErrorKind::NotFound => 0,
            Err(_) => 0,
        };
        let next_rev = self.revision.max(disk_rev).saturating_add(1);
        let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
        let temporary = dir.join(format!("{}.{}.{seq}.tmp", self.key, std::process::id()));
        let data = serde_json::to_vec(&Stored {
            key: &self.key,
            workspace: &self.workspace,
            resume: &self.resume,
            turns,
            revision: next_rev,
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
            rename_with_retry(&temporary, &target)
        })();
        if res.is_err() {
            let _ = fs::remove_file(&temporary);
        } else {
            self.revision = next_rev;
            self.loaded_from_disk = true;
            self.disk_fingerprint = Some(fingerprint_bytes(&data));
        }
        res
    }

    /// Safely removes a stale empty session file under lock after verifying the on-disk record
    /// has not been concurrently updated with a newer revision, different bytes, turns, plan,
    /// link, or another workspace's data.
    pub fn retire_if_stale(&mut self) -> io::Result<RetireOutcome> {
        self.retire_if_stale_in(&directory()?)
    }

    pub fn retire_if_stale_in(&mut self, dir: &Path) -> io::Result<RetireOutcome> {
        let _lock = acquire_lock(dir, &self.key)?;
        let target = dir.join(format!("{}.json", self.key));
        let bytes = match fs::read(&target) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                self.loaded_from_disk = false;
                self.disk_fingerprint = None;
                return Ok(RetireOutcome::AlreadyAbsent);
            }
            Err(err) => return Err(err),
        };
        let on_disk: Self = serde_json::from_slice(&bytes)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        if canonical_workspace_key(&on_disk.workspace) != canonical_workspace_key(&self.workspace) {
            return Ok(RetireOutcome::SkippedNewerOnDisk);
        }
        if on_disk.revision > self.revision {
            return Ok(RetireOutcome::SkippedNewerOnDisk);
        }
        if let Some(expected_fp) = self.disk_fingerprint
            && fingerprint_bytes(&bytes) != expected_fp
        {
            return Ok(RetireOutcome::SkippedNewerOnDisk);
        }
        if !on_disk.turns.is_empty() || on_disk.plan.is_some() || on_disk.link.is_some() {
            return Ok(RetireOutcome::SkippedNewerOnDisk);
        }
        remove_with_retry(&target)?;
        self.loaded_from_disk = false;
        self.disk_fingerprint = None;
        Ok(RetireOutcome::Retired)
    }
}

impl History {
    /// Deletes this session's history file (nothing to do when it was never saved).
    pub fn delete(&mut self) -> io::Result<()> {
        let dir = directory()?;
        let _lock = acquire_lock(&dir, &self.key)?;
        remove_with_retry(&dir.join(format!("{}.json", self.key)))?;
        self.loaded_from_disk = false;
        self.disk_fingerprint = None;
        Ok(())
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

    #[test]
    fn pin_empty_restart_unpin_restart_twice_retires_stale_file() {
        let dir = scratch("unpin_cycle");
        let ws = PathBuf::from(r"D:\repo");
        let mut h = History::new(ws.clone());
        h.meta.toggle_pin();
        assert!(h.should_persist(&[], ""));
        h.save_to(&dir, &[], &Pickers::default(), &Ledger::default(), "")
            .unwrap();
        assert!(h.loaded_from_disk);
        let key = h.key.clone();

        // Restart #1: reloads pinned empty session.
        let (mut loaded1, _) = History::read_all_from(&dir).unwrap();
        assert_eq!(loaded1.len(), 1);
        assert_eq!(loaded1[0].key, key);
        assert!(loaded1[0].meta.pinned);
        assert!(loaded1[0].loaded_from_disk);

        // Unpin removes the last persistence reason -> retire stale file safely.
        loaded1[0].meta.toggle_pin();
        assert!(!loaded1[0].should_persist(&[], ""));
        assert_eq!(loaded1[0].retire_if_stale_in(&dir).unwrap(), RetireOutcome::Retired);
        assert!(!loaded1[0].loaded_from_disk);
        assert!(!dir.join(format!("{key}.json")).exists());

        // Restart #2 and #3: session stays gone with zero ghost files.
        let (loaded2, skipped2) = History::read_all_from(&dir).unwrap();
        assert!(loaded2.is_empty());
        assert!(skipped2.is_empty());
        let (loaded3, skipped3) = History::read_all_from(&dir).unwrap();
        assert!(loaded3.is_empty());
        assert!(skipped3.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn retire_rejects_concurrent_newer_write_and_protects_meaningful_data() {
        let dir = scratch("retire_cas");
        let ws = PathBuf::from(r"D:\repo");
        let mut win_a = History::new(ws.clone());
        win_a.meta.toggle_pin();
        win_a
            .save_to(&dir, &[], &Pickers::default(), &Ledger::default(), "")
            .unwrap();
        let (mut loaded, _) = History::read_all_from(&dir).unwrap();
        let mut win_b = History::read_all_from(&dir).unwrap().0.pop().unwrap();
        win_a = loaded.pop().unwrap();

        // Window B adds a title and saves a newer revision.
        win_b.meta.rename("Kept by Window B");
        win_b
            .save_to(&dir, &[], &Pickers::default(), &Ledger::default(), "")
            .unwrap();

        // Window A unpins its stale snapshot; retirement MUST refuse to delete Window B's write.
        win_a.meta.toggle_pin();
        assert_eq!(
            win_a.retire_if_stale_in(&dir).unwrap(),
            RetireOutcome::SkippedNewerOnDisk
        );
        let (after, _) = History::read_all_from(&dir).unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].meta.title.as_deref(), Some("Kept by Window B"));

        // Different workspace guard.
        let mut wrong_ws = after[0].clone_meta_stub_for_test(PathBuf::from(r"D:\other-repo"));
        assert_eq!(
            wrong_ws.retire_if_stale_in(&dir).unwrap(),
            RetireOutcome::SkippedNewerOnDisk
        );

        let _ = fs::remove_dir_all(&dir);
    }

    impl History {
        fn clone_meta_stub_for_test(&self, workspace: PathBuf) -> Self {
            Self {
                key: self.key.clone(),
                workspace,
                resume: self.resume.clone(),
                turns: Vec::new(),
                revision: self.revision,
                loaded_from_disk: self.loaded_from_disk,
                disk_fingerprint: self.disk_fingerprint,
                pane: PaneTabs::default(),
                meta: self.meta.clone(),
                pickers: Pickers::default(),
                ledger: Ledger::default(),
                draft: String::new(),
                permission_mode: None,
                plan: None,
                project_id: None,
                link: None,
            }
        }
    }

    #[test]
    fn retire_preserves_corrupt_file_and_reports_error() {
        let dir = scratch("retire_corrupt");
        let mut h = History::new(PathBuf::from(r"D:\repo"));
        h.loaded_from_disk = true;
        let path = dir.join(format!("{}.json", h.key));
        fs::write(&path, b"{broken json").unwrap();
        assert!(h.retire_if_stale_in(&dir).is_err());
        assert!(path.exists(), "corrupt file must not be deleted by stale retirement");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn retire_never_deletes_history_with_turns_plan_or_link() {
        let dir = scratch("retire_meaningful");
        let ws = PathBuf::from(r"D:\repo");
        let mut with_plan = History::new(ws.clone());
        with_plan.plan = Some(PlanState {
            title: Some("Task".into()),
            steps: Vec::new(),
        });
        with_plan
            .save_to(&dir, &[], &Pickers::default(), &Ledger::default(), "")
            .unwrap();
        assert_eq!(
            with_plan.retire_if_stale_in(&dir).unwrap(),
            RetireOutcome::SkippedNewerOnDisk
        );
        assert!(dir.join(format!("{}.json", with_plan.key)).exists());

        let mut with_link = History::new(ws);
        with_link.link = Some(SessionLink {
            parent_key: "p".into(),
            parent_session_id: None,
            root_key: "r".into(),
            kind: crate::session_link::SessionLinkKind::Handoff,
            parent_title: Some("Parent".into()),
            source_turn_id: None,
            source_git_sha: None,
            phase_label: None,
            created_at_ms: 1,
        });
        with_link
            .save_to(&dir, &[], &Pickers::default(), &Ledger::default(), "")
            .unwrap();
        assert_eq!(
            with_link.retire_if_stale_in(&dir).unwrap(),
            RetireOutcome::SkippedNewerOnDisk
        );
        assert!(dir.join(format!("{}.json", with_link.key)).exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
