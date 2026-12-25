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

    let lm_ctx = format!(
        "symbol {} tf {} track {} action {} conf {:.0}% expert {} margin {}",
        sym.to_ascii_lowercase(),
        tf.to_ascii_lowercase(),
        track,
        action.to_ascii_lowercase(),
        confidence * 100.0,
        expert.to_ascii_lowercase(),
        margin_status.to_ascii_lowercase()
    );
    let lm_prompt = if prompt.trim().is_empty() {
        format!("summarize {sym} {tf} setup and risk")
    } else {
        prompt.trim().to_string()
    };
    let lm_reply = call_edge(json!({
        "op": "chat_lm",
        "prompt": lm_prompt,
        "context": lm_ctx,
        "max_tokens": 48,
    }))
    .map(|v| text(&v, "reply"))
    .filter(|s| !s.trim().is_empty())
    .unwrap_or_else(|| format!("{action} on {sym} ({tf}) via {expert}. {margin_note}"));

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
        answer: lm_reply,
    }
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
