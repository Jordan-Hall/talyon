//! Passwords and the sign-in, in the desktop's own keyring. With no keyring
//! they are kept in memory until the app closes; they are never put in a file.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

pub const NOT_KEPT: &str = "This desktop has no keyring open, so your passwords and sign-in are kept only until you close the app. Unlock or install a keyring, such as GNOME Keyring or KWallet, to keep them.";

pub trait Secrets: Send + Sync {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&self, key: &str, label: &str, value: &str);
    fn delete(&self, key: &str);
    /// Whether what is saved is still there after a restart.
    fn lasting(&self) -> bool;
}

#[derive(Default)]
pub struct InMemory(Mutex<HashMap<String, String>>);

impl Secrets for InMemory {
    fn get(&self, key: &str) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
    }
    fn set(&self, key: &str, _: &str, value: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.into(), value.into());
    }
    fn delete(&self, key: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
    }
    fn lasting(&self) -> bool {
        false
    }
}

/// The keyring, with what was read this run beside it, so one that is locked
/// halfway through does not lose the sign-in.
pub struct Keyring {
    app: String,
    here: InMemory,
    works: AtomicBool,
}

impl Keyring {
    pub fn new(app: &str) -> Self {
        let k = Self {
            app: app.into(),
            here: InMemory::default(),
            works: AtomicBool::new(false),
        };
        k.works.store(store::ready(), Ordering::Relaxed);
        k
    }
}

impl Secrets for Keyring {
    fn get(&self, key: &str) -> Option<String> {
        self.here.get(key).or_else(|| {
            let found = store::get(&self.app, key)?;
            self.here.set(key, "", &found);
            Some(found)
        })
    }
    fn set(&self, key: &str, label: &str, value: &str) {
        self.here.set(key, label, value);
        self.works
            .store(store::set(&self.app, key, label, value), Ordering::Relaxed);
    }
    fn delete(&self, key: &str) {
        self.here.delete(key);
        store::delete(&self.app, key);
    }
    fn lasting(&self) -> bool {
        self.works.load(Ordering::Relaxed)
    }
}

#[cfg(target_os = "linux")]
mod store {
    use secret_service::blocking::SecretService;
    use secret_service::EncryptionType;
    use std::collections::HashMap;

    fn attributes<'a>(app: &'a str, key: &'a str) -> HashMap<&'a str, &'a str> {
        HashMap::from([("application", app), ("key", key)])
    }

    pub fn ready() -> bool {
        SecretService::connect(EncryptionType::Dh).is_ok_and(|s| s.get_default_collection().is_ok())
    }

    pub fn get(app: &str, key: &str) -> Option<String> {
        let s = SecretService::connect(EncryptionType::Dh).ok()?;
        let found = s.search_items(attributes(app, key)).ok()?;
        let item = found.unlocked.first().or(found.locked.first())?;
        item.ensure_unlocked().or_else(|_| item.unlock()).ok()?;
        String::from_utf8(item.get_secret().ok()?).ok()
    }

    pub fn set(app: &str, key: &str, label: &str, value: &str) -> bool {
        let save = || -> Result<(), secret_service::Error> {
            let s = SecretService::connect(EncryptionType::Dh)?;
            let c = s.get_default_collection()?;
            if c.is_locked()? {
                c.unlock()?;
            }
            c.create_item(
                label,
                attributes(app, key),
                value.as_bytes(),
                true,
                "text/plain",
            )?;
            Ok(())
        };
        save().is_ok()
    }

    pub fn delete(app: &str, key: &str) {
        let Ok(s) = SecretService::connect(EncryptionType::Dh) else {
            return;
        };
        let Ok(found) = s.search_items(attributes(app, key)) else {
            return;
        };
        for item in found.unlocked.iter().chain(&found.locked) {
            let _ = item.unlock();
            let _ = item.delete();
        }
    }
}

/// Only so the logic can be tested on another system: it says it keeps nothing.
#[cfg(not(target_os = "linux"))]
mod store {
    pub fn ready() -> bool {
        false
    }
    pub fn get(_: &str, _: &str) -> Option<String> {
        None
    }
    pub fn set(_: &str, _: &str, _: &str, _: &str) -> bool {
        false
    }
    pub fn delete(_: &str, _: &str) {}
}
