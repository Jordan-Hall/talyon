//! Data-driven white-label branding engine for native desktop builds.
//!
//! Public open-core builds ship with the neutral `Kedge` profile. White-label
//! client builds inject a `brand.json` overlay beside the executable (or inside
//! macOS `.app/Contents/Resources/brand.json`, or via `KEDGE_BRAND_CONFIG`)
//! generated from the private brand catalogue, and may also refresh live brand
//! metadata from their tenant hub at runtime.

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopBrandProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub hub_tenant: String,
    #[serde(default)]
    pub hub_url: String,
    pub app_id: String,
    #[serde(default)]
    pub customer_app: bool,
    pub accent_dark: String,
    pub on_accent_dark: String,
    pub accent_light: String,
    pub on_accent_light: String,
    #[serde(default)]
    pub colour_blind_default: bool,
    #[serde(default = "default_symbols")]
    pub symbols: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wordmark_path: Option<String>,
    #[serde(default = "default_publisher")]
    pub publisher: String,
    #[serde(default)]
    pub website_url: String,
    #[serde(default)]
    pub update_feed_url: String,
    #[serde(default = "default_app_version")]
    pub app_version: String,
    #[serde(default = "default_app_version_code")]
    pub app_version_code: u64,
}

fn default_publisher() -> String {
    "Kedge".into()
}

fn default_app_version() -> String {
    "1.0.0".into()
}

fn default_app_version_code() -> u64 {
    10000
}

fn default_symbols() -> Vec<String> {
    vec![
        "XAUUSD".into(),
        "BTCUSD".into(),
        "EURUSD".into(),
        "US100".into(),
        "GER40".into(),
    ]
}

impl DesktopBrandProfile {
    /// Neutral public open-core brand used when no white-label overlay is present.
    pub fn open_core_default() -> Self {
        Self {
            id: "kedge".into(),
            name: "Kedge".into(),
            hub_tenant: String::new(),
            hub_url: String::new(),
            app_id: "org.kedge.desktop".into(),
            customer_app: false,
            accent_dark: "#D9A441".into(),
            on_accent_dark: "#0B0F14".into(),
            accent_light: "#8A6212".into(),
            on_accent_light: "#FFFFFF".into(),
            colour_blind_default: false,
            symbols: default_symbols(),
            logo_path: None,
            wordmark_path: None,
            publisher: default_publisher(),
            website_url: String::new(),
            update_feed_url: String::new(),
            app_version: default_app_version(),
            app_version_code: default_app_version_code(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() || self.name.trim().is_empty() {
            return Err("brand id and name are required".into());
        }
        for (label, hex) in [
            ("accent_dark", &self.accent_dark),
            ("on_accent_dark", &self.on_accent_dark),
            ("accent_light", &self.accent_light),
            ("on_accent_light", &self.on_accent_light),
        ] {
            if !is_valid_hex_color(hex) {
                return Err(format!("{label} must be #RRGGBB, got '{hex}'"));
            }
        }
        Ok(())
    }

    /// Loads a `brand.json` overlay from a specific file path, resolving relative
    /// logo/wordmark paths against the overlay directory.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let raw =
            std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let mut profile: Self =
            serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
        profile.validate()?;
        if let Some(base) = path.parent() {
            profile.logo_path = resolve_asset(base, profile.logo_path.take());
            profile.wordmark_path = resolve_asset(base, profile.wordmark_path.take());
        }
        if profile.symbols.is_empty() {
            profile.symbols = default_symbols();
        }
        Ok(profile)
    }

    /// Searches standard overlay locations (env var, exe directory, macOS Resources)
    /// and falls back cleanly to the open-core default.
    pub fn discover() -> Self {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(env_path) = std::env::var("KEDGE_BRAND_CONFIG") {
            if !env_path.trim().is_empty() {
                candidates.push(PathBuf::from(env_path.trim()));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("brand.json"));
                // macOS .app/Contents/MacOS/<bin> -> ../Resources/brand.json
                if let Some(contents) = dir.parent() {
                    candidates.push(contents.join("Resources").join("brand.json"));
                }
            }
        }
        for p in candidates {
            if p.is_file() {
                match Self::load_from_file(&p) {
                    Ok(loaded) => return loaded,
                    // Said out loud: the app would otherwise just open under
                    // the wrong name.
                    Err(e) => eprintln!("brand file ignored: {e}"),
                }
            }
        }
        Self::open_core_default()
    }
}

fn is_valid_hex_color(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
}

fn resolve_asset(base: &Path, maybe_rel: Option<String>) -> Option<String> {
    let raw = maybe_rel?.trim().to_string();
    if raw.is_empty() {
        return None;
    }
    let p = PathBuf::from(&raw);
    let resolved = if p.is_absolute() { p } else { base.join(p) };
    resolved
        .exists()
        .then(|| resolved.to_string_lossy().into_owned())
}

static ACTIVE_BRAND: LazyLock<RwLock<DesktopBrandProfile>> =
    LazyLock::new(|| RwLock::new(DesktopBrandProfile::discover()));

pub fn active_brand_profile() -> DesktopBrandProfile {
    ACTIVE_BRAND
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn set_active_brand_json(json_str: &str) -> Result<DesktopBrandProfile, String> {
    let mut profile: DesktopBrandProfile =
        serde_json::from_str(json_str).map_err(|e| format!("invalid brand JSON: {e}"))?;
    profile.validate()?;
    if profile.symbols.is_empty() {
        profile.symbols = default_symbols();
    }
    *ACTIVE_BRAND.write().unwrap_or_else(|e| e.into_inner()) = profile.clone();
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_core_default_validates_and_overlay_overrides_cleanly() {
        let def = DesktopBrandProfile::open_core_default();
        assert_eq!(def.id, "kedge");
        assert!(def.validate().is_ok());

        let custom_json = serde_json::json!({
            "id": "acme",
            "name": "Acme Desk",
            "hub_tenant": "acme",
            "hub_url": "https://hub.example.invalid",
            "app_id": "com.acme.desktop",
            "customer_app": true,
            "accent_dark": "#E8C46A",
            "on_accent_dark": "#0B0F14",
            "accent_light": "#7A5A0E",
            "on_accent_light": "#FFFFFF",
            "colour_blind_default": false,
            "symbols": ["XAUUSD", "BTCUSD"]
        })
        .to_string();
        let parsed: DesktopBrandProfile = serde_json::from_str(&custom_json).unwrap();
        assert!(parsed.validate().is_ok());
        assert_eq!(parsed.name, "Acme Desk");
        assert!(parsed.customer_app);
    }

    #[test]
    fn invalid_hex_colour_is_rejected() {
        let mut p = DesktopBrandProfile::open_core_default();
        p.accent_dark = "gold".into();
        assert!(p.validate().is_err());
    }
}
