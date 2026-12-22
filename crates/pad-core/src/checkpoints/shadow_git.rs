//! Shadow-Git checkpoint repository, per-turn diff computation, and conflict-checked file restore.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    checkpoints::hunk::{DiffHunk, revert_hunk_in_bytes},
    mention::{self, MAX_ENTRIES},
    workspace::git_executable,
};

pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
pub const DIFF_LIMIT: usize = 96 * 1024;
pub const MAX_CHECKPOINTS: usize = 100;
const MAX_STORE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

static NEXT_REF_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CheckpointId(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    TurnStart,
    TurnEnd,
    BeforeUndo,
}

impl Phase {
    fn tag_str(self) -> &'static str {
        match self {
            Self::TurnStart => "turn_start",
            Self::TurnEnd => "turn_end",
            Self::BeforeUndo => "before_undo",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointLabel {
    pub session_id: String,
    pub turn: u32,
    pub phase: Phase,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub id: CheckpointId,
    pub session_id: String,
    pub turn: u32,
    pub phase: Phase,
    pub at_ms: u64,
    #[serde(default)]
    pub skipped: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
}

impl ChangeKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub status: ChangeKind,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub additions: u32,
    #[serde(default)]
    pub deletions: u32,
    #[serde(default)]
    pub binary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnChanges {
    pub turn: u32,
    pub before: CheckpointId,
    pub after: CheckpointId,
    pub files: Vec<FileChange>,
    #[serde(default)]
    pub skipped: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoResult {
    Applied {
        files: Vec<String>,
        before_undo: CheckpointId,
    },
    Conflicts {
        files: Vec<String>,
    },
}

/// Deterministic FNV-1a 64-bit hash of the normalized workspace path for store naming.
pub fn workspace_hash(workspace: &Path) -> String {
    let raw = workspace.to_string_lossy();
    let trimmed = if raw.len() > 3 {
        raw.trim_end_matches(['\\', '/'])
    } else {
        raw.as_ref()
    };
    let normalized = if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_owned()
    };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in normalized.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

pub fn default_store_root() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Prime Agent Desktop")
        .join("checkpoints")
}

/// Owns a bare Git repository dedicated to snapshots for one workspace.
#[derive(Clone, Debug)]
pub struct ShadowStore {
    workspace: PathBuf,
    git_dir: PathBuf,
    max_file_bytes: u64,
    max_checkpoints: usize,
    max_store_bytes: u64,
}

impl ShadowStore {
    pub fn open(workspace: PathBuf) -> Self {
        let root = default_store_root();
        Self::open_at(workspace, root)
    }

    pub fn open_at(workspace: PathBuf, store_root: PathBuf) -> Self {
        let git_dir = store_root.join(format!("{}.git", workspace_hash(&workspace)));
        Self {
            workspace,
            git_dir,
            max_file_bytes: MAX_FILE_BYTES,
            max_checkpoints: MAX_CHECKPOINTS,
            max_store_bytes: MAX_STORE_BYTES,
        }
    }

    pub fn with_limits(
        mut self,
        max_file_bytes: u64,
        max_checkpoints: usize,
        max_store_bytes: u64,
    ) -> Self {
        self.max_file_bytes = max_file_bytes;
        self.max_checkpoints = max_checkpoints;
        self.max_store_bytes = max_store_bytes;
        self
    }

    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    pub fn workspace(&self) -> &Path {
        &self.workspace
    }

    fn base_git(&self, with_work_tree: bool) -> Command {
        let mut cmd = Command::new(git_executable());
        cmd.current_dir(&self.workspace)
            .arg("--git-dir")
            .arg(&self.git_dir);
        if with_work_tree {
            cmd.arg("--work-tree").arg(&self.workspace);
        }
        cmd.args([
            "--literal-pathspecs",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.safecrlf=false",
            "-c",
            "core.quotepath=false",
            "-c",
            "core.symlinks=false",
            "-c",
            "user.name=Prime Agent Desktop",
            "-c",
            "user.email=checkpoints@primeagent.local",
        ])
        .env("GIT_INDEX_FILE", self.git_dir.join("pad-index"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        cmd
    }

    fn ensure_init(&self) -> io::Result<()> {
        if self.git_dir.join("HEAD").is_file() {
            return Ok(());
        }
        fs::create_dir_all(&self.git_dir)?;
        let mut cmd = Command::new(git_executable());
        cmd.args(["init", "--bare"])
            .arg(&self.git_dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("LC_ALL", "C");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd.output()?;
        if !out.status.success() {
            return Err(io::Error::other(
                String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            ));
        }
        Ok(())
    }

    fn run_ok(&self, mut cmd: Command, stdin_bytes: Option<&[u8]>) -> io::Result<Vec<u8>> {
        if stdin_bytes.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn()?;
        if let Some(bytes) = stdin_bytes
            && let Some(mut stdin) = child.stdin.take()
        {
            stdin.write_all(bytes)?;
        }
        let output = child.wait_with_output()?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(io::Error::other(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ))
        }
    }

    /// Captures a full tree snapshot of the workspace in the shadow bare repo.
    pub fn snapshot(&self, label: CheckpointLabel) -> io::Result<Checkpoint> {
        self.ensure_init()?;

        let index = mention::walk(&self.workspace, MAX_ENTRIES);
        let mut include = Vec::new();
        let mut skipped = Vec::new();

        for entry in index.entries {
            if entry.is_dir {
                continue;
            }
            let full = self.workspace.join(&entry.rel);
            let Ok(meta) = fs::symlink_metadata(&full) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            if meta.len() > self.max_file_bytes {
                skipped.push(entry.rel);
            } else {
                include.push(entry.rel);
            }
        }

        let pad_index = self.git_dir.join("pad-index");
        if pad_index.is_file() {
            if self.sync_index_incremental(&include).is_err() {
                let _ = fs::remove_file(&pad_index);
                self.sync_index_full(&include)?;
            }
        } else {
            self.sync_index_full(&include)?;
        }

        let mut tree_cmd = self.base_git(false);
        tree_cmd.args(["write-tree"]);
        let tree_sha = String::from_utf8_lossy(&self.run_ok(tree_cmd, None)?)
            .trim()
            .to_owned();

        let msg = format!(
            "session={} turn={} phase={}",
            label.session_id,
            label.turn,
            label.phase.tag_str()
        );
        let mut commit_cmd = self.base_git(false);
        commit_cmd.args(["commit-tree", &tree_sha, "-m", &msg]);
        let commit_sha = String::from_utf8_lossy(&self.run_ok(commit_cmd, None)?)
            .trim()
            .to_owned();

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let at_ms = now.as_millis() as u64;
        let seq = NEXT_REF_SEQ.fetch_add(1, Ordering::Relaxed);
        let ref_name = format!(
            "refs/pad/cp/{:020}-{}-{seq}",
            now.as_nanos(),
            std::process::id()
        );
        let mut ref_cmd = self.base_git(false);
        ref_cmd.args(["update-ref", &ref_name, &commit_sha]);
        self.run_ok(ref_cmd, None)?;

        let _ = self.prune_retention();

        Ok(Checkpoint {
            id: CheckpointId(commit_sha),
            session_id: label.session_id,
            turn: label.turn,
            phase: label.phase,
            at_ms,
            skipped,
        })
    }

    fn update_index_paths<'a>(
        &self,
        with_work_tree: bool,
        args: &[&str],
        paths: impl IntoIterator<Item = &'a str>,
    ) -> io::Result<()> {
        let mut buf = Vec::new();
        for rel in paths {
            buf.extend_from_slice(rel.as_bytes());
            buf.push(0);
        }
        if buf.is_empty() {
            return Ok(());
        }
        let mut cmd = self.base_git(with_work_tree);
        cmd.args(args);
        self.run_ok(cmd, Some(&buf)).map(|_| ())
    }

    fn sync_index_full(&self, include: &[String]) -> io::Result<()> {
        let mut empty_cmd = self.base_git(false);
        empty_cmd.args(["read-tree", "--empty"]);
        self.run_ok(empty_cmd, None)?;
        if !include.is_empty() {
            self.update_index_paths(
                true,
                &["update-index", "--add", "--replace", "-z", "--stdin"],
                include.iter().map(String::as_str),
            )?;
        }
        Ok(())
    }

    fn sync_index_incremental(&self, include: &[String]) -> io::Result<()> {
        let mut ls_cmd = self.base_git(false);
        ls_cmd.args(["ls-files", "-z"]);
        let ls_out = self.run_ok(ls_cmd, None)?;
        let indexed: BTreeSet<String> = ls_out
            .split(|b| *b == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect();

        let current: BTreeSet<&str> = include.iter().map(String::as_str).collect();
        let removed: Vec<&str> = indexed
            .iter()
            .map(String::as_str)
            .filter(|path| !current.contains(*path))
            .collect();
        if !removed.is_empty() {
            self.update_index_paths(
                false,
                &["update-index", "--force-remove", "-z", "--stdin"],
                removed,
            )?;
        }

        let mut diff_cmd = self.base_git(true);
        diff_cmd.args(["diff-files", "--name-only", "-z"]);
        let diff_out = self.run_ok(diff_cmd, None)?;
        let mut to_add: BTreeSet<&str> = include
            .iter()
            .map(String::as_str)
            .filter(|path| !indexed.contains(*path))
            .collect();
        for part in diff_out.split(|b| *b == 0).filter(|part| !part.is_empty()) {
            let path = String::from_utf8_lossy(part);
            if let Some(exact) = current.get(path.as_ref()) {
                to_add.insert(*exact);
            }
        }

        if !to_add.is_empty() {
            self.update_index_paths(
                true,
                &["update-index", "--add", "--replace", "-z", "--stdin"],
                to_add,
            )?;
        }
        Ok(())
    }

    fn list_checkpoint_refs(&self) -> io::Result<Vec<String>> {
        let mut cmd = self.base_git(false);
        cmd.args([
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname)",
            "refs/pad/cp",
        ]);
        let out = self.run_ok(cmd, None)?;
        let refs = String::from_utf8_lossy(&out)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        Ok(refs)
    }

    fn prune_retention(&self) -> io::Result<()> {
        let mut refs = self.list_checkpoint_refs()?;
        let mut deleted = false;

        if self.max_checkpoints > 0 && refs.len() > self.max_checkpoints {
            let excess = refs.len() - self.max_checkpoints;
            for old_ref in refs.drain(..excess) {
                let mut del = self.base_git(false);
                del.args(["update-ref", "-d", &old_ref]);
                let _ = self.run_ok(del, None);
                deleted = true;
            }
        }

        if dir_bytes(&self.git_dir) > self.max_store_bytes {
            while refs.len() > 2 && dir_bytes(&self.git_dir) > self.max_store_bytes {
                let old_ref = refs.remove(0);
                let mut del = self.base_git(false);
                del.args(["update-ref", "-d", &old_ref]);
                let _ = self.run_ok(del, None);
                deleted = true;
            }
        }

        if deleted {
            let mut gc = self.base_git(false);
            gc.args(["gc", "--prune=now", "--quiet"]);
            let _ = self.run_ok(gc, None);
        }
        Ok(())
    }

    /// Computes per-file changes between two checkpoints (`a` -> `b`).
    pub fn diff(&self, a: &CheckpointId, b: &CheckpointId) -> io::Result<Vec<FileChange>> {
        self.ensure_commit_exists(a)?;
        self.ensure_commit_exists(b)?;

        let mut ns_cmd = self.base_git(false);
        ns_cmd.args(["diff", "--name-status", "-M", "-z", &a.0, &b.0]);
        let ns_out = self.run_ok(ns_cmd, None)?;

        let mut num_cmd = self.base_git(false);
        num_cmd.args(["diff", "--numstat", "-M", "-z", &a.0, &b.0]);
        let num_out = self.run_ok(num_cmd, None)?;

        let stats = parse_numstat_z(&num_out);
        let entries = parse_name_status_z(&ns_out);

        let files = entries
            .into_iter()
            .map(|(status, path, source)| {
                let (additions, deletions, binary) =
                    stats.get(&path).copied().unwrap_or((0, 0, false));
                FileChange {
                    path,
                    status,
                    source,
                    additions,
                    deletions,
                    binary,
                }
            })
            .collect();
        Ok(files)
    }

    /// Reads the unified diff for one file between checkpoints `a` and `b`.
    pub fn file_diff(
        &self,
        a: &CheckpointId,
        b: &CheckpointId,
        path: &str,
        source: Option<&str>,
    ) -> io::Result<String> {
        self.ensure_commit_exists(a)?;
        self.ensure_commit_exists(b)?;

        let mut cmd = self.base_git(false);
        cmd.args([
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "-M",
            "-U3",
            &a.0,
            &b.0,
            "--",
            path,
        ]);
        if let Some(src) = source {
            cmd.arg(src);
        }
        let out = self.run_ok(cmd, None)?;
        if out.len() > DIFF_LIMIT {
            let head = String::from_utf8_lossy(&out[..DIFF_LIMIT]).into_owned();
            return Ok(format!("{head}\n… Preview limit reached"));
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    fn ensure_commit_exists(&self, id: &CheckpointId) -> io::Result<()> {
        let mut cmd = self.base_git(false);
        let spec = format!("{}^{{commit}}", id.0);
        cmd.args(["rev-parse", "--verify", &spec]);
        self.run_ok(cmd, None).map(|_| ())
    }

    fn read_blob(&self, commit: &CheckpointId, rel: &str) -> io::Result<Option<Vec<u8>>> {
        let mut cmd = self.base_git(false);
        let spec = format!("{}:{rel}", commit.0);
        cmd.args(["cat-file", "blob", &spec])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let output = cmd.output()?;
        if output.status.success() {
            Ok(Some(output.stdout))
        } else {
            Ok(None)
        }
    }

    fn read_disk(&self, rel: &str) -> io::Result<Option<Vec<u8>>> {
        let full = self.workspace.join(rel);
        match fs::symlink_metadata(&full) {
            Ok(meta) if meta.is_file() => fs::read(&full).map(Some),
            Ok(_) => Err(io::Error::other(format!(
                "{rel} is not a regular file on disk."
            ))),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn write_disk_atomic(&self, rel: &str, bytes: &[u8]) -> io::Result<()> {
        let full = self.workspace.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp_name = format!(
            ".pad-tmp-{}-{}",
            std::process::id(),
            NEXT_REF_SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let tmp_path = full
            .parent()
            .unwrap_or(&self.workspace)
            .join(tmp_name);
        fs::write(&tmp_path, bytes)?;
        #[cfg(windows)]
        if full.exists() {
            let _ = fs::remove_file(&full);
        }
        if let Err(err) = fs::rename(&tmp_path, &full) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
        Ok(())
    }

    /// Safely restores workspace files from `target`, verifying first that every touched path on
    /// disk still matches `expected_current`. If any path was edited since `expected_current`,
    /// writes nothing and returns [`UndoResult::Conflicts`].
    pub fn restore(
        &self,
        expected_current: &CheckpointId,
        target: &CheckpointId,
        only: Option<&[String]>,
        session_id: &str,
        turn: u32,
    ) -> io::Result<UndoResult> {
        let changes = self.diff(target, expected_current)?;
        let selected: Vec<&FileChange> = match only {
            Some(filter) => changes
                .iter()
                .filter(|c| {
                    filter.iter().any(|f| {
                        f == &c.path || c.source.as_deref() == Some(f.as_str())
                    })
                })
                .collect(),
            None => changes.iter().collect(),
        };

        if selected.is_empty() {
            let before_undo = self.snapshot(CheckpointLabel {
                session_id: session_id.to_owned(),
                turn,
                phase: Phase::BeforeUndo,
            })?;
            return Ok(UndoResult::Applied {
                files: Vec::new(),
                before_undo: before_undo.id,
            });
        }

        let mut concrete_paths = BTreeSet::new();
        let mut display_files = Vec::new();
        for item in &selected {
            display_files.push(item.path.clone());
            concrete_paths.insert(item.path.clone());
            if let Some(src) = &item.source {
                concrete_paths.insert(src.clone());
            }
        }

        let mut conflicts = Vec::new();
        for rel in &concrete_paths {
            let expected = self.read_blob(expected_current, rel)?;
            let actual = self.read_disk(rel)?;
            if expected != actual {
                conflicts.push(rel.clone());
            }
        }

        if !conflicts.is_empty() {
            return Ok(UndoResult::Conflicts { files: conflicts });
        }

        let before_undo = self.snapshot(CheckpointLabel {
            session_id: session_id.to_owned(),
            turn,
            phase: Phase::BeforeUndo,
        })?;

        for rel in &concrete_paths {
            match self.read_blob(target, rel)? {
                Some(bytes) => self.write_disk_atomic(rel, &bytes)?,
                None => {
                    let full = self.workspace.join(rel);
                    if full.is_file() {
                        fs::remove_file(full)?;
                    }
                }
            }
        }

        Ok(UndoResult::Applied {
            files: display_files,
            before_undo: before_undo.id,
        })
    }

    /// Reverts a single hunk of `path` with the same conflict safety check and `BeforeUndo`
    /// snapshot.
    pub fn revert_hunk(
        &self,
        path: &str,
        hunk: &DiffHunk,
        session_id: &str,
        turn: u32,
    ) -> io::Result<UndoResult> {
        let Some(disk_bytes) = self.read_disk(path)? else {
            return Ok(UndoResult::Conflicts {
                files: vec![path.to_owned()],
            });
        };
        let Ok(reverted) = revert_hunk_in_bytes(&disk_bytes, hunk) else {
            return Ok(UndoResult::Conflicts {
                files: vec![path.to_owned()],
            });
        };
        let before_undo = self.snapshot(CheckpointLabel {
            session_id: session_id.to_owned(),
            turn,
            phase: Phase::BeforeUndo,
        })?;
        self.write_disk_atomic(path, &reverted)?;
        Ok(UndoResult::Applied {
            files: vec![path.to_owned()],
            before_undo: before_undo.id,
        })
    }

    /// Takes a fresh `TurnEnd` snapshot after a partial per-file or per-hunk revert and returns
    /// `(after_id, remaining_changes)` relative to `before`, keeping `TurnChanges` synced with disk
    /// so subsequent full-turn Undo sees no false conflict.
    pub fn refresh_turn_after(
        &self,
        before: &CheckpointId,
        session_id: &str,
        turn: u32,
    ) -> io::Result<(CheckpointId, Vec<FileChange>)> {
        let snap = self.snapshot(CheckpointLabel {
            session_id: session_id.to_owned(),
            turn,
            phase: Phase::TurnEnd,
        })?;
        let files = self.diff(before, &snap.id)?;
        Ok((snap.id, files))
    }
}

fn dir_bytes(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn parse_name_status_z(raw: &[u8]) -> Vec<(ChangeKind, String, Option<String>)> {
    let mut parts = raw.split(|b| *b == 0);
    let mut out = Vec::new();
    while let Some(status_bytes) = parts.next() {
        if status_bytes.is_empty() {
            continue;
        }
        let status = String::from_utf8_lossy(status_bytes);
        let code = status.chars().next().unwrap_or('M');
        if code == 'R' || code == 'C' {
            let Some(old_bytes) = parts.next() else { break };
            let Some(new_bytes) = parts.next() else { break };
            let old_path = String::from_utf8_lossy(old_bytes).into_owned();
            let new_path = String::from_utf8_lossy(new_bytes).into_owned();
            out.push((
                if code == 'R' {
                    ChangeKind::Renamed
                } else {
                    ChangeKind::Added
                },
                new_path,
                Some(old_path),
            ));
        } else {
            let Some(path_bytes) = parts.next() else { break };
            let path = String::from_utf8_lossy(path_bytes).into_owned();
            let kind = match code {
                'A' => ChangeKind::Added,
                'D' => ChangeKind::Deleted,
                _ => ChangeKind::Modified,
            };
            out.push((kind, path, None));
        }
    }
    out
}

fn parse_numstat_z(raw: &[u8]) -> BTreeMap<String, (u32, u32, bool)> {
    let mut parts = raw.split(|b| *b == 0);
    let mut map = BTreeMap::new();
    while let Some(entry_bytes) = parts.next() {
        if entry_bytes.is_empty() {
            continue;
        }
        let line = String::from_utf8_lossy(entry_bytes);
        let mut fields = line.splitn(3, '\t');
        let (Some(add_s), Some(del_s), Some(path_rest)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let binary = add_s == "-" || del_s == "-";
        let add = add_s.parse::<u32>().unwrap_or(0);
        let del = del_s.parse::<u32>().unwrap_or(0);
        let path = if path_rest.is_empty() {
            // In `-z --numstat -M`, renamed records leave the 3rd tab field empty and follow with old\0new\0.
            let Some(_old_b) = parts.next() else { break };
            let Some(new_b) = parts.next() else { break };
            String::from_utf8_lossy(new_b).into_owned()
        } else {
            path_rest.to_owned()
        };
        map.insert(path, (add, del, binary));
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checkpoints::hunk::parse_hunks;

    fn scratch(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!(
            "pad-cp-{tag}-{}-{}",
            std::process::id(),
            NEXT_REF_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let ws = base.join("ws");
        let store = base.join("store");
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&store).unwrap();
        (base, ws, store)
    }

    #[test]
    fn works_in_non_git_folder() {
        let (base, ws, store_root) = scratch("non_git");
        fs::write(ws.join("notes.txt"), b"v1\n").unwrap();
        let store = ShadowStore::open_at(ws.clone(), store_root);
        let cp1 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();

        fs::write(ws.join("notes.txt"), b"v2\n").unwrap();
        fs::write(ws.join("added.txt"), b"hello\n").unwrap();
        let cp2 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnEnd,
            })
            .unwrap();

        assert!(!ws.join(".git").exists(), "must never create .git inside user folder");
        let changes = store.diff(&cp1.id, &cp2.id).unwrap();
        assert_eq!(changes.len(), 2);
        assert!(changes.iter().any(|c| c.path == "notes.txt" && c.status == ChangeKind::Modified));
        assert!(changes.iter().any(|c| c.path == "added.txt" && c.status == ChangeKind::Added));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn snapshot_ignores_gitignored() {
        let (base, ws, store_root) = scratch("gitignore");
        fs::write(ws.join(".gitignore"), "*.log\nignored_dir/\n").unwrap();
        fs::write(ws.join("kept.txt"), b"keep\n").unwrap();
        fs::write(ws.join("debug.log"), b"ignore\n").unwrap();
        fs::create_dir_all(ws.join("ignored_dir")).unwrap();
        fs::write(ws.join("ignored_dir/secret.txt"), b"ignore\n").unwrap();

        let store = ShadowStore::open_at(ws.clone(), store_root);
        let cp1 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();
        fs::write(ws.join("debug.log"), b"changed log\n").unwrap();
        fs::write(ws.join("kept.txt"), b"changed kept\n").unwrap();
        let cp2 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnEnd,
            })
            .unwrap();

        let changes = store.diff(&cp1.id, &cp2.id).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "kept.txt");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn user_repo_untouched() {
        let (base, ws, store_root) = scratch("repo_untouched");
        let init = Command::new(git_executable())
            .current_dir(&ws)
            .args(["init", "-q"])
            .status()
            .unwrap();
        assert!(init.success());
        Command::new(git_executable())
            .current_dir(&ws)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "--allow-empty",
                "-m",
                "init",
                "-q",
            ])
            .status()
            .unwrap();

        fs::write(ws.join("tracked.txt"), b"before\n").unwrap();
        Command::new(git_executable())
            .current_dir(&ws)
            .args(["add", "tracked.txt"])
            .status()
            .unwrap();
        Command::new(git_executable())
            .current_dir(&ws)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "add tracked",
                "-q",
            ])
            .status()
            .unwrap();
        fs::write(ws.join("untracked.txt"), b"draft\n").unwrap();

        let head_before = fs::read(ws.join(".git/HEAD")).unwrap();
        let index_before = fs::read(ws.join(".git/index")).unwrap();
        let status_before = Command::new(git_executable())
            .current_dir(&ws)
            .args(["status", "--porcelain=v1"])
            .output()
            .unwrap()
            .stdout;

        let store = ShadowStore::open_at(ws.clone(), store_root);
        let cp1 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();
        fs::write(ws.join("tracked.txt"), b"after\n").unwrap();
        let cp2 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnEnd,
            })
            .unwrap();

        let head_after = fs::read(ws.join(".git/HEAD")).unwrap();
        let index_after = fs::read(ws.join(".git/index")).unwrap();
        assert_eq!(head_before, head_after);
        assert_eq!(index_before, index_after);
        assert!(store.diff(&cp1.id, &cp2.id).unwrap().iter().any(|c| c.path == "tracked.txt"));

        // Restore works without polluting user repo index or HEAD.
        let res = store.restore(&cp2.id, &cp1.id, None, "s1", 0).unwrap();
        assert!(matches!(res, UndoResult::Applied { .. }));
        assert_eq!(fs::read(ws.join("tracked.txt")).unwrap(), b"before\n");
        let status_after = Command::new(git_executable())
            .current_dir(&ws)
            .args(["status", "--porcelain=v1"])
            .output()
            .unwrap()
            .stdout;
        assert_eq!(status_before, status_after);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn restore_round_trip_binary_and_crlf() {
        let (base, ws, store_root) = scratch("bin_crlf");
        let binary_v1: Vec<u8> = vec![0x00, 0xFF, 0x10, 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        let crlf_v1: Vec<u8> = b"alpha\r\nbeta\r\ngamma\r\n".to_vec();
        fs::write(ws.join("data.bin"), &binary_v1).unwrap();
        fs::write(ws.join("crlf.txt"), &crlf_v1).unwrap();

        let store = ShadowStore::open_at(ws.clone(), store_root);
        let cp1 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();

        fs::write(ws.join("data.bin"), b"\x01\x02\x03").unwrap();
        fs::write(ws.join("crlf.txt"), b"changed\n").unwrap();
        let cp2 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnEnd,
            })
            .unwrap();

        let res = store.restore(&cp2.id, &cp1.id, None, "s1", 0).unwrap();
        assert!(matches!(res, UndoResult::Applied { .. }));
        assert_eq!(fs::read(ws.join("data.bin")).unwrap(), binary_v1);
        assert_eq!(fs::read(ws.join("crlf.txt")).unwrap(), crlf_v1);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn large_file_skipped_and_reported() {
        let (base, ws, store_root) = scratch("large_skip");
        fs::write(ws.join("small.txt"), b"ok\n").unwrap();
        fs::write(ws.join("big.bin"), vec![b'x'; 2048]).unwrap();

        let store = ShadowStore::open_at(ws.clone(), store_root).with_limits(1024, 100, MAX_STORE_BYTES);
        let cp = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();
        assert_eq!(cp.skipped, vec!["big.bin".to_owned()]);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn retention_prunes_oldest() {
        let (base, ws, store_root) = scratch("retention");
        let store = ShadowStore::open_at(ws.clone(), store_root).with_limits(MAX_FILE_BYTES, 3, MAX_STORE_BYTES);
        for turn in 0..5u32 {
            fs::write(ws.join("counter.txt"), format!("t{turn}\n")).unwrap();
            store
                .snapshot(CheckpointLabel {
                    session_id: "s1".into(),
                    turn,
                    phase: Phase::TurnEnd,
                })
                .unwrap();
        }
        let refs = store.list_checkpoint_refs().unwrap();
        assert_eq!(refs.len(), 3);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn paths_with_unicode_and_spaces() {
        let (base, ws, store_root) = scratch("unicode");
        let rel = "sub dir/café [notes] — v1.txt";
        fs::create_dir_all(ws.join("sub dir")).unwrap();
        fs::write(ws.join(rel), b"initial\r\n").unwrap();

        let store = ShadowStore::open_at(ws.clone(), store_root);
        let cp1 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();
        fs::write(ws.join(rel), b"modified\r\n").unwrap();
        let cp2 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnEnd,
            })
            .unwrap();

        let diff = store.diff(&cp1.id, &cp2.id).unwrap();
        assert_eq!(diff.len(), 1);
        assert_eq!(diff[0].path, rel);

        let res = store.restore(&cp2.id, &cp1.id, None, "s1", 0).unwrap();
        assert!(matches!(res, UndoResult::Applied { .. }));
        assert_eq!(fs::read(ws.join(rel)).unwrap(), b"initial\r\n");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn undo_restores_pre_turn_bytes_and_redo_reapplies() {
        let (base, ws, store_root) = scratch("undo_redo");
        fs::write(ws.join("app.rs"), b"fn a() { 1 }\r\n").unwrap();
        let store = ShadowStore::open_at(ws.clone(), store_root);
        let before = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();
        fs::write(ws.join("app.rs"), b"fn a() { 2 }\r\n").unwrap();
        fs::write(ws.join("extra.rs"), b"// extra\r\n").unwrap();
        let after = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnEnd,
            })
            .unwrap();

        let UndoResult::Applied { before_undo, .. } =
            store.restore(&after.id, &before.id, None, "s1", 0).unwrap()
        else {
            panic!("expected clean Undo");
        };
        assert_eq!(fs::read(ws.join("app.rs")).unwrap(), b"fn a() { 1 }\r\n");
        assert!(!ws.join("extra.rs").exists());

        // Redo restores the post-turn bytes back cleanly using the BeforeUndo checkpoint.
        let redo = store.restore(&before.id, &before_undo, None, "s1", 0).unwrap();
        assert!(matches!(redo, UndoResult::Applied { .. }));
        assert_eq!(fs::read(ws.join("app.rs")).unwrap(), b"fn a() { 2 }\r\n");
        assert_eq!(fs::read(ws.join("extra.rs")).unwrap(), b"// extra\r\n");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn undo_refuses_on_later_user_edit() {
        let (base, ws, store_root) = scratch("undo_conflict");
        fs::write(ws.join("clean.txt"), b"c0\n").unwrap();
        fs::write(ws.join("edited.txt"), b"e0\n").unwrap();
        let store = ShadowStore::open_at(ws.clone(), store_root);
        let before = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();

        fs::write(ws.join("clean.txt"), b"c1\n").unwrap();
        fs::write(ws.join("edited.txt"), b"e1\n").unwrap();
        let after = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnEnd,
            })
            .unwrap();

        // User edits `edited.txt` afterwards.
        fs::write(ws.join("edited.txt"), b"user manual edit\n").unwrap();

        let result = store.restore(&after.id, &before.id, None, "s1", 0).unwrap();
        assert_eq!(
            result,
            UndoResult::Conflicts {
                files: vec!["edited.txt".to_owned()]
            }
        );
        // Neither file must be overwritten when conflicts occur.
        assert_eq!(fs::read(ws.join("clean.txt")).unwrap(), b"c1\n");
        assert_eq!(fs::read(ws.join("edited.txt")).unwrap(), b"user manual edit\n");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn store_hunk_revert_round_trip() {
        let (base, ws, store_root) = scratch("hunk_store");
        fs::write(
            ws.join("file.txt"),
            b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n",
        )
        .unwrap();
        let store = ShadowStore::open_at(ws.clone(), store_root);
        let before = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();
        fs::write(
            ws.join("file.txt"),
            b"1\n2-edited\n3\n4\n5\n6\n7\n8\n9\n10\n11-edited\n12\n",
        )
        .unwrap();
        let after = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnEnd,
            })
            .unwrap();

        let diff = store.file_diff(&before.id, &after.id, "file.txt", None).unwrap();
        let hunks = parse_hunks(&diff);
        assert_eq!(hunks.len(), 2);

        let applied = store.revert_hunk("file.txt", &hunks[1], "s1", 0).unwrap();
        assert!(matches!(applied, UndoResult::Applied { .. }));
        assert_eq!(
            fs::read(ws.join("file.txt")).unwrap(),
            b"1\n2-edited\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn revert_hunk_then_undo_turn_has_no_false_conflict() {
        let (base, ws, store_root) = scratch("hunk_then_undo");
        let original = b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n".to_vec();
        fs::write(ws.join("demo.txt"), &original).unwrap();
        let store = ShadowStore::open_at(ws.clone(), store_root);
        let before = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();
        fs::write(
            ws.join("demo.txt"),
            b"1\n2 UPDATED\n3\n4\n5\n6\n7\n8\n9\n10\n11 UPDATED\n12\n",
        )
        .unwrap();
        let after = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnEnd,
            })
            .unwrap();

        let diff = store.file_diff(&before.id, &after.id, "demo.txt", None).unwrap();
        let hunks = parse_hunks(&diff);
        assert_eq!(hunks.len(), 2);

        // Revert only the second hunk, then reconcile the turn's post-revert snapshot.
        let reverted = store.revert_hunk("demo.txt", &hunks[1], "s1", 0).unwrap();
        assert!(matches!(reverted, UndoResult::Applied { .. }));
        let (new_after, remaining) = store.refresh_turn_after(&before.id, "s1", 0).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!((remaining[0].additions, remaining[0].deletions), (1, 1));

        // Full-turn Undo against the reconciled snapshot must succeed with zero conflict.
        let undo = store
            .restore(&new_after, &before.id, None, "s1", 0)
            .unwrap();
        assert!(
            matches!(undo, UndoResult::Applied { .. }),
            "expected no false conflict after partial hunk revert, got {undo:?}"
        );
        assert_eq!(fs::read(ws.join("demo.txt")).unwrap(), original);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn revert_all_hunks_reconciles_empty_remaining_changes() {
        let (base, ws, store_root) = scratch("hunk_all");
        let original = b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n".to_vec();
        fs::write(ws.join("demo.txt"), &original).unwrap();
        let store = ShadowStore::open_at(ws.clone(), store_root);
        let before = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();
        fs::write(
            ws.join("demo.txt"),
            b"1\n2 UPDATED\n3\n4\n5\n6\n7\n8\n9\n10\n11 UPDATED\n12\n",
        )
        .unwrap();
        let after = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnEnd,
            })
            .unwrap();

        let diff1 = store.file_diff(&before.id, &after.id, "demo.txt", None).unwrap();
        let hunks1 = parse_hunks(&diff1);
        assert!(matches!(
            store.revert_hunk("demo.txt", &hunks1[0], "s1", 0).unwrap(),
            UndoResult::Applied { .. }
        ));
        let (mid_after, remaining1) = store.refresh_turn_after(&before.id, "s1", 0).unwrap();
        assert_eq!(remaining1.len(), 1);

        let diff2 = store.file_diff(&before.id, &mid_after, "demo.txt", None).unwrap();
        let hunks2 = parse_hunks(&diff2);
        assert_eq!(hunks2.len(), 1);
        assert!(matches!(
            store.revert_hunk("demo.txt", &hunks2[0], "s1", 0).unwrap(),
            UndoResult::Applied { .. }
        ));
        let (_, remaining2) = store.refresh_turn_after(&before.id, "s1", 0).unwrap();
        assert!(remaining2.is_empty());
        assert_eq!(fs::read(ws.join("demo.txt")).unwrap(), original);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn incremental_snapshot_tracks_add_modify_delete_and_unchanged() {
        let (base, ws, store_root) = scratch("incremental");
        fs::write(ws.join("keep.txt"), b"same\n").unwrap();
        fs::write(ws.join("edit.txt"), b"abcd\n").unwrap();
        fs::write(ws.join("drop.txt"), b"gone soon\n").unwrap();

        let store = ShadowStore::open_at(ws.clone(), store_root);
        let cp0 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnStart,
            })
            .unwrap();
        assert!(store.git_dir().join("pad-index").is_file());

        // Unchanged turn should produce an empty diff cleanly.
        let cp_same = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 0,
                phase: Phase::TurnEnd,
            })
            .unwrap();
        assert!(store.diff(&cp0.id, &cp_same.id).unwrap().is_empty());

        // Add, same-size modify, and delete.
        fs::write(ws.join("new.txt"), b"hello\n").unwrap();
        fs::write(ws.join("edit.txt"), b"WXYZ\n").unwrap();
        fs::remove_file(ws.join("drop.txt")).unwrap();
        let cp1 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 1,
                phase: Phase::TurnEnd,
            })
            .unwrap();
        let diff = store.diff(&cp0.id, &cp1.id).unwrap();
        assert_eq!(diff.len(), 3, "unexpected diff: {diff:?}");
        assert!(diff.iter().any(|c| c.path == "new.txt" && c.status == ChangeKind::Added));
        assert!(diff.iter().any(|c| c.path == "edit.txt" && c.status == ChangeKind::Modified));
        assert!(diff.iter().any(|c| c.path == "drop.txt" && c.status == ChangeKind::Deleted));

        // Corrupt pad-index must recover seamlessly via full rebuild.
        fs::write(store.git_dir().join("pad-index"), b"not-a-git-index").unwrap();
        fs::write(ws.join("after_corrupt.txt"), b"recovered\n").unwrap();
        let cp2 = store
            .snapshot(CheckpointLabel {
                session_id: "s1".into(),
                turn: 2,
                phase: Phase::TurnEnd,
            })
            .unwrap();
        let diff2 = store.diff(&cp1.id, &cp2.id).unwrap();
        assert_eq!(diff2.len(), 1);
        assert_eq!(diff2[0].path, "after_corrupt.txt");
        assert_eq!(diff2[0].status, ChangeKind::Added);

        let _ = fs::remove_dir_all(&base);
    }
}
