//! Where the app keeps its files, and how it writes them.

use std::io::Write;
use std::path::{Path, PathBuf};

/// `$XDG_DATA_HOME/<brand>-desktop`, or `~/.local/share/<brand>-desktop`.
/// `KEDGE_DESKTOP_DATA` points a test run at a folder of its own. Never /tmp.
pub fn data_folder(brand_id: &str) -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    folder(
        var("KEDGE_DESKTOP_DATA"),
        var("XDG_DATA_HOME"),
        var("HOME"),
        brand_id,
    )
}

fn folder(
    custom: Option<PathBuf>,
    xdg: Option<PathBuf>,
    home: Option<PathBuf>,
    brand_id: &str,
) -> Option<PathBuf> {
    if custom.is_some() {
        return custom;
    }
    // The XDG rules say a relative path there is to be ignored.
    let base = xdg
        .filter(|p| p.has_root())
        .or_else(|| home.map(|h| h.join(".local").join("share")))?;
    let safe: String = brand_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    Some(base.join(format!(
        "{}-desktop",
        if safe.is_empty() { "talyon" } else { &safe }
    )))
}

/// Written whole or not at all, and readable by this user only.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        make_private_dir(dir)?;
    }
    let temp = path.with_extension("tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temp, path)
}

pub fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A fresh folder for one test.
    pub fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("talyon-linux-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn data_goes_to_the_users_own_folder() {
        let p = |s: &str| Some(PathBuf::from(s));
        assert_eq!(
            folder(None, p("/x/data"), p("/home/a"), "talyon"),
            p("/x/data/talyon-desktop")
        );
        assert_eq!(
            folder(None, None, p("/home/a"), "talyon"),
            p("/home/a/.local/share/talyon-desktop")
        );
        assert_eq!(
            folder(None, p("relative"), p("/home/a"), "../x"),
            p("/home/a/.local/share/x-desktop")
        );
        assert_eq!(folder(p("/t"), p("/x"), None, "talyon"), p("/t"));
        assert_eq!(folder(None, None, None, "talyon"), None);
    }

    #[test]
    fn a_file_is_replaced_whole() {
        let path = temp("files").join("deep").join("a.json");
        write_private(&path, b"one").unwrap();
        write_private(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert!(!path.with_extension("tmp").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
