//! Merging local `%LOCALAPPDATA%\Prime Agent Desktop\sessions` metadata with the engine's
//! `session/list` response (docs/backend-spec.md §3.1).

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SessionOrigin {
    /// New session not yet bound to an engine session ID.
    Local,
    /// Present only in the Prime Agent daemon (`session/list`).
    Engine,
    /// Present both locally and in the Prime Agent daemon.
    Both,
    /// Present locally with a stored `session_id` no longer returned by the engine (read-only).
    LocalOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineSessionEntry {
    pub session_id: String,
    pub cwd: PathBuf,
    pub title: Option<String>,
    pub updated_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionListResult {
    pub entries: Vec<EngineSessionEntry>,
    /// False when the engine does not support `session/list`, reported `hasMore`/`truncated`,
    /// hit the page cap, or repeated a pagination cursor. Incomplete lists never downgrade local
    /// sessions to `LocalOnly`.
    pub complete: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalSessionEntry {
    pub local_key: String,
    pub session_id: Option<String>,
    pub cwd: PathBuf,
    pub title: Option<String>,
    pub updated_at: Option<u64>,
    pub has_turns: bool,
    pub is_live: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionSummary {
    pub session_id: Option<String>,
    pub local_key: Option<String>,
    pub cwd: PathBuf,
    pub title: Option<String>,
    pub updated_at: Option<u64>,
    pub origin: SessionOrigin,
}

/// Merges local session entries with a complete `session/list` response by `session_id`.
pub fn merge_sessions(
    local: &[LocalSessionEntry],
    engine: &[EngineSessionEntry],
) -> Vec<SessionSummary> {
    merge_sessions_checked(local, engine, true)
}

/// Merges local session entries with `session/list` entries, honoring list completeness,
/// live/pending session protection, and confirmed-empty local session recovery.
///
/// Missing from `engine`:
/// - `!engine_list_complete`: preserve `SessionOrigin::Local` and existing `session_id`.
/// - `loc.is_live`: preserve `SessionOrigin::Local` and existing `session_id`.
/// - `!loc.has_turns`: emit `SessionOrigin::Local` with `session_id: None` so first send starts a
///   fresh `session/new` instead of locking the session read-only.
/// - `engine_list_complete && loc.has_turns && !loc.is_live`: emit `SessionOrigin::LocalOnly`.
pub fn merge_sessions_checked(
    local: &[LocalSessionEntry],
    engine: &[EngineSessionEntry],
    engine_list_complete: bool,
) -> Vec<SessionSummary> {
    let engine_by_id: HashMap<&str, &EngineSessionEntry> = engine
        .iter()
        .map(|entry| (entry.session_id.as_str(), entry))
        .collect();
    let mut matched_engine: HashSet<&str> = HashSet::new();
    let mut out = Vec::with_capacity(local.len() + engine.len());

    for loc in local {
        match loc.session_id.as_deref() {
            Some(sid) => {
                if let Some(eng) = engine_by_id.get(sid) {
                    matched_engine.insert(sid);
                    out.push(SessionSummary {
                        session_id: Some(sid.to_owned()),
                        local_key: Some(loc.local_key.clone()),
                        cwd: loc.cwd.clone(),
                        title: loc.title.clone().or_else(|| eng.title.clone()),
                        updated_at: loc.updated_at.or(eng.updated_at),
                        origin: SessionOrigin::Both,
                    });
                } else if !engine_list_complete || loc.is_live {
                    out.push(SessionSummary {
                        session_id: Some(sid.to_owned()),
                        local_key: Some(loc.local_key.clone()),
                        cwd: loc.cwd.clone(),
                        title: loc.title.clone(),
                        updated_at: loc.updated_at,
                        origin: SessionOrigin::Local,
                    });
                } else if !loc.has_turns {
                    // Confirmed empty local session with an obsolete engine binding: clear
                    // session_id so the next send creates a fresh session/new.
                    out.push(SessionSummary {
                        session_id: None,
                        local_key: Some(loc.local_key.clone()),
                        cwd: loc.cwd.clone(),
                        title: loc.title.clone(),
                        updated_at: loc.updated_at,
                        origin: SessionOrigin::Local,
                    });
                } else {
                    out.push(SessionSummary {
                        session_id: Some(sid.to_owned()),
                        local_key: Some(loc.local_key.clone()),
                        cwd: loc.cwd.clone(),
                        title: loc.title.clone(),
                        updated_at: loc.updated_at,
                        origin: SessionOrigin::LocalOnly,
                    });
                }
            }
            None => {
                out.push(SessionSummary {
                    session_id: None,
                    local_key: Some(loc.local_key.clone()),
                    cwd: loc.cwd.clone(),
                    title: loc.title.clone(),
                    updated_at: loc.updated_at,
                    origin: SessionOrigin::Local,
                });
            }
        }
    }

    let mut engine_only: Vec<&EngineSessionEntry> = engine
        .iter()
        .filter(|eng| !matched_engine.contains(eng.session_id.as_str()))
        .collect();
    engine_only.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    for eng in engine_only {
        out.push(SessionSummary {
            session_id: Some(eng.session_id.clone()),
            local_key: None,
            cwd: eng.cwd.clone(),
            title: eng.title.clone(),
            updated_at: eng.updated_at,
            origin: SessionOrigin::Engine,
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_merges_local_both_local_only_and_engine_entries() {
        let cwd = PathBuf::from(r"D:\repo");
        let local = vec![
            LocalSessionEntry {
                local_key: "k-shared".into(),
                session_id: Some("acp-1".into()),
                cwd: cwd.clone(),
                title: Some("Shared chat".into()),
                updated_at: Some(100),
                has_turns: true,
                is_live: false,
            },
            LocalSessionEntry {
                local_key: "k-stale".into(),
                session_id: Some("acp-missing".into()),
                cwd: cwd.clone(),
                title: Some("Old deleted session".into()),
                updated_at: Some(50),
                has_turns: true,
                is_live: false,
            },
            LocalSessionEntry {
                local_key: "k-empty-stale".into(),
                session_id: Some("acp-ephemeral".into()),
                cwd: cwd.clone(),
                title: Some("Pinned empty".into()),
                updated_at: None,
                has_turns: false,
                is_live: false,
            },
            LocalSessionEntry {
                local_key: "k-live".into(),
                session_id: Some("acp-just-created".into()),
                cwd: cwd.clone(),
                title: Some("Live turn".into()),
                updated_at: Some(150),
                has_turns: true,
                is_live: true,
            },
            LocalSessionEntry {
                local_key: "k-fresh".into(),
                session_id: None,
                cwd: cwd.clone(),
                title: None,
                updated_at: None,
                has_turns: false,
                is_live: false,
            },
        ];
        let engine = vec![
            EngineSessionEntry {
                session_id: "acp-1".into(),
                cwd: cwd.clone(),
                title: Some("Engine title".into()),
                updated_at: Some(120),
            },
            EngineSessionEntry {
                session_id: "acp-cli".into(),
                cwd: cwd.clone(),
                title: Some("CLI run".into()),
                updated_at: Some(200),
            },
        ];

        let merged = merge_sessions(&local, &engine);
        assert_eq!(merged.len(), 6);
        assert_eq!(merged[0].origin, SessionOrigin::Both);
        assert_eq!(merged[0].local_key.as_deref(), Some("k-shared"));
        assert_eq!(merged[1].origin, SessionOrigin::LocalOnly);
        assert_eq!(merged[2].origin, SessionOrigin::Local);
        assert_eq!(merged[2].session_id, None, "empty stale resume must clear");
        assert_eq!(merged[3].origin, SessionOrigin::Local);
        assert_eq!(merged[3].session_id.as_deref(), Some("acp-just-created"), "live binding preserved");
        assert_eq!(merged[4].origin, SessionOrigin::Local);
        assert_eq!(merged[5].origin, SessionOrigin::Engine);
        assert_eq!(merged[5].session_id.as_deref(), Some("acp-cli"));
    }

    #[test]
    fn incomplete_engine_list_never_downgrades_local_sessions() {
        let cwd = PathBuf::from(r"D:\repo");
        let local = vec![LocalSessionEntry {
            local_key: "k-history".into(),
            session_id: Some("acp-page-2".into()),
            cwd,
            title: Some("History".into()),
            updated_at: Some(10),
            has_turns: true,
            is_live: false,
        }];
        let merged = merge_sessions_checked(&local, &[], false);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].origin, SessionOrigin::Local);
        assert_eq!(merged[0].session_id.as_deref(), Some("acp-page-2"));
    }
}
