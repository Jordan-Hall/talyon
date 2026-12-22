//! Kedge Native Linux Desktop (GTK4 + Libadwaita + Direct OpenGL/Vulkan Instanced 240fps).
//! Links `gd-desktop-ffi` and `gd-chart-gpu` directly in Rust — zero WebView, zero wgpu bloat, zero FFI overhead.

use talyon_chart_gpu::{
    hotkeys::{evaluate_hotkey, HotkeyAction, HotkeyConfig, HotkeyOutcome, KeyChord},
    scene::GpuQuad,
    ChartSurfaceEngine, MultiMonitorLink,
};
use talyon_desktop_ffi::{
    active_brand_profile, ai_harness, ai_runtime_handle, arm_with_biometric, disarm_host,
    talyon_ai_harness, stop_host, workspace_hub, DesktopBrandProfile,
};

pub struct LinuxWorkspaceController {
    pub brand: DesktopBrandProfile,
    pub chart: ChartSurfaceEngine,
    pub hotkeys: HotkeyConfig,
    pub armed: bool,
    pub link_group: String,
    pub status_banner: String,
}

impl LinuxWorkspaceController {
    pub fn new(symbol: &str, timeframe: &str, width: f32, height: f32, dpi: f32) -> Self {
        let brand = active_brand_profile();
        let status_banner = format!("{} Native Linux (GTK4 + Direct GPU 240fps) · Disarmed", brand.name);
        Self {
            brand,
            chart: ChartSurfaceEngine::new(symbol, timeframe, width, height, dpi),
            hotkeys: HotkeyConfig::default(),
            armed: false,
            link_group: "amber".into(),
            status_banner,
        }
    }

    /// The library refuses this for a broker account.
    pub fn arm_after_polkit(&mut self, polkit_verified: bool) -> Result<(), String> {
        let ok = arm_with_biometric(polkit_verified, "linux_polkit")?;
        self.armed = ok;
        self.status_banner = if ok {
            "ARMED via Polkit · Single Broker Writer active".into()
        } else {
            "Disarmed · Read-only charting active".into()
        };
        Ok(())
    }

    pub fn disarm(&mut self, reason: &str) {
        disarm_host(reason);
        self.armed = false;
        self.status_banner = format!("Disarmed ({reason})");
    }

    pub fn on_key(&mut self, chord: &KeyChord) -> HotkeyOutcome {
        let outcome = evaluate_hotkey(&self.hotkeys, chord, self.armed);
        if matches!(outcome, HotkeyOutcome::Dispatch { action: HotkeyAction::EmergencyFlattenAndDisarm, .. }) {
            self.disarm("emergency_flatten");
        }
        outcome
    }

    pub fn broadcast_symbol(&self, symbol: &str, timeframe: &str, crosshair_time: Option<i64>) {
        workspace_hub().update(MultiMonitorLink {
            group: self.link_group.clone(),
            symbol: symbol.into(),
            timeframe: timeframe.into(),
            crosshair_time,
        });
    }

    pub fn frame_quads(&mut self) -> &[GpuQuad] {
        self.chart.prepare_frame_quads()
    }

    pub fn render_frame_rgba(&mut self) -> Vec<u8> {
        self.chart.render_rgba8()
    }

    /// Discovers all installed desktop AI subscriptions (Claude Code, Codex, Grok, Gemini, Copilot, Cursor, Ollama).
    pub fn ai_providers(&self) -> Vec<talyon_ai_harness::ProviderDescriptor> {
        ai_harness().discover_providers()
    }

    pub fn create_ai_thread(
        &self,
        title: &str,
        provider: talyon_ai_harness::ProviderId,
        mode: talyon_ai_harness::PermissionMode,
    ) -> Result<talyon_ai_harness::AiThread, String> {
        ai_harness().create_thread(talyon_ai_harness::CreateThreadInput {
            title: title.into(),
            provider,
            model: None,
            reasoning_effort: Some("high".into()),
            mode,
        })
    }

    pub fn send_ai_prompt(&self, thread_id: &str, prompt: &str) -> Result<String, String> {
        let ctx = serde_json::json!({
            "armed": self.armed,
            "link_group": self.link_group,
        })
        .to_string();
        ai_harness().send_turn(&ai_runtime_handle(), thread_id, prompt.into(), ctx)
    }

    /// Returns canonical 9-track risk-first training syllabus JSON directly from `gd-desktop-ffi`.
    pub fn training_catalogue_json(&self) -> String {
        let ptr = talyon_desktop_ffi::gd_training_catalogue_json();
        if ptr.is_null() {
            return "{}".into();
        }
        let s = unsafe { std::ffi::CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned();
        talyon_desktop_ffi::gd_desktop_string_free(ptr);
        s
    }

    /// Evaluates Step 0 Risk & Vulnerability safeguarding gate locally from JSON answers.
    pub fn evaluate_training_risk_gate(&self, answers_json: &str) -> String {
        let Ok(c) = std::ffi::CString::new(answers_json) else { return "{}".into(); };
        let ptr = talyon_desktop_ffi::gd_training_evaluate_risk_gate_json(c.as_ptr());
        if ptr.is_null() {
            return "{}".into();
        }
        let s = unsafe { std::ffi::CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned();
        talyon_desktop_ffi::gd_desktop_string_free(ptr);
        s
    }
}

/// Checks the brand's Linux release feed for a newer version.
#[cfg_attr(not(feature = "native-gtk"), allow(dead_code))]
pub fn check_for_update(
    brand: &DesktopBrandProfile,
) -> Result<talyon_desktop_ffi::updater::UpdateCheckResult, String> {
    let feed_url = if !brand.update_feed_url.trim().is_empty() {
        brand.update_feed_url.clone()
    } else if !brand.hub_url.trim().is_empty() {
        format!(
            "{}/pkg/linux/latest.json",
            brand.hub_url.trim_end_matches('/')
        )
    } else {
        return Err("no Linux update feed configured".into());
    };
    talyon_desktop_ffi::updater::check_for_update(
        &feed_url,
        &brand.app_version,
        brand.app_version_code,
    )
}

/// Downloads, verifies and applies an AppImage update. An app installed by a
/// package manager is updated by it instead, and this says so.
#[cfg_attr(not(feature = "native-gtk"), allow(dead_code))]
pub fn download_and_apply_update(
    brand: &DesktopBrandProfile,
    manifest: &talyon_desktop_ffi::updater::DesktopReleaseManifest,
) -> Result<(), String> {
    let dest_dir = std::env::var("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir())
        .join(&brand.id)
        .join("updates");
    let downloaded = talyon_desktop_ffi::updater::download_and_verify(manifest, &dest_dir)?;
    talyon_desktop_ffi::updater::apply_downloaded_update(
        std::path::Path::new(&downloaded.path),
        &downloaded.installer_type,
    )
}

#[cfg(feature = "native-gtk")]
mod desk;

#[cfg(feature = "native-gtk")]
fn run() {
    use libadwaita::prelude::*;
    let brand = active_brand_profile();
    let app = libadwaita::Application::builder()
        .application_id(&brand.app_id)
        .build();
    app.connect_activate(move |app| desk::open(app, &brand.name, &brand.symbols));
    app.run();
    stop_host();
}

fn main() {
    #[cfg(feature = "native-gtk")]
    {
        run();
    }
    #[cfg(not(feature = "native-gtk"))]
    {
        let info = talyon_desktop_ffi::runtime_info();
        println!(
            "{} Linux Native Controller ready ({} / {}, renderer={}, webview_used={}). Rebuild with `--features native-gtk` on Linux GTK4/Libadwaita.",
            info.project, info.os, info.arch, info.renderer_mode, info.webview_used
        );
        stop_host();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use talyon_chart_gpu::ChartPointerEvent;

    #[test]
    fn linux_controller_instanced_quads_and_polkit_arming() {
        let mut ctrl = LinuxWorkspaceController::new("XAUUSD", "M15", 640.0, 360.0, 1.0);
        assert!(ctrl.arm_after_polkit(false).is_err());
        ctrl.chart.on_pointer(ChartPointerEvent::Move { x: 120.0, y: 80.0 });
        assert!(ctrl.frame_quads().len() > 20);
        let frame = ctrl.render_frame_rgba();
        assert_eq!(frame.len(), 640 * 360 * 4);
        ctrl.broadcast_symbol("XAUUSD", "M15", Some(1_700_000_900));
        assert_eq!(workspace_hub().get("amber").unwrap().symbol, "XAUUSD");

        // Multi-provider AI subscription harness on Linux
        let providers = ctrl.ai_providers();
        assert!(providers.iter().any(|p| p.id == talyon_ai_harness::ProviderId::ClaudeCode));
        assert!(providers.iter().any(|p| p.id == talyon_ai_harness::ProviderId::Codex));
        assert!(providers.iter().any(|p| p.id == talyon_ai_harness::ProviderId::Grok));
        let thr = ctrl
            .create_ai_thread("Linux Desk", talyon_ai_harness::ProviderId::KedgeLocal, talyon_ai_harness::PermissionMode::ApprovalRequired)
            .unwrap();
        let turn_id = ctrl.send_ai_prompt(&thr.id, "Check Gold risk").unwrap();
        assert!(turn_id.starts_with("trn-"));
    }
}
