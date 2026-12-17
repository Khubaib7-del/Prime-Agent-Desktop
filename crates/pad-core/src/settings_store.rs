//! Self-editing application settings store with sensitivity classes and an append-only undo log
//! (`docs/backend-spec.md` §3.16).
//!
//! Stores user-configurable UI and runtime preferences atomically in `settings.json` under the
//! app data root, and records every applied mutation in `settings-undo.jsonl` so both the user
//! (via the Undo toast) and the agent (`settings_undo`) can revert changes cleanly.
//!
//! API keys, secrets, tokens, and Windows Credential Manager targets are hard-blocked (`Forbidden`)
//! and can never be read, listed, or written through this store.

use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    io::{self, BufRead, Write},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::secret;

static NEXT_UNDO_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    Safe,
    Sensitive,
    Forbidden,
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingSnapshot {
    pub key: String,
    pub sensitivity: Sensitivity,
    pub description: String,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub allowed_values: Vec<String>,
    pub value: Value,
    pub is_default: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UndoEntry {
    pub id: String,
    pub at_ms: u64,
    pub session_id: String,
    pub key: String,
    pub old_value: Value,
    pub new_value: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverts_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppliedSetting {
    pub undo_id: String,
    pub key: String,
    pub old_value: Value,
    pub new_value: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SensitiveProposal {
    pub session_id: String,
    pub key: String,
    pub old_value: Value,
    pub new_value: Value,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SetOutcome {
    Applied(AppliedSetting),
    NeedsApproval(SensitiveProposal),
    Forbidden(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyClass {
    Safe,
    Sensitive,
    Forbidden(&'static str),
    Unknown,
}

struct SchemaDef {
    key: &'static str,
    sensitivity: Sensitivity,
    description: &'static str,
    allowed_values: &'static [&'static str],
}

const SCHEMAS: &[SchemaDef] = &[
    SchemaDef {
        key: "theme",
        sensitivity: Sensitivity::Safe,
        description: "Application color theme (dark, light, or follow system).",
        allowed_values: &["dark", "light", "system"],
    },
    SchemaDef {
        key: "accent",
        sensitivity: Sensitivity::Safe,
        description: "Accent swatch (mono, blue, violet, green, rose, or orange).",
        allowed_values: &["mono", "blue", "violet", "green", "rose", "orange"],
    },
    SchemaDef {
        key: "reduce_motion",
        sensitivity: Sensitivity::Safe,
        description: "Disable UI spring/slide animations when true.",
        allowed_values: &["true", "false"],
    },
    SchemaDef {
        key: "auto_update",
        sensitivity: Sensitivity::Safe,
        description: "Automatically check for app releases in the background.",
        allowed_values: &["true", "false"],
    },
    SchemaDef {
        key: "mode",
        sensitivity: Sensitivity::Safe,
        description: "Composer behavior mode envelope (code, plan, architect, debug, ask).",
        allowed_values: &["code", "plan", "architect", "debug", "ask"],
    },
    SchemaDef {
        key: "permission_mode",
        sensitivity: Sensitivity::Sensitive,
        description: "Approval policy for tool actions (ask, auto_edit, read_only, full_auto).",
        allowed_values: &["ask", "auto_edit", "read_only", "full_auto"],
    },
    SchemaDef {
        key: "sidebar_open",
        sensitivity: Sensitivity::Safe,
        description: "Whether the left sessions sidebar is expanded.",
        allowed_values: &["true", "false"],
    },
    SchemaDef {
        key: "right_pane_open",
        sensitivity: Sensitivity::Safe,
        description: "Whether the right inspector pane is expanded.",
        allowed_values: &["true", "false"],
    },
    SchemaDef {
        key: "default_model",
        sensitivity: Sensitivity::Sensitive,
        description: "Default model selector value applied to newly created sessions.",
        allowed_values: &[],
    },
    SchemaDef {
        key: "provider_base_url",
        sensitivity: Sensitivity::Sensitive,
        description: "Custom OpenAI-compatible provider base URL (http:// or https://).",
        allowed_values: &[],
    },
    SchemaDef {
        key: "max_turns",
        sensitivity: Sensitivity::Sensitive,
        description: "Maximum autonomous turn budget before pausing (1..=500).",
        allowed_values: &[],
    },
    SchemaDef {
        key: "auto_approve_edits",
        sensitivity: Sensitivity::Sensitive,
        description: "Automatically approve file modifications without prompting.",
        allowed_values: &["true", "false"],
    },
];

fn default_for(key: &str) -> Value {
    match key {
        "theme" => json!("dark"),
        "accent" => json!("mono"),
        "reduce_motion" => json!(false),
        "auto_update" => json!(true),
        "mode" => json!("code"),
        "permission_mode" => json!("ask"),
        "sidebar_open" => json!(true),
        "right_pane_open" => json!(false),
        "default_model" => Value::Null,
        "provider_base_url" => Value::Null,
        "max_turns" => json!(50),
        "auto_approve_edits" => json!(false),
        _ => Value::Null,
    }
}

/// Rejects API keys, Credential Manager targets, tokens, and secret storage keys cleanly.
pub fn is_forbidden_key(raw_key: &str) -> Option<&'static str> {
    let k = raw_key.trim().to_ascii_lowercase();
    let svc = secret::SERVICE.to_ascii_lowercase();
    if k.contains(&svc) {
        return Some("Windows Credential Manager targets are forbidden from agent settings tools.");
    }
    const BLOCKED: &[&str] = &[
        "api_key",
        "apikey",
        "secret",
        "token",
        "password",
        "passwd",
        "credential",
        "keyring",
        "vault",
        "auth_header",
        "bearer",
        "oauth",
        "private_key",
        "cookie",
        "session_key",
    ];
    if BLOCKED.iter().any(|needle| k.contains(needle)) {
        return Some("Secrets, API keys, and credential targets are forbidden from agent settings tools.");
    }
    None
}

pub fn classify_key(key: &str) -> KeyClass {
    let trimmed = key.trim();
    if let Some(reason) = is_forbidden_key(trimmed) {
        return KeyClass::Forbidden(reason);
    }
    match SCHEMAS.iter().find(|s| s.key == trimmed) {
        Some(def) => match def.sensitivity {
            Sensitivity::Safe => KeyClass::Safe,
            Sensitivity::Sensitive => KeyClass::Sensitive,
            Sensitivity::Forbidden => KeyClass::Forbidden("Forbidden setting."),
        },
        None => KeyClass::Unknown,
    }
}

pub fn validate_value(key: &str, value: &Value) -> Result<(), String> {
    match key {
        "theme" | "accent" | "mode" | "permission_mode" => {
            let s = value
                .as_str()
                .ok_or_else(|| format!("'{key}' expects a string value."))?;
            let allowed = SCHEMAS
                .iter()
                .find(|d| d.key == key)
                .map(|d| d.allowed_values)
                .unwrap_or(&[]);
            if allowed.contains(&s) {
                Ok(())
            } else {
                Err(format!(
                    "Invalid value '{s}' for '{key}'; expected one of: {}.",
                    allowed.join(", ")
                ))
            }
        }
        "reduce_motion" | "auto_update" | "sidebar_open" | "right_pane_open"
        | "auto_approve_edits" => {
            if value.is_boolean() {
                Ok(())
            } else {
                Err(format!("'{key}' expects a boolean (true/false)."))
            }
        }
        "default_model" => {
            if value.is_null() {
                return Ok(());
            }
            let s = value
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 200)
                .ok_or_else(|| "default_model must be a non-empty string (<= 200 chars) or null.".to_owned())?;
            let _ = s;
            Ok(())
        }
        "provider_base_url" => {
            if value.is_null() {
                return Ok(());
            }
            let s = value
                .as_str()
                .map(str::trim)
                .ok_or_else(|| "provider_base_url must be an http/https URL string or null.".to_owned())?;
            if !(s.starts_with("http://") || s.starts_with("https://")) || s.contains(char::is_whitespace) {
                return Err("provider_base_url must begin with http:// or https:// and contain no spaces.".into());
            }
            Ok(())
        }
        "max_turns" => {
            let n = value
                .as_u64()
                .ok_or_else(|| "max_turns expects an integer in 1..=500.".to_owned())?;
            if (1..=500).contains(&n) {
                Ok(())
            } else {
                Err(format!("max_turns must be between 1 and 500 (got {n})."))
            }
        }
        _ => Err(format!("Unknown setting '{key}'.")),
    }
}

pub fn default_root() -> PathBuf {
    #[cfg(windows)]
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("Prime Agent Desktop");
    }
    env::temp_dir().join("prime-agent-desktop")
}

#[derive(Clone, Debug)]
pub struct SettingsStore {
    root: PathBuf,
}

impl SettingsStore {
    pub fn open() -> Self {
        Self { root: default_root() }
    }

    pub fn open_at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn settings_path(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn undo_log_path(&self) -> PathBuf {
        self.root.join("settings-undo.jsonl")
    }

    fn load_map(&self) -> Result<BTreeMap<String, Value>, String> {
        let path = self.settings_path();
        match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<BTreeMap<String, Value>>(&raw)
                .map_err(|e| format!("Malformed {}: {e}", path.display())),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(err) => Err(format!("Could not read {}: {err}", path.display())),
        }
    }

    fn write_map_atomic(&self, map: &BTreeMap<String, Value>) -> Result<(), String> {
        fs::create_dir_all(&self.root)
            .map_err(|e| format!("Could not create {}: {e}", self.root.display()))?;
        let path = self.settings_path();
        let tmp = self.root.join(format!(
            "settings.json.tmp.{}.{}",
            std::process::id(),
            NEXT_UNDO_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let body = serde_json::to_string_pretty(map)
            .map_err(|e| format!("Could not encode settings: {e}"))?;
        fs::write(&tmp, body).map_err(|e| format!("Could not write {}: {e}", tmp.display()))?;
        #[cfg(windows)]
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
        if let Err(err) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("Could not replace {}: {err}", path.display()));
        }
        Ok(())
    }

    fn append_undo_entry(&self, entry: &UndoEntry) -> Result<(), String> {
        fs::create_dir_all(&self.root)
            .map_err(|e| format!("Could not create {}: {e}", self.root.display()))?;
        let mut line = serde_json::to_string(entry)
            .map_err(|e| format!("Could not encode undo entry: {e}"))?;
        line.push('\n');
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.undo_log_path())
            .map_err(|e| format!("Could not open undo log: {e}"))?;
        file.write_all(line.as_bytes())
            .and_then(|_| file.flush())
            .map_err(|e| format!("Could not write undo log: {e}"))
    }

    pub fn list(&self) -> Result<Vec<SettingSnapshot>, String> {
        let map = self.load_map()?;
        Ok(SCHEMAS
            .iter()
            .map(|def| {
                let default = default_for(def.key);
                let (value, is_default) = match map.get(def.key) {
                    Some(v) => (v.clone(), *v == default),
                    None => (default, true),
                };
                SettingSnapshot {
                    key: def.key.to_owned(),
                    sensitivity: def.sensitivity,
                    description: def.description.to_owned(),
                    allowed_values: def.allowed_values.iter().map(|s| (*s).to_owned()).collect(),
                    value,
                    is_default,
                }
            })
            .collect())
    }

    pub fn get(&self, key: &str) -> Result<SettingSnapshot, String> {
        let key = key.trim();
        if let Some(reason) = is_forbidden_key(key) {
            return Err(reason.to_owned());
        }
        let def = SCHEMAS
            .iter()
            .find(|s| s.key == key)
            .ok_or_else(|| format!("Unknown setting '{key}'."))?;
        let map = self.load_map()?;
        let default = default_for(def.key);
        let (value, is_default) = match map.get(def.key) {
            Some(v) => (v.clone(), *v == default),
            None => (default, true),
        };
        Ok(SettingSnapshot {
            key: def.key.to_owned(),
            sensitivity: def.sensitivity,
            description: def.description.to_owned(),
            allowed_values: def.allowed_values.iter().map(|s| (*s).to_owned()).collect(),
            value,
            is_default,
        })
    }

    /// Evaluates a `settings_set` request. `Safe` keys apply immediately; `Sensitive` keys return
    /// [`SetOutcome::NeedsApproval`] without mutating disk until [`Self::commit_proposal`] is called;
    /// `Forbidden` keys return [`SetOutcome::Forbidden`].
    pub fn evaluate_set(
        &self,
        session_id: &str,
        key: &str,
        value: Value,
    ) -> Result<SetOutcome, String> {
        let key = key.trim();
        match classify_key(key) {
            KeyClass::Forbidden(reason) => Ok(SetOutcome::Forbidden(reason.to_owned())),
            KeyClass::Unknown => Err(format!("Unknown setting '{key}'.")),
            KeyClass::Safe => {
                validate_value(key, &value)?;
                let applied = self.apply_value(session_id, key, value, None)?;
                Ok(SetOutcome::Applied(applied))
            }
            KeyClass::Sensitive => {
                validate_value(key, &value)?;
                let old_value = self.get(key)?.value;
                let summary = format!("Change sensitive setting '{key}' from {old_value} to {value}");
                Ok(SetOutcome::NeedsApproval(SensitiveProposal {
                    session_id: session_id.to_owned(),
                    key: key.to_owned(),
                    old_value,
                    new_value: value,
                    summary,
                }))
            }
        }
    }

    pub fn commit_proposal(&self, proposal: &SensitiveProposal) -> Result<AppliedSetting, String> {
        if let Some(reason) = is_forbidden_key(&proposal.key) {
            return Err(reason.to_owned());
        }
        validate_value(&proposal.key, &proposal.new_value)?;
        self.apply_value(&proposal.session_id, &proposal.key, proposal.new_value.clone(), None)
    }

    fn apply_value(
        &self,
        session_id: &str,
        key: &str,
        new_value: Value,
        reverts_id: Option<String>,
    ) -> Result<AppliedSetting, String> {
        let mut map = self.load_map()?;
        let old_value = map.get(key).cloned().unwrap_or_else(|| default_for(key));
        if new_value.is_null() {
            map.remove(key);
        } else {
            map.insert(key.to_owned(), new_value.clone());
        }
        self.write_map_atomic(&map)?;
        let at_ms = now_ms();
        let seq = NEXT_UNDO_SEQ.fetch_add(1, Ordering::Relaxed);
        let undo_id = format!("u-{at_ms}-{seq}");
        let entry = UndoEntry {
            id: undo_id.clone(),
            at_ms,
            session_id: session_id.to_owned(),
            key: key.to_owned(),
            old_value: old_value.clone(),
            new_value: new_value.clone(),
            reverts_id,
        };
        self.append_undo_entry(&entry)?;
        Ok(AppliedSetting {
            undo_id,
            key: key.to_owned(),
            old_value,
            new_value,
        })
    }

    pub fn read_undo_log(&self) -> Result<Vec<UndoEntry>, String> {
        let path = self.undo_log_path();
        let file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(format!("Could not read undo log: {err}")),
        };
        let mut entries = Vec::new();
        for line in io::BufReader::new(file).lines() {
            let line = line.map_err(|e| format!("Could not read undo line: {e}"))?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<UndoEntry>(trimmed) {
                entries.push(entry);
            }
        }
        Ok(entries)
    }

    /// Reverts a specific `undo_id`, or the most recent un-reverted mutation if `id` is `None`.
    pub fn undo(&self, session_id: &str, id: Option<&str>) -> Result<AppliedSetting, String> {
        let entries = self.read_undo_log()?;
        let reverted: HashSet<String> = entries
            .iter()
            .filter_map(|e| e.reverts_id.clone())
            .collect();
        let target = match id {
            Some(wanted) => entries
                .iter()
                .rev()
                .find(|e| e.id == wanted)
                .ok_or_else(|| format!("Undo entry '{wanted}' not found."))?,
            None => entries
                .iter()
                .rev()
                .find(|e| e.reverts_id.is_none() && !reverted.contains(&e.id))
                .ok_or_else(|| "Nothing left to undo.".to_owned())?,
        };
        if reverted.contains(&target.id) {
            return Err(format!("Change '{}' was already undone.", target.id));
        }
        self.apply_value(
            session_id,
            &target.key,
            target.old_value.clone(),
            Some(target.id.clone()),
        )
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_store(tag: &str) -> (PathBuf, SettingsStore) {
        let seq = NEXT_UNDO_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("pad_settings_test_{tag}_{}_{}", std::process::id(), seq));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store = SettingsStore::open_at(dir.clone());
        (dir, store)
    }

    #[test]
    fn forbidden_keys_and_credman_targets_are_blocked() {
        assert!(matches!(classify_key("openai_api_key"), KeyClass::Forbidden(_)));
        assert!(matches!(classify_key("Prime Agent Desktop/openai"), KeyClass::Forbidden(_)));
        assert!(matches!(classify_key("auth_token"), KeyClass::Forbidden(_)));
        let (dir, store) = scratch_store("forbidden");
        let outcome = store.evaluate_set("s1", "api_key", json!("sk-123")).unwrap();
        assert!(matches!(outcome, SetOutcome::Forbidden(_)));
        assert!(store.get("Prime Agent Desktop/openai").is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn safe_set_applies_atomically_and_undoes_cleanly() {
        let (dir, store) = scratch_store("safe_undo");
        let out = store.evaluate_set("s1", "theme", json!("light")).unwrap();
        let SetOutcome::Applied(applied) = out else {
            panic!("expected immediate apply for Safe key");
        };
        assert_eq!(applied.old_value, json!("dark"));
        assert_eq!(applied.new_value, json!("light"));
        assert_eq!(store.get("theme").unwrap().value, json!("light"));

        let undone = store.undo("s1", Some(&applied.undo_id)).unwrap();
        assert_eq!(undone.new_value, json!("dark"));
        assert_eq!(store.get("theme").unwrap().value, json!("dark"));
        assert!(store.undo("s1", None).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn sensitive_setting_requires_approval_until_committed() {
        let (dir, store) = scratch_store("sensitive");
        let out = store
            .evaluate_set("s1", "max_turns", json!(120))
            .unwrap();
        let SetOutcome::NeedsApproval(prop) = out else {
            panic!("expected approval gate for Sensitive key");
        };
        assert_eq!(store.get("max_turns").unwrap().value, json!(50));
        let applied = store.commit_proposal(&prop).unwrap();
        assert_eq!(applied.new_value, json!(120));
        assert_eq!(store.get("max_turns").unwrap().value, json!(120));
        let _ = fs::remove_dir_all(dir);
    }
}
