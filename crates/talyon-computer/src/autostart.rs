//! Starts this program when the member signs in to their computer, as them
//! and without any extra rights, and stops doing so when they unpair.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(any(windows, target_os = "linux"))]
const NAME: &str = "gd-computer";
#[cfg(target_os = "macos")]
const LABEL: &str = "com.golddesk.computer";

fn ran(c: &mut Command) -> io::Result<()> {
    match c
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?
    {
        s if s.success() => Ok(()),
        s => Err(io::Error::other(format!("the system refused ({s})"))),
    }
}

/// A path inside a systemd unit, where `%`, `"` and `\` mean something.
#[cfg(any(target_os = "linux", test))]
fn unit(exe: &str) -> String {
    let exe = exe
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$");
    format!("[Unit]\nDescription=AI for your other devices\n\n[Service]\nExecStart=\"{exe}\" run\nRestart=on-failure\nRestartSec=30\n\n[Install]\nWantedBy=default.target\n")
}

#[cfg(any(target_os = "macos", test))]
fn plist(label: &str, exe: &str) -> String {
    let exe = exe
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>{label}</string><key>ProgramArguments</key><array><string>{exe}</string><string>run</string></array><key>RunAtLoad</key><true/><key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict><key>ThrottleInterval</key><integer>30</integer></dict></plist>\n")
}

#[cfg(windows)]
pub fn on(exe: &Path) -> io::Result<()> {
    // conhost --headless: no window appears at sign-in.
    let line = format!("conhost.exe --headless \"{}\" run", exe.display());
    ran(Command::new("reg").args([
        "add", RUN_KEY, "/v", NAME, "/t", "REG_SZ", "/d", &line, "/f",
    ]))?;
    Command::new("conhost.exe")
        .arg("--headless")
        .arg(exe)
        .arg("run")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

#[cfg(windows)]
pub fn off() -> io::Result<()> {
    ran(Command::new("reg").args(["delete", RUN_KEY, "/v", NAME, "/f"]))
}

#[cfg(target_os = "macos")]
fn file() -> io::Result<std::path::PathBuf> {
    let home = std::env::var_os("HOME").ok_or_else(|| io::Error::other("no home folder"))?;
    Ok(Path::new(&home)
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

#[cfg(target_os = "macos")]
pub fn on(exe: &Path) -> io::Result<()> {
    let f = file()?;
    std::fs::create_dir_all(f.parent().unwrap_or(Path::new("/")))?;
    let _ = ran(Command::new("launchctl").arg("unload").arg(&f));
    std::fs::write(&f, plist(LABEL, &exe.to_string_lossy()))?;
    ran(Command::new("launchctl").arg("load").arg(&f))
}

#[cfg(target_os = "macos")]
pub fn off() -> io::Result<()> {
    let f = file()?;
    let _ = ran(Command::new("launchctl").arg("unload").arg(&f));
    std::fs::remove_file(f)
}

#[cfg(target_os = "linux")]
fn file() -> io::Result<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")))
        .ok_or_else(|| io::Error::other("no home folder"))?;
    Ok(base.join("systemd/user").join(format!("{NAME}.service")))
}

#[cfg(target_os = "linux")]
pub fn on(exe: &Path) -> io::Result<()> {
    let f = file()?;
    std::fs::create_dir_all(f.parent().unwrap_or(Path::new("/")))?;
    std::fs::write(&f, unit(&exe.to_string_lossy()))?;
    ran(Command::new("systemctl").args(["--user", "daemon-reload"]))?;
    ran(Command::new("systemctl").args(["--user", "enable", NAME]))?;
    ran(Command::new("systemctl").args(["--user", "restart", NAME]))
}

#[cfg(target_os = "linux")]
pub fn off() -> io::Result<()> {
    let _ = ran(Command::new("systemctl").args(["--user", "disable", "--now", NAME]));
    std::fs::remove_file(file()?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn paths_cannot_change_what_is_started() {
        assert!(super::unit("/a b/%n\"x").contains("ExecStart=\"/a b/%%n\\\"x\" run\n"));
        assert!(super::plist("l", "/a&<b>")
            .contains("<string>/a&amp;&lt;b&gt;</string><string>run</string>"));
    }
}
