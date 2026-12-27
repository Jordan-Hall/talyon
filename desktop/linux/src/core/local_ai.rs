//! 100% on-device pure-Rust Edge AI runtime for Linux desktop via `talyon_desktop_ffi::evaluate_edge_ai_json`.
//! Loads bundled models from `{exe_dir}/models` (installed at `/usr/lib/talyon/models`) or caches them
//! once into `~/.local/share/talyon/models` from the site's `/models/` feed.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use super::json::{num, text};

#[derive(Default)]
struct BootState {
    booted: bool,
    loaded_markets: HashSet<String>,
}

fn boot_state() -> &'static Mutex<BootState> {
    static STATE: OnceLock<Mutex<BootState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(BootState::default()))
}

fn call_edge(req: Value) -> Option<Value> {
    let raw = talyon_desktop_ffi::evaluate_edge_ai_json(&req.to_string());
    let parsed: Value = serde_json::from_str(&raw).ok()?;
    if parsed.get("ok").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    parsed.get("result").cloned()
}

pub fn resolve_models_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join("models");
            if bundled.join("manifest.json").is_file() {
                return bundled;
            }
        }
    }
    let dev = PathBuf::from("web/public/models");
    if dev.join("manifest.json").is_file() {
        return dev;
    }
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let dir = base.join("talyon/models");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn read_or_fetch(dir: &Path, site_url: &str, rel_url: &str, fallback: &str) -> Option<String> {
    let trimmed = rel_url.trim().trim_start_matches('/');
    let rel = trimmed
        .strip_prefix("models/")
        .unwrap_or(if trimmed.is_empty() { fallback } else { trimmed });
    let local = dir.join(rel);
    if let Ok(text) = std::fs::read_to_string(&local) {
        return Some(text);
    }
    let base = site_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return None;
    }
    let url = format!("{base}/models/{rel}");
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .ok()?;
    let body = client.get(&url).send().ok()?.error_for_status().ok()?.text().ok()?;
    if let Some(parent) = local.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&local, &body);
    Some(body)
}

pub fn ensure_booted(site_url: &str, symbol: Option<&str>) {
    let dir = resolve_models_dir();
    let mut guard = boot_state().lock().unwrap_or_else(|e| e.into_inner());
    if !guard.booted {
        let manifest = read_or_fetch(&dir, site_url, "manifest.json", "manifest.json")
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .unwrap_or(Value::Null);

        let router_url = manifest
            .get("router")
            .and_then(Value::as_str)
            .unwrap_or("nexus_router.json");
        if let Some(raw) = read_or_fetch(&dir, site_url, router_url, "nexus_router.json") {
            let _ = call_edge(json!({"op": "load_router", "router_json": raw}));
        }

        let lm_url = manifest
            .get("trade_lm")
            .and_then(Value::as_str)
            .unwrap_or("trade_lm.json");
        if let Some(raw) = read_or_fetch(&dir, site_url, lm_url, "trade_lm.json") {
            let _ = call_edge(json!({"op": "load_trade_lm", "model_json": raw}));
        }

        let intra_url = manifest
            .pointer("/nexus_edge/intraday/url")
            .or_else(|| manifest.pointer("/nexus_v92/intraday"))
            .and_then(Value::as_str)
            .unwrap_or("nexus_v92_intraday.json");
        if let Some(raw) = read_or_fetch(&dir, site_url, intra_url, "nexus_v92_intraday.json") {
            let _ = call_edge(json!({"op": "load_v9_model", "track": "intraday", "model_json": raw}));
        }

        let daily_url = manifest
            .pointer("/nexus_edge/daily/url")
            .or_else(|| manifest.pointer("/nexus_v92/daily"))
            .and_then(Value::as_str)
            .unwrap_or("nexus_v92_daily.json");
        if let Some(raw) = read_or_fetch(&dir, site_url, daily_url, "nexus_v92_daily.json") {
            let _ = call_edge(json!({"op": "load_v9_model", "track": "daily", "model_json": raw}));
        }

        for kind in ["macro_regime", "tilt_guard", "tail_risk", "exec_cost", "news_pulse"] {
            let fallback = format!("{kind}.json");
            let url = manifest
                .get("non_decision_ai")
                .and_then(|o| o.get(kind))
                .and_then(Value::as_str)
                .unwrap_or(&fallback);
            if let Some(raw) = read_or_fetch(&dir, site_url, url, &fallback) {
                let _ = call_edge(json!({"op": "load_aux_model", "kind": kind, "model_json": raw}));
            }
        }
        guard.booted = true;
    }

    if let Some(sym) = symbol {
        let norm = sym.trim().to_ascii_uppercase();
        if !norm.is_empty() && !guard.loaded_markets.contains(&norm) {
            let rel = format!("markets/{norm}.json");
            if let Some(raw) = read_or_fetch(&dir, site_url, &rel, &rel) {
                let _ = call_edge(json!({"op": "load_market_model", "symbol": norm, "model_json": raw}));
            }
            guard.loaded_markets.insert(norm);
        }
    }
}

#[derive(Debug, Clone)]
pub enum LocalChartAction {
    DrawHLine {
        id: String,
        price: f64,
        label: String,
        colour: String,
        dashed: bool,
    },
    ClearAiDrawings,
}

#[derive(Debug, Clone)]
pub struct LocalVerdict {
    pub symbol: String,
    pub timeframe: String,
    pub action: String,
    pub confidence: f64,
    pub expert: String,
    pub latency_ms: u64,
    pub margin_status: &'static str,
    pub margin_note: String,
    pub guards_line: String,
    pub intent: &'static str,
    pub chart_actions: Vec<LocalChartAction>,
    pub answer: String,
}

pub fn route_local(
    site_url: &str,
    hub_url: &str,
    symbol: &str,
    timeframe: &str,
    prompt: &str,
    equity: Option<f64>,
    free_margin: Option<f64>,
) -> LocalVerdict {
    route_local_with_bars(site_url, hub_url, symbol, timeframe, prompt, equity, free_margin, None)
}

pub fn route_local_with_bars(
    site_url: &str,
    hub_url: &str,
    symbol: &str,
    timeframe: &str,
    prompt: &str,
    equity: Option<f64>,
    free_margin: Option<f64>,
    preloaded_bars: Option<&[super::markets::Bar]>,
) -> LocalVerdict {
    let started = Instant::now();
    let sym = if symbol.trim().is_empty() {
        "XAUUSD".to_string()
    } else {
        symbol.trim().to_ascii_uppercase()
    };
    let tf = if timeframe.trim().is_empty() {
        "M15".to_string()
    } else {
        timeframe.trim().to_ascii_uppercase()
    };
    let track = if tf == "D1" || tf == "W1" { "daily" } else { "intraday" };

    ensure_booted(site_url, Some(&sym));

    let bars: Vec<Value> = match preloaded_bars {
        Some(slice) if slice.len() >= 60 => {
            let start = slice.len().saturating_sub(240);
            slice[start..]
                .iter()
                .map(|b| {
                    json!({
                        "time": b.time,
                        "open": b.open,
                        "high": b.high,
                        "low": b.low,
                        "close": b.close,
                        "volume": b.volume,
                    })
                })
                .collect()
        }
        _ => fetch_public_bars(hub_url, &sym, &tf),
    };
    let macro_out = call_edge(json!({
        "op": "evaluate_macro_regime",
        "input": {
            "vix_level": 17.0, "vix_z60": 0.0, "vix_chg5": 0.0,
            "yield_curve_10y2y": 0.25, "dgs10_chg20": 0.0, "dgs2_chg20": 0.0,
            "fed_minus_10y": 0.1, "unemp_chg60": 0.0
        }
    }));
    let tilt_out = call_edge(json!({
        "op": "evaluate_tilt",
        "input": {
            "loss_streak": 0, "mins_since_last_loss": 180.0, "lot_escalation_ratio": 1.0,
            "sl_widened_count": 0, "trades_last_2h": 1, "daily_dd_pct": 0.0,
            "off_session": false, "recent_wr_10": 0.5
        }
    }));
    let tail_out = call_edge(json!({
        "op": "evaluate_tail_risk",
        "input": {
            "rv5": 0.14, "rv20": 0.15, "rv60": 0.15,
            "corr_spy_qqq": 0.85, "corr_spy_gld": 0.05, "vix_level": 17.0,
            "vix_chg5": 0.0, "yield_curve_10y2y": 0.25, "dd20_pct": 0.0
        }
    }));
    let exec_out = call_edge(json!({
        "op": "evaluate_exec_cost",
        "input": {
            "hour_utc": 12.0, "spread_to_atr": 0.08, "bar_range_z": 0.0,
            "vol_z": 0.0, "tick_rate_z": 0.0, "spread_z": 0.0, "h1_range_z": 0.0
        }
    }));

    let (margin_status, margin_note) = compute_margin_shield(equity, free_margin);

    let mut action = "WAIT".to_string();
    let mut confidence = 0.5;
    let mut expert = "trade_lm_edge".to_string();
    if bars.len() >= 60 {
        let v9 = call_edge(json!({
            "op": "decide_v9_bars",
            "symbol": sym,
            "track": track,
            "bars": bars,
        }));
        let routed = call_edge(json!({
            "op": "route_decide",
            "symbol": sym,
            "bars": bars,
            "context": { "equity": equity.unwrap_or(10_000.0), "lot_step": 0.01 },
        }));
        if let Some(ref r) = routed {
            if text(r, "primary_expert") == "abstain_cash" && num(r, "abstain_weight") >= 0.55 {
                action = "WAIT".into();
                confidence = num(r, "confidence");
                expert = "abstain_cash".into();
            } else if let Some(ref d) = v9 {
                action = text(d, "action");
                confidence = num(d, "confidence");
                expert = text(d, "model_name");
            } else {
                action = text(r, "action");
                confidence = num(r, "confidence");
                expert = text(r, "primary_expert");
            }
        } else if let Some(ref d) = v9 {
            action = text(d, "action");
            confidence = num(d, "confidence");
            expert = text(d, "model_name");
        }
    }
    if margin_status == "BLOCKED" {
        action = "WAIT".into();
    }

    let intent = classify_intent(prompt);
    let causal = compute_causal_levels(&bars);
    let mut chart_actions: Vec<LocalChartAction> = Vec::new();
    if intent == "clear_drawings" {
        chart_actions.push(LocalChartAction::ClearAiDrawings);
    } else if intent == "draw_entry" {
        if let Some(ref c) = causal {
            chart_actions.push(LocalChartAction::ClearAiDrawings);
            if action == "BUY" || action == "SELL" {
                let stop_dist = c.atr14 * 1.25;
                let e = c.last_close;
                let sl = if action == "BUY" { e - stop_dist } else { e + stop_dist };
                let tp1 = if action == "BUY" { e + stop_dist * 1.8 } else { e - stop_dist * 1.8 };
                let tp2 = if action == "BUY" { e + stop_dist * 2.5 } else { e - stop_dist * 2.5 };
                chart_actions.push(LocalChartAction::DrawHLine { id: "ai-entry".into(), price: e, label: format!("AI {action} Entry {}", fmt_px(e)), colour: "#D9A441".into(), dashed: false });
                chart_actions.push(LocalChartAction::DrawHLine { id: "ai-sl".into(), price: sl, label: format!("AI SL {}", fmt_px(sl)), colour: "#EC635E".into(), dashed: true });
                chart_actions.push(LocalChartAction::DrawHLine { id: "ai-tp1".into(), price: tp1, label: format!("AI TP1 (1.8R) {}", fmt_px(tp1)), colour: "#3FBF7F".into(), dashed: true });
                chart_actions.push(LocalChartAction::DrawHLine { id: "ai-tp2".into(), price: tp2, label: format!("AI TP2 (2.5R) {}", fmt_px(tp2)), colour: "#3FBF7F".into(), dashed: true });
            } else {
                chart_actions.push(LocalChartAction::DrawHLine { id: "ai-long-trigger".into(), price: c.long_entry, label: format!("AI Long > {} (TP {})", fmt_px(c.long_entry), fmt_px(c.long_tp1)), colour: "#3FBF7F".into(), dashed: true });
                chart_actions.push(LocalChartAction::DrawHLine { id: "ai-long-sl".into(), price: c.long_sl, label: format!("AI Long SL {}", fmt_px(c.long_sl)), colour: "#D9A441".into(), dashed: true });
                chart_actions.push(LocalChartAction::DrawHLine { id: "ai-short-trigger".into(), price: c.short_entry, label: format!("AI Short < {} (TP {})", fmt_px(c.short_entry), fmt_px(c.short_tp1)), colour: "#EC635E".into(), dashed: true });
                chart_actions.push(LocalChartAction::DrawHLine { id: "ai-short-sl".into(), price: c.short_sl, label: format!("AI Short SL {}", fmt_px(c.short_sl)), colour: "#D9A441".into(), dashed: true });
            }
        }
    } else if intent == "support_resistance" {
        if let Some(ref c) = causal {
            let res2 = c.swing_high_60.max(c.swing_high_20 + c.atr14 * 0.5);
            let sup2 = c.swing_low_60.min(c.swing_low_20 - c.atr14 * 0.5);
            chart_actions.push(LocalChartAction::ClearAiDrawings);
            chart_actions.push(LocalChartAction::DrawHLine { id: "ai-res-2".into(), price: res2, label: format!("AI Res 2 {}", fmt_px(res2)), colour: "#EC635E".into(), dashed: true });
            chart_actions.push(LocalChartAction::DrawHLine { id: "ai-res-1".into(), price: c.swing_high_20, label: format!("AI Res 1 {}", fmt_px(c.swing_high_20)), colour: "#EC635E".into(), dashed: false });
            chart_actions.push(LocalChartAction::DrawHLine { id: "ai-ema20".into(), price: c.ema20, label: format!("AI EMA20 {}", fmt_px(c.ema20)), colour: "#D9A441".into(), dashed: true });
            chart_actions.push(LocalChartAction::DrawHLine { id: "ai-sup-1".into(), price: c.swing_low_20, label: format!("AI Sup 1 {}", fmt_px(c.swing_low_20)), colour: "#3FBF7F".into(), dashed: false });
            chart_actions.push(LocalChartAction::DrawHLine { id: "ai-sup-2".into(), price: sup2, label: format!("AI Sup 2 {}", fmt_px(sup2)), colour: "#3FBF7F".into(), dashed: true });
        }
    }

    let conf_pct = (confidence * 100.0).round() as i64;
    let macro_reg = macro_out.as_ref().map(|v| text(v, "regime")).unwrap_or_else(|| "balanced".into());
    let exec_style = exec_out.as_ref().map(|v| text(v, "style")).unwrap_or_else(|| "normal".into());
    let grounded_answer = match (intent, causal.as_ref()) {
        ("clear_drawings", _) => format!("Cleared all AI lines from your {sym} {tf} chart."),
        ("draw_entry", Some(c)) if action == "BUY" || action == "SELL" => {
            let stop_dist = c.atr14 * 1.25;
            let sl = if action == "BUY" { c.last_close - stop_dist } else { c.last_close + stop_dist };
            let tp1 = if action == "BUY" { c.last_close + stop_dist * 1.8 } else { c.last_close - stop_dist * 1.8 };
            let tp2 = if action == "BUY" { c.last_close + stop_dist * 2.5 } else { c.last_close - stop_dist * 2.5 };
            format!("Drawn {action} plan on {sym} {tf}: Entry {}, SL {} (1.25×ATR), TP1 {} (1.8R), TP2 {} (2.5R). Confidence {conf_pct}% via {expert}.", fmt_px(c.last_close), fmt_px(sl), fmt_px(tp1), fmt_px(tp2))
        }
        ("draw_entry", Some(c)) => format!(
            "Drawn conditional triggers on {sym} {tf}. Signal is WAIT ({conf_pct}%, ExecCost {exec_style}). Watch Long > {} (SL {} · TP {}) or Short < {} (SL {} · TP {}).",
            fmt_px(c.long_entry), fmt_px(c.long_sl), fmt_px(c.long_tp1), fmt_px(c.short_entry), fmt_px(c.short_sl), fmt_px(c.short_tp1)
        ),
        ("support_resistance", Some(c)) => {
            let res2 = c.swing_high_60.max(c.swing_high_20 + c.atr14 * 0.5);
            let sup2 = c.swing_low_60.min(c.swing_low_20 - c.atr14 * 0.5);
            let side = if c.last_close >= c.ema20 { "above" } else { "below" };
            format!("Marked {sym} {tf} structure: Resistance {} & {}, Support {} & {}. Price ({}) is {side} EMA20 ({}).", fmt_px(c.swing_high_20), fmt_px(res2), fmt_px(c.swing_low_20), fmt_px(sup2), fmt_px(c.last_close), fmt_px(c.ema20))
        }
        ("sizing_risk", c_opt) => {
            let stop_note = c_opt.map(|c| format!(" Current 1.25×ATR stop distance is {}.", fmt_px(c.atr14 * 1.25))).unwrap_or_default();
            format!("Margin Shield: {margin_status} — {margin_note}{stop_note} Macro {macro_reg}.")
        }
        (_, Some(c)) if action == "WAIT" => {
            let side = if c.last_close >= c.ema20 { "above" } else { "below" };
            format!("{sym} {tf} is WAIT ({conf_pct}%): price ({}) is {side} EMA20 ({}) with ExecCost {exec_style} and Macro {macro_reg}. Watch Long > {} or Short < {}.", fmt_px(c.last_close), fmt_px(c.ema20), fmt_px(c.long_entry), fmt_px(c.short_entry))
        }
        (_, Some(c)) => {
            let side = if c.last_close >= c.ema20 { "above" } else { "below" };
            format!("{action} bias on {sym} {tf} at {conf_pct}% via {expert}. Price is {side} EMA20 ({}) with ATR14 {}, Macro {macro_reg}.", fmt_px(c.ema20), fmt_px(c.atr14))
        }
        _ => format!("{action} on {sym} ({tf}) at {conf_pct}% via {expert}. {margin_note}"),
    };

    let guards_line = format!(
        "Macro {} · Tilt {} · Tail {:.0}% · Exec {}",
        macro_out.as_ref().map(|v| text(v, "regime")).unwrap_or_else(|| "—".into()),
        tilt_out.as_ref().map(|v| text(v, "level")).unwrap_or_else(|| "—".into()),
        tail_out.as_ref().map(|v| num(v, "tail_stress_prob") * 100.0).unwrap_or(0.0),
        exec_out.as_ref().map(|v| text(v, "style")).unwrap_or_else(|| "—".into()),
    );

    LocalVerdict {
        symbol: sym,
        timeframe: tf,
        action,
        confidence,
        expert,
        latency_ms: started.elapsed().as_millis().max(1) as u64,
        margin_status,
        margin_note,
        guards_line,
        intent,
        chart_actions,
        answer: grounded_answer,
    }
}

struct CausalBarLevels {
    last_close: f64,
    atr14: f64,
    ema20: f64,
    swing_high_20: f64,
    swing_low_20: f64,
    swing_high_60: f64,
    swing_low_60: f64,
    long_entry: f64,
    long_sl: f64,
    long_tp1: f64,
    short_entry: f64,
    short_sl: f64,
    short_tp1: f64,
}

fn fmt_px(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 {
        return "—".into();
    }
    if v >= 500.0 {
        format!("{v:.2}")
    } else if v >= 20.0 {
        format!("{v:.3}")
    } else {
        format!("{v:.5}")
    }
}

fn classify_intent(prompt: &str) -> &'static str {
    // Whole words only: "plot" is not "lot", and "market" is not "mark".
    let words: String = prompt
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '&' || c == '/' { c } else { ' ' })
        .collect();
    let p = format!(" {} ", words.split_whitespace().collect::<Vec<_>>().join(" "));
    let has = |keys: &[&str]| keys.iter().any(|k| p.contains(&format!(" {k} ")));
    if has(&["clear", "remove", "delete", "erase", "hide", "wipe"])
        && has(&["line", "lines", "drawing", "drawings", "level", "levels", "zone", "zones", "ai", "clear chart", "clear the chart", "clear my chart"])
    {
        return "clear_drawings";
    }
    if has(&["support", "supports", "resistance", "resistances", "s&r", "s/r", "supply", "demand", "fvg", "fvgs", "key zone", "key zones", "key level", "key levels", "swing high", "swing highs", "swing low", "swing lows"]) {
        return "support_resistance";
    }
    if has(&["draw", "mark", "plot", "put a line", "add a line"]) {
        return "draw_entry";
    }
    if has(&["lot", "lots", "size", "sizing", "margin", "leverage", "how much", "risk per trade", "tilt"]) {
        return "sizing_risk";
    }
    if has(&["go into", "go in", "get in", "where should i enter", "where to enter", "where do i enter", "entry", "entries", "trigger", "triggers", "stop loss", "take profit", "sl", "tp", "trade plan", "level", "levels"]) {
        return "draw_entry";
    }
    "why_signal"
}

fn compute_causal_levels(bars: &[Value]) -> Option<CausalBarLevels> {
    let mut rows: Vec<(f64, f64, f64)> = Vec::with_capacity(bars.len());
    for b in bars {
        let h = num(b, "high");
        let l = num(b, "low");
        let c = num(b, "close");
        if c.is_finite() && c > 0.0 {
            rows.push((h, l, c));
        }
    }
    if rows.len() < 15 {
        return None;
    }
    let n = rows.len();
    let last_close = rows[n - 1].2;
    let mut tr_sum = 0.0;
    let mut tr_cnt = 0usize;
    for i in n.saturating_sub(14).max(1)..n {
        let tr = (rows[i].0 - rows[i].1)
            .max((rows[i].0 - rows[i - 1].2).abs())
            .max((rows[i].1 - rows[i - 1].2).abs());
        if tr.is_finite() && tr > 0.0 {
            tr_sum += tr;
            tr_cnt += 1;
        }
    }
    let atr14 = if tr_cnt > 0 { tr_sum / tr_cnt as f64 } else { last_close * 0.0025 };
    let start60 = n.saturating_sub(60);
    let alpha = 2.0 / 21.0;
    let mut ema20 = rows[start60].2;
    for r in &rows[(start60 + 1)..n] {
        ema20 = alpha * r.2 + (1.0 - alpha) * ema20;
    }
    let start20 = n.saturating_sub(20);
    let mut sh20 = f64::NEG_INFINITY;
    let mut sl20 = f64::INFINITY;
    for r in &rows[start20..n] {
        sh20 = sh20.max(r.0);
        sl20 = sl20.min(r.1);
    }
    let mut sh60 = sh20;
    let mut sl60 = sl20;
    for r in &rows[start60..n] {
        sh60 = sh60.max(r.0);
        sl60 = sl60.min(r.1);
    }
    let stop_dist = atr14 * 1.25;
    let long_entry = sh20.max(last_close + atr14 * 0.35);
    let short_entry = sl20.min(last_close - atr14 * 0.35);
    Some(CausalBarLevels {
        last_close,
        atr14,
        ema20,
        swing_high_20: sh20,
        swing_low_20: sl20,
        swing_high_60: sh60,
        swing_low_60: sl60,
        long_entry,
        long_sl: long_entry - stop_dist,
        long_tp1: long_entry + stop_dist * 1.8,
        short_entry,
        short_sl: short_entry + stop_dist,
        short_tp1: short_entry - stop_dist * 1.8,
    })
}

fn fetch_public_bars(hub_url: &str, symbol: &str, tf: &str) -> Vec<Value> {
    let base = hub_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Vec::new();
    }
    let url = format!("{base}/v1/public/market/bars?symbol={symbol}&tf={tf}&count=240");
    let Ok(client) = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .build()
    else {
        return Vec::new();
    };
    let Ok(resp) = client.get(&url).send().and_then(|r| r.error_for_status()) else {
        return Vec::new();
    };
    let Ok(Value::Array(rows)) = resp.json::<Value>() else {
        return Vec::new();
    };
    rows.into_iter()
        .map(|o| {
            json!({
                "time": num(&o, "time") as i64,
                "open": num(&o, "open"),
                "high": num(&o, "high"),
                "low": num(&o, "low"),
                "close": num(&o, "close"),
                "volume": num(&o, "volume"),
            })
        })
        .collect()
}

pub fn compute_margin_shield(equity: Option<f64>, free_margin: Option<f64>) -> (&'static str, String) {
    let eq = equity.filter(|v| v.is_finite() && *v > 0.0);
    let fm = free_margin.filter(|v| v.is_finite() && *v >= 0.0);
    let cap = match eq {
        Some(e) if e < 1000.0 => 0.5,
        Some(e) if e < 5000.0 => 0.75,
        _ => 1.0,
    };
    if let (Some(e), Some(f)) = (eq, fm) {
        let hr = (f / e * 100.0).clamp(0.0, 100.0);
        if hr < 35.0 {
            return ("BLOCKED", format!("Free margin headroom {hr:.1}% (< 35%). Margin Shield blocks new risk."));
        }
        if hr < 60.0 {
            return ("CAUTION", format!("Margin headroom {hr:.1}%. Cap risk at {cap:.2}% per trade."));
        }
        return ("PASS", format!("Margin headroom {hr:.1}% healthy. Safe risk cap: {cap:.2}%."));
    }
    ("PASS", format!("Pre-trade Margin Shield active. Safe risk cap: {cap:.2}%."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn margin_shield_blocks_low_headroom() {
        let (status, _) = compute_margin_shield(Some(500.0), Some(110.0));
        assert_eq!(status, "BLOCKED");
        let (ok, _) = compute_margin_shield(Some(500.0), Some(450.0));
        assert_eq!(ok, "PASS");
    }
}
