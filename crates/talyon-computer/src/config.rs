//! Where this computer keeps its pairing and its conversations.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

pub const HOME_ENV: &str = "GD_COMPUTER_HOME";

pub fn home() -> PathBuf {
    if let Some(p) = std::env::var_os(HOME_ENV) {
        return p.into();
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library").join("Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share"))
            })
    };
    base.unwrap_or_else(|| ".".into()).join("gd-computer")
}

#[derive(Clone, Debug)]
pub struct Config {
    pub hub: String,
    pub token: String,
    pub name: String,
}

/// A whole address, encrypted unless it is this machine.
pub fn hub_address(raw: &str) -> Result<String, String> {
    let url = raw.trim().trim_end_matches('/');
    let host = url
        .strip_prefix("http://")
        .map(|r| r.split(['/', ':']).next().unwrap_or(""));
    if url.len() > 8 && url.starts_with("https://")
        || matches!(host, Some("127.0.0.1" | "localhost"))
    {
        Ok(url.to_string())
    } else {
        Err("the website address must start with https://".into())
    }
}

/// Written beside, then moved over, so a crash leaves the old file.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    io::Write::write_all(&mut o.open(&tmp)?, text.as_bytes())?;
    std::fs::rename(&tmp, path)
}

pub fn load(home: &Path) -> Option<Config> {
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("config.json")).ok()?).ok()?;
    let s = |k: &str| v[k].as_str().map(str::to_string);
    Some(Config {
        hub: hub_address(&s("hub")?).ok()?,
        token: s("token")?,
        name: s("name").unwrap_or_default(),
    })
}

pub fn save(home: &Path, c: &Config) -> io::Result<()> {
    std::fs::create_dir_all(home)?;
    write(
        &home.join("config.json"),
        &json!({"hub": c.hub, "token": c.token, "name": c.name}).to_string(),
    )
}

pub fn forget(home: &Path) -> io::Result<()> {
    std::fs::remove_file(home.join("config.json"))
}
