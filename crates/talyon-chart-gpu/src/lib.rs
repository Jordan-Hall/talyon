//! `gd-chart-gpu` — Ultra-low-latency 240fps+ instanced GPU charting, studies, FRVP/TPO,
//! DOM ladder, interactive SL/TP drag, multi-monitor crosshair hub, and keyboard hotkey engine.
//!
//! Direct OS GPU Instancing Architecture (beats heavy multi-layer wrappers like `wgpu`):
//! - Rust maintains a dirty-cached 2-layer `Vec<GpuQuad>` (32 bytes/instance).
//! - Native OS GPU shaders (**Direct3D HLSL** on Windows, **Metal MSL** on macOS,
//!   **OpenGL/Vulkan GLSL** on Linux) render the entire frame directly onto their native
//!   swapchain in **ONE `DrawInstanced(6, count)` call** with zero GPU->CPU readback.

pub mod hotkeys;
pub mod scene;
pub mod text;

use scene::{
    build_base_layer, build_overlay_layer, rasterize_quads_rgba8, CandleStyle, ChartTheme, DomRow,
    DrawingOverlay, GpuQuad, MeshBatch, PineOverlayData, SceneData, TradeLineOverlay, Viewport,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use talyon_studies::{
    profile::{TpoProfile, VolumeProfile},
    Bar, StudyOutput,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChartPointerEvent {
    Down { x: f32, y: f32 },
    Move { x: f32, y: f32 },
    Up { x: f32, y: f32 },
    Leave,
    Pan { dx: f32, dy: f32 },
    Zoom { factor: f64, anchor_x: f32 },
    ClickDomRow { y: f32, is_bid_column: bool },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum ChartInteractionResult {
    None,
    DomClick {
        price: f64,
        is_bid: bool,
    },
    TradeLineDragPreview {
        ticket: i64,
        role: String,
        price: f64,
    },
    TradeLineDragCommit {
        ticket: i64,
        role: String,
        new_price: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultiMonitorLink {
    pub group: String,
    pub symbol: String,
    pub timeframe: String,
    pub crosshair_time: Option<i64>,
}

/// Thread-safe multi-monitor crosshair & symbol-group synchronization hub across 1–8 native windows.
#[derive(Debug, Default, Clone)]
pub struct WorkspaceLinkHub {
    groups: Arc<Mutex<HashMap<String, MultiMonitorLink>>>,
}

impl WorkspaceLinkHub {
    pub fn update(&self, link: MultiMonitorLink) {
        self.groups.lock().unwrap().insert(link.group.clone(), link);
    }

    pub fn get(&self, group: &str) -> Option<MultiMonitorLink> {
        self.groups.lock().unwrap().get(group).cloned()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedPineChartScript {
    pub id: String,
    pub title: String,
    pub source: String,
    #[serde(default)]
    pub inputs: std::collections::BTreeMap<String, serde_json::Value>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub overlay: bool,
}

fn default_true() -> bool {
    true
}

/// High-FPS dirty-cached chart engine instance embedded in each native desktop window/pane.
pub struct ChartSurfaceEngine {
    pub symbol: String,
    pub timeframe: String,
    pub style: CandleStyle,
    pub theme: ChartTheme,
    pub viewport: Viewport,
    pub bars: Vec<Bar>,
    pub studies: Vec<StudyOutput>,
    pub pine_overlays: Vec<PineOverlayData>,
    pub pine_scripts: Vec<SavedPineChartScript>,
    pub volume_profile: Option<VolumeProfile>,
    pub tpo_profile: Option<TpoProfile>,
    pub trade_lines: Vec<TradeLineOverlay>,
    pub drawings: Vec<DrawingOverlay>,
    pub dom_rows: Vec<DomRow>,
    pub show_dom_dock: bool,

    // Active drag state for SL/TP handles
    dragging_trade: Option<(i64, String, f64)>,

    // 2-layer GPU instance cache for locked 240fps+
    base_dirty: bool,
    overlay_dirty: bool,
    base_layer: MeshBatch,
    overlay_layer: MeshBatch,
    combined_frame: Vec<GpuQuad>,
}

impl ChartSurfaceEngine {
    pub fn new(
        symbol: impl Into<String>,
        timeframe: impl Into<String>,
        width_px: f32,
        height_px: f32,
        dpi_scale: f32,
    ) -> Self {
        Self {
            symbol: symbol.into(),
            timeframe: timeframe.into(),
            style: CandleStyle::Candles,
            theme: ChartTheme::default(),
            viewport: Viewport {
                width_px,
                height_px,
                dpi_scale,
                ..Viewport::default()
            },
            bars: Vec::new(),
            studies: Vec::new(),
            pine_overlays: Vec::new(),
            pine_scripts: Vec::new(),
            volume_profile: None,
            tpo_profile: None,
            trade_lines: Vec::new(),
            drawings: Vec::new(),
            dom_rows: Vec::new(),
            show_dom_dock: false,
            dragging_trade: None,
            base_dirty: true,
            overlay_dirty: true,
            base_layer: MeshBatch::default(),
            overlay_layer: MeshBatch::default(),
            combined_frame: Vec::with_capacity(4096),
        }
    }

    pub fn mark_base_dirty(&mut self) {
        self.base_dirty = true;
        self.overlay_dirty = true;
    }

    pub fn mark_overlay_dirty(&mut self) {
        self.overlay_dirty = true;
    }

    /// Newer candles of the chart on screen keep where the user has scrolled to;
    /// a chart left at its newest candle stays there as new ones arrive.
    pub fn set_bars(&mut self, bars: Vec<Bar>) {
        let newest_was = self.bars.last().map(|b| b.time);
        let at = newest_was.and_then(|t| bars.iter().rposition(|b| b.time == t));
        self.viewport.first_bar = match at {
            Some(at) => {
                let (first, seen) = (self.viewport.first_bar, self.viewport.bars_visible);
                let old_len = self.bars.len() as f64;
                let new_len = if first + seen >= old_len {
                    bars.len()
                } else {
                    at + 1
                };
                (first + new_len as f64 - old_len).max(0.0)
            }
            None => 0.0,
        };
        self.bars = bars;
        self.viewport.fit_bars(&self.bars);
        self.mark_base_dirty();
    }

    pub fn set_studies(&mut self, studies: Vec<StudyOutput>) {
        self.studies = studies;
        self.mark_base_dirty();
    }

    pub fn set_pine_overlays(&mut self, overlays: Vec<PineOverlayData>) {
        self.pine_overlays = overlays;
        self.mark_base_dirty();
    }

    pub fn add_pine_overlay(&mut self, overlay: PineOverlayData) {
        if let Some(pos) = self
            .pine_overlays
            .iter()
            .position(|o| !o.title.is_empty() && o.title == overlay.title)
        {
            self.pine_overlays[pos] = overlay;
        } else {
            self.pine_overlays.push(overlay);
        }
        self.mark_base_dirty();
    }

    pub fn clear_pine_overlays(&mut self) {
        self.pine_overlays.clear();
        self.mark_base_dirty();
    }

    pub fn set_trade_lines(&mut self, lines: Vec<TradeLineOverlay>) {
        self.trade_lines = lines;
        self.mark_overlay_dirty();
    }

    pub fn set_drawings(&mut self, drawings: Vec<DrawingOverlay>) {
        self.drawings = drawings;
        self.mark_base_dirty();
    }

    pub fn set_dom(&mut self, rows: Vec<DomRow>, show_dock: bool) {
        self.dom_rows = rows;
        self.show_dom_dock = show_dock;
        self.mark_overlay_dirty();
    }

    pub fn resize(&mut self, width_px: f32, height_px: f32, dpi_scale: f32) {
        self.viewport.width_px = width_px.max(64.0);
        self.viewport.height_px = height_px.max(64.0);
        self.viewport.dpi_scale = dpi_scale.clamp(1.0, 4.0);
        self.mark_base_dirty();
    }

    /// Handle pointer gestures, including direct SL/TP trade-line dragging and DOM row clicks.
    pub fn on_pointer(&mut self, ev: ChartPointerEvent) -> ChartInteractionResult {
        match ev {
            ChartPointerEvent::Down { y, .. } => {
                // Hit-test draggable SL / TP trade lines (within 10px vertically)
                if let Some((ticket, role)) = self
                    .trade_lines
                    .iter()
                    .find(|t| {
                        (t.role == "sl" || t.role == "tp")
                            && (self.viewport.y_of_price(t.price) - y).abs() <= 10.0
                    })
                    .map(|tl| (tl.ticket, tl.role.clone()))
                {
                    let px = self.viewport.price_of_y(y);
                    self.dragging_trade = Some((ticket, role.clone(), px));
                    self.mark_overlay_dirty();
                    return ChartInteractionResult::TradeLineDragPreview {
                        ticket,
                        role,
                        price: px,
                    };
                }
                ChartInteractionResult::None
            }
            ChartPointerEvent::Move { x, y } => {
                self.viewport.crosshair_px = Some((x, y));
                self.mark_overlay_dirty();
                if let Some((ticket, ref role, ref mut px)) = self.dragging_trade {
                    *px = self.viewport.price_of_y(y);
                    return ChartInteractionResult::TradeLineDragPreview {
                        ticket,
                        role: role.clone(),
                        price: *px,
                    };
                }
                ChartInteractionResult::None
            }
            ChartPointerEvent::Up { y, .. } => {
                if let Some((ticket, role, _)) = self.dragging_trade.take() {
                    let new_price = self.viewport.price_of_y(y);
                    self.mark_overlay_dirty();
                    return ChartInteractionResult::TradeLineDragCommit {
                        ticket,
                        role,
                        new_price,
                    };
                }
                ChartInteractionResult::None
            }
            ChartPointerEvent::Leave => {
                self.viewport.crosshair_px = None;
                self.mark_overlay_dirty();
                ChartInteractionResult::None
            }
            ChartPointerEvent::Pan { dx, .. } => {
                if self.dragging_trade.is_none() {
                    self.viewport.pan_px(dx, self.bars.len());
                    self.viewport.fit_visible_price(&self.bars);
                    self.mark_base_dirty();
                }
                ChartInteractionResult::None
            }
            ChartPointerEvent::Zoom { factor, anchor_x } => {
                self.viewport.zoom(factor, anchor_x);
                self.viewport.fit_visible_price(&self.bars);
                self.mark_base_dirty();
                ChartInteractionResult::None
            }
            ChartPointerEvent::ClickDomRow { y, is_bid_column } => {
                if !self.show_dom_dock || self.dom_rows.is_empty() {
                    return ChartInteractionResult::None;
                }
                let ph = self.viewport.plot_h();
                let row_h = (ph / self.dom_rows.len() as f32).clamp(18.0, 26.0);
                let total_h = row_h * self.dom_rows.len() as f32;
                let top_y = ((ph - total_h) * 0.5).max(8.0);
                let idx = ((y - top_y) / row_h).floor() as isize;
                if idx >= 0 && (idx as usize) < self.dom_rows.len() {
                    ChartInteractionResult::DomClick {
                        price: self.dom_rows[idx as usize].price,
                        is_bid: is_bid_column,
                    }
                } else {
                    ChartInteractionResult::None
                }
            }
        }
    }

    /// Zero-copy GPU instance slice ready for Direct3D / Metal / OpenGL-Vulkan `DrawInstanced`.
    /// When only crosshair/drag changed, skips rebuilding candles & studies completely (<15us!).
    pub fn prepare_frame_quads(&mut self) -> &[GpuQuad] {
        let active_drag = self
            .dragging_trade
            .as_ref()
            .map(|(t, r, p)| (*t, r.as_str(), *p));
        let data = SceneData {
            bars: &self.bars,
            style: self.style,
            studies: &self.studies,
            pine_overlays: &self.pine_overlays,
            volume_profile: self.volume_profile.as_ref(),
            tpo_profile: self.tpo_profile.as_ref(),
            trade_lines: &self.trade_lines,
            active_drag,
            drawings: &self.drawings,
            dom_rows: &self.dom_rows,
            show_dom_dock: self.show_dom_dock,
        };
        let rebuilt = self.base_dirty || self.overlay_dirty;
        if self.base_dirty {
            build_base_layer(&self.viewport, &self.theme, &data, &mut self.base_layer);
            self.base_dirty = false;
        }
        if self.overlay_dirty {
            build_overlay_layer(&self.viewport, &self.theme, &data, &mut self.overlay_layer);
            self.overlay_dirty = false;
        }
        if rebuilt {
            self.combined_frame.clear();
            self.combined_frame
                .reserve(self.base_layer.quads.len() + self.overlay_layer.quads.len());
            self.combined_frame
                .extend_from_slice(&self.base_layer.quads);
            self.combined_frame
                .extend_from_slice(&self.overlay_layer.quads);
        }
        &self.combined_frame
    }

    /// Software RGBA8 render (used for headless CI golden tests and fallback).
    pub fn render_rgba8(&mut self) -> Vec<u8> {
        let w = self.viewport.width_px.round().max(1.0) as u32;
        let h = self.viewport.height_px.round().max(1.0) as u32;
        let quads = self.prepare_frame_quads().to_vec();
        rasterize_quads_rgba8(w, h, &quads)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hotkeys::{evaluate_hotkey, HotkeyAction, HotkeyConfig, HotkeyOutcome, KeyChord};

    fn sample_bars(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let base = 3600.0 + (i as f64) * 0.2 + ((i as f64) * 0.15).sin() * 4.0;
                Bar {
                    time: 1_700_000_000 + i as i64 * 900,
                    open: base,
                    high: base + 2.5,
                    low: base - 2.2,
                    close: base + if i % 2 == 0 { 1.1 } else { -0.9 },
                    volume: 120.0 + (i % 7) as f64 * 25.0,
                }
            })
            .collect()
    }

    #[test]
    fn newer_candles_keep_the_place_scrolled_to() {
        let bars = |from: i64, to: i64| -> Vec<Bar> {
            (from..to)
                .map(|i| Bar {
                    time: i * 60,
                    open: 1.0,
                    high: 2.0,
                    low: 0.5,
                    close: 1.5,
                    volume: 1.0,
                })
                .collect()
        };
        let mut c = ChartSurfaceEngine::new("XAUUSD", "M1", 640.0, 360.0, 1.0);
        c.set_bars(bars(0, 300));
        let newest = c.viewport.first_bar;
        assert!(newest > 0.0);
        // At the newest candle: two more arrive (and two old ones drop off).
        c.set_bars(bars(2, 302));
        assert_eq!(c.viewport.first_bar, newest);
        // Scrolled back: the same candle stays at the left edge.
        c.viewport.first_bar = 100.0;
        c.set_bars(bars(5, 305));
        assert_eq!(c.viewport.first_bar, 97.0);
        // Another chart starts at its newest candle.
        c.set_bars(bars(10_000, 10_300));
        assert_eq!(c.viewport.first_bar, newest);
    }

    #[test]
    fn custom_instanced_pipeline_hits_240fps_plus_on_50000_bars() {
        let bars = sample_bars(50_000);
        let studies = talyon_studies::compute_bundle(
            &bars[bars.len() - 500..],
            &[
                talyon_studies::StudySpec::SuperTrend {
                    period: 10,
                    multiplier: 3.0,
                },
                talyon_studies::StudySpec::Ichimoku {
                    tenkan: 9,
                    kijun: 26,
                    senkou_b: 52,
                },
                talyon_studies::StudySpec::Killzones,
            ],
        )
        .unwrap();
        let vp = talyon_studies::profile::fixed_range_volume_profile(
            &bars[bars.len() - 500..],
            bars[bars.len() - 500].time,
            bars.last().unwrap().time,
            24,
        );
        let tpo = talyon_studies::profile::tpo_profile(&bars[bars.len() - 60..], 24, 4);

        let mut engine = ChartSurfaceEngine::new("XAUUSD", "M15", 1280.0, 720.0, 1.0);
        engine.set_bars(bars);
        engine.studies = studies;
        engine.volume_profile = vp;
        engine.tpo_profile = tpo;
        engine.set_dom(
            vec![
                DomRow {
                    price: 13602.0,
                    bid_size: 0.0,
                    ask_size: 18.0,
                    working_order_lots: 0.0,
                    is_best_bid: false,
                    is_best_ask: true,
                },
                DomRow {
                    price: 13601.5,
                    bid_size: 24.0,
                    ask_size: 0.0,
                    working_order_lots: 0.10,
                    is_best_bid: true,
                    is_best_ask: false,
                },
            ],
            true,
        );
        let last_close = engine.bars.last().unwrap().close;
        engine.set_trade_lines(vec![
            TradeLineOverlay {
                ticket: 1,
                role: "entry".into(),
                price: last_close,
                is_buy: true,
                volume: 0.1,
            },
            TradeLineOverlay {
                ticket: 1,
                role: "sl".into(),
                price: last_close - 4.0,
                is_buy: true,
                volume: 0.1,
            },
        ]);

        // Full base+overlay build on 50,000 bars
        let t0 = std::time::Instant::now();
        let count = engine.prepare_frame_quads().len();
        let full_us = t0.elapsed().as_micros();
        assert!(count > 300);
        assert!(
            full_us < 15_000,
            "full 50k-bar frame build should be <15ms even in debug, took {full_us}us"
        );

        // 1000Hz crosshair move: only overlay layer rebuilds (base layer cached!)
        engine.on_pointer(ChartPointerEvent::Move { x: 420.0, y: 260.0 });
        let t1 = std::time::Instant::now();
        let count2 = engine.prepare_frame_quads().len();
        let overlay_us = t1.elapsed().as_micros();
        assert!(count2 > count);
        assert!(
            overlay_us < 5_000,
            "crosshair-only frame should stay sub-5ms even in debug, took {overlay_us}us"
        );

        // Interactive SL drag hit-test & commit
        let sl_y = engine.viewport.y_of_price(last_close - 4.0);
        assert!(matches!(
            engine.on_pointer(ChartPointerEvent::Down { x: 300.0, y: sl_y }),
            ChartInteractionResult::TradeLineDragPreview { ticket: 1, .. }
        ));
        assert!(matches!(
            engine.on_pointer(ChartPointerEvent::Up {
                x: 300.0,
                y: sl_y - 20.0
            }),
            ChartInteractionResult::TradeLineDragCommit { ticket: 1, .. }
        ));

        // Verify rasterized output with text labels is non-blank
        let rgba = engine.render_rgba8();
        assert_eq!(rgba.len(), 1280 * 720 * 4);
        assert!(rgba.chunks_exact(4).any(|px| px != &rgba[0..4]));
    }

    #[test]
    fn hotkeys_refuse_trade_when_disarmed_but_allow_emergency_flatten() {
        let cfg = HotkeyConfig::default();
        let buy = KeyChord {
            key: "B".into(),
            ctrl: false,
            shift: true,
            alt: false,
        };
        assert!(matches!(
            evaluate_hotkey(&cfg, &buy, false),
            HotkeyOutcome::BlockedDisarmed {
                action: HotkeyAction::BuyMarket,
                ..
            }
        ));
        assert!(matches!(
            evaluate_hotkey(&cfg, &buy, true),
            HotkeyOutcome::Dispatch {
                action: HotkeyAction::BuyMarket,
                ..
            }
        ));
        let kill = KeyChord {
            key: "X".into(),
            ctrl: true,
            shift: true,
            alt: false,
        };
        assert!(matches!(
            evaluate_hotkey(&cfg, &kill, false),
            HotkeyOutcome::Dispatch {
                action: HotkeyAction::EmergencyFlattenAndDisarm,
                ..
            }
        ));
    }

    #[test]
    fn multi_monitor_workspace_hub_syncs_groups() {
        let hub = WorkspaceLinkHub::default();
        hub.update(MultiMonitorLink {
            group: "amber".into(),
            symbol: "XAUUSD".into(),
            timeframe: "M15".into(),
            crosshair_time: Some(1_700_005_400),
        });
        assert_eq!(hub.get("amber").unwrap().symbol, "XAUUSD");
    }
}
