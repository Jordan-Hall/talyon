//! Whose app this is. A brand.json beside the program says so; without one the
//! shared library would call itself by its open-source name, so Talyon is set.

use serde_json::json;
use talyon_desktop_ffi::{active_brand_profile, set_active_brand_json, DesktopBrandProfile};

const DEFAULT_HUB: &str = "https://api.talyon.example";

pub fn load() -> DesktopBrandProfile {
    let found = active_brand_profile();
    if found.id != DesktopBrandProfile::open_core_default().id {
        return found;
    }
    let mut own = serde_json::to_value(&found).unwrap_or_default();
    for (key, value) in [
        ("id", "talyon"),
        ("name", "Talyon"),
        ("app_id", "com.talyon.desktop"),
        ("publisher", "Talyon"),
        ("hub_tenant", "talyon"),
    ] {
        own[key] = json!(value);
    }
    own["app_version"] = json!(env!("CARGO_PKG_VERSION"));
    set_active_brand_json(&own.to_string()).unwrap_or(found)
}

/// The version people installed: a branded package has its own number.
pub fn version() -> String {
    let set = load().app_version;
    if set.trim().is_empty() {
        env!("CARGO_PKG_VERSION").into()
    } else {
        set
    }
}

pub fn hub_url(b: &DesktopBrandProfile) -> String {
    let set = b.hub_url.trim().trim_end_matches('/');
    if set.is_empty() {
        DEFAULT_HUB.into()
    } else {
        set.into()
    }
}

pub fn tenant(b: &DesktopBrandProfile) -> String {
    let set = b.hub_tenant.trim();
    if set.is_empty() {
        b.id.trim().into()
    } else {
        set.into()
    }
}
