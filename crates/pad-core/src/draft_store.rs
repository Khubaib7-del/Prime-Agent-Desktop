//! Atomic, revision-aware persistent store for unsent composer drafts, caret positions, and
//! text selections scoped by canonical workspace identity and conversation target.

use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

const SCHEMA_VERSION: u32 = 1;
const LOCK_STALE_AGE: Duration = Duration::from_secs(5);
const LOCK_MAX_ATTEMPTS: usize = 100;
const LOCK_RETRY_SLEEP: Duration = Duration::from_millis(5);
const RENAME_MAX_ATTEMPTS: usize = 8;

/// Identifies which composer inside a workspace owns a draft slot.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "key", rename_all = "snake_case")]
pub enum DraftTarget {
    /// A persisted conversation identified by its stable session key.
    Conversation(String),
    /// The transient 0-turn New chat composer for a workspace (never creates an empty session).
    NewChat,
}

/// Persisted draft record with revision metadata for optimistic concurrency control.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftRecord {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub workspace: String,
    pub target: DraftTarget,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub selection_start: usize,
    #[serde(default)]
    pub selection_end: usize,
    #[serde(default)]
    pub selection_reversed: bool,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub writer_id: String,
    #[serde(default)]
    pub updated_ms: u64,
}

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

impl DraftRecord {
    /// Clamps and snaps stored UTF-8 byte offsets to safe char boundaries for `self.text`,
    /// guaranteeing `start <= end <= text.len()` and `reversed == false` when collapsed.
    pub fn normalized_selection(&self) -> (Range<usize>, bool) {
        normalize_selection(
            &self.text,
            self.selection_start..self.selection_end,
            self.selection_reversed,
        )
    }
}

/// Clamps `selection` to valid UTF-8 character boundaries within `text`, orders `start <= end`,
/// and clears `reversed` when the range is collapsed to a caret.
pub fn normalize_selection(
    text: &str,
    selection: Range<usize>,
    reversed: bool,
) -> (Range<usize>, bool) {
    let start = clamp_char_boundary(text, selection.start);
    let end = clamp_char_boundary(text, selection.end);
    let (lo, hi) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    (lo..hi, reversed && lo < hi)
}

fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut i = offset.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Canonicalizes Windows and POSIX workspace paths so formatting differences (`/` vs `\`,
/// trailing slashes, duplicate separators, `\\?\` verbatim prefixes, and Windows casing) map
/// to a single draft slot key.
pub fn canonical_workspace_key(path: &Path) -> String {
    let raw_os = path.to_string_lossy();
    let mut s = raw_os.replace('/', "\\");
    let mut is_unc = false;
    if let Some(rest) = s.strip_prefix("\\\\?\\UNC\\") {
        s = format!("\\\\{rest}");
        is_unc = true;
    } else if let Some(rest) = s.strip_prefix("\\\\?\\unc\\") {
        s = format!("\\\\{rest}");
        is_unc = true;
    } else if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_owned();
    } else if s.starts_with("\\\\") {
        is_unc = true;
    }

    // Collapse repeated internal separators while keeping the leading `\\` for UNC paths.
    let body = if is_unc { &s[2..] } else { s.as_str() };
    let mut collapsed = String::with_capacity(s.len());
    if is_unc {
        collapsed.push_str("\\\\");
    }
    let mut prev_sep = false;
    for ch in body.chars() {
        if ch == '\\' {
            if !prev_sep {
                collapsed.push('\\');
                prev_sep = true;
            }
        } else {
            collapsed.push(ch);
            prev_sep = false;
        }
    }

    // Trim trailing separators while preserving drive root (`C:\`) and POSIX/root (`\` or `/`).
    while collapsed.ends_with('\\') {
        let keep_root =
            collapsed.len() == 1 || (collapsed.len() == 3 && collapsed.as_bytes()[1] == b':');
        if keep_root {
            break;
        }
        collapsed.pop();
    }

    if cfg!(windows) {
        collapsed.to_ascii_lowercase()
    } else {
        collapsed.replace('\\', "/")
    }
}

/// Result of a revision-guarded draft persistence attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved { revision: u64 },
    Cleared { revision: u64 },
    RejectedStale { current_revision: u64 },
}

/// File-backed, per-slot locked, atomic draft store.
#[derive(Clone, Debug)]
pub struct DraftStore {
    dir: PathBuf,
}

impl DraftStore {
    /// Creates a store rooted at an explicit directory (used in tests and isolated profiles).
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Default per-user store directory (`%LOCALAPPDATA%\Prime Agent Desktop\drafts`).
    pub fn default_dir() -> io::Result<PathBuf> {
        env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|dir| dir.join("Prime Agent Desktop").join("drafts"))
            .ok_or_else(|| io::Error::other("Windows local application data is unavailable."))
    }

    pub fn open_default() -> io::Result<Self> {
        Ok(Self::new(Self::default_dir()?))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn slot_stem(workspace: &Path, target: &DraftTarget) -> String {
        let ws = canonical_workspace_key(workspace);
        let tag = match target {
            DraftTarget::NewChat => format!("new\0{ws}"),
            DraftTarget::Conversation(key) => format!("conv\0{ws}\0{key}"),
        };
        let h1 = fnv1a_64(tag.as_bytes(), 0xcbf2_9ce4_8422_2325);
        let h2 = fnv1a_64(tag.as_bytes(), 0x8422_2325_cbf2_9ce4);
        format!("draft-{h1:016x}{h2:016x}")
    }

    fn slot_path(&self, workspace: &Path, target: &DraftTarget) -> PathBuf {
        self.dir
            .join(format!("{}.json", Self::slot_stem(workspace, target)))
    }

    fn lock_path(&self, workspace: &Path, target: &DraftTarget) -> PathBuf {
        self.dir
            .join(format!("{}.lock", Self::slot_stem(workspace, target)))
    }

    fn acquire_lock(&self, workspace: &Path, target: &DraftTarget) -> io::Result<SlotLock> {
        fs::create_dir_all(&self.dir)?;
        let path = self.lock_path(workspace, target);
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
            "timed out acquiring draft slot lock",
        ))
    }

    fn read_slot_unlocked(&self, path: &Path) -> io::Result<Option<DraftRecord>> {
        match fs::read(path) {
            Ok(bytes) => match serde_json::from_slice::<DraftRecord>(&bytes) {
                Ok(rec) => Ok(Some(rec)),
                // Corrupt single draft file must never crash startup or overwrite healthy siblings.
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
            .unwrap_or("draft");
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

    /// Loads the latest persisted draft record for `(workspace, target)`.
    /// Corrupt or missing files return `Ok(None)` without mutating disk.
    pub fn load(&self, workspace: &Path, target: &DraftTarget) -> io::Result<Option<DraftRecord>> {
        self.read_slot_unlocked(&self.slot_path(workspace, target))
    }

    /// Atomically saves a draft (or empty-text tombstone) if and only if
    /// `expected_base_revision >= on_disk_revision`. Never overwrites a newer revision.
    pub fn save(
        &self,
        workspace: &Path,
        target: &DraftTarget,
        text: &str,
        selection: Range<usize>,
        reversed: bool,
        expected_base_revision: u64,
        writer_id: &str,
    ) -> io::Result<SaveOutcome> {
        let _lock = self.acquire_lock(workspace, target)?;
        let path = self.slot_path(workspace, target);
        let current = self.read_slot_unlocked(&path)?;
        let current_rev = current.as_ref().map_or(0, |r| r.revision);
        if expected_base_revision < current_rev {
            return Ok(SaveOutcome::RejectedStale {
                current_revision: current_rev,
            });
        }
        let next_rev = current_rev.max(expected_base_revision).saturating_add(1);
        let (norm_sel, norm_rev) = normalize_selection(text, selection, reversed);
        let record = DraftRecord {
            schema_version: SCHEMA_VERSION,
            workspace: canonical_workspace_key(workspace),
            target: target.clone(),
            text: text.to_owned(),
            selection_start: norm_sel.start,
            selection_end: norm_sel.end,
            selection_reversed: norm_rev,
            revision: next_rev,
            writer_id: writer_id.to_owned(),
            updated_ms: now_ms(),
        };
        let bytes = serde_json::to_vec(&record)?;
        self.write_atomic(&path, &bytes)?;
        if text.is_empty() {
            Ok(SaveOutcome::Cleared { revision: next_rev })
        } else {
            Ok(SaveOutcome::Saved { revision: next_rev })
        }
    }

    /// Writes an empty-text tombstone revision so older writers cannot resurrect a cleared draft.
    pub fn clear(
        &self,
        workspace: &Path,
        target: &DraftTarget,
        expected_base_revision: u64,
        writer_id: &str,
    ) -> io::Result<SaveOutcome> {
        self.save(
            workspace,
            target,
            "",
            0..0,
            false,
            expected_base_revision,
            writer_id,
        )
    }

    /// Removes a deleted thread's draft slot file (if present).
    pub fn delete_slot(&self, workspace: &Path, target: &DraftTarget) -> io::Result<()> {
        match fs::remove_file(self.slot_path(workspace, target)) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        }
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
                if attempt + 1 < RENAME_MAX_ATTEMPTS
                    && matches!(
                        err.kind(),
                        io::ErrorKind::PermissionDenied | io::ErrorKind::WouldBlock
                    ) =>
            {
                thread::sleep(Duration::from_millis(5 * (attempt as u64 + 1)));
            }
            Err(err) => return Err(err),
        }
    }
    fs::rename(from, to)
}

fn fnv1a_64(bytes: &[u8], seed: u64) -> u64 {
    let mut hash = seed;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Ensures an existing file can be created/synced without touching callers' paths.
#[allow(dead_code)]
fn _assert_file_sync_used(_: &File) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("pad-draft-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn canonical_workspace_key_unifies_separators_verbatim_and_case() {
        let a = canonical_workspace_key(Path::new(r"D:\Work\App\"));
        let b = canonical_workspace_key(Path::new("D:/Work//App"));
        let c = canonical_workspace_key(Path::new(r"\\?\D:\Work\App\"));
        if cfg!(windows) {
            let d = canonical_workspace_key(Path::new(r"d:\work\app"));
            assert_eq!(a, d);
            assert_eq!(
                canonical_workspace_key(Path::new(r"\\?\UNC\Server\Share\Repo\")),
                canonical_workspace_key(Path::new(r"\\server\share\repo"))
            );
            assert_eq!(canonical_workspace_key(Path::new(r"D:\")), r"d:\");
        }
        assert_eq!(a, b);
        assert_eq!(b, c);
        assert_ne!(
            canonical_workspace_key(Path::new(r"D:\Work\A")),
            canonical_workspace_key(Path::new(r"D:\Work\B"))
        );
    }

    #[test]
    fn unicode_and_corrupted_offsets_clamp_safely_without_panicking() {
        let text = "Hi 日本語 🚀👨‍👩‍👧‍👦 e\u{0301}\nend";
        let emoji_start = text.find('🚀').unwrap();
        let emoji_mid = emoji_start + 2; // invalid UTF-8 byte boundary
        let end_of_cjk = text.find(" 🚀").unwrap();

        let (sel, rev) = normalize_selection(text, emoji_mid..end_of_cjk, true);
        assert!(text.is_char_boundary(sel.start));
        assert!(text.is_char_boundary(sel.end));
        assert_eq!(sel.start, end_of_cjk);
        assert_eq!(sel.end, emoji_start);
        assert!(rev);

        let (sel_oob, rev_oob) = normalize_selection(text, 9999..9999, true);
        assert_eq!(sel_oob, text.len()..text.len());
        assert!(!rev_oob);
    }

    #[test]
    fn atomic_revisions_reject_stale_writer_and_prevent_clear_resurrection() {
        let dir = scratch("revisions");
        let store = DraftStore::new(dir.clone());
        let ws = Path::new(r"D:\Work\Repo");
        let target = DraftTarget::Conversation("sess-1".into());

        // Window A writes rev 1.
        let r1 = store
            .save(ws, &target, "first draft", 5..5, false, 0, "win-a")
            .unwrap();
        assert_eq!(r1, SaveOutcome::Saved { revision: 1 });

        // Window B reads rev 1 and writes rev 2.
        let loaded = store.load(ws, &target).unwrap().unwrap();
        assert_eq!(loaded.revision, 1);
        let r2 = store
            .save(
                ws,
                &target,
                "newer from B",
                0..5,
                true,
                loaded.revision,
                "win-b",
            )
            .unwrap();
        assert_eq!(r2, SaveOutcome::Saved { revision: 2 });

        // Stale Window A (still at base rev 1) is rejected; disk keeps B's rev 2.
        let stale = store
            .save(ws, &target, "older from A", 0..0, false, 1, "win-a")
            .unwrap();
        assert_eq!(
            stale,
            SaveOutcome::RejectedStale {
                current_revision: 2
            }
        );
        let after = store.load(ws, &target).unwrap().unwrap();
        assert_eq!(after.text, "newer from B");
        assert_eq!(after.normalized_selection(), (0..5, true));
        assert_eq!(after.revision, 2);

        // Clearing writes a tombstone at rev 3; stale writer at rev 2 cannot resurrect it.
        let cleared = store.clear(ws, &target, 2, "win-b").unwrap();
        assert_eq!(cleared, SaveOutcome::Cleared { revision: 3 });
        let resurrect = store
            .save(ws, &target, "zombie", 0..0, false, 2, "win-a")
            .unwrap();
        assert_eq!(
            resurrect,
            SaveOutcome::RejectedStale {
                current_revision: 3
            }
        );
        assert_eq!(store.load(ws, &target).unwrap().unwrap().text, "");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_file_and_stray_tmp_do_not_break_healthy_drafts_or_io_errors() {
        let dir = scratch("corrupt");
        let store = DraftStore::new(dir.clone());
        let ws = Path::new(r"D:\Work\Repo");
        let target_a = DraftTarget::NewChat;
        let target_b = DraftTarget::Conversation("sess-b".into());

        store
            .save(ws, &target_a, "new chat draft", 3..3, false, 0, "w1")
            .unwrap();
        store
            .save(ws, &target_b, "conv b draft", 1..4, false, 0, "w1")
            .unwrap();

        // Corrupt target_b and drop a stray partial .tmp file.
        let path_b = store.slot_path(ws, &target_b);
        fs::write(&path_b, b"{truncated").unwrap();
        fs::write(dir.join("draft-partial.123.0.tmp"), b"half written").unwrap();

        assert_eq!(store.load(ws, &target_b).unwrap(), None);
        let a = store.load(ws, &target_a).unwrap().unwrap();
        assert_eq!(a.text, "new chat draft");
        assert_eq!(a.normalized_selection(), (3..3, false));

        // Non-directory store path surfaces an I/O error without wiping existing files.
        let file_as_dir = dir.join("not-a-dir");
        fs::write(&file_as_dir, b"blocker").unwrap();
        let bad_store = DraftStore::new(file_as_dir);
        assert!(
            bad_store
                .save(ws, &target_a, "fail", 0..0, false, 0, "w1")
                .is_err()
        );
        assert_eq!(
            store.load(ws, &target_a).unwrap().unwrap().text,
            "new chat draft"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn workspaces_and_targets_are_isolated() {
        let dir = scratch("isolate");
        let store = DraftStore::new(dir.clone());
        let ws1 = Path::new(r"D:\Work\One");
        let ws2 = Path::new(r"D:\Work\Two");

        store
            .save(ws1, &DraftTarget::NewChat, "one new", 0..0, false, 0, "w")
            .unwrap();
        store
            .save(ws2, &DraftTarget::NewChat, "two new", 0..0, false, 0, "w")
            .unwrap();
        store
            .save(
                ws1,
                &DraftTarget::Conversation("k1".into()),
                "one conv",
                0..0,
                false,
                0,
                "w",
            )
            .unwrap();

        assert_eq!(
            store
                .load(ws1, &DraftTarget::NewChat)
                .unwrap()
                .unwrap()
                .text,
            "one new"
        );
        assert_eq!(
            store
                .load(ws2, &DraftTarget::NewChat)
                .unwrap()
                .unwrap()
                .text,
            "two new"
        );
        assert_eq!(
            store
                .load(ws1, &DraftTarget::Conversation("k1".into()))
                .unwrap()
                .unwrap()
                .text,
            "one conv"
        );
        store
            .delete_slot(ws1, &DraftTarget::Conversation("k1".into()))
            .unwrap();
        assert_eq!(
            store
                .load(ws1, &DraftTarget::Conversation("k1".into()))
                .unwrap(),
            None
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
