//! Persistent user settings (`%APPDATA%\R6Fixer\settings.json`).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    /// Follow the operating system.
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    /// Look for a newer version when the app starts.
    pub check_for_updates: bool,
    /// Offer GitHub pre-releases as updates too. Off by default: stable releases only.
    pub include_prereleases: bool,
    /// A Rainbow Six Siege folder (or a library containing it) to look in, for installs the
    /// launchers do not report. Empty = automatic only.
    pub game_dir: String,
    /// The stats.cc API key as 0.2.x stored it, in plain text. It is only ever read, to move it
    /// into the secret vault ([`Settings::migrate_legacy_key`]); once moved it is cleared and
    /// no longer written back to the file.
    #[serde(skip_serializing_if = "String::is_empty")]
    statscc_api_key: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            check_for_updates: true,
            include_prereleases: false,
            game_dir: String::new(),
            statscc_api_key: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Migration {
    NothingToMigrate,
    /// The key now lives in the vault; the caller should save the settings to drop it from disk.
    Migrated,
    /// The vault cannot keep secrets across runs (not Windows), so the file is left alone.
    Skipped,
    /// The vault refused the key. The plain-text copy stays so the key is not lost.
    Failed(String),
}

impl Settings {
    pub fn path() -> PathBuf {
        dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join(crate::APP_TITLE).join("settings.json")
    }

    /// A missing or unreadable file yields defaults; settings must never block startup.
    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &std::path::Path) -> Self {
        fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        self.save_to(&Self::path());
    }

    /// Failing to persist a preference is not worth interrupting the user for.
    pub fn save_to(&self, path: &std::path::Path) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    /// The extra game folder as a list (empty when unset).
    pub fn extra_game_dirs(&self) -> Vec<PathBuf> {
        let dir = self.game_dir.trim().trim_matches('"');
        if dir.is_empty() { Vec::new() } else { vec![PathBuf::from(dir)] }
    }

    /// A plain-text key left over from 0.2.x that has not been moved into the vault.
    pub fn legacy_key(&self) -> Option<&str> {
        Some(self.statscc_api_key.trim()).filter(|k| !k.is_empty())
    }

    /// Drop the legacy plain-text key (e.g. because the user just stored a new one).
    pub fn forget_legacy_key(&mut self) {
        self.statscc_api_key.clear();
    }

    /// Move a legacy plain-text key into the vault.
    pub fn migrate_legacy_key(&mut self, vault: &crate::secrets::Vault) -> Migration {
        let Some(key) = self.legacy_key().map(str::to_string) else {
            return Migration::NothingToMigrate;
        };
        if !vault.persistent() {
            return Migration::Skipped;
        }
        match vault.set_statscc_key(&key) {
            Ok(()) => {
                self.statscc_api_key.clear();
                Migration::Migrated
            }
            Err(error) => Migration::Failed(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::{MemoryBackend, SecretBackend, SecretError, Vault};

    #[test]
    fn round_trips_and_tolerates_garbage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("settings.json");

        assert_eq!(Settings::load_from(&path), Settings::default());

        let settings = Settings { theme: ThemeChoice::Dark, check_for_updates: false, ..Settings::default() };
        settings.save_to(&path);
        assert_eq!(Settings::load_from(&path), settings);

        fs::write(&path, "{ not json").unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default());

        // Unknown or missing fields fall back per-field.
        fs::write(&path, r#"{"theme":"light","future_field":1}"#).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.theme, ThemeChoice::Light);
        assert!(loaded.check_for_updates && !loaded.include_prereleases);
    }

    /// Pretends to be a persistent store (Credential Manager) while keeping values in memory.
    struct FakeCredentialManager(MemoryBackend);

    impl SecretBackend for FakeCredentialManager {
        fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
            self.0.get(name)
        }
        fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
            self.0.set(name, value)
        }
        fn delete(&self, name: &str) -> Result<(), SecretError> {
            self.0.delete(name)
        }
        fn describe(&self) -> &'static str {
            "fake"
        }
        fn persistent(&self) -> bool {
            true
        }
    }

    struct BrokenStore;

    impl SecretBackend for BrokenStore {
        fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
            Err(SecretError("locked".into()))
        }
        fn set(&self, _: &str, _: &str) -> Result<(), SecretError> {
            Err(SecretError("locked".into()))
        }
        fn delete(&self, _: &str) -> Result<(), SecretError> {
            Err(SecretError("locked".into()))
        }
        fn describe(&self) -> &'static str {
            "broken"
        }
        fn persistent(&self) -> bool {
            true
        }
    }

    fn legacy_file(dir: &std::path::Path) -> PathBuf {
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"theme":"dark","statscc_api_key":"scc_old"}"#).unwrap();
        path
    }

    #[test]
    fn legacy_plaintext_key_moves_into_the_vault_and_off_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = legacy_file(dir.path());
        let vault = Vault::new(Box::new(FakeCredentialManager(MemoryBackend::default())));

        let mut settings = Settings::load_from(&path);
        assert_eq!(settings.legacy_key(), Some("scc_old"));
        assert_eq!(settings.migrate_legacy_key(&vault), Migration::Migrated);
        settings.save_to(&path);

        assert_eq!(vault.statscc_key().unwrap().as_deref(), Some("scc_old"));
        let on_disk = fs::read_to_string(&path).unwrap();
        assert!(!on_disk.contains("scc_old") && !on_disk.contains("statscc_api_key"), "{on_disk}");
        assert_eq!(Settings::load_from(&path).theme, ThemeChoice::Dark, "other settings survive");
        assert_eq!(Settings::load_from(&path).migrate_legacy_key(&vault), Migration::NothingToMigrate);
    }

    #[test]
    fn a_failed_migration_keeps_the_key_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = legacy_file(dir.path());
        let mut settings = Settings::load_from(&path);
        let outcome = settings.migrate_legacy_key(&Vault::new(Box::new(BrokenStore)));
        assert!(matches!(outcome, Migration::Failed(_)));
        settings.save_to(&path); // e.g. the user changes the theme afterwards
        assert!(fs::read_to_string(&path).unwrap().contains("scc_old"));
    }

    #[test]
    fn nothing_is_migrated_into_a_vault_that_forgets() {
        let dir = tempfile::tempdir().unwrap();
        let path = legacy_file(dir.path());
        let mut settings = Settings::load_from(&path);
        let outcome = settings.migrate_legacy_key(&Vault::new(Box::new(MemoryBackend::default())));
        assert_eq!(outcome, Migration::Skipped);
        assert_eq!(settings.legacy_key(), Some("scc_old"));
    }
}
