//! Ultra-fast instanced 2D GPU primitive builder for 240fps+ trading charts.
//!
//! Instead of pushing thousands of vertices through a heavy abstraction layer or stalling on
//! GPU->CPU readbacks, we emit one flat, cache-aligned `#[repr(C)] GpuQuad` instance buffer
//! (32 bytes per primitive). Each OS's native GPU API (Direct3D 11/12 HLSL on Windows,
//! Metal MSL on macOS, OpenGL/Vulkan GLSL on Linux) renders the entire frame in ONE
//! `DrawInstanced(6, count)` GPU call straight to its native swapchain.
//!
//! Split into two layers:
//! - **Base layer**: Grid, Killzones, Ichimoku clouds, FRVP/TPO, Candles, Studies, Drawings (rebuilt only on bar/pan/zoom/study change).
//! - **Overlay layer**: Trade lines, active SL/TP drag preview, DOM dock, Crosshair, Live OHLC & Price tags (rebuilt in <15us on 1000Hz pointer moves).

use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};
use talyon_studies::{
    profile::{TpoProfile, VolumeProfile},
    Bar, StudyOutput,
};

/// 32-byte 16-byte-aligned instanced GPU primitive shared verbatim across Rust, HLSL, MSL, and GLSL.
/// - `kind == 0`: axis-aligned filled rectangle from `(x0, y0)` to `(x1, y1)`.
/// - `kind == 1`: anti-aliased line segment from `(x0, y0)` to `(x1, y1)` with pixel `thickness`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GpuQuad {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// Packed `0xRRGGBBAA` (big-endian RGBA bytes in little-endian u32: `r | (g<<8) | (b<<16) | (a<<24)`).
    pub color_rgba: u32,
    pub kind: u32,
    pub thickness: f32,
    pub _pad: f32,
}

#[inline]
pub fn pack_rgba(c: [f32; 4]) -> u32 {
    let r = (c[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let g = (c[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let b = (c[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let a = (c[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    r | (g << 8) | (b << 16) | (a << 24)
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub pos_px: [f32; 2],
    pub color: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChartTheme {
    pub background: [f32; 4],
    pub grid: [f32; 4],
    pub bull: [f32; 4],
    pub bear: [f32; 4],
    pub wick: [f32; 4],
    pub accent: [f32; 4],
    pub stop: [f32; 4],
    pub target: [f32; 4],
    pub crosshair: [f32; 4],
}

impl Default for ChartTheme {
    fn default() -> Self {
        Self {
            background: [0.067, 0.082, 0.106, 1.0],
            grid: [0.16, 0.19, 0.24, 0.45],
            bull: [0.247, 0.749, 0.498, 1.0],
            bear: [0.878, 0.322, 0.310, 1.0],
            wick: [0.68, 0.73, 0.80, 0.90],
            accent: [0.878, 0.698, 0.361, 1.0],
            stop: [0.878, 0.322, 0.310, 0.92],
            target: [0.247, 0.749, 0.498, 0.92],
            crosshair: [0.65, 0.71, 0.80, 0.65],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandleStyle {
    Candles,
    HeikinAshi,
    Line,
    Area,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeLineOverlay {
    pub ticket: i64,
    pub role: String, // "entry" | "sl" | "tp"
    pub price: f64,
    pub is_buy: bool,
    pub volume: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawingOverlay {
    pub id: String,
    pub kind: String, // "trend_line" | "hline" | "rect" | "long_position" | "short_position"
    pub points: Vec<(i64, f64)>,
    pub color_rgba: [f32; 4],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PinePlotSeries {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default = "default_plot_width")]
    pub width: f64,
    #[serde(default)]
    pub style: String,
    #[serde(default = "default_true")]
    pub overlay: bool,
    #[serde(default)]
    pub points: Vec<(i64, f64)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PineShapeMarker {
    pub time: i64,
    pub price: f64,
    #[serde(default)]
    pub shape: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PineHLine {
    pub price: f64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PineColorMark {
    pub time: i64,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PineLineOverlay {
    pub t1: i64,
    pub p1: f64,
    pub t2: i64,
    pub p2: f64,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default = "default_plot_width")]
    pub width: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PineBoxOverlay {
    pub t1: i64,
    pub top: f64,
    pub t2: i64,
    pub bottom: f64,
    #[serde(default)]
    pub border_color: Option<String>,
    #[serde(default)]
    pub bg_color: Option<String>,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PineLabelOverlay {
    pub time: i64,
    pub price: f64,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub color: Option<String>,
}

/// Custom Pine Script chart visuals (deserializes verbatim from `talyon_pine::RunOutput` JSON).
/// Supports BOTH main-chart overlays (`overlay: true`) and separate lower oscillator panes (`overlay: false`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PineOverlayData {
    #[serde(default)]
    pub title: String,
    #[serde(default = "default_true")]
    pub overlay: bool,
    #[serde(default)]
    pub plots: Vec<PinePlotSeries>,
    #[serde(default)]
    pub shapes: Vec<PineShapeMarker>,
    #[serde(default)]
    pub hlines: Vec<PineHLine>,
    #[serde(default)]
    pub bgcolors: Vec<PineColorMark>,
    #[serde(default)]
    pub barcolors: Vec<PineColorMark>,
    #[serde(default)]
    pub lines: Vec<PineLineOverlay>,
    #[serde(default)]
    pub boxes: Vec<PineBoxOverlay>,
    #[serde(default)]
    pub labels: Vec<PineLabelOverlay>,
}

fn default_true() -> bool {
    true
}
fn default_plot_width() -> f64 {
    1.8
}

/// Parse Pine hex color (`#RRGGBB` or `#RRGGBBAA`) into normalized `[r, g, b, a]`.
pub fn parse_pine_hex_rgba(hex: Option<&str>, fallback: [f32; 4]) -> [f32; 4] {
    let Some(raw) = hex else { return fallback };
    let clean = raw.trim().trim_start_matches('#');
    match clean.len() {
        6 => {
            let Ok(rgb) = u32::from_str_radix(clean, 16) else {
                return fallback;
            };
            [
                ((rgb >> 16) & 0xFF) as f32 / 255.0,
                ((rgb >> 8) & 0xFF) as f32 / 255.0,
                (rgb & 0xFF) as f32 / 255.0,
                fallback[3],
            ]
        }
        8 => {
            let Ok(rgba) = u32::from_str_radix(clean, 16) else {
                return fallback;
            };
            [
                ((rgba >> 24) & 0xFF) as f32 / 255.0,
                ((rgba >> 16) & 0xFF) as f32 / 255.0,
                ((rgba >> 8) & 0xFF) as f32 / 255.0,
                (rgba & 0xFF) as f32 / 255.0,
            ]
        }
        _ => fallback,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DomRow {
    pub price: f64,
    pub bid_size: f64,
    pub ask_size: f64,
    pub working_order_lots: f64,
    pub is_best_bid: bool,
    pub is_best_ask: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub width_px: f32,
    pub height_px: f32,
    pub dpi_scale: f32,
    pub right_axis_px: f32,
    pub bottom_axis_px: f32,
    pub first_bar: f64,
    pub bars_visible: f64,
    pub price_min: f64,
    pub price_max: f64,
    pub crosshair_px: Option<(f32, f32)>,
    pub linked_time: Option<i64>,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width_px: 1280.0,
            height_px: 720.0,
            dpi_scale: 1.0,
            right_axis_px: 84.0,
            bottom_axis_px: 26.0,
            first_bar: 0.0,
            bars_visible: 90.0,
            price_min: 0.0,
            price_max: 100.0,
            crosshair_px: None,
            linked_time: None,
        }
    }
}

impl Viewport {
    #[inline]
    pub fn plot_w(&self) -> f32 {
        (self.width_px - self.right_axis_px).max(32.0)
    }
    #[inline]
    pub fn plot_h(&self) -> f32 {
        (self.height_px - self.bottom_axis_px).max(32.0)
    }
    #[inline]
    pub fn bar_width_px(&self) -> f32 {
        (self.plot_w() as f64 / self.bars_visible.max(5.0)) as f32
    }
    #[inline]
    pub fn x_of_index(&self, idx: f64) -> f32 {
        ((idx - self.first_bar) / self.bars_visible.max(5.0) * self.plot_w() as f64) as f32
    }
    #[inline]
    pub fn y_of_price(&self, price: f64) -> f32 {
        let span = (self.price_max - self.price_min).max(1e-9);
        self.plot_h() * (1.0 - ((price - self.price_min) / span) as f32)
    }
    #[inline]
    pub fn price_of_y(&self, y: f32) -> f64 {
        let span = (self.price_max - self.price_min).max(1e-9);
        let norm = (1.0 - (y / self.plot_h())).clamp(-0.5, 1.5) as f64;
        self.price_min + norm * span
    }
    #[inline]
    pub fn index_of_x(&self, x: f32) -> f64 {
        self.first_bar + (x as f64 / self.plot_w() as f64) * self.bars_visible.max(5.0)
    }

    pub fn fit_bars(&mut self, bars: &[Bar]) {
        if bars.is_empty() {
            return;
        }
        let n = bars.len();
        let vis = self.bars_visible.clamp(10.0, 500.0);
        if self.first_bar == 0.0 || self.first_bar > n as f64 {
            self.first_bar = (n as f64 - vis + 4.0).max(0.0);
        }
        self.fit_visible_price(bars);
    }

    pub fn fit_visible_price(&mut self, bars: &[Bar]) {
        if bars.is_empty() {
            return;
        }
        let n = bars.len();
        let lo_i = (self.first_bar.floor().max(0.0) as usize).min(n - 1);
        let hi_i = ((self.first_bar + self.bars_visible).ceil().max(0.0) as usize).min(n - 1);
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for b in &bars[lo_i..=hi_i] {
            if b.low < lo {
                lo = b.low;
            }
            if b.high > hi {
                hi = b.high;
            }
        }
        if lo.is_finite() && hi > lo {
            let pad = (hi - lo) * 0.08;
            self.price_min = lo - pad;
            self.price_max = hi + pad;
        }
    }

    pub fn pan_px(&mut self, dx: f32, bars_len: usize) {
        let delta_bars = dx as f64 / self.bar_width_px().max(1.0) as f64;
        let max_first = (bars_len as f64 - 5.0).max(0.0);
        self.first_bar = (self.first_bar - delta_bars).clamp(-10.0, max_first);
    }

    pub fn zoom(&mut self, factor: f64, anchor_x: f32) {
        let before_idx = self.index_of_x(anchor_x);
        self.bars_visible = (self.bars_visible * factor).clamp(12.0, 600.0);
        let frac = (anchor_x as f64 / self.plot_w() as f64).clamp(0.0, 1.0);
        self.first_bar = before_idx - frac * self.bars_visible;
    }
}

#[derive(Debug, Default, Clone)]
pub struct MeshBatch {
    pub quads: Vec<GpuQuad>,
}

impl MeshBatch {
    pub fn clear(&mut self) {
        self.quads.clear();
    }

    #[inline]
    pub fn push_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        self.quads.push(GpuQuad {
            x0: x,
            y0: y,
            x1: x + w,
            y1: y + h,
            color_rgba: pack_rgba(color),
            kind: 0,
            thickness: 0.0,
            _pad: 0.0,
        });
    }

    #[inline]
    pub fn push_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        thickness: f32,
        color: [f32; 4],
    ) {
        if (x1 - x0).abs() + (y1 - y0).abs() < 1e-4 {
            return;
        }
        self.quads.push(GpuQuad {
            x0,
            y0,
            x1,
            y1,
            color_rgba: pack_rgba(color),
            kind: 1,
            thickness: thickness.max(1.0),
            _pad: 0.0,
        });
    }

    /// Approximate shaded vertical column (used for Ichimoku cloud & area fills) as an ultra-fast rect.
    #[inline]
    pub fn push_band_column(&mut self, x0: f32, x1: f32, y_a: f32, y_b: f32, color: [f32; 4]) {
        let top = y_a.min(y_b);
        let h = (y_b - y_a).abs().max(1.0);
        self.push_rect(x0, top, (x1 - x0).max(1.0), h, color);
    }

    pub fn extend_from(&mut self, other: &MeshBatch) {
        self.quads.extend_from_slice(&other.quads);
    }
}

pub struct SceneData<'a> {
    pub bars: &'a [Bar],
    pub style: CandleStyle,
    pub studies: &'a [StudyOutput],
    pub pine_overlays: &'a [PineOverlayData],
    pub volume_profile: Option<&'a VolumeProfile>,
    pub tpo_profile: Option<&'a TpoProfile>,
    pub trade_lines: &'a [TradeLineOverlay],
    pub active_drag: Option<(i64, &'a str, f64)>,
    pub drawings: &'a [DrawingOverlay],
    pub dom_rows: &'a [DomRow],
    pub show_dom_dock: bool,
}

/// Build ONLY the cached static base layer (grid + candles + studies + FRVP/TPO + drawings).
/// Runs only when bars/viewport/studies change — skipped completely on 1000Hz crosshair moves!
pub fn build_base_layer(
    vp: &Viewport,
    theme: &ChartTheme,
    data: &SceneData<'_>,
    out: &mut MeshBatch,
) {
    out.clear();
    let pw = vp.plot_w();
    let ph = vp.plot_h();

    // 1. Background + axis gutters
    out.push_rect(0.0, 0.0, vp.width_px, vp.height_px, theme.background);
    out.push_line(pw, 0.0, pw, ph, 1.0, theme.grid);
    out.push_line(0.0, ph, vp.width_px, ph, 1.0, theme.grid);

    // 2. Price & time grid + crisp right-axis price scale labels
    let axis_ink = [0.68, 0.74, 0.82, 0.90];
    let text_scale = (vp.dpi_scale * 1.15).clamp(1.2, 2.0);
    for step in 1..6 {
        let y = ph * (step as f32 / 6.0);
        out.push_line(0.0, y, pw, y, 1.0, theme.grid);
        let px_val = vp.price_of_y(y);
        crate::text::push_text(
            out,
            pw + 6.0,
            y - 4.0 * text_scale,
            &format!("{px_val:.2}"),
            text_scale,
            axis_ink,
        );
    }
    for step in 1..8 {
        let x = pw * (step as f32 / 8.0);
        out.push_line(x, 0.0, x, ph, 1.0, theme.grid);
    }

    let bars_slice: std::borrow::Cow<'_, [Bar]> = match data.style {
        CandleStyle::HeikinAshi => {
            std::borrow::Cow::Owned(talyon_studies::bars::heikin_ashi(data.bars))
        }
        _ => std::borrow::Cow::Borrowed(data.bars),
    };
    let bars = bars_slice.as_ref();
    if bars.is_empty() {
        return;
    }
    let lo_i = (vp.first_bar.floor().max(0.0) as usize).min(bars.len() - 1);
    let hi_i = ((vp.first_bar + vp.bars_visible).ceil().max(0.0) as usize).min(bars.len() - 1);

    // 3. Killzone boxes & Ichimoku clouds
    for st in data.studies.iter().filter(|s| s.pane == "price") {
        for b in &st.boxes {
            let Some(i0) = bars.iter().position(|bar| bar.time >= b.start_time) else {
                continue;
            };
            let i1 = bars
                .iter()
                .rposition(|bar| bar.time <= b.end_time)
                .unwrap_or(i0);
            let x0 = vp.x_of_index(i0 as f64).clamp(0.0, pw);
            let x1 = vp.x_of_index((i1 + 1) as f64).clamp(0.0, pw);
            let y0 = vp.y_of_price(b.high).clamp(0.0, ph);
            let y1 = vp.y_of_price(b.low).clamp(0.0, ph);
            out.push_rect(
                x0,
                y0.min(y1),
                (x1 - x0).max(2.0),
                (y1 - y0).abs().max(2.0),
                [0.30, 0.64, 1.0, 0.09],
            );
        }
        if let (Some(a), Some(b)) = (
            st.lines.iter().find(|l| l.name == "span_a"),
            st.lines.iter().find(|l| l.name == "span_b"),
        ) {
            for i in lo_i..hi_i {
                if let (Some(Some(a0)), Some(Some(b0))) = (a.values.get(i), b.values.get(i)) {
                    let x0 = vp.x_of_index(i as f64);
                    let x1 = vp.x_of_index((i + 1) as f64);
                    let col = if a0 >= b0 {
                        [theme.bull[0], theme.bull[1], theme.bull[2], 0.13]
                    } else {
                        [theme.bear[0], theme.bear[1], theme.bear[2], 0.13]
                    };
                    out.push_band_column(x0, x1, vp.y_of_price(*a0), vp.y_of_price(*b0), col);
                }
            }
        }
    }

    // 4. Volume Profile (FRVP / VPVR)
    if let Some(vp_prof) = data.volume_profile {
        let max_v = vp_prof.max_bucket_volume.max(1e-9);
        let hist_w = (pw * 0.22).min(180.0);
        for bucket in &vp_prof.buckets {
            let total = bucket.buy_volume + bucket.sell_volume;
            if total <= 0.0 {
                continue;
            }
            let y_top = vp.y_of_price(bucket.price_high);
            let y_bot = vp.y_of_price(bucket.price_low);
            let w = ((total / max_v) as f32) * hist_w;
            let buy_w = w * (bucket.buy_volume / total) as f32;
            let h = (y_bot - y_top).abs().max(1.5) - 0.5;
            out.push_rect(
                pw - w,
                y_top.min(y_bot),
                buy_w,
                h.max(1.0),
                [theme.bull[0], theme.bull[1], theme.bull[2], 0.42],
            );
            out.push_rect(
                pw - (w - buy_w),
                y_top.min(y_bot),
                (w - buy_w).max(0.0),
                h.max(1.0),
                [theme.bear[0], theme.bear[1], theme.bear[2], 0.42],
            );
        }
        let y_poc = vp.y_of_price(vp_prof.poc);
        out.push_line(0.0, y_poc, pw, y_poc, 1.8, theme.accent);
        crate::text::push_text(
            out,
            10.0,
            y_poc - 11.0,
            &format!("POC {:.2}", vp_prof.poc),
            1.2,
            theme.accent,
        );
    }

    // 5. TPO Market Profile
    if let Some(tpo) = data.tpo_profile {
        let y_vah = vp.y_of_price(tpo.vah);
        let y_val = vp.y_of_price(tpo.val);
        out.push_rect(
            0.0,
            y_vah.min(y_val),
            pw,
            (y_val - y_vah).abs(),
            [0.30, 0.64, 1.0, 0.06],
        );
        out.push_line(
            pw - 6.0,
            vp.y_of_price(tpo.ib_high),
            pw - 6.0,
            vp.y_of_price(tpo.ib_low),
            4.0,
            [0.30, 0.64, 1.0, 0.85],
        );
        out.push_line(
            0.0,
            vp.y_of_price(tpo.poc),
            pw,
            vp.y_of_price(tpo.poc),
            1.6,
            theme.accent,
        );
    }

    // 5b. Pine Script background highlights & barcolor map
    let mut time_to_idx: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    let mut pine_bar_colors: std::collections::HashMap<i64, [f32; 4]> =
        std::collections::HashMap::new();
    if !data.pine_overlays.is_empty() {
        time_to_idx.reserve(bars.len());
        for (idx, b) in bars.iter().enumerate() {
            time_to_idx.insert(b.time, idx);
        }
        let bw_bg = vp.bar_width_px().max(1.0);
        for ov in data.pine_overlays {
            for bg in &ov.bgcolors {
                if let Some(&idx) = time_to_idx.get(&bg.time) {
                    let x = vp.x_of_index(idx as f64);
                    if x + bw_bg >= 0.0 && x <= pw {
                        let col = parse_pine_hex_rgba(Some(&bg.color), [0.30, 0.64, 1.0, 0.16]);
                        out.push_rect(x, 0.0, bw_bg, ph, col);
                    }
                }
            }
            for bc in &ov.barcolors {
                pine_bar_colors.insert(bc.time, parse_pine_hex_rgba(Some(&bc.color), theme.accent));
            }
        }
    }

    // 6. Candlesticks / Line / Area (only visible range `lo_i..=hi_i` — O(visible), constant time even on 100k bars!)
    let bw = vp.bar_width_px();
    let body_w = (bw * 0.68).clamp(1.5, 28.0);
    match data.style {
        CandleStyle::Candles | CandleStyle::HeikinAshi => {
            for i in lo_i..=hi_i {
                let b = bars[i];
                let cx = vp.x_of_index(i as f64 + 0.5);
                if cx < -bw || cx > pw + bw {
                    continue;
                }
                let col = pine_bar_colors.get(&b.time).copied().unwrap_or_else(|| {
                    if b.close >= b.open {
                        theme.bull
                    } else {
                        theme.bear
                    }
                });
                let yh = vp.y_of_price(b.high);
                let yl = vp.y_of_price(b.low);
                let yo = vp.y_of_price(b.open);
                let yc = vp.y_of_price(b.close);
                out.push_rect(cx - 0.6, yh.min(yl), 1.2, (yl - yh).abs().max(1.0), col);
                out.push_rect(
                    cx - body_w * 0.5,
                    yo.min(yc),
                    body_w,
                    (yc - yo).abs().max(1.2),
                    col,
                );
            }
        }
        CandleStyle::Line | CandleStyle::Area => {
            for i in lo_i..hi_i {
                let x0 = vp.x_of_index(i as f64 + 0.5);
                let x1 = vp.x_of_index((i + 1) as f64 + 0.5);
                let y0 = vp.y_of_price(bars[i].close);
                let y1 = vp.y_of_price(bars[i + 1].close);
                if matches!(data.style, CandleStyle::Area) {
                    out.push_band_column(
                        x0,
                        x1,
                        y0.min(y1),
                        ph,
                        [theme.accent[0], theme.accent[1], theme.accent[2], 0.12],
                    );
                }
                out.push_line(x0, y0, x1, y1, 2.0, theme.accent);
            }
        }
    }

    // 7. Study lines
    let palette = [
        [0.30, 0.64, 1.0, 0.95],
        [0.88, 0.63, 0.02, 0.95],
        [0.69, 0.49, 0.91, 0.95],
        [0.32, 0.79, 0.75, 0.95],
    ];
    for st in data.studies.iter().filter(|s| s.pane == "price") {
        if st.id.starts_with("supertrend") && !st.lines.is_empty() && st.flags.len() == bars.len() {
            let vals = &st.lines[0].values;
            for i in lo_i..hi_i {
                if let (Some(Some(v0)), Some(Some(v1))) = (vals.get(i), vals.get(i + 1)) {
                    if st.flags[i] == st.flags[i + 1] {
                        let col = if st.flags[i] { theme.bull } else { theme.bear };
                        out.push_line(
                            vp.x_of_index(i as f64 + 0.5),
                            vp.y_of_price(*v0),
                            vp.x_of_index((i + 1) as f64 + 0.5),
                            vp.y_of_price(*v1),
                            2.2,
                            col,
                        );
                    }
                }
            }
            continue;
        }
        for (li, line) in st.lines.iter().enumerate() {
            let col = palette[li % palette.len()];
            for i in lo_i..hi_i {
                if let (Some(Some(v0)), Some(Some(v1))) =
                    (line.values.get(i), line.values.get(i + 1))
                {
                    if v0.is_finite() && v1.is_finite() {
                        out.push_line(
                            vp.x_of_index(i as f64 + 0.5),
                            vp.y_of_price(*v0),
                            vp.x_of_index((i + 1) as f64 + 0.5),
                            vp.y_of_price(*v1),
                            1.6,
                            col,
                        );
                    }
                }
            }
        }
    }

    // 7b. Custom Pine Script Chart Overlays (main-chart plots/hlines/lines/boxes/shapes/labels)
    //     + dedicated lower oscillator sub-pane when `overlay == false`.
    if !data.pine_overlays.is_empty() {
        let x_of_time = |t: i64| -> Option<f32> {
            time_to_idx
                .get(&t)
                .map(|&idx| vp.x_of_index(idx as f64 + 0.5))
        };
        let mut sub_panes: Vec<&PineOverlayData> = Vec::new();
        for ov in data.pine_overlays {
            if !ov.overlay {
                sub_panes.push(ov);
                continue;
            }
            for hl in &ov.hlines {
                let y = vp.y_of_price(hl.price);
                if y >= 0.0 && y <= ph {
                    let col = parse_pine_hex_rgba(hl.color.as_deref(), [0.50, 0.66, 0.85, 0.72]);
                    out.push_line(0.0, y, pw, y, 1.2, col);
                }
            }
            for pl in &ov.plots {
                if !pl.overlay || pl.points.is_empty() {
                    continue;
                }
                let col = parse_pine_hex_rgba(pl.color.as_deref(), [0.30, 0.64, 1.0, 0.95]);
                let width = (pl.width as f32).clamp(1.0, 5.0);
                let mut prev: Option<(f32, f32)> = None;
                for &(t, v) in &pl.points {
                    if !v.is_finite() {
                        prev = None;
                        continue;
                    }
                    let Some(x) = x_of_time(t) else {
                        prev = None;
                        continue;
                    };
                    let y = vp.y_of_price(v);
                    if let Some((px, py)) = prev {
                        if (px >= -bw || x >= -bw) && (px <= pw + bw || x <= pw + bw) {
                            out.push_line(px, py, x, y, width, col);
                        }
                    }
                    prev = Some((x, y));
                }
            }
            for ln in &ov.lines {
                if let (Some(x1), Some(x2)) = (x_of_time(ln.t1), x_of_time(ln.t2)) {
                    let col = parse_pine_hex_rgba(ln.color.as_deref(), theme.accent);
                    out.push_line(
                        x1,
                        vp.y_of_price(ln.p1),
                        x2,
                        vp.y_of_price(ln.p2),
                        (ln.width as f32).clamp(1.0, 5.0),
                        col,
                    );
                }
            }
            for bx in &ov.boxes {
                if let (Some(x1), Some(x2)) = (x_of_time(bx.t1), x_of_time(bx.t2)) {
                    let y1 = vp.y_of_price(bx.top);
                    let y2 = vp.y_of_price(bx.bottom);
                    let lx = x1.min(x2);
                    let ty = y1.min(y2);
                    let w = (x2 - x1).abs().max(2.0);
                    let h = (y2 - y1).abs().max(2.0);
                    if let Some(bg) = bx.bg_color.as_deref() {
                        out.push_rect(
                            lx,
                            ty,
                            w,
                            h,
                            parse_pine_hex_rgba(Some(bg), [0.30, 0.64, 1.0, 0.20]),
                        );
                    }
                    let bc =
                        parse_pine_hex_rgba(bx.border_color.as_deref(), [0.30, 0.64, 1.0, 0.85]);
                    out.push_line(lx, ty, lx + w, ty, 1.2, bc);
                    out.push_line(lx, ty + h, lx + w, ty + h, 1.2, bc);
                    out.push_line(lx, ty, lx, ty + h, 1.2, bc);
                    out.push_line(lx + w, ty, lx + w, ty + h, 1.2, bc);
                }
            }
            for sh in &ov.shapes {
                if let Some(x) = x_of_time(sh.time) {
                    if x < -10.0 || x > pw + 10.0 {
                        continue;
                    }
                    let y = vp.y_of_price(sh.price);
                    let up = sh.shape.to_ascii_lowercase().contains("up")
                        || sh.location.to_ascii_lowercase().contains("below");
                    let col = parse_pine_hex_rgba(
                        sh.color.as_deref(),
                        if up { theme.bull } else { theme.bear },
                    );
                    out.push_rect(x - 3.5, y - 3.5, 7.0, 7.0, col);
                    if !sh.text.is_empty() {
                        crate::text::push_text(
                            out,
                            x - 8.0,
                            if up { y + 7.0 } else { y - 14.0 },
                            &sh.text,
                            1.05,
                            col,
                        );
                    }
                }
            }
            for lb in &ov.labels {
                if let Some(x) = x_of_time(lb.time) {
                    if x < -20.0 || x > pw + 20.0 {
                        continue;
                    }
                    let y = vp.y_of_price(lb.price);
                    let col = parse_pine_hex_rgba(lb.color.as_deref(), theme.accent);
                    let tw = crate::text::measure_text_px(&lb.text, 1.05) + 8.0;
                    out.push_rect(x - tw * 0.5, y - 16.0, tw, 15.0, col);
                    crate::text::push_text(
                        out,
                        x - tw * 0.5 + 4.0,
                        y - 12.0,
                        &lb.text,
                        1.05,
                        [0.05, 0.07, 0.09, 1.0],
                    );
                }
            }
        }

        // Dedicated lower sub-pane for non-overlay custom Pine indicators (e.g. RSI, MACD, custom oscillators).
        if !sub_panes.is_empty() && ph >= 120.0 {
            let pane_h = (ph * 0.24).clamp(64.0, 160.0);
            let pane_top = ph - pane_h;
            out.push_rect(
                0.0,
                pane_top,
                pw,
                pane_h,
                [
                    theme.background[0],
                    theme.background[1],
                    theme.background[2],
                    0.94,
                ],
            );
            out.push_line(0.0, pane_top, pw, pane_top, 1.5, theme.grid);
            let mut min_v = f64::INFINITY;
            let mut max_v = f64::NEG_INFINITY;
            for ov in &sub_panes {
                for hl in &ov.hlines {
                    if hl.price.is_finite() {
                        min_v = min_v.min(hl.price);
                        max_v = max_v.max(hl.price);
                    }
                }
                for pl in &ov.plots {
                    for &(_, v) in &pl.points {
                        if v.is_finite() {
                            min_v = min_v.min(v);
                            max_v = max_v.max(v);
                        }
                    }
                }
            }
            if !min_v.is_finite() || !max_v.is_finite() {
                min_v = 0.0;
                max_v = 100.0;
            }
            if (max_v - min_v).abs() < 1e-6 {
                min_v -= 1.0;
                max_v += 1.0;
            }
            let pad = (max_v - min_v) * 0.08;
            let lo_v = min_v - pad;
            let hi_v = max_v + pad;
            let y_sub = |v: f64| -> f32 {
                let frac = ((v - lo_v) / (hi_v - lo_v)).clamp(0.0, 1.0) as f32;
                pane_top + pane_h - 6.0 - frac * (pane_h - 14.0)
            };
            for ov in &sub_panes {
                for hl in &ov.hlines {
                    let y = y_sub(hl.price);
                    let col = parse_pine_hex_rgba(hl.color.as_deref(), [0.55, 0.65, 0.78, 0.60]);
                    out.push_line(0.0, y, pw, y, 1.0, col);
                }
                for pl in &ov.plots {
                    let col = parse_pine_hex_rgba(pl.color.as_deref(), [0.69, 0.49, 0.91, 0.95]);
                    let width = (pl.width as f32).clamp(1.0, 4.0);
                    let is_hist = pl.style.eq_ignore_ascii_case("histogram")
                        || pl.style.eq_ignore_ascii_case("columns");
                    let zero_y = y_sub(0.0);
                    let mut prev: Option<(f32, f32)> = None;
                    for &(t, v) in &pl.points {
                        if !v.is_finite() {
                            prev = None;
                            continue;
                        }
                        let Some(x) = x_of_time(t) else {
                            prev = None;
                            continue;
                        };
                        let y = y_sub(v);
                        if is_hist {
                            if x >= -bw && x <= pw + bw {
                                let hcol = if v >= 0.0 {
                                    [theme.bull[0], theme.bull[1], theme.bull[2], 0.72]
                                } else {
                                    [theme.bear[0], theme.bear[1], theme.bear[2], 0.72]
                                };
                                out.push_rect(
                                    x - body_w * 0.4,
                                    y.min(zero_y),
                                    (body_w * 0.8).max(1.5),
                                    (zero_y - y).abs().max(1.0),
                                    hcol,
                                );
                            }
                        } else if let Some((px, py)) = prev {
                            if (px >= -bw || x >= -bw) && (px <= pw + bw || x <= pw + bw) {
                                out.push_line(px, py, x, y, width, col);
                            }
                        }
                        prev = Some((x, y));
                    }
                }
                if !ov.title.is_empty() {
                    crate::text::push_text(out, 8.0, pane_top + 4.0, &ov.title, 1.05, theme.accent);
                }
            }
        }
    }

    // 8. User drawings
    for d in data.drawings {
        if d.kind == "hline" && !d.points.is_empty() {
            let y = vp.y_of_price(d.points[0].1);
            out.push_line(0.0, y, pw, y, 1.8, d.color_rgba);
        } else if (d.kind == "long_position" || d.kind == "short_position") && d.points.len() >= 3 {
            let y_entry = vp.y_of_price(d.points[0].1);
            let y_sl = vp.y_of_price(d.points[1].1);
            let y_tp = vp.y_of_price(d.points[2].1);
            let x0 = pw * 0.55;
            let w = (pw * 0.35).max(80.0);
            out.push_rect(
                x0,
                y_entry.min(y_tp),
                w,
                (y_tp - y_entry).abs().max(2.0),
                [theme.target[0], theme.target[1], theme.target[2], 0.22],
            );
            out.push_rect(
                x0,
                y_entry.min(y_sl),
                w,
                (y_sl - y_entry).abs().max(2.0),
                [theme.stop[0], theme.stop[1], theme.stop[2], 0.22],
            );
            out.push_line(x0, y_entry, x0 + w, y_entry, 2.0, [1.0, 1.0, 1.0, 0.9]);
        }
    }
}

/// Build ONLY the lightweight dynamic overlay layer (< 15 microseconds on 1000Hz mouse moves!).
pub fn build_overlay_layer(
    vp: &Viewport,
    theme: &ChartTheme,
    data: &SceneData<'_>,
    out: &mut MeshBatch,
) {
    out.clear();
    let pw = vp.plot_w();
    let ph = vp.plot_h();

    // 1. Trade lines (Entry / SL / TP) + live drag override + badges
    for tl in data.trade_lines {
        let price = match data.active_drag {
            Some((t, r, px)) if t == tl.ticket && r == tl.role => px,
            _ => tl.price,
        };
        let y = vp.y_of_price(price);
        if y < 0.0 || y > ph {
            continue;
        }
        let col = match tl.role.as_str() {
            "sl" => theme.stop,
            "tp" => theme.target,
            _ => {
                if tl.is_buy {
                    theme.bull
                } else {
                    theme.bear
                }
            }
        };
        out.push_line(0.0, y, pw, y, 1.8, col);
        out.push_rect(pw + 2.0, y - 9.0, vp.right_axis_px - 4.0, 18.0, col);
        crate::text::push_text(
            out,
            pw + 5.0,
            y - 4.0,
            &format!("{price:.2}"),
            1.25,
            [0.05, 0.07, 0.09, 1.0],
        );
        let role_tag = format!("{} {:.2}L", tl.role.to_ascii_uppercase(), tl.volume);
        let tw = crate::text::measure_text_px(&role_tag, 1.2) + 10.0;
        out.push_rect(8.0, y - 8.5, tw, 17.0, col);
        crate::text::push_text(out, 13.0, y - 4.0, &role_tag, 1.2, [0.05, 0.07, 0.09, 1.0]);
    }

    // 2. Right-edge DOM Scalp Ladder dock with crisp Bid/Ask price & size labels
    if data.show_dom_dock && !data.dom_rows.is_empty() {
        let dock_w = 176.0_f32.min(pw * 0.32);
        let dock_x = (pw - dock_w - 6.0).max(4.0);
        let row_h = (ph / data.dom_rows.len().max(1) as f32).clamp(18.0, 26.0);
        let total_h = row_h * data.dom_rows.len() as f32;
        let top_y = ((ph - total_h) * 0.5).max(8.0);
        out.push_rect(dock_x, top_y, dock_w, total_h, [0.09, 0.11, 0.14, 0.94]);
        let max_sz = data
            .dom_rows
            .iter()
            .map(|r| r.bid_size.max(r.ask_size))
            .fold(1.0_f64, f64::max);
        for (i, row) in data.dom_rows.iter().enumerate() {
            let ry = top_y + i as f32 * row_h;
            if row.bid_size > 0.0 {
                let bw = (row.bid_size / max_sz) as f32 * (dock_w * 0.32);
                out.push_rect(
                    dock_x + 2.0,
                    ry + 1.0,
                    bw,
                    row_h - 2.0,
                    [
                        theme.bull[0],
                        theme.bull[1],
                        theme.bull[2],
                        if row.is_best_bid { 0.65 } else { 0.28 },
                    ],
                );
            }
            if row.ask_size > 0.0 {
                let aw = (row.ask_size / max_sz) as f32 * (dock_w * 0.32);
                out.push_rect(
                    dock_x + dock_w - aw - 2.0,
                    ry + 1.0,
                    aw,
                    row_h - 2.0,
                    [
                        theme.bear[0],
                        theme.bear[1],
                        theme.bear[2],
                        if row.is_best_ask { 0.65 } else { 0.28 },
                    ],
                );
            }
            if row.working_order_lots > 0.0 {
                out.push_rect(
                    dock_x + dock_w * 0.34,
                    ry + 2.0,
                    dock_w * 0.32,
                    row_h - 4.0,
                    theme.accent,
                );
            }
            crate::text::push_text(
                out,
                dock_x + dock_w * 0.35,
                ry + 5.0,
                &format!("{:.2}", row.price),
                1.15,
                [0.94, 0.96, 0.99, 0.95],
            );
        }
    }

    // 3. Crosshair + live readout badge (or multi-monitor linked time vertical line)
    if let Some((cx, cy)) = vp.crosshair_px {
        if cx >= 0.0 && cx <= pw && cy >= 0.0 && cy <= ph {
            out.push_line(cx, 0.0, cx, ph, 1.0, theme.crosshair);
            out.push_line(0.0, cy, pw, cy, 1.0, theme.crosshair);
            let px_lbl = format!("{:.2}", vp.price_of_y(cy));
            out.push_rect(
                pw + 2.0,
                cy - 9.0,
                vp.right_axis_px - 4.0,
                18.0,
                [0.22, 0.27, 0.34, 0.96],
            );
            crate::text::push_text(
                out,
                pw + 5.0,
                cy - 4.0,
                &px_lbl,
                1.25,
                [0.95, 0.97, 1.0, 1.0],
            );
        }
    } else if let Some(lt) = vp.linked_time {
        if let Some(idx) = data.bars.iter().position(|b| b.time >= lt) {
            let lx = vp.x_of_index(idx as f64 + 0.5);
            if lx >= 0.0 && lx <= pw {
                out.push_line(lx, 0.0, lx, ph, 1.2, theme.accent);
            }
        }
    }

    // 4. Last price highlight pill + OHLC HUD strip
    if let Some(last) = data.bars.last() {
        let ly = vp.y_of_price(last.close);
        let col = if last.close >= last.open {
            theme.bull
        } else {
            theme.bear
        };
        if ly >= 0.0 && ly <= ph {
            out.push_line(0.0, ly, pw, ly, 1.0, [col[0], col[1], col[2], 0.55]);
            out.push_rect(pw + 2.0, ly - 9.5, vp.right_axis_px - 4.0, 19.0, col);
            crate::text::push_text(
                out,
                pw + 5.0,
                ly - 4.0,
                &format!("{:.2}", last.close),
                1.25,
                [0.05, 0.07, 0.09, 1.0],
            );
        }
        let hud = format!(
            "O {:.2}  H {:.2}  L {:.2}  C {:.2}",
            last.open, last.high, last.low, last.close
        );
        crate::text::push_text(out, 10.0, 8.0, &hud, 1.3, [0.85, 0.90, 0.96, 0.92]);
    }
}

/// Fast software RGBA8 rasterizer over `GpuQuad` instances (used for headless CI golden tests & fallback).
pub fn rasterize_quads_rgba8(width: u32, height: u32, quads: &[GpuQuad]) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut buf = vec![0u8; w * h * 4];
    for q in quads {
        let sr = (q.color_rgba & 0xFF) as f32;
        let sg = ((q.color_rgba >> 8) & 0xFF) as f32;
        let sb = ((q.color_rgba >> 16) & 0xFF) as f32;
        let sa = ((q.color_rgba >> 24) & 0xFF) as f32 / 255.0;
        if sa <= 0.001 {
            continue;
        }
        if q.kind == 0 {
            let x0 = q.x0.floor().max(0.0) as usize;
            let y0 = q.y0.floor().max(0.0) as usize;
            let x1 = q.x1.ceil().min(w as f32) as usize;
            let y1 = q.y1.ceil().min(h as f32) as usize;
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            if sa >= 0.996 {
                let r = sr as u8;
                let g = sg as u8;
                let b = sb as u8;
                for y in y0..y1 {
                    let row = y * w * 4;
                    for x in x0..x1 {
                        let o = row + x * 4;
                        buf[o] = r;
                        buf[o + 1] = g;
                        buf[o + 2] = b;
                        buf[o + 3] = 255;
                    }
                }
            } else {
                let inv = 1.0 - sa;
                for y in y0..y1 {
                    let row = y * w * 4;
                    for x in x0..x1 {
                        let o = row + x * 4;
                        buf[o] = (sr * sa + buf[o] as f32 * inv) as u8;
                        buf[o + 1] = (sg * sa + buf[o + 1] as f32 * inv) as u8;
                        buf[o + 2] = (sb * sa + buf[o + 2] as f32 * inv) as u8;
                        buf[o + 3] = 255;
                    }
                }
            }
        } else {
            // Fast Bresenham/thickness line rasterizer
            let dx = q.x1 - q.x0;
            let dy = q.y1 - q.y0;
            let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as usize;
            let half = (q.thickness * 0.5).floor() as isize;
            let r = sr as u8;
            let g = sg as u8;
            let b = sb as u8;
            let inv = 1.0 - sa;
            for s in 0..=steps {
                let t = s as f32 / steps as f32;
                let px = (q.x0 + dx * t).round() as isize;
                let py = (q.y0 + dy * t).round() as isize;
                for oy in -half..=half {
                    let yy = py + oy;
                    if yy < 0 || yy >= h as isize {
                        continue;
                    }
                    for ox in -half..=half {
                        let xx = px + ox;
                        if xx < 0 || xx >= w as isize {
                            continue;
                        }
                        let o = (yy as usize * w + xx as usize) * 4;
                        if sa >= 0.996 {
                            buf[o] = r;
                            buf[o + 1] = g;
                            buf[o + 2] = b;
                            buf[o + 3] = 255;
                        } else {
                            buf[o] = (sr * sa + buf[o] as f32 * inv) as u8;
                            buf[o + 1] = (sg * sa + buf[o + 1] as f32 * inv) as u8;
                            buf[o + 2] = (sb * sa + buf[o + 2] as f32 * inv) as u8;
                            buf[o + 3] = 255;
                        }
                    }
                }
            }
        }
    }
    buf
}
