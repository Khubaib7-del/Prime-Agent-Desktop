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
pub struct LocalSessionEntry {
    pub local_key: String,
    pub session_id: Option<String>,
    pub cwd: PathBuf,
    pub title: Option<String>,
    pub updated_at: Option<u64>,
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

/// Merges local session entries with `session/list` entries by `session_id`.
///
/// Order: local entries in caller order first (preserving local recency/pin order, upgraded to
/// `Both` when matched in `engine` or marked `LocalOnly` when their `session_id` is absent from
/// `engine`), followed by engine-only entries sorted newest-first when timestamps exist.
pub fn merge_sessions(
    local: &[LocalSessionEntry],
    engine: &[EngineSessionEntry],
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
            },
            LocalSessionEntry {
                local_key: "k-stale".into(),
                session_id: Some("acp-missing".into()),
                cwd: cwd.clone(),
                title: Some("Old deleted session".into()),
                updated_at: Some(50),
            },
            LocalSessionEntry {
                local_key: "k-fresh".into(),
                session_id: None,
                cwd: cwd.clone(),
                title: None,
                updated_at: None,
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
        assert_eq!(merged.len(), 4);
        assert_eq!(merged[0].origin, SessionOrigin::Both);
        assert_eq!(merged[0].local_key.as_deref(), Some("k-shared"));
        assert_eq!(merged[1].origin, SessionOrigin::LocalOnly);
        assert_eq!(merged[2].origin, SessionOrigin::Local);
        assert_eq!(merged[3].origin, SessionOrigin::Engine);
        assert_eq!(merged[3].session_id.as_deref(), Some("acp-cli"));
    }
}
