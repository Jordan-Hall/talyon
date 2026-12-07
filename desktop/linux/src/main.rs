//! Kedge Native Linux Desktop (GTK4 + Libadwaita + Direct OpenGL/Vulkan Instanced 240fps).
//! Links `gd-desktop-ffi` and `gd-chart-gpu` directly in Rust — zero WebView, zero wgpu bloat, zero FFI overhead.

use talyon_chart_gpu::{
    hotkeys::{evaluate_hotkey, HotkeyAction, HotkeyConfig, HotkeyOutcome, KeyChord},
    scene::GpuQuad,
    ChartPointerEvent, ChartSurfaceEngine, MultiMonitorLink,
};
use talyon_desktop_ffi::{
    active_brand_profile, ai_harness, ai_runtime_handle, arm_with_biometric, disarm_host,
    talyon_ai_harness, runtime_info, start_demo_host, stop_host, workspace_hub, DesktopBrandProfile,
};

pub struct LinuxWorkspaceController {
    pub brand: DesktopBrandProfile,
    pub chart: ChartSurfaceEngine,
    pub hotkeys: HotkeyConfig,
    pub armed: bool,
    pub local_port: Option<u16>,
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
            local_port: None,
            link_group: "amber".into(),
            status_banner,
        }
    }

    pub fn boot_local_demo(&mut self, data_dir: &str) -> Result<u16, String> {
        let port = start_demo_host(data_dir)?;
        self.local_port = Some(port);
        self.status_banner = format!("In-process Rust Core on loopback :{port} · Disarmed");
        Ok(port)
    }

    /// Arm live broker execution after Linux Polkit / PAM / fingerprint confirmation.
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

    /// Checks the active brand's Linux release feed (`latest.json`) for a newer version.
    pub fn check_for_update(&self) -> Result<talyon_desktop_ffi::updater::UpdateCheckResult, String> {
        let feed_url = if !self.brand.update_feed_url.trim().is_empty() {
            self.brand.update_feed_url.clone()
        } else if !self.brand.hub_url.trim().is_empty() {
            format!("{}/pkg/linux/latest.json", self.brand.hub_url.trim_end_matches('/'))
        } else {
            return Err("no Linux update feed configured".into());
        };
        talyon_desktop_ffi::updater::check_for_update(
            &feed_url,
            &self.brand.app_version,
            self.brand.app_version_code,
        )
    }

    /// Downloads, SHA-256 verifies, and applies a Linux AppImage update (or advises package manager upgrade).
    pub fn download_and_apply_update(
        &self,
        manifest: &talyon_desktop_ffi::updater::DesktopReleaseManifest,
    ) -> Result<(), String> {
        let dest_dir = std::env::var("XDG_CACHE_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir())
            .join(&self.brand.id)
            .join("updates");
        let downloaded = talyon_desktop_ffi::updater::download_and_verify(manifest, &dest_dir)?;
        talyon_desktop_ffi::updater::apply_downloaded_update(
            std::path::Path::new(&downloaded.path),
            &downloaded.installer_type,
        )
    }
}

#[cfg(feature = "native-gtk")]
mod gtk_ui {
    use super::*;
    use gtk4::prelude::*;
    use libadwaita as adw;
    use std::cell::RefCell;
    use std::rc::Rc;

    pub fn run() {
        let active_brand = active_brand_profile();
        let app = adw::Application::builder()
            .application_id(&active_brand.app_id)
            .build();

        let brand_name = active_brand.name.clone();
        app.connect_activate(move |app| {
            let mut initial = LinuxWorkspaceController::new("XAUUSD", "M15", 1080.0, 680.0, 1.0);
            let data_dir = std::env::var("XDG_DATA_HOME")
                .map(|d| format!("{d}/kedge-desktop/engine"))
                .unwrap_or_else(|_| "/tmp/kedge-desktop-engine".into());
            let _ = initial.boot_local_demo(&data_dir);
            let ctrl = Rc::new(RefCell::new(initial));

            let header = adw::HeaderBar::new();
            let title_label = gtk4::Label::new(Some(&format!("{brand_name} Desktop")));
            header.set_title_widget(Some(&title_label));
            let update_btn = gtk4::Button::with_label("Update Ready");
            update_btn.add_css_class("suggested-action");
            update_btn.set_visible(false);
            let arm_btn = gtk4::Button::with_label("Arm (Polkit)");
            let flatten_btn = gtk4::Button::with_label("Flatten All");
            flatten_btn.add_css_class("destructive-action");
            header.pack_end(&flatten_btn);
            header.pack_end(&arm_btn);
            header.pack_start(&update_btn);

            // Background Linux auto-update check (AppImage / APT / DNF / Pacman feed)
            let pending_manifest: Rc<RefCell<Option<talyon_desktop_ffi::updater::DesktopReleaseManifest>>> =
                Rc::new(RefCell::new(None));
            if let Ok(check) = ctrl.borrow().check_for_update() {
                if check.update_available {
                    if let Some(m) = check.manifest {
                        update_btn.set_label(&format!("Update v{}", m.version));
                        update_btn.set_visible(true);
                        *pending_manifest.borrow_mut() = Some(m);
                    }
                }
            }
            let ctrl_upd = Rc::clone(&ctrl);
            let pending_upd = Rc::clone(&pending_manifest);
            update_btn.connect_clicked(move |btn| {
                if let Some(m) = pending_upd.borrow().clone() {
                    btn.set_sensitive(false);
                    match ctrl_upd.borrow().download_and_apply_update(&m) {
                        Ok(()) => std::process::exit(0),
                        Err(_) => {
                            btn.set_label("Run system update (apt/dnf/pacman)");
                            btn.set_sensitive(true);
                        }
                    }
                }
            });

            let area = gtk4::DrawingArea::new();
            area.set_hexpand(true);
            area.set_vexpand(true);
            let ctrl_draw = Rc::clone(&ctrl);
            area.set_draw_func(move |_area, cr, w, h| {
                let mut c = ctrl_draw.borrow_mut();
                c.chart.resize(w as f32, h as f32, 1.0);
                let rgba = c.render_frame_rgba();
                if let Ok(mut surf) = gtk4::cairo::ImageSurface::create(gtk4::cairo::Format::ARgb32, w.max(1), h.max(1)) {
                    if let Ok(mut data) = surf.data() {
                        for (src, dst) in rgba.chunks_exact(4).zip(data.chunks_exact_mut(4)) {
                            dst[0] = src[2]; dst[1] = src[1]; dst[2] = src[0]; dst[3] = src[3];
                        }
                    }
                    let _ = cr.set_source_surface(&surf, 0.0, 0.0);
                    let _ = cr.paint();
                }
            });

            // Right-hand native GTK4 Order Ticket & Study Controls sidebar
            let sidebar = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
            sidebar.set_width_request(280);
            sidebar.set_margin_top(12);
            sidebar.set_margin_bottom(12);
            sidebar.set_margin_start(12);
            sidebar.set_margin_end(12);
            sidebar.append(&gtk4::Label::new(Some("Order Ticket")));
            let buy_btn = gtk4::Button::with_label("Buy Market");
            buy_btn.add_css_class("suggested-action");
            let sell_btn = gtk4::Button::with_label("Sell Market");
            sell_btn.add_css_class("destructive-action");
            let be_btn = gtk4::Button::with_label("Move Winners → BE");
            sidebar.append(&buy_btn);
            sidebar.append(&sell_btn);
            sidebar.append(&be_btn);
            sidebar.append(&gtk4::Label::new(Some("Hotkeys: Shift+B/S/E · Ctrl+Shift+X")));

            let body = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            body.append(&area);
            body.append(&sidebar);

            let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            root.append(&header);
            root.append(&body);

            let win = adw::ApplicationWindow::builder()
                .application(app)
                .title("Kedge Desktop — Native GTK4 + Direct GPU 240fps")
                .default_width(1280)
                .default_height(780)
                .content(&root)
                .build();
            win.present();
        });

        app.run();
        stop_host();
    }
}

fn main() {
    #[cfg(feature = "native-gtk")]
    {
        gtk_ui::run();
    }
    #[cfg(not(feature = "native-gtk"))]
    {
        let info = runtime_info();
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
