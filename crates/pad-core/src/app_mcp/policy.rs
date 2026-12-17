//! Governance policies for the loopback App MCP server:
//! - Capability Mode Envelopes (`Code`, `Plan`, `Architect`, `Debug`, `Ask`)
//! - Permission Modes (`Ask`, `Auto-edit`, `Read-only`, `Full auto`)
//! - Per-session write rate limiting (10 writes / 60s sliding window)
//! - Canonical workspace path-jail & symlink-escape guard
//! - Freehand-style middle-truncation + `_last_stdout` / `artifact://sha256/<hex>` disk spillover

use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

pub const DEFAULT_SPILL_LIMIT_BYTES: usize = 4096;
pub const RATE_LIMIT_WRITES: usize = 10;
pub const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeEnvelope {
    #[default]
    Code,
    Plan,
    Architect,
    Debug,
    Ask,
}

impl ModeEnvelope {
    pub const ALL: [Self; 5] = [
        Self::Code,
        Self::Plan,
        Self::Architect,
        Self::Debug,
        Self::Ask,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Plan => "plan",
            Self::Architect => "architect",
            Self::Debug => "debug",
            Self::Ask => "ask",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "code" => Some(Self::Code),
            "plan" => Some(Self::Plan),
            "architect" => Some(Self::Architect),
            "debug" => Some(Self::Debug),
            "ask" => Some(Self::Ask),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Code => "Code",
            Self::Plan => "Plan",
            Self::Architect => "Architect",
            Self::Debug => "Debug",
            Self::Ask => "Ask",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Code => "Full coding execution and edits",
            Self::Plan => "Read-only exploration and structured plan via plan_set",
            Self::Architect => "Read-only system design and tradeoff analysis",
            Self::Debug => "Reproduce, inspect logs, and apply surgical fixes",
            Self::Ask => "Answer questions concisely without editing files",
        }
    }

    pub fn allows_write(self) -> bool {
        matches!(self, Self::Code | Self::Debug)
    }

    /// Concise runtime envelope prefix sent on the wire when a non-default mode is chosen.
    /// `Code` adds zero tokens so `Zone 0` prefixes stay untouched by default.
    pub fn prompt_prefix(self) -> Option<&'static str> {
        match self {
            Self::Code => None,
            Self::Plan => Some(
                "[Mode: Plan (read-only)] Inspect the workspace without modifying files, call `plan_set` on `prime-desktop` to publish ordered steps, and use `ask_user` if critical decisions remain.\n\n",
            ),
            Self::Architect => Some(
                "[Mode: Architect (read-only)] Analyze structure, interfaces, and failure modes without modifying workspace files.\n\n",
            ),
            Self::Debug => Some(
                "[Mode: Debug] Focus on reproducing the defect, isolating root cause from real evidence, and verifying the minimal fix.\n\n",
            ),
            Self::Ask => Some(
                "[Mode: Ask (read-only)] Answer the user's question directly using workspace inspection only; do not modify files or run mutating commands.\n\n",
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    #[default]
    Ask,
    AutoEdit,
    ReadOnly,
    FullAuto,
}

impl PermissionMode {
    pub const ALL: [Self; 4] = [
        Self::Ask,
        Self::AutoEdit,
        Self::ReadOnly,
        Self::FullAuto,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::AutoEdit => "auto_edit",
            Self::ReadOnly => "read_only",
            Self::FullAuto => "full_auto",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ask" => Some(Self::Ask),
            "auto_edit" | "auto-edit" => Some(Self::AutoEdit),
            "read_only" | "read-only" => Some(Self::ReadOnly),
            "full_auto" | "full-auto" | "auto" => Some(Self::FullAuto),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::AutoEdit => "Auto-edit",
            Self::ReadOnly => "Read-only",
            Self::FullAuto => "Full auto",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Ask => "Prompt before running edits or commands",
            Self::AutoEdit => "Auto-approve reads & file edits; prompt on commands",
            Self::ReadOnly => "Approve reads only; block file mutations and shells",
            Self::FullAuto => "Auto-approve permitted tool calls without prompting",
        }
    }

    /// Concise advisory runtime guidance prepended only when the active engine does not support
    /// native `session/request_permission` interception (`caps_permissions == false`).
    pub fn prompt_prefix(self, caps_permissions: bool) -> Option<&'static str> {
        if caps_permissions {
            return None;
        }
        match self {
            Self::FullAuto => None,
            Self::Ask => Some(
                "[Permission Policy: Ask (advisory)] Before installing or downloading packages/toolchains (uv, pip, npm, cargo, installers) or running destructive/system-changing commands, ask the user first via `ask_user` on `prime-desktop`.\n\n",
            ),
            Self::AutoEdit => Some(
                "[Permission Policy: Auto-edit (advisory)] Workspace file reads and edits are allowed; before installing/downloading packages (uv, pip, npm, cargo) or running destructive commands, ask the user first via `ask_user` on `prime-desktop`.\n\n",
            ),
            Self::ReadOnly => Some(
                "[Permission Policy: Read-only (advisory)] Inspect the workspace without modifying files, downloading packages, or running mutating shell commands; use `ask_user` if you need confirmation.\n\n",
            ),
        }
    }

    /// Returns `Some(true)` to auto-approve, `Some(false)` to auto-deny, or `None` to show the card.
    pub fn auto_decision_for_acp_kind(self, kind: &str) -> Option<bool> {
        let k = kind.trim().to_ascii_lowercase();
        match self {
            Self::Ask => None,
            Self::FullAuto => Some(true),
            Self::AutoEdit => match k.as_str() {
                "read" | "search" | "edit" | "create" | "write" | "move" => Some(true),
                _ => None,
            },
            Self::ReadOnly => match k.as_str() {
                "read" | "search" => Some(true),
                "edit" | "create" | "write" | "delete" | "move" | "execute" => Some(false),
                _ => None,
            },
        }
    }
}

/// Sliding-window per-session rate limiter for state-mutating App MCP tools.
#[derive(Debug, Default)]
pub struct WriteRateLimiter {
    windows: HashMap<String, VecDeque<Instant>>,
}

impl WriteRateLimiter {
    pub fn check_and_record(&mut self, session_id: &str, now: Instant) -> Result<(), u64> {
        let q = self.windows.entry(session_id.to_owned()).or_default();
        while let Some(&front) = q.front() {
            if now.duration_since(front) >= RATE_LIMIT_WINDOW {
                q.pop_front();
            } else {
                break;
            }
        }
        if q.len() >= RATE_LIMIT_WRITES {
            let wait_secs = q
                .front()
                .map(|&f| RATE_LIMIT_WINDOW.saturating_sub(now.duration_since(f)).as_secs().max(1))
                .unwrap_or(1);
            return Err(wait_secs);
        }
        q.push_back(now);
        Ok(())
    }
}

/// Resolves `requested` inside `workspace`, rejecting empty paths, `..` traversal outside root,
/// absolute escapes, and symlinks pointing outside the canonical workspace root.
pub fn resolve_jailed_path(workspace: &Path, requested: &str) -> Result<PathBuf, String> {
    let trimmed = requested.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("Path cannot be empty.".into());
    }
    let root = fs::canonicalize(workspace)
        .map_err(|e| format!("Workspace root invalid ({}): {e}", workspace.display()))?;

    let req_path = Path::new(trimmed);
    let candidate = if req_path.is_absolute() {
        req_path.to_path_buf()
    } else {
        // Guard against relative `..` escapes lexically first, then canonicalize.
        let mut depth: i32 = 0;
        for comp in req_path.components() {
            match comp {
                Component::CurDir => {}
                Component::Normal(_) => depth += 1,
                Component::ParentDir => {
                    depth -= 1;
                    if depth < 0 {
                        return Err(format!("Path '{trimmed}' escapes workspace root."));
                    }
                }
                Component::Prefix(_) | Component::RootDir => {
                    return Err(format!("Invalid relative path component in '{trimmed}'."));
                }
            }
        }
        root.join(req_path)
    };

    // Walk up until an existing ancestor is found, canonicalize it, and verify it lives in `root`.
    let mut probe = candidate.as_path();
    let canonical = loop {
        match fs::symlink_metadata(probe) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    let target = fs::canonicalize(probe)
                        .map_err(|e| format!("Cannot resolve symlink '{}': {e}", probe.display()))?;
                    if !target.starts_with(&root) {
                        return Err(format!("Symlink '{}' points outside workspace.", trimmed));
                    }
                }
                let canon_existing = fs::canonicalize(probe)
                    .map_err(|e| format!("Cannot resolve '{}': {e}", probe.display()))?;
                if !canon_existing.starts_with(&root) {
                    return Err(format!("Path '{trimmed}' is outside workspace root."));
                }
                let suffix = candidate.strip_prefix(probe).unwrap_or_else(|_| Path::new(""));
                break if suffix.as_os_str().is_empty() {
                    canon_existing
                } else {
                    canon_existing.join(suffix)
                };
            }
            Err(_) => match probe.parent() {
                Some(parent) => probe = parent,
                None => return Err(format!("Path '{trimmed}' is outside workspace root.")),
            },
        }
    };

    if !canonical.starts_with(&root) {
        return Err(format!("Path '{trimmed}' escapes workspace root."));
    }
    Ok(canonical)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpillOutcome {
    pub shown: String,
    pub spilled: bool,
    pub artifact_uri: Option<String>,
    pub sha256: Option<String>,
    pub total_bytes: usize,
}

/// Spills `text` to `<artifacts_root>/sha256/<hex>.txt` + `last_stdout.txt` whenever it exceeds
/// `inline_limit_bytes`, returning Freehand-style head+tail truncated text + `artifact://sha256/<hex>`.
pub fn spill_if_large(
    artifacts_root: &Path,
    text: &str,
    inline_limit_bytes: usize,
) -> Result<SpillOutcome, String> {
    let total_bytes = text.len();
    if total_bytes <= inline_limit_bytes {
        return Ok(SpillOutcome {
            shown: text.to_owned(),
            spilled: false,
            artifact_uri: None,
            sha256: None,
            total_bytes,
        });
    }
    let hex = sha256_hex(text.as_bytes());
    let sha_dir = artifacts_root.join("sha256");
    fs::create_dir_all(&sha_dir)
        .map_err(|e| format!("Could not create artifact cache: {e}"))?;
    let artifact_path = sha_dir.join(format!("{hex}.txt"));
    if !artifact_path.exists() {
        let mut f = fs::File::create(&artifact_path)
            .map_err(|e| format!("Could not write spilled artifact: {e}"))?;
        f.write_all(text.as_bytes())
            .and_then(|_| f.flush())
            .map_err(|e| format!("Could not flush spilled artifact: {e}"))?;
    }
    let last_path = artifacts_root.join("last_stdout.txt");
    let _ = fs::write(&last_path, text.as_bytes());

    let uri = format!("artifact://sha256/{hex}");
    let shown = truncate_middle(text, inline_limit_bytes, &uri);
    Ok(SpillOutcome {
        shown,
        spilled: true,
        artifact_uri: Some(uri),
        sha256: Some(hex),
        total_bytes,
    })
}

/// Preserves equal head + tail slices around an informative omission notice pointing to `spill_ref`.
pub fn truncate_middle(text: &str, max_bytes: usize, spill_ref: &str) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let half = (max_bytes / 2).max(64).min(text.len() / 2);
    let mut head_end = half;
    while head_end > 0 && !text.is_char_boundary(head_end) {
        head_end -= 1;
    }
    let mut tail_start = text.len().saturating_sub(half);
    while tail_start < text.len() && !text.is_char_boundary(tail_start) {
        tail_start += 1;
    }
    if head_end >= tail_start {
        return text.to_owned();
    }
    let omitted = tail_start - head_end;
    format!(
        "{}\n…[{omitted} bytes omitted; full output saved to {spill_ref} (inspect with artifact_read)]\n{}",
        &text[..head_end],
        &text[tail_start..]
    )
}

/// Reads an `artifact://sha256/<hex>` (or `_last_stdout`) file safely from `artifacts_root`.
pub fn resolve_artifact_path(artifacts_root: &Path, uri: &str) -> Result<PathBuf, String> {
    let u = uri.trim();
    if u == "_last_stdout" || u == "artifact://_last_stdout" {
        let p = artifacts_root.join("last_stdout.txt");
        if p.is_file() {
            return Ok(p);
        }
        return Err("No _last_stdout artifact has been recorded yet.".into());
    }
    let hex = u
        .strip_prefix("artifact://sha256/")
        .ok_or_else(|| "Artifact URI must be '_last_stdout' or 'artifact://sha256/<64-hex>'.".to_owned())?;
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid artifact SHA-256 digest.".into());
    }
    let p = artifacts_root.join("sha256").join(format!("{hex}.txt"));
    if p.is_file() {
        Ok(p)
    } else {
        Err(format!("Artifact not found: {u}"))
    }
}

/// Self-contained FIPS 180-4 SHA-256 hex digest (zero external crates).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(out, "{word:08x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limiter_blocks_eleventh_write_in_window() {
        let mut rl = WriteRateLimiter::default();
        let t0 = Instant::now();
        for _ in 0..RATE_LIMIT_WRITES {
            assert!(rl.check_and_record("sess-1", t0).is_ok());
        }
        assert!(rl.check_and_record("sess-1", t0 + Duration::from_secs(1)).is_err());
        assert!(rl.check_and_record("sess-2", t0 + Duration::from_secs(1)).is_ok());
        assert!(rl.check_and_record("sess-1", t0 + RATE_LIMIT_WINDOW).is_ok());
    }

    #[test]
    fn path_jail_blocks_parent_traversal_and_absolute_escapes() {
        let dir = std::env::temp_dir().join(format!("pad_jail_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/ok.txt"), b"hello").unwrap();

        assert!(resolve_jailed_path(&dir, "sub/ok.txt").is_ok());
        assert!(resolve_jailed_path(&dir, "../escape.txt").is_err());
        assert!(resolve_jailed_path(&dir, "sub/../../escape.txt").is_err());
        let outside = std::env::temp_dir().join("outside_secret.txt");
        assert!(resolve_jailed_path(&dir, &outside.to_string_lossy()).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn spill_writes_sha256_artifact_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("pad_spill_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let big = "A".repeat(3000) + &"B".repeat(3000);
        let res = spill_if_large(&dir, &big, 1024).unwrap();
        assert!(res.spilled);
        let uri = res.artifact_uri.as_deref().unwrap();
        assert!(uri.starts_with("artifact://sha256/"));
        assert!(res.shown.contains(uri));
        let path = resolve_artifact_path(&dir, uri).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), big);
        assert!(resolve_artifact_path(&dir, "_last_stdout").is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn permission_mode_advisory_prefix_respects_engine_caps() {
        assert!(PermissionMode::Ask.prompt_prefix(true).is_none());
        assert!(PermissionMode::FullAuto.prompt_prefix(false).is_none());
        assert!(PermissionMode::Ask.prompt_prefix(false).is_some());
        assert!(PermissionMode::AutoEdit.prompt_prefix(false).is_some());
        assert!(PermissionMode::ReadOnly.prompt_prefix(false).is_some());
    }
}
