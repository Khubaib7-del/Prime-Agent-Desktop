//! Project-level profiles and reusable defaults stored per normalized workspace path.
//!
//! Backs continuous multi-session project workflows so starting or continuing a session in the
//! same workspace automatically inherits the user's chosen model, effort, permission policy,
//! and future project-scoped metadata without reconfiguring every thread.

use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::app_mcp::PermissionMode;

/// Controls whether future long-term memory retrieves global lessons or stays project-isolated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectMemoryScope {
    #[default]
    InheritGlobal,
    ProjectOnly,
}

/// Reusable defaults inherited by new or linked sessions belonging to a project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectPreset {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thought_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<PermissionMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pinned_skills: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow_recipe: Option<String>,
    pub memory_scope: ProjectMemoryScope,
}

/// Persistent metadata container for a workspace project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectProfile {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub folders: Vec<PathBuf>,
    pub preset: ProjectPreset,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<String>,
}

impl Default for ProjectProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            display_name: None,
            folders: Vec::new(),
            preset: ProjectPreset::default(),
            sections: Vec::new(),
        }
    }
}

/// Normalizes a Windows/POSIX workspace path into a case-folded slash key (`d:/foo/bar`).
pub fn normalize_workspace_key(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        raw.to_ascii_lowercase()
    } else {
        trimmed.to_ascii_lowercase()
    }
}

fn default_store_dir() -> io::Result<PathBuf> {
    let base = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is not set"))?;
    Ok(base.join("Prime Agent Desktop"))
}

/// Persistent store for [`ProjectProfile`] records (`projects.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectStore {
    #[serde(skip)]
    dir: Option<PathBuf>,
    pub profiles: BTreeMap<String, ProjectProfile>,
}

impl ProjectStore {
    /// Loads `%LOCALAPPDATA%\Prime Agent Desktop\projects.json`, returning empty on first run.
    pub fn load_default() -> Self {
        match default_store_dir() {
            Ok(dir) => Self::load_from(&dir),
            Err(_) => Self::default(),
        }
    }

    /// Loads `projects.json` from `dir`, falling back to empty if missing or invalid.
    pub fn load_from(dir: &Path) -> Self {
        let path = dir.join("projects.json");
        let mut store = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Self>(&bytes).unwrap_or_default(),
            Err(_) => Self::default(),
        };
        store.dir = Some(dir.to_path_buf());
        store
    }

    /// Looks up the profile matching `workspace` (by normalized folder key).
    pub fn get_for_workspace(&self, workspace: &Path) -> Option<&ProjectProfile> {
        let key = normalize_workspace_key(workspace);
        self.profiles.get(&key)
    }

    /// Saves or updates the preset for `workspace` atomically to `projects.json`.
    pub fn upsert_preset(&mut self, workspace: &Path, preset: ProjectPreset) -> io::Result<()> {
        let key = normalize_workspace_key(workspace);
        let entry = self
            .profiles
            .entry(key.clone())
            .or_insert_with(|| ProjectProfile {
                id: key,
                display_name: workspace
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_owned),
                folders: vec![workspace.to_path_buf()],
                preset: ProjectPreset::default(),
                sections: Vec::new(),
            });
        entry.preset = preset;
        if !entry
            .folders
            .iter()
            .any(|p| normalize_workspace_key(p) == normalize_workspace_key(workspace))
        {
            entry.folders.push(workspace.to_path_buf());
        }
        self.save()
    }

    /// Persists all project profiles atomically when backed by a store directory.
    pub fn save(&self) -> io::Result<()> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        fs::create_dir_all(dir)?;
        let target = dir.join("projects.json");
        let temp = dir.join(format!("projects.{}.tmp", std::process::id()));
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        fs::write(&temp, bytes)?;
        fs::rename(temp, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_key_handles_slashes_and_case() {
        assert_eq!(
            normalize_workspace_key(Path::new(r"D:\Prime Agent\App\")),
            "d:/prime agent/app"
        );
        assert_eq!(
            normalize_workspace_key(Path::new("d:/prime agent/app")),
            "d:/prime agent/app"
        );
    }

    #[test]
    fn project_store_round_trips_presets() {
        let dir = env::temp_dir().join(format!("pad_proj_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let ws = PathBuf::from(r"D:\Work\Demo");

        let mut store = ProjectStore::load_from(&dir);
        assert!(store.get_for_workspace(&ws).is_none());

        store
            .upsert_preset(
                &ws,
                ProjectPreset {
                    model: Some("subq/savant".into()),
                    thought_level: Some("high".into()),
                    permission_mode: Some(PermissionMode::AutoEdit),
                    ..ProjectPreset::default()
                },
            )
            .unwrap();

        let reloaded = ProjectStore::load_from(&dir);
        let prof = reloaded.get_for_workspace(Path::new("d:/work/demo")).unwrap();
        assert_eq!(prof.preset.model.as_deref(), Some("subq/savant"));
        assert_eq!(prof.preset.thought_level.as_deref(), Some("high"));
        assert_eq!(prof.preset.permission_mode, Some(PermissionMode::AutoEdit));
        let _ = fs::remove_dir_all(&dir);
    }
}
