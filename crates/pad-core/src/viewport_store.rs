//! Atomic, revision-aware persistent store for per-conversation reading position, right-pane
//! inspector view state, and intentional transcript expansions, scoped by canonical workspace
//! identity and stable session key.

use std::{
    collections::BTreeMap,
    env,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::draft_store::canonical_workspace_key;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

const SCHEMA_VERSION: u32 = 1;
const LOCK_STALE_AGE: Duration = Duration::from_secs(5);
const LOCK_MAX_ATTEMPTS: usize = 100;
const LOCK_RETRY_SLEEP: Duration = Duration::from_millis(5);
const RENAME_MAX_ATTEMPTS: usize = 8;

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

fn default_review_mode() -> String {
    "working_tree".to_owned()
}

/// Turn-relative transcript reading position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportAnchor {
    pub turn_index: usize,
    #[serde(default)]
    pub offset_in_item_px: f32,
    #[serde(default = "default_follow_tail")]
    pub follow_tail: bool,
}

fn default_follow_tail() -> bool {
    true
}

impl ViewportAnchor {
    /// Clamps this anchor so `turn_index` is in bounds for `turn_count` and `offset_in_item_px`
    /// is finite and non-negative. Returns `None` for empty transcripts.
    pub fn clamped_for_turns(&self, turn_count: usize) -> Option<Self> {
        if turn_count == 0 {
            return None;
        }
        if self.follow_tail {
            return Some(Self {
                turn_index: turn_count - 1,
                offset_in_item_px: 0.0,
                follow_tail: true,
            });
        }
        if self.turn_index >= turn_count {
            return Some(Self {
                turn_index: turn_count - 1,
                offset_in_item_px: 0.0,
                follow_tail: false,
            });
        }
        let offset = if self.offset_in_item_px.is_finite() && self.offset_in_item_px > 0.0 {
            self.offset_in_item_px
        } else {
            0.0
        };
        Some(Self {
            turn_index: self.turn_index,
            offset_in_item_px: offset,
            follow_tail: false,
        })
    }
}

/// Per-conversation right-pane inspector view state (tab contents, filter, selection, preview).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectorViewState {
    #[serde(default)]
    pub files_query: String,
    #[serde(default = "default_review_mode")]
    pub review_mode: String,
    #[serde(default)]
    pub selected_review_file: Option<String>,
    #[serde(default)]
    pub selected_turn_cp: Option<usize>,
    #[serde(default)]
    pub preview_rel_path: Option<String>,
    #[serde(default)]
    pub preview_line: Option<usize>,
    #[serde(default)]
    pub preview_raw: bool,
    #[serde(default)]
    pub expanded_subagents: Vec<String>,
    #[serde(default)]
    pub context_scroll_px: f32,
}

impl Default for InspectorViewState {
    fn default() -> Self {
        Self {
            files_query: String::new(),
            review_mode: default_review_mode(),
            selected_review_file: None,
            selected_turn_cp: None,
            preview_rel_path: None,
            preview_line: None,
            preview_raw: false,
            expanded_subagents: Vec::new(),
            context_scroll_px: 0.0,
        }
    }
}

/// Per-conversation intentional expansion overrides for transcript groups, tools, code blocks,
/// and the live plan strip.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpansionState {
    /// Explicit open/closed overrides keyed by `"{turn}:{first_step}"`.
    #[serde(default)]
    pub group_overrides: BTreeMap<String, bool>,
    /// Long activity groups unfolded completely, keyed by `"{turn}:{first_step}"`.
    #[serde(default)]
    pub full_groups: Vec<String>,
    /// Full-output tool drawers expanded by the user.
    #[serde(default)]
    pub expanded_tools: Vec<String>,
    /// Session-relative expanded fenced code block keys (leading `"{turn}:"`).
    #[serde(default)]
    pub expanded_code_blocks: Vec<String>,
    #[serde(default)]
    pub plan_collapsed: bool,
    #[serde(default)]
    pub plan_minimized: bool,
}

impl ExpansionState {
    pub fn group_key(turn: usize, first_step: usize) -> String {
        format!("{turn}:{first_step}")
    }

    pub fn parse_group_key(key: &str) -> Option<(usize, usize)> {
        let (turn_s, step_s) = key.split_once(':')?;
        Some((turn_s.parse().ok()?, step_s.parse().ok()?))
    }

    fn parse_leading_turn(key: &str) -> Option<usize> {
        key.split(':').next()?.parse().ok()
    }

    /// Removes expansion entries belonging to turns at or after `turn_index`.
    pub fn prune_from_turn(&mut self, turn_index: usize) {
        self.group_overrides
            .retain(|k, _| Self::parse_leading_turn(k).is_none_or(|t| t < turn_index));
        self.full_groups
            .retain(|k| Self::parse_leading_turn(k).is_none_or(|t| t < turn_index));
        self.expanded_tools
            .retain(|k| Self::parse_leading_turn(k).is_none_or(|t| t < turn_index));
        self.expanded_code_blocks
            .retain(|k| Self::parse_leading_turn(k).is_none_or(|t| t < turn_index));
    }
}

/// Persisted reading-position, inspector, and expansion record with OCC revision metadata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportRecord {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub workspace: String,
    pub session_key: String,
    #[serde(default)]
    pub anchor: Option<ViewportAnchor>,
    #[serde(default)]
    pub inspector: InspectorViewState,
    #[serde(default)]
    pub expansion: ExpansionState,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub writer_id: String,
    #[serde(default)]
    pub updated_ms: u64,
}

/// Result of a revision-guarded viewport persistence attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewportSaveOutcome {
    Saved { revision: u64 },
    RejectedStale { current_revision: u64 },
}

/// File-backed, per-slot locked, atomic viewport & reading-state store.
#[derive(Clone, Debug)]
pub struct ViewportStore {
    dir: PathBuf,
}

impl ViewportStore {
    /// Creates a store rooted at an explicit directory (used in tests and isolated profiles).
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Default per-user store directory (`%LOCALAPPDATA%\Prime Agent Desktop\viewport`).
    pub fn default_dir() -> io::Result<PathBuf> {
        env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|dir| dir.join("Prime Agent Desktop").join("viewport"))
            .ok_or_else(|| io::Error::other("Windows local application data is unavailable."))
    }

    pub fn open_default() -> io::Result<Self> {
        Ok(Self::new(Self::default_dir()?))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn slot_stem(workspace: &Path, session_key: &str) -> String {
        let ws = canonical_workspace_key(workspace);
        let tag = format!("viewport\0{ws}\0{session_key}");
        let h1 = fnv1a_64(tag.as_bytes(), 0xcbf2_9ce4_8422_2325);
        let h2 = fnv1a_64(tag.as_bytes(), 0x8422_2325_cbf2_9ce4);
        format!("viewport-{h1:016x}{h2:016x}")
    }

    fn slot_path(&self, workspace: &Path, session_key: &str) -> PathBuf {
        self.dir
            .join(format!("{}.json", Self::slot_stem(workspace, session_key)))
    }

    fn lock_path(&self, workspace: &Path, session_key: &str) -> PathBuf {
        self.dir
            .join(format!("{}.lock", Self::slot_stem(workspace, session_key)))
    }

    fn acquire_lock(&self, workspace: &Path, session_key: &str) -> io::Result<SlotLock> {
        fs::create_dir_all(&self.dir)?;
        let path = self.lock_path(workspace, session_key);
        for attempt in 0..LOCK_MAX_ATTEMPTS {
            match OpenOptions::new().create_new(true).write(true).open(&path) {
                Ok(mut file) => {
                    let _ = write!(file, "{}", std::process::id());
                    return Ok(SlotLock { path });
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
            "timed out acquiring viewport slot lock",
        ))
    }

    fn read_slot_unlocked(&self, path: &Path) -> io::Result<Option<ViewportRecord>> {
        match fs::read(path) {
            Ok(bytes) => match serde_json::from_slice::<ViewportRecord>(&bytes) {
                Ok(rec) => Ok(Some(rec)),
                // Corrupt single viewport file must never crash startup or affect siblings.
                Err(_) => Ok(None),
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn write_atomic(&self, target: &Path, bytes: &[u8]) -> io::Result<()> {
        let stem = target
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("viewport");
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .dir
            .join(format!("{stem}.{}.{seq}.tmp", std::process::id()));
        let write_result = (|| -> io::Result<()> {
            let mut file = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            rename_with_retry(&tmp, target)
        })();
        if write_result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        write_result
    }

    /// Loads the latest persisted viewport record for `(workspace, session_key)`.
    /// Corrupt or missing files return `Ok(None)` without mutating disk.
    pub fn load(&self, workspace: &Path, session_key: &str) -> io::Result<Option<ViewportRecord>> {
        self.read_slot_unlocked(&self.slot_path(workspace, session_key))
    }

    /// Atomically saves a viewport record if and only if
    /// `expected_base_revision >= on_disk_revision`. Never overwrites a newer revision.
    #[allow(clippy::too_many_arguments)]
    pub fn save(
        &self,
        workspace: &Path,
        session_key: &str,
        anchor: Option<ViewportAnchor>,
        mut inspector: InspectorViewState,
        expansion: ExpansionState,
        expected_base_revision: u64,
        writer_id: &str,
    ) -> io::Result<ViewportSaveOutcome> {
        let _lock = self.acquire_lock(workspace, session_key)?;
        let path = self.slot_path(workspace, session_key);
        let current = self.read_slot_unlocked(&path)?;
        let current_rev = current.as_ref().map_or(0, |r| r.revision);
        if expected_base_revision < current_rev {
            return Ok(ViewportSaveOutcome::RejectedStale {
                current_revision: current_rev,
            });
        }
        if !inspector.context_scroll_px.is_finite() || inspector.context_scroll_px < 0.0 {
            inspector.context_scroll_px = 0.0;
        }
        let next_rev = current_rev.max(expected_base_revision).saturating_add(1);
        let record = ViewportRecord {
            schema_version: SCHEMA_VERSION,
            workspace: canonical_workspace_key(workspace),
            session_key: session_key.to_owned(),
            anchor,
            inspector,
            expansion,
            revision: next_rev,
            writer_id: writer_id.to_owned(),
            updated_ms: now_ms(),
        };
        let bytes = serde_json::to_vec(&record)?;
        self.write_atomic(&path, &bytes)?;
        Ok(ViewportSaveOutcome::Saved { revision: next_rev })
    }

    /// Removes the persisted slot for `(workspace, session_key)` when a conversation is deleted.
    /// Acquires the slot lock and retries transient Windows sharing violations.
    pub fn delete_slot(&self, workspace: &Path, session_key: &str) -> io::Result<()> {
        let _lock = match self.acquire_lock(workspace, session_key) {
            Ok(lock) => Some(lock),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        let path = self.slot_path(workspace, session_key);
        for attempt in 0..RENAME_MAX_ATTEMPTS {
            match fs::remove_file(&path) {
                Ok(()) => return Ok(()),
                Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(err)
                    if cfg!(windows)
                        && err.kind() == io::ErrorKind::PermissionDenied
                        && attempt + 1 < RENAME_MAX_ATTEMPTS =>
                {
                    thread::sleep(LOCK_RETRY_SLEEP);
                }
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

struct SlotLock {
    path: PathBuf,
}

impl Drop for SlotLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn rename_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    for attempt in 0..RENAME_MAX_ATTEMPTS {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(err)
                if cfg!(windows)
                    && matches!(
                        err.kind(),
                        io::ErrorKind::PermissionDenied | io::ErrorKind::AlreadyExists
                    )
                    && attempt + 1 < RENAME_MAX_ATTEMPTS =>
            {
                let _ = File::open(to);
                thread::sleep(Duration::from_millis(5 * (attempt as u64 + 1)));
            }
            Err(err) => return Err(err),
        }
    }
    fs::rename(from, to)
}

fn fnv1a_64(bytes: &[u8], seed: u64) -> u64 {
    let mut hash = seed;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "pad-viewport-{tag}-{}-{}",
            std::process::id(),
            TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn round_trip_and_canonical_workspace_key() {
        let dir = scratch_dir("roundtrip");
        let store = ViewportStore::new(dir.clone());
        let ws_a = Path::new(r"D:\Work\Repo\");
        let ws_b = Path::new(r"\\?\d:/work/repo");

        let anchor = Some(ViewportAnchor {
            turn_index: 2,
            offset_in_item_px: 145.5,
            follow_tail: false,
        });
        let inspector = InspectorViewState {
            files_query: "shell".into(),
            review_mode: "turn_changes".into(),
            selected_review_file: Some("src/shell.rs".into()),
            selected_turn_cp: Some(1),
            preview_rel_path: Some("README.md".into()),
            preview_line: Some(42),
            preview_raw: true,
            expanded_subagents: vec!["sub-1".into()],
            context_scroll_px: 64.0,
        };
        let mut expansion = ExpansionState::default();
        expansion
            .group_overrides
            .insert(ExpansionState::group_key(1, 0), false);
        expansion.full_groups.push(ExpansionState::group_key(2, 1));
        expansion.expanded_tools.push("0:2".into());
        expansion.expanded_code_blocks.push("2:code:0".into());
        expansion.plan_collapsed = true;
        expansion.plan_minimized = false;

        let out = store
            .save(
                ws_a,
                "sess-1",
                anchor.clone(),
                inspector.clone(),
                expansion.clone(),
                0,
                "win-a",
            )
            .unwrap();
        assert_eq!(out, ViewportSaveOutcome::Saved { revision: 1 });

        let loaded = store.load(ws_b, "sess-1").unwrap().unwrap();
        assert_eq!(loaded.revision, 1);
        assert_eq!(loaded.anchor, anchor);
        assert_eq!(loaded.inspector, inspector);
        assert_eq!(loaded.expansion, expansion);

        // Stale writer with base 0 must be rejected without clobbering rev 1.
        let stale = store
            .save(
                ws_a,
                "sess-1",
                None,
                InspectorViewState::default(),
                ExpansionState::default(),
                0,
                "win-b",
            )
            .unwrap();
        assert_eq!(
            stale,
            ViewportSaveOutcome::RejectedStale {
                current_revision: 1
            }
        );
        assert_eq!(store.load(ws_a, "sess-1").unwrap().unwrap().revision, 1);

        store.delete_slot(ws_b, "sess-1").unwrap();
        assert!(store.load(ws_a, "sess-1").unwrap().is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_slot_and_leftover_tmp_do_not_affect_healthy_siblings() {
        let dir = scratch_dir("corrupt");
        let store = ViewportStore::new(dir.clone());
        let ws = Path::new(r"D:\Work\Repo");

        let corrupt_path = store.slot_path(ws, "bad");
        fs::write(&corrupt_path, b"{not json").unwrap();
        fs::write(dir.join("viewport-stray.123.0.tmp"), b"partial").unwrap();

        assert!(store.load(ws, "bad").unwrap().is_none());
        let ok = store
            .save(
                ws,
                "good",
                Some(ViewportAnchor {
                    turn_index: 0,
                    offset_in_item_px: 10.0,
                    follow_tail: false,
                }),
                InspectorViewState::default(),
                ExpansionState::default(),
                0,
                "win-a",
            )
            .unwrap();
        assert_eq!(ok, ViewportSaveOutcome::Saved { revision: 1 });
        assert_eq!(store.load(ws, "good").unwrap().unwrap().revision, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn anchor_clamping_and_expansion_pruning() {
        let a = ViewportAnchor {
            turn_index: 9,
            offset_in_item_px: f32::NAN,
            follow_tail: false,
        };
        assert_eq!(a.clamped_for_turns(0), None);
        assert_eq!(
            a.clamped_for_turns(4),
            Some(ViewportAnchor {
                turn_index: 3,
                offset_in_item_px: 0.0,
                follow_tail: false,
            })
        );
        let b = ViewportAnchor {
            turn_index: 1,
            offset_in_item_px: -5.0,
            follow_tail: false,
        };
        assert_eq!(
            b.clamped_for_turns(4),
            Some(ViewportAnchor {
                turn_index: 1,
                offset_in_item_px: 0.0,
                follow_tail: false,
            })
        );

        let mut exp = ExpansionState::default();
        exp.group_overrides.insert("0:0".into(), true);
        exp.group_overrides.insert("2:1".into(), false);
        exp.full_groups = vec!["1:0".into(), "3:2".into()];
        exp.expanded_tools = vec!["0:1".into(), "2:0".into()];
        exp.expanded_code_blocks = vec!["1:code:0".into(), "2:code:0".into()];
        exp.prune_from_turn(2);
        assert!(exp.group_overrides.contains_key("0:0"));
        assert!(!exp.group_overrides.contains_key("2:1"));
        assert_eq!(exp.full_groups, vec!["1:0".to_owned()]);
        assert_eq!(exp.expanded_tools, vec!["0:1".to_owned()]);
        assert_eq!(exp.expanded_code_blocks, vec!["1:code:0".to_owned()]);
    }
}
