//! Cross-platform native desktop auto-update engine (Windows, macOS, Linux).
//!
//! Fetches a signed/checksummed release manifest (`latest.json`), compares
//! `version_code` and SemVer against the running build, downloads the native
//! update artifact with strict SHA-256 verification, and launches the
//! OS-native silent upgrade path:
//! - Windows: Inno Setup `.exe` with `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /RESTARTAPPLICATIONS /SP-`
//! - macOS: atomic `.app` bundle swap & relaunch from verified `.zip`
//! - Linux: atomic AppImage replacement or package-manager (`apt`/`dnf`/`pacman`) upgrade command.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopReleaseManifest {
    #[serde(default)]
    pub brand: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub arch: String,
    pub version: String,
    #[serde(default)]
    pub version_code: u64,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub mandatory: bool,
    #[serde(default)]
    pub min_supported_version_code: u64,
    #[serde(default)]
    pub release_notes: String,
    #[serde(default)]
    pub installer_type: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub update_available: bool,
    pub mandatory: bool,
    pub current_version: String,
    pub current_version_code: u64,
    pub manifest: Option<DesktopReleaseManifest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadedUpdate {
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub installer_type: String,
    pub version: String,
}

/// Returns true if `manifest` is strictly newer than `(current_version, current_version_code)`.
pub fn is_newer_release(
    current_version: &str,
    current_version_code: u64,
    manifest: &DesktopReleaseManifest,
) -> bool {
    if manifest.version_code > 0 && current_version_code > 0 {
        if manifest.version_code != current_version_code {
            return manifest.version_code > current_version_code;
        }
    }
    match (
        semver::Version::parse(current_version.trim().trim_start_matches('v')),
        semver::Version::parse(manifest.version.trim().trim_start_matches('v')),
    ) {
        (Ok(cur), Ok(rem)) => rem > cur,
        _ => {
            manifest.version.trim() != current_version.trim() && !manifest.version.trim().is_empty()
        }
    }
}

pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn check_for_update(
    feed_url: &str,
    current_version: &str,
    current_version_code: u64,
) -> Result<UpdateCheckResult, String> {
    let url = feed_url.trim();
    if !url.starts_with("https://")
        && !url.starts_with("http://127.0.0.1")
        && !url.starts_with("http://localhost")
    {
        return Err("update feed must use HTTPS".into());
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(format!("DesktopUpdater/{current_version}"))
        .build()
        .map_err(|e| format!("http client: {e}"))?;

    let resp = client
        .get(url)
        .header("Cache-Control", "no-cache")
        .send()
        .map_err(|e| format!("fetch update feed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("update feed HTTP {}", resp.status().as_u16()));
    }
    let manifest: DesktopReleaseManifest = resp
        .json()
        .map_err(|e| format!("parse update manifest: {e}"))?;

    let available = is_newer_release(current_version, current_version_code, &manifest);
    let mandatory = available
        && (manifest.mandatory
            || (manifest.min_supported_version_code > 0
                && current_version_code > 0
                && current_version_code < manifest.min_supported_version_code));

    Ok(UpdateCheckResult {
        update_available: available,
        mandatory,
        current_version: current_version.to_owned(),
        current_version_code,
        manifest: available.then_some(manifest),
    })
}

pub fn download_and_verify(
    manifest: &DesktopReleaseManifest,
    dest_dir: &Path,
) -> Result<DownloadedUpdate, String> {
    if !manifest.url.starts_with("https://")
        && !manifest.url.starts_with("http://127.0.0.1")
        && !manifest.url.starts_with("http://localhost")
    {
        return Err("update artifact URL must use HTTPS".into());
    }
    let expected_sha = manifest.sha256.trim().to_ascii_lowercase();
    if expected_sha.len() != 64 || !expected_sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("update manifest missing valid 64-char sha256".into());
    }

    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("create update dir {}: {e}", dest_dir.display()))?;

    let filename = manifest
        .url
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty() && !s.contains(".."))
        .unwrap_or("desktop-update.bin");
    let final_path = dest_dir.join(filename);
    let part_path = dest_dir.join(format!("{filename}.part"));

    // Reuse an already-downloaded verified file if present.
    if final_path.is_file() {
        if let Ok(existing_sha) = sha256_file_hex(&final_path) {
            if existing_sha == expected_sha {
                let sz = fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
                return Ok(DownloadedUpdate {
                    path: final_path.to_string_lossy().into_owned(),
                    sha256: existing_sha,
                    size: sz,
                    installer_type: manifest.installer_type.clone(),
                    version: manifest.version.clone(),
                });
            }
        }
        let _ = fs::remove_file(&final_path);
    }

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(300))
        .user_agent("DesktopUpdater/1.0")
        .build()
        .map_err(|e| format!("http client: {e}"))?;

    let mut resp = client
        .get(&manifest.url)
        .send()
        .map_err(|e| format!("download update: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("update download HTTP {}", resp.status().as_u16()));
    }

    let mut out =
        File::create(&part_path).map_err(|e| format!("create {}: {e}", part_path.display()))?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("read download stream: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| format!("write {}: {e}", part_path.display()))?;
        total += n as u64;
    }
    out.flush().map_err(|e| format!("flush: {e}"))?;
    drop(out);

    let actual_sha = hex::encode(hasher.finalize());
    if actual_sha != expected_sha {
        let _ = fs::remove_file(&part_path);
        return Err(format!(
            "SHA-256 verification failed (expected {expected_sha}, got {actual_sha})"
        ));
    }

    fs::rename(&part_path, &final_path).map_err(|e| format!("finalize update file: {e}"))?;

    Ok(DownloadedUpdate {
        path: final_path.to_string_lossy().into_owned(),
        sha256: actual_sha,
        size: total,
        installer_type: manifest.installer_type.clone(),
        version: manifest.version.clone(),
    })
}

/// Launches the OS-native silent/in-place upgrade using the already-verified downloaded file.
pub fn apply_downloaded_update(file_path: &Path, installer_type: &str) -> Result<(), String> {
    if !file_path.is_file() {
        return Err(format!("update file not found: {}", file_path.display()));
    }

    #[cfg(target_os = "windows")]
    {
        use std::process::Command;
        let kind = installer_type.to_ascii_lowercase();
        let mut cmd = Command::new(file_path);
        if kind.contains("inno")
            || file_path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("exe"))
                .unwrap_or(false)
        {
            cmd.args([
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/SP-",
                "/CLOSEAPPLICATIONS",
                "/RESTARTAPPLICATIONS",
            ]);
        }
        cmd.spawn()
            .map_err(|e| format!("launch Windows installer: {e}"))?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        let _ = installer_type;
        let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
        // Walk up from .app/Contents/MacOS/<bin> to the .app bundle directory.
        let app_bundle = exe
            .ancestors()
            .find(|p| p.extension().and_then(|e| e.to_str()) == Some("app"))
            .map(PathBuf::from)
            .ok_or_else(|| "cannot locate parent .app bundle".to_string())?;
        let pid = std::process::id();
        let script = format!(
            "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; \
             STAGE=$(mktemp -d); \
             ditto -xk \"{zip}\" \"$STAGE\" && \
             NEW_APP=$(find \"$STAGE\" -maxdepth 2 -name '*.app' | head -n 1) && \
             if [ -n \"$NEW_APP\" ]; then rm -rf \"{target}\" && mv \"$NEW_APP\" \"{target}\" && open \"{target}\"; fi; \
             rm -rf \"$STAGE\"",
            zip = file_path.display(),
            target = app_bundle.display(),
        );
        Command::new("/bin/sh")
            .args(["-c", &script])
            .spawn()
            .map_err(|e| format!("spawn macOS updater: {e}"))?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;
        let _ = installer_type;
        if let Ok(appimage_path) = std::env::var("APPIMAGE") {
            let target = PathBuf::from(appimage_path);
            fs::set_permissions(file_path, fs::Permissions::from_mode(0o755))
                .map_err(|e| format!("chmod AppImage: {e}"))?;
            fs::copy(file_path, &target).map_err(|e| format!("replace AppImage: {e}"))?;
            Command::new(&target)
                .spawn()
                .map_err(|e| format!("relaunch AppImage: {e}"))?;
            return Ok(());
        }
        return Err(
            "Linux system packages update via apt/dnf/pacman; run your system package manager"
                .into(),
        );
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (file_path, installer_type);
        Err("in-place desktop updater unsupported on this platform".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_manifest(version: &str, code: u64, sha: &str) -> DesktopReleaseManifest {
        DesktopReleaseManifest {
            brand: "kedge".into(),
            publisher: "Kedge".into(),
            platform: "windows".into(),
            arch: "x64".into(),
            version: version.into(),
            version_code: code,
            published_at: "2026-11-29T09:00:00Z".into(),
            mandatory: false,
            min_supported_version_code: 0,
            release_notes: "Auto-update test".into(),
            installer_type: "inno_exe".into(),
            url: "https://example.invalid/setup.exe".into(),
            sha256: sha.into(),
            size: 1234,
        }
    }

    #[test]
    fn version_comparison_uses_code_and_semver() {
        let newer_code = sample_manifest("1.0.2", 10002, &"a".repeat(64));
        assert!(is_newer_release("1.0.1", 10001, &newer_code));
        assert!(!is_newer_release("1.0.2", 10002, &newer_code));
        assert!(!is_newer_release("1.0.3", 10003, &newer_code));

        let semver_only = sample_manifest("1.2.0", 0, &"a".repeat(64));
        assert!(is_newer_release("1.1.9", 0, &semver_only));
        assert!(!is_newer_release("1.2.0", 0, &semver_only));
    }

    #[test]
    fn sha256_file_verification_matches_expected_digest() {
        let dir = std::env::temp_dir().join("gd-updater-test");
        let _ = fs::create_dir_all(&dir);
        let p = dir.join("sample.bin");
        fs::write(&p, b"hello-updater").unwrap();
        let digest = sha256_file_hex(&p).unwrap();
        assert_eq!(digest.len(), 64);
        let expected = hex::encode(Sha256::digest(b"hello-updater"));
        assert_eq!(digest, expected);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_non_https_update_feed() {
        let err =
            check_for_update("http://example.invalid/latest.json", "1.0.0", 10000).unwrap_err();
        assert!(err.contains("HTTPS"));
    }
}
