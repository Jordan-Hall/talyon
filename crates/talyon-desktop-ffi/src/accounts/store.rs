//! What is kept on this computer: passwords in the system's own password store,
//! everything else in files only this user can read.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

/// The system's password store (Mac Keychain, Linux Secret Service).
///
/// "Nothing saved" and "the store could not be read" are different answers:
/// only the first means signed out.
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    fn delete(&self, key: &str) -> Result<(), String>;
}

/// Kept until the app closes: tests, and systems with no store wired up here.
#[cfg(any(test, not(any(target_os = "macos", target_os = "linux"))))]
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

#[cfg(any(test, not(any(target_os = "macos", target_os = "linux"))))]
impl SecretStore for MemoryStore {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        Ok(super::lock(&self.0).get(key).cloned())
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        super::lock(&self.0).insert(key.into(), value.into());
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<(), String> {
        super::lock(&self.0).remove(key);
        Ok(())
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub struct SystemStore {
    pub service: String,
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl SystemStore {
    fn entry(&self, key: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, key).map_err(|e| e.to_string())
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl SecretStore for SystemStore {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        match self.entry(key)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.entry(key)?
            .set_password(value)
            .map_err(|e| e.to_string())
    }
    fn delete(&self, key: &str) -> Result<(), String> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

pub fn system_store(service: &str) -> Box<dyn SecretStore> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        Box::new(SystemStore {
            service: service.into(),
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        // Windows keeps its own accounts (desktop/windows), under data protection.
        let _ = service;
        Box::new(MemoryStore::default())
    }
}

/// The store, with what this run already knows in front of it. A store that is
/// missing or locked costs being remembered, never the connection itself.
pub struct Secrets {
    store: Box<dyn SecretStore>,
    known: Mutex<HashMap<String, Option<String>>>,
    problem: Mutex<Option<String>>,
}

impl Secrets {
    pub fn new(store: Box<dyn SecretStore>) -> Self {
        Self {
            store,
            known: Mutex::default(),
            problem: Mutex::default(),
        }
    }

    /// Why the last save was not kept, if it was not.
    pub fn problem(&self) -> Option<String> {
        super::lock(&self.problem).clone()
    }

    pub fn get(&self, key: &str) -> Result<Option<String>, String> {
        if let Some(v) = super::lock(&self.known).get(key) {
            return Ok(v.clone());
        }
        let v = self.store.get(key)?;
        super::lock(&self.known).insert(key.into(), v.clone());
        Ok(v)
    }

    pub fn set(&self, key: &str, value: &str) {
        super::lock(&self.known).insert(key.into(), Some(value.into()));
        let result = self.store.set(key, value);
        if result.is_err() {
            // An older value left behind would be tried, and refused, next time.
            let _ = self.store.delete(key);
        }
        *super::lock(&self.problem) = result.err();
    }

    pub fn delete(&self, key: &str) {
        super::lock(&self.known).insert(key.into(), None);
        let _ = self.store.delete(key);
    }
}

pub fn private_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Writes the whole file or leaves the old one, readable by this user only.
pub fn private_write(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let temp = path.with_extension("tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let save = || -> std::io::Result<()> {
        let mut file = options.open(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)
    };
    save().map_err(|e| format!("cannot save {}: {e}", path.display()))
}
