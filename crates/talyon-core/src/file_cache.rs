//! A parsed file kept in memory until the file changes: model files are read
//! on every decision but written only when a model is installed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

type Kept<T> = HashMap<PathBuf, (SystemTime, u64, Option<Arc<T>>)>;

/// One kind of file. A file that does not parse is remembered too, so a
/// broken one is not read again until it is replaced.
pub struct FileCache<T>(LazyLock<Mutex<Kept<T>>>);

impl<T: serde::de::DeserializeOwned> FileCache<T> {
    pub const fn new() -> Self {
        Self(LazyLock::new(Default::default))
    }

    /// The parsed file, or `None` when it is missing or does not parse.
    pub fn get(&self, path: &Path) -> Option<Arc<T>> {
        // A change is seen by the time and size the file system keeps.
        let stamp = std::fs::metadata(path)
            .and_then(|m| Ok((m.modified()?, m.len())))
            .ok();
        let Some((time, len)) = stamp else {
            self.0.lock().unwrap().remove(path);
            return None;
        };
        if let Some((t, l, v)) = self.0.lock().unwrap().get(path)
            && (*t, *l) == (time, len)
        {
            return v.clone();
        }
        let v = std::fs::read(path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .map(Arc::new);
        self.0
            .lock()
            .unwrap()
            .insert(path.to_path_buf(), (time, len, v.clone()));
        v
    }
}

impl<T: serde::de::DeserializeOwned> Default for FileCache<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_once_until_the_file_changes() {
        static C: FileCache<Vec<u32>> = FileCache::new();
        let p = std::env::temp_dir().join(format!("file-cache-{}.json", std::process::id()));
        std::fs::write(&p, "[1]").unwrap();
        let a = C.get(&p).unwrap();
        assert!(Arc::ptr_eq(&a, &C.get(&p).unwrap()));
        std::fs::write(&p, "[1,2]").unwrap();
        assert_eq!(*C.get(&p).unwrap(), [1, 2]);
        std::fs::write(&p, "not json").unwrap();
        assert!(C.get(&p).is_none());
        std::fs::remove_file(&p).unwrap();
        assert!(C.get(&p).is_none());
        assert_eq!(*a, [1]);
    }
}
