//! Secret storage.
//!
//! On Windows secrets live in the Credential Manager (per-user, encrypted by the OS, visible in
//! *Control Panel > Credential Manager > Windows Credentials* as `R6Fixer/<name>`). Everywhere
//! else there is no store, so a session-only in-memory vault stands in for development.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

/// Credential Manager target prefix.
pub const SERVICE: &str = "R6Fixer";
/// Name under which the stats.cc API key is stored.
pub const STATSCC_API_KEY: &str = "stats.cc API key";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretError(pub String);

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SecretError {}

pub trait SecretBackend: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError>;
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError>;
    /// Deleting something that is not there is not an error.
    fn delete(&self, name: &str) -> Result<(), SecretError>;
    /// Where secrets end up, for display.
    fn describe(&self) -> &'static str;
    /// Whether secrets survive the app closing.
    fn persistent(&self) -> bool;
}

/// Session-only storage: used by tests and on platforms without a native store.
#[derive(Default)]
pub struct MemoryBackend {
    values: Mutex<HashMap<String, String>>,
}

impl SecretBackend for MemoryBackend {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        Ok(self.values.lock().unwrap().get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        self.values.lock().unwrap().insert(name.to_string(), value.to_string());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), SecretError> {
        self.values.lock().unwrap().remove(name);
        Ok(())
    }
    fn describe(&self) -> &'static str {
        "memory (this session only)"
    }
    fn persistent(&self) -> bool {
        false
    }
}

#[cfg(windows)]
mod credential_manager {
    use std::sync::Arc;

    use keyring_core::{Entry, Error, api::CredentialStore};

    use super::{SERVICE, SecretBackend, SecretError};

    pub struct CredentialManager {
        store: Arc<CredentialStore>,
    }

    fn err(error: Error) -> SecretError {
        SecretError(format!("Windows Credential Manager: {error}"))
    }

    impl CredentialManager {
        pub fn new() -> Result<Self, SecretError> {
            let store: Arc<CredentialStore> = windows_native_keyring_store::Store::new().map_err(err)?;
            Ok(Self { store })
        }

        fn entry(&self, name: &str) -> Result<Entry, SecretError> {
            Entry::new_in_store(&self.store, SERVICE, name).map_err(err)
        }
    }

    impl SecretBackend for CredentialManager {
        fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
            match self.entry(name)?.get_password() {
                Ok(value) => Ok(Some(value)),
                Err(Error::NoEntry) => Ok(None),
                Err(error) => Err(err(error)),
            }
        }
        fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
            self.entry(name)?.set_password(value).map_err(err)
        }
        fn delete(&self, name: &str) -> Result<(), SecretError> {
            match self.entry(name)?.delete_credential() {
                Ok(()) | Err(Error::NoEntry) => Ok(()),
                Err(error) => Err(err(error)),
            }
        }
        fn describe(&self) -> &'static str {
            "Windows Credential Manager"
        }
        fn persistent(&self) -> bool {
            true
        }
    }
}

/// A secret backend plus the app's conventions for using it.
pub struct Vault {
    backend: Box<dyn SecretBackend>,
}

impl Vault {
    pub fn new(backend: Box<dyn SecretBackend>) -> Self {
        Self { backend }
    }

    /// The platform's native store (Credential Manager on Windows).
    pub fn system() -> Self {
        #[cfg(windows)]
        {
            match credential_manager::CredentialManager::new() {
                Ok(manager) => return Self::new(Box::new(manager)),
                // Extremely unlikely; fall through to the session-only vault rather than crash.
                Err(error) => eprintln!("{error}"),
            }
        }
        Self::new(Box::new(MemoryBackend::default()))
    }

    pub fn describe(&self) -> &'static str {
        self.backend.describe()
    }

    pub fn persistent(&self) -> bool {
        self.backend.persistent()
    }

    pub fn statscc_key(&self) -> Result<Option<String>, SecretError> {
        Ok(self.backend.get(STATSCC_API_KEY)?.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()))
    }

    pub fn set_statscc_key(&self, key: &str) -> Result<(), SecretError> {
        self.backend.set(STATSCC_API_KEY, key.trim())
    }

    pub fn clear_statscc_key(&self) -> Result<(), SecretError> {
        self.backend.delete(STATSCC_API_KEY)
    }
}

/// The key to send to stats.cc: the vault's, else the `STATSCC_API_KEY` environment variable.
pub fn effective_statscc_key(vault_key: Option<&str>) -> Option<String> {
    vault_key
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(str::to_string)
        .or_else(|| std::env::var("STATSCC_API_KEY").ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statscc_key_round_trip_trims_and_clears() {
        let vault = Vault::new(Box::new(MemoryBackend::default()));
        assert_eq!(vault.statscc_key().unwrap(), None);
        vault.set_statscc_key("  scc_abc \n").unwrap();
        assert_eq!(vault.statscc_key().unwrap().as_deref(), Some("scc_abc"));
        vault.clear_statscc_key().unwrap();
        assert_eq!(vault.statscc_key().unwrap(), None);
        vault.clear_statscc_key().unwrap(); // clearing twice is fine
    }

    #[test]
    fn blank_values_read_back_as_absent() {
        let vault = Vault::new(Box::new(MemoryBackend::default()));
        vault.set_statscc_key("   ").unwrap();
        assert_eq!(vault.statscc_key().unwrap(), None);
    }

    #[test]
    fn vault_key_wins_over_environment() {
        assert_eq!(effective_statscc_key(Some(" k ")).as_deref(), Some("k"));
    }
}
