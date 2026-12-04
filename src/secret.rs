//! Provider API keys: the [`Secret`] wrapper (never printed, wiped on drop), redaction of any text
//! that might echo a key, and the key store. On Windows keys live only in Credential Manager as
//! generic credentials named `Prime Agent Desktop/<provider>`; nothing else in the app writes
//! them anywhere (not providers.json, not models.json, not session files, not logs). Elsewhere
//! (the Linux `cargo check` sandbox, tests) an in-process map stands in.

use std::fmt;

/// The Credential Manager "service" every key is filed under.
pub const SERVICE: &str = "Prime Agent Desktop";

/// An API key. `Debug` prints `Secret(redacted)`; there is no `Display`, so a key cannot reach a
/// log line or a label by `format!` accident. The bytes are overwritten when it is dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Trims surrounding whitespace (a pasted key often carries a newline) and refuses anything
    /// that cannot be an API key: empty, inner whitespace or control characters, or absurdly long.
    pub fn parse(raw: &str) -> Result<Self, &'static str> {
        let key = raw.trim();
        if key.is_empty() {
            return Err("Paste a key first.");
        }
        if key.len() > 512 {
            return Err("That is too long to be an API key.");
        }
        if key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("API keys have no spaces or line breaks.");
        }
        if !key.is_ascii() {
            return Err("API keys are plain ASCII.");
        }
        Ok(Self(key.to_owned()))
    }

    /// The key itself, for the one place that needs it (a child-process env var or a request
    /// header). Never format it.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// `••••3f9a`-style hint: the last four characters of a key long enough that four reveal
    /// nothing useful, otherwise only dots.
    pub fn hint(&self) -> String {
        let n = self.0.chars().count();
        if n >= 20 {
            let tail: String = self.0.chars().skip(n - 4).collect();
            format!("••••{tail}")
        } else {
            "••••".into()
        }
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(redacted)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // Overwrite in place; volatile so the store is not optimised away.
        // SAFETY: zero bytes keep the String valid UTF-8.
        for byte in unsafe { self.0.as_bytes_mut() } {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
    }
}

/// Replaces every occurrence of each key in `text` with `[redacted]` (error bodies and process
/// output can echo a request back).
pub fn redact(text: &str, secrets: &[&Secret]) -> String {
    let mut out = text.to_owned();
    for secret in secrets {
        let key = secret.expose();
        if key.len() >= 4 {
            out = out.replace(key, "[redacted]");
        }
    }
    out
}

/// Where keys are kept.
pub trait KeyStore: Send + Sync {
    fn get(&self, provider: &str) -> Result<Option<Secret>, String>;
    fn set(&self, provider: &str, key: &Secret) -> Result<(), String>;
    fn delete(&self, provider: &str) -> Result<(), String>;
    /// What the settings screen says about where keys go.
    fn describe(&self) -> &'static str;
}

/// The credential's target name in Credential Manager.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn target(provider: &str) -> String {
    format!("{SERVICE}/{provider}")
}

/// The platform store.
pub fn store() -> &'static dyn KeyStore {
    #[cfg(windows)]
    {
        static STORE: CredentialManager = CredentialManager;
        &STORE
    }
    #[cfg(not(windows))]
    {
        static STORE: std::sync::OnceLock<MemoryStore> = std::sync::OnceLock::new();
        STORE.get_or_init(MemoryStore::default)
    }
}

/// Windows Credential Manager (generic credentials, `keyring`'s `windows-native` store).
#[cfg(windows)]
pub struct CredentialManager;

#[cfg(windows)]
impl CredentialManager {
    fn entry(provider: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new_with_target(&target(provider), SERVICE, provider).map_err(|e| e.to_string())
    }
}

#[cfg(windows)]
impl KeyStore for CredentialManager {
    fn get(&self, provider: &str) -> Result<Option<Secret>, String> {
        match Self::entry(provider)?.get_password() {
            Ok(raw) => {
                let secret = Secret::parse(&raw).ok();
                // Wipe the copy keyring handed back.
                let mut raw = raw;
                for byte in unsafe { raw.as_bytes_mut() } {
                    unsafe { std::ptr::write_volatile(byte, 0) };
                }
                Ok(secret)
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn set(&self, provider: &str, key: &Secret) -> Result<(), String> {
        Self::entry(provider)?.set_password(key.expose()).map_err(|e| e.to_string())
    }

    fn delete(&self, provider: &str) -> Result<(), String> {
        match Self::entry(provider)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn describe(&self) -> &'static str {
        "Windows Credential Manager"
    }
}

/// An in-process store: keys vanish when the app exits. Used off Windows and in tests.
#[derive(Default)]
pub struct MemoryStore(std::sync::Mutex<std::collections::HashMap<String, Secret>>);

impl KeyStore for MemoryStore {
    fn get(&self, provider: &str) -> Result<Option<Secret>, String> {
        Ok(self.0.lock().map_err(|e| e.to_string())?.get(provider).cloned())
    }

    fn set(&self, provider: &str, key: &Secret) -> Result<(), String> {
        self.0.lock().map_err(|e| e.to_string())?.insert(provider.to_owned(), key.clone());
        Ok(())
    }

    fn delete(&self, provider: &str) -> Result<(), String> {
        self.0.lock().map_err(|e| e.to_string())?.remove(provider);
        Ok(())
    }

    fn describe(&self) -> &'static str {
        "memory only (this platform has no credential store wired up)"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_print() {
        let key = Secret::parse("  sk-subq-0123456789abcdef0123\n").unwrap();
        assert_eq!(key.expose(), "sk-subq-0123456789abcdef0123");
        assert_eq!(format!("{key:?}"), "Secret(redacted)");
        assert_eq!(format!("{:?}", Some(&key)), "Some(Secret(redacted))");
        assert_eq!(key.hint(), "••••0123");
        assert_eq!(Secret::parse("short").unwrap().hint(), "••••");
    }

    #[test]
    fn junk_is_not_a_key() {
        assert!(Secret::parse("   ").is_err());
        assert!(Secret::parse("two words").is_err());
        assert!(Secret::parse("line\nbreak").is_err());
        assert!(Secret::parse("ключ").is_err());
        assert!(Secret::parse(&"x".repeat(600)).is_err());
    }

    #[test]
    fn redaction_removes_every_copy() {
        let key = Secret::parse("sk-live-abcdef123456").unwrap();
        let text = "401: bad key sk-live-abcdef123456 (sent sk-live-abcdef123456)";
        let clean = redact(text, &[&key]);
        assert!(!clean.contains(key.expose()));
        assert_eq!(clean, "401: bad key [redacted] (sent [redacted])");
    }

    #[test]
    fn memory_store_round_trips() {
        let store = MemoryStore::default();
        let key = Secret::parse("sk-test-1234567890").unwrap();
        assert_eq!(store.get("subq").unwrap(), None);
        store.set("subq", &key).unwrap();
        assert_eq!(store.get("subq").unwrap().unwrap().expose(), key.expose());
        store.delete("subq").unwrap();
        store.delete("subq").unwrap();
        assert_eq!(store.get("subq").unwrap(), None);
    }

    /// The real Credential Manager on the Windows CI runner: write, read back, delete, under a
    /// throwaway provider name so it never touches a real key.
    #[cfg(windows)]
    #[test]
    fn credential_manager_round_trips() {
        let store = CredentialManager;
        let provider = format!("ci-test-{}", std::process::id());
        let key = Secret::parse("sk-ci-test-0000000000000000").unwrap();
        store.set(&provider, &key).unwrap();
        assert_eq!(store.get(&provider).unwrap().unwrap().expose(), key.expose());
        store.delete(&provider).unwrap();
        assert_eq!(store.get(&provider).unwrap(), None);
    }
}
