//! A tenant's brand, public: the app shows it on its sign-in screen before
//! anyone has signed in, and the admin page shows it after.

use axum::Json;
use axum::extract::{Path, State as AxState};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::{Actor, ApiError, ApiResult, State};
use crate::store;

pub async fn brand(AxState(hub): AxState<State>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let c = hub.db.lock().unwrap();
    let t = store::tenant(&c, &id)?
        .filter(|t| t.active())
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(public_brand(&t)))
}

/// What anyone may know about a brand before signing in.
pub fn public_brand(t: &store::Tenant) -> Value {
    json!({
        "id": t.id,
        "name": t.name,
        "accent": t.accent,
        "logo_url": t.has_logo.then(|| format!("/v1/tenants/{}/logo", t.id)),
        "registration": t.registration,
    })
}

pub async fn logo(AxState(hub): AxState<State>, Path(id): Path<String>) -> ApiResult<Response> {
    let c = hub.db.lock().unwrap();
    let (kind, bytes) = store::logo(&c, &id)?.ok_or_else(ApiError::not_found)?;
    Ok((
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "public, max-age=3600".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        bytes,
    )
        .into_response())
}

/// Which app a release is for: the native app, or the React Native app
/// (its own application id, installed beside the native one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppKind {
    Native,
    Rn,
}

/// Who a release is for. `Stable` is every phone; `Test` only signed-in
/// holders of `app.test_builds` in that brand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Stable,
    Test,
}

/// The files a channel publishes. Only the React Native app has a JavaScript
/// bundle: its signed manifest and the bundle it names. Only the native app
/// has delta patches (deploy/android/build.sh): `patch-<from>-<to>.zst`, the
/// first 16 hex digits of the two APKs' sha256.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppFile {
    Feed,
    Apk,
    BundleManifest,
    Bundle,
    Patch(String),
}

impl AppFile {
    /// The file named in a URL. Nothing else is served.
    pub fn parse(name: &str, kind: AppKind) -> Option<AppFile> {
        match (name, kind) {
            ("latest.json", _) => Some(AppFile::Feed),
            ("app.apk", _) => Some(AppFile::Apk),
            ("bundle.json", AppKind::Rn) => Some(AppFile::BundleManifest),
            ("index.android.bundle", AppKind::Rn) => Some(AppFile::Bundle),
            (name, AppKind::Native) if patch_name(name) => Some(AppFile::Patch(name.to_string())),
            _ => None,
        }
    }

    fn name(&self) -> &str {
        match self {
            AppFile::Feed => "latest.json",
            AppFile::Apk => "app.apk",
            AppFile::BundleManifest => "bundle.json",
            AppFile::Bundle => "index.android.bundle",
            AppFile::Patch(name) => name,
        }
    }

    fn content_type(&self) -> &'static str {
        match self {
            AppFile::Feed | AppFile::BundleManifest => "application/json",
            AppFile::Apk => "application/vnd.android.package-archive",
            AppFile::Bundle | AppFile::Patch(_) => "application/octet-stream",
        }
    }
}

/// `patch-`, 16 lower-case hex digits, `-`, 16 more, `.zst`, and nothing
/// else: no separator or extra dot can reach the path.
fn patch_name(name: &str) -> bool {
    let hex16 =
        |s: &str| s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    name.strip_prefix("patch-")
        .and_then(|rest| rest.strip_suffix(".zst"))
        .and_then(|rest| rest.split_once('-'))
        .is_some_and(|(from, to)| hex16(from) && hex16(to))
}

/// Where a brand's release lives, written by the build pipeline under
/// `data_dir/apps/<brand>/`:
///
/// - native, stable: `latest.json`, `app.apk` (where they always were, so
///   every phone already installed keeps finding them)
/// - native, test: `test/`
/// - React Native: `rn/stable/` and `rn/test/`
///
/// Only a valid brand id and the fixed names above are served, so the path
/// can never leave that folder.
pub fn app_file(
    data_dir: &std::path::Path,
    brand: &str,
    kind: AppKind,
    channel: Channel,
    file: &AppFile,
) -> Option<std::path::PathBuf> {
    if !store::valid_tenant_id(brand) || AppFile::parse(file.name(), kind).as_ref() != Some(file) {
        return None;
    }
    let mut dir = data_dir.join("apps").join(brand);
    match (kind, channel) {
        (AppKind::Native, Channel::Stable) => {}
        (AppKind::Native, Channel::Test) => dir.push("test"),
        (AppKind::Rn, Channel::Stable) => dir.extend(["rn", "stable"]),
        (AppKind::Rn, Channel::Test) => dir.extend(["rn", "test"]),
    }
    Some(dir.join(file.name()))
}

async fn serve_app_file(
    hub: &State,
    brand: &str,
    kind: AppKind,
    channel: Channel,
    file: AppFile,
    headers: &HeaderMap,
) -> ApiResult<Response> {
    let path =
        app_file(&hub.cfg.data_dir, brand, kind, channel, &file).ok_or_else(ApiError::not_found)?;
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| ApiError::not_found())?;
    let common = [
        (header::CONTENT_TYPE, file.content_type().to_string()),
        (header::CACHE_CONTROL, "no-cache".to_string()),
        (header::ACCEPT_RANGES, "bytes".to_string()),
    ];
    // A phone whose download broke off asks for the rest ("bytes=N-") and
    // appends it; anything else gets the whole file.
    let from = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(resume_from);
    match from {
        Some(start) if start > 0 && start < bytes.len() => {
            let range = format!("bytes {start}-{}/{}", bytes.len() - 1, bytes.len());
            Ok((
                StatusCode::PARTIAL_CONTENT,
                common,
                [(header::CONTENT_RANGE, range)],
                bytes[start..].to_vec(),
            )
                .into_response())
        }
        _ => Ok((common, bytes).into_response()),
    }
}

/// The start of an open-ended byte range, the only kind a resumed download asks for.
fn resume_from(range: &str) -> Option<usize> {
    range
        .trim()
        .strip_prefix("bytes=")?
        .strip_suffix('-')?
        .parse()
        .ok()
}

/// The native app's update feed for a brand (version stamp, name, size, download URL).
pub async fn app_feed(
    AxState(hub): AxState<State>,
    Path(brand): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    serve_app_file(
        &hub,
        &brand,
        AppKind::Native,
        Channel::Stable,
        AppFile::Feed,
        &headers,
    )
    .await
}

/// The APK the feed names. Android asks before installing it.
pub async fn app_apk(
    AxState(hub): AxState<State>,
    Path(brand): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    serve_app_file(
        &hub,
        &brand,
        AppKind::Native,
        Channel::Stable,
        AppFile::Apk,
        &headers,
    )
    .await
}

/// A delta patch the stable feed names, from one of the last few stable
/// APKs to the current one. Public, as `app.apk` is; only the patch file
/// pattern is served from this route.
pub async fn app_patch(
    AxState(hub): AxState<State>,
    Path((brand, file)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let file = match AppFile::parse(&file, AppKind::Native) {
        Some(f @ AppFile::Patch(_)) => f,
        _ => return Err(ApiError::not_found()),
    };
    serve_app_file(
        &hub,
        &brand,
        AppKind::Native,
        Channel::Stable,
        file,
        &headers,
    )
    .await
}

/// The React Native app's stable channel: its feed, APK, and signed JavaScript bundle.
pub async fn rn_stable(
    AxState(hub): AxState<State>,
    Path((brand, file)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let file = AppFile::parse(&file, AppKind::Rn).ok_or_else(ApiError::not_found)?;
    serve_app_file(&hub, &brand, AppKind::Rn, Channel::Stable, file, &headers).await
}

/// The native app's test channel. The route needs `app.test_builds`; the
/// brand in the path must be the one the caller acts in, so one brand's
/// testers never see another brand's builds.
pub async fn native_test(
    actor: Actor,
    AxState(hub): AxState<State>,
    Path((brand, file)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let file = AppFile::parse(&file, AppKind::Native).ok_or_else(ApiError::not_found)?;
    own_brand(&actor, &brand)?;
    serve_app_file(&hub, &brand, AppKind::Native, Channel::Test, file, &headers).await
}

/// The React Native app's test channel, as [`native_test`].
pub async fn rn_test(
    actor: Actor,
    AxState(hub): AxState<State>,
    Path((brand, file)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let file = AppFile::parse(&file, AppKind::Rn).ok_or_else(ApiError::not_found)?;
    own_brand(&actor, &brand)?;
    serve_app_file(&hub, &brand, AppKind::Rn, Channel::Test, file, &headers).await
}

/// A plain file name: letters, digits, `.`, `_`, `-`, never `..`.
fn plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name != "."
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// What a `Range` header asks of a file of `len` bytes.
#[derive(Debug, PartialEq, Eq)]
enum ByteRange {
    /// No usable single range: serve the whole file.
    Whole,
    /// Inclusive start and end, both inside the file.
    Part(u64, u64),
    Unsatisfiable,
}

fn byte_range(header: Option<&str>, len: u64) -> ByteRange {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else {
        return ByteRange::Whole;
    };
    if spec.contains(',') {
        return ByteRange::Whole;
    }
    let Some((a, b)) = spec.split_once('-') else {
        return ByteRange::Whole;
    };
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() {
        // "bytes=-N": the last N bytes.
        let Ok(n) = b.parse::<u64>() else {
            return ByteRange::Whole;
        };
        return if n == 0 || len == 0 {
            ByteRange::Unsatisfiable
        } else {
            ByteRange::Part(len.saturating_sub(n), len - 1)
        };
    }
    let Ok(start) = a.parse::<u64>() else {
        return ByteRange::Whole;
    };
    let end = if b.is_empty() {
        u64::MAX
    } else {
        match b.parse::<u64>() {
            Ok(e) => e,
            Err(_) => return ByteRange::Whole,
        }
    };
    if start >= len || end < start {
        return ByteRange::Unsatisfiable;
    }
    ByteRange::Part(start, end.min(len - 1))
}

/// Model and voice files the apps download, public, from `data_dir/models/`.
/// Streamed from disk (they run to hundreds of megabytes) with single-range
/// support so an interrupted download resumes.
pub async fn model_file(
    AxState(hub): AxState<State>,
    Path(file): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    if !plain_file_name(&file) {
        return Err(ApiError::not_found());
    }
    serve_model_path(hub.cfg.data_dir.join("models").join(&file), headers).await
}

/// Per-market 7-timeframe models and verified discovered rules (`data_dir/models/markets/<file>`).
pub async fn market_model_file(
    AxState(hub): AxState<State>,
    Path(file): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    if !plain_file_name(&file) {
        return Err(ApiError::not_found());
    }
    serve_model_path(
        hub.cfg.data_dir.join("models").join("markets").join(&file),
        headers,
    )
    .await
}

async fn serve_model_path(path: std::path::PathBuf, headers: HeaderMap) -> ApiResult<Response> {
    use futures::StreamExt;
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|_| ApiError::not_found())?;
    if !meta.is_file() {
        return Err(ApiError::not_found());
    }
    let len = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let etag = format!("\"{len:x}-{mtime:x}\"");
    let common = [
        (header::CONTENT_TYPE, "application/octet-stream".to_string()),
        (header::CACHE_CONTROL, "public, max-age=86400".to_string()),
        (header::ACCEPT_RANGES, "bytes".to_string()),
        (header::ETAG, etag.clone()),
    ];
    let matches = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|t| t.trim().trim_start_matches("W/") == etag || t.trim() == "*")
        });
    if matches {
        return Ok((StatusCode::NOT_MODIFIED, common).into_response());
    }
    let (status, start, count, content_range) = match byte_range(
        headers.get(header::RANGE).and_then(|v| v.to_str().ok()),
        len,
    ) {
        ByteRange::Whole => (StatusCode::OK, 0, len, None),
        ByteRange::Part(s, e) => (
            StatusCode::PARTIAL_CONTENT,
            s,
            e - s + 1,
            Some(format!("bytes {s}-{e}/{len}")),
        ),
        ByteRange::Unsatisfiable => {
            return Ok((
                StatusCode::RANGE_NOT_SATISFIABLE,
                common,
                [(header::CONTENT_RANGE, format!("bytes */{len}"))],
            )
                .into_response());
        }
    };
    let mut f = tokio::fs::File::open(&path)
        .await
        .map_err(|_| ApiError::not_found())?;
    if start > 0 {
        f.seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(|_| ApiError::not_found())?;
    }
    let stream = futures::stream::unfold(
        (f.take(count), vec![0u8; 64 * 1024]),
        |(mut r, mut buf)| async move {
            match r.read(&mut buf).await {
                Ok(0) => None,
                Ok(n) => Some((
                    Ok::<_, std::io::Error>(axum::body::Bytes::copy_from_slice(&buf[..n])),
                    (r, buf),
                )),
                Err(e) => Some((Err(e), (r, buf))),
            }
        },
    )
    // The compressor may ask again after the end, which `unfold` panics on.
    .fuse();
    let mut resp = (
        status,
        common,
        [(header::CONTENT_LENGTH, count.to_string())],
        axum::body::Body::from_stream(stream),
    )
        .into_response();
    if let Some(cr) = content_range {
        resp.headers_mut()
            .insert(header::CONTENT_RANGE, cr.parse().unwrap());
    }
    Ok(resp)
}

/// Self-hosted Linux & desktop package repository files under `data_dir/pkg/`
/// (APT `.deb` + `dists/...`, RPM/DNF/Zypper `rpm/...`, Arch Pacman `arch/...`,
/// AppImage, GPG public key `gpg.asc`, and auto-detecting `install.sh`).
pub async fn pkg_file(
    AxState(hub): AxState<State>,
    Path(rel): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    use futures::StreamExt;
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut path = hub.cfg.data_dir.join("pkg");
    let mut depth = 0usize;
    let mut last_seg = "";
    for seg in rel.split('/') {
        if seg.is_empty()
            || seg == "."
            || seg == ".."
            || seg.contains("..")
            || seg.len() > 200
            || !seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+' | b'~'))
        {
            return Err(ApiError::not_found());
        }
        depth += 1;
        if depth > 8 {
            return Err(ApiError::not_found());
        }
        path.push(seg);
        last_seg = seg;
    }
    if depth == 0 {
        return Err(ApiError::not_found());
    }
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|_| ApiError::not_found())?;
    if !meta.is_file() {
        return Err(ApiError::not_found());
    }
    let len = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let etag = format!("\"{len:x}-{mtime:x}\"");
    let content_type = if last_seg.ends_with(".deb") {
        "application/vnd.debian.binary-package"
    } else if last_seg.ends_with(".rpm") {
        "application/x-rpm"
    } else if last_seg.ends_with(".zst") {
        "application/zstd"
    } else if last_seg.ends_with(".gz") {
        "application/gzip"
    } else if last_seg.ends_with(".json") {
        "application/json; charset=utf-8"
    } else if last_seg.ends_with(".xml") {
        "application/xml; charset=utf-8"
    } else if last_seg.ends_with(".asc") || last_seg.ends_with(".gpg") {
        "application/pgp-keys"
    } else if last_seg.ends_with(".sh") {
        "text/x-shellscript; charset=utf-8"
    } else if last_seg.ends_with(".ps1") {
        "text/plain; charset=utf-8"
    } else if last_seg.ends_with(".yaml") || last_seg.ends_with(".yml") {
        "text/yaml; charset=utf-8"
    } else if last_seg.ends_with(".rb") {
        "text/plain; charset=utf-8"
    } else if last_seg.ends_with(".zip") {
        "application/zip"
    } else if last_seg.ends_with(".dmg") {
        "application/x-apple-diskimage"
    } else if last_seg.ends_with(".exe") || last_seg.ends_with(".msi") {
        "application/vnd.microsoft.portable-executable"
    } else if last_seg.ends_with(".swbn") {
        "application/webbundle"
    } else if last_seg.ends_with(".mjs") {
        "text/javascript; charset=utf-8"
    } else if last_seg.ends_with(".repo")
        || matches!(last_seg, "Release" | "InRelease" | "Packages")
    {
        "text/plain; charset=utf-8"
    } else {
        "application/octet-stream"
    };
    let is_immutable = last_seg.ends_with(".deb")
        || last_seg.ends_with(".rpm")
        || last_seg.ends_with(".pkg.tar.zst")
        || (names_a_version(last_seg)
            && [".AppImage", ".zip", ".dmg", ".exe"]
                .iter()
                .any(|end| last_seg.ends_with(end)));
    let cache_ctrl = if last_seg.ends_with(".json") {
        "no-cache"
    } else if is_immutable {
        "public, max-age=604800"
    } else {
        "public, max-age=300"
    };
    let common = [
        (header::CONTENT_TYPE, content_type.to_string()),
        (header::CACHE_CONTROL, cache_ctrl.to_string()),
        (header::ACCEPT_RANGES, "bytes".to_string()),
        (header::ETAG, etag.clone()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
    ];
    let matches = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|t| t.trim().trim_start_matches("W/") == etag || t.trim() == "*")
        });
    if matches {
        return Ok((StatusCode::NOT_MODIFIED, common).into_response());
    }
    let (status, start, count, content_range) = match byte_range(
        headers.get(header::RANGE).and_then(|v| v.to_str().ok()),
        len,
    ) {
        ByteRange::Whole => (StatusCode::OK, 0, len, None),
        ByteRange::Part(s, e) => (
            StatusCode::PARTIAL_CONTENT,
            s,
            e - s + 1,
            Some(format!("bytes {s}-{e}/{len}")),
        ),
        ByteRange::Unsatisfiable => {
            return Ok((
                StatusCode::RANGE_NOT_SATISFIABLE,
                common,
                [(header::CONTENT_RANGE, format!("bytes */{len}"))],
            )
                .into_response());
        }
    };
    let mut f = tokio::fs::File::open(&path)
        .await
        .map_err(|_| ApiError::not_found())?;
    if start > 0 {
        f.seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(|_| ApiError::not_found())?;
    }
    let stream = futures::stream::unfold(
        (f.take(count), vec![0u8; 64 * 1024]),
        |(mut r, mut buf)| async move {
            match r.read(&mut buf).await {
                Ok(0) => None,
                Ok(n) => Some((
                    Ok::<_, std::io::Error>(axum::body::Bytes::copy_from_slice(&buf[..n])),
                    (r, buf),
                )),
                Err(e) => Some((Err(e), (r, buf))),
            }
        },
    )
    // The compressor may ask again after the end, which `unfold` panics on.
    .fuse();
    let mut resp = (
        status,
        common,
        [(header::CONTENT_LENGTH, count.to_string())],
        axum::body::Body::from_stream(stream),
    )
        .into_response();
    if let Some(cr) = content_range {
        resp.headers_mut()
            .insert(header::CONTENT_RANGE, cr.parse().unwrap());
    }
    Ok(resp)
}

fn own_brand(actor: &Actor, brand: &str) -> ApiResult<()> {
    if actor.tenant == brand {
        Ok(())
    } else {
        Err(ApiError::not_found())
    }
}

#[cfg(test)]
mod tests {
    use super::{AppFile, AppKind, Channel, app_file, resume_from};
    use std::path::Path;

    #[test]
    fn a_broken_download_can_ask_for_the_rest() {
        assert_eq!(resume_from("bytes=1000-"), Some(1000));
        assert_eq!(resume_from("bytes=0-99"), None);
        assert_eq!(resume_from("bytes=5-10,20-"), None);
        assert_eq!(resume_from("items=3-"), None);
    }

    #[test]
    fn only_a_brands_update_files_are_reachable() {
        let root = Path::new("/hub/data");
        let native = |b: &str, f: AppFile| app_file(root, b, AppKind::Native, Channel::Stable, &f);
        assert_eq!(
            native("talyon", AppFile::Apk),
            Some(root.join("apps").join("talyon").join("app.apk"))
        );
        assert_eq!(
            native("talyon", AppFile::Feed),
            Some(root.join("apps").join("talyon").join("latest.json"))
        );
        assert_eq!(native("..", AppFile::Apk), None);
        assert_eq!(native("Talyon/..", AppFile::Apk), None);
        assert_eq!(
            native("talyon", AppFile::Bundle),
            None,
            "the native app has no JavaScript bundle"
        );
        for name in [
            "../hub.db",
            "test/app.apk",
            "",
            "LATEST.JSON",
            "bundle.json",
        ] {
            assert_eq!(AppFile::parse(name, AppKind::Native), None, "{name}");
        }
        for name in [
            "../hub.db",
            "rn/app.apk",
            "index.android.bundle/..",
            "bundle.js",
        ] {
            assert_eq!(AppFile::parse(name, AppKind::Rn), None, "{name}");
        }
    }

    #[test]
    fn each_app_and_channel_has_its_own_folder_and_stable_native_never_moved() {
        let root = Path::new("/d");
        let at = |k, c, f: AppFile| app_file(root, "tmt", k, c, &f).unwrap();
        let apps = root.join("apps").join("tmt");
        assert_eq!(
            at(AppKind::Native, Channel::Stable, AppFile::Feed),
            apps.join("latest.json")
        );
        assert_eq!(
            at(AppKind::Native, Channel::Test, AppFile::Feed),
            apps.join("test").join("latest.json")
        );
        assert_eq!(
            at(AppKind::Rn, Channel::Stable, AppFile::Apk),
            apps.join("rn").join("stable").join("app.apk")
        );
        assert_eq!(
            at(AppKind::Rn, Channel::Test, AppFile::BundleManifest),
            apps.join("rn").join("test").join("bundle.json")
        );
        assert_eq!(
            at(AppKind::Rn, Channel::Test, AppFile::Bundle),
            apps.join("rn").join("test").join("index.android.bundle")
        );
    }

    #[test]
    fn only_well_formed_patch_names_are_served() {
        const PATCH: &str = "patch-0123456789abcdef-fedcba9876543210.zst";
        assert_eq!(
            AppFile::parse(PATCH, AppKind::Native),
            Some(AppFile::Patch(PATCH.into()))
        );
        assert_eq!(
            AppFile::parse(PATCH, AppKind::Rn),
            None,
            "the React Native app has no patches"
        );
        for name in [
            "patch-0123456789abcdef-fedcba9876543210.zst/..",
            "../patch-0123456789abcdef-fedcba9876543210.zst",
            "patch-0123456789ABCDEF-fedcba9876543210.zst",
            "patch-0123456789abcdef-fedcba987654321.zst",
            "patch-0123456789abcdef-fedcba9876543210.zip",
            "patch-0123456789abcdef_fedcba9876543210.zst",
            "patch-0123456789abcdef-..cba9876543210.zst",
            "patch-0123456789abcdef-fedcba9876543210-0123456789abcdef.zst",
            "patch-.zst",
            "app-1.0.5.apk",
        ] {
            assert_eq!(AppFile::parse(name, AppKind::Native), None, "{name}");
        }
        let root = Path::new("/d");
        let apps = root.join("apps").join("talyon");
        let patch = AppFile::Patch(PATCH.into());
        assert_eq!(
            app_file(root, "talyon", AppKind::Native, Channel::Stable, &patch),
            Some(apps.join(PATCH))
        );
        assert_eq!(
            app_file(root, "talyon", AppKind::Native, Channel::Test, &patch),
            Some(apps.join("test").join(PATCH))
        );
        assert_eq!(
            app_file(
                root,
                "talyon",
                AppKind::Native,
                Channel::Stable,
                &AppFile::Patch("../hub.db".into())
            ),
            None
        );
        assert_eq!(
            app_file(root, "..", AppKind::Native, Channel::Stable, &patch),
            None
        );
    }
}

/// "Talyon-1.3.5-Setup-x64.exe" never changes; "Talyon-Setup-x64.exe" is replaced
/// by every release. Cached for a week, the second kept handing out 1.3.3 after
/// 1.3.4 was out, and the app refused it as an update.
fn names_a_version(file: &str) -> bool {
    file.split('-').any(|part| {
        let numbers: Vec<&str> = part.split('.').take(3).collect();
        numbers.len() == 3
            && numbers
                .iter()
                .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

#[cfg(test)]
mod package_cache_tests {
    #[test]
    fn only_a_file_named_for_its_version_is_kept_for_a_week() {
        assert!(super::names_a_version("Talyon-1.3.5-Setup-x64.exe"));
        assert!(!super::names_a_version("Talyon-Setup-x64.exe"));
        assert!(!super::names_a_version("Talyon-x86_64.AppImage"));
    }
}
