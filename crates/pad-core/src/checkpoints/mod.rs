//! Shadow-Git workspace checkpoints, per-turn diffs, conflict-checked Undo/Redo, and per-hunk
//! revert (`docs/backend-spec.md` §3.8 & §3.15).
//!
//! Stores snapshots in `%LOCALAPPDATA%\Prime Agent Desktop\checkpoints\<workspace-hash>.git`
//! using `--git-dir` + `GIT_INDEX_FILE`, leaving the workspace's own `.git`, index, and stash
//! completely untouched and supporting plain non-Git folders cleanly.

pub mod hunk;
pub mod shadow_git;

pub use hunk::{DiffHunk, HunkLine, parse_hunks, revert_hunk_in_bytes};
pub use shadow_git::{
    ChangeKind, Checkpoint, CheckpointId, CheckpointLabel, DIFF_LIMIT, FileChange, MAX_CHECKPOINTS,
    MAX_FILE_BYTES, Phase, ShadowStore, TurnChanges, UndoResult, default_store_root,
    workspace_hash,
};
