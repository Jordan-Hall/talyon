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
    manifest: Value,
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
        let mut loaded = 0;

        let router_url = manifest
            .get("router")
            .and_then(Value::as_str)
            .unwrap_or("nexus_router.json");
        if let Some(raw) = read_or_fetch(&dir, site_url, router_url, "nexus_router.json") {
            loaded += usize::from(call_edge(json!({"op": "load_router", "router_json": raw})).is_some());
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
            loaded += usize::from(call_edge(json!({"op": "load_v9_model", "track": "intraday", "model_json": raw})).is_some());
        }

        let daily_url = manifest
            .pointer("/nexus_edge/daily/url")
            .or_else(|| manifest.pointer("/nexus_v92/daily"))
            .and_then(Value::as_str)
            .unwrap_or("nexus_v92_daily.json");
        if let Some(raw) = read_or_fetch(&dir, site_url, daily_url, "nexus_v92_daily.json") {
            loaded += usize::from(call_edge(json!({"op": "load_v9_model", "track": "daily", "model_json": raw})).is_some());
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
        // Started offline: the next question tries again.
        guard.booted = loaded == 3;
        guard.manifest = manifest;
    }

    if let Some(sym) = symbol {
        let norm = sym.trim().to_ascii_uppercase();
        if !norm.is_empty() && !guard.loaded_markets.contains(&norm) {
            let rel = format!("markets/{norm}.json");
            let done = match listed(&guard.manifest, &norm) {
                Some(false) => true,
                Some(true) => read_or_fetch(&dir, site_url, &rel, &rel)
                    .and_then(|raw| call_edge(json!({"op": "load_market_model", "symbol": norm, "model_json": raw})))
                    .is_some(),
                None => false,
            };
            if done {
                guard.loaded_markets.insert(norm);
            }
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
    pub intent: String,
    pub chart_actions: Vec<LocalChartAction>,
    pub answer: String,
}

impl LocalVerdict {
    /// Whether it is a view on taking a trade, so a heading about one belongs over it.
    pub fn about_a_trade(&self) -> bool {
        matches!(self.intent.as_str(), "why_signal" | "draw_entry")
    }
}

pub fn route_local(
    site_url: &str,
    hub_url: &str,
    symbol: &str,
    timeframe: &str,
    prompt: &str,
    equity: Option<f64>,
    free_margin: Option<f64>,
    account: Option<&super::engine_state::Snapshot>,
    quote_ms: Option<i64>,
    range: Option<&Value>,
) -> LocalVerdict {
    route_local_with_bars(site_url, hub_url, symbol, timeframe, prompt, equity, free_margin, None, account, quote_ms, range)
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
    account: Option<&super::engine_state::Snapshot>,
    // When this market's last price came, in milliseconds.
    quote_ms: Option<i64>,
    // Where price is likely to end up, as the account's own engine answered.
    range: Option<&Value>,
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
    let now_sec = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let closed = closed_bars(&bars, &tf, now_sec);

    let (margin_status, margin_note) = compute_margin_shield(equity, free_margin);

    let mut action = "WAIT".to_string();
    let mut confidence = 0.0;
    let mut tested_model = false;
    let mut expert = "trade_lm_edge".to_string();
    if closed.len() >= 60 {
        let v9 = call_edge(json!({
            "op": "decide_v9_bars",
            "symbol": sym,
            "track": track,
            "bars": closed,
        }));
        let routed = call_edge(json!({
            "op": "route_decide",
            "symbol": sym,
            "bars": closed,
            "context": { "equity": equity.unwrap_or(10_000.0), "lot_step": 0.01 },
        }));
        if let Some(ref r) = routed {
            tested_model = r.get("specialists").and_then(Value::as_array).is_some_and(|list| {
                list.iter().any(|s| {
                    s.get("available").and_then(Value::as_bool) == Some(true)
                        && text(s, "expert_name") != "abstain_cash"
                })
            });
            // The daily model speaks for a market whose own model is tested, on other candles.
            let proven_elsewhere = !tested_model
                && r.get("specialists").and_then(Value::as_array).is_some_and(|list| {
                    list.iter().any(|s| {
                        s.get("evidence_pass").and_then(Value::as_bool) == Some(true)
                            && text(s, "expert_name") != "abstain_cash"
                    })
                });
            if text(r, "primary_expert") == "abstain_cash"
                && num(r, "abstain_weight") >= 0.55
                && !(v9.is_some() && proven_elsewhere)
            {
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
    let held = old_prices(&bars, &tf, now_sec)
        .or_else(|| (margin_status == "BLOCKED").then(|| margin_note.clone()));
    let no_view = if closed.len() < 60 {
        Some(format!("I have only {} finished candles and need 60 to judge it.", closed.len()))
    } else if expert == "abstain_cash" {
        Some(if tested_model {
            "conditions are too poor for the tested models to call a direction.".to_string()
        } else {
            "no tested model covers this market or timeframe, so I can't call a direction.".to_string()
        })
    } else if confidence <= 0.0 {
        Some("the models could not run, so I can't call a direction.".to_string())
    } else {
        None
    };
    if held.is_some() || no_view.is_some() {
        action = "WAIT".into();
    }

    // What was asked, and the answer when there is no call: the same shared place for every app.
    let price_age = quote_ms.filter(|q| *q > 0).map(|q| (now_sec - q / 1_000).max(0));
    let reply = shared_answer(prompt, &sym, &tf, &bars, equity, held.as_deref(), account, (now_sec, price_age), range);
    let intent = reply.as_ref().map(|r| text(r, "intent")).unwrap_or_else(|| "unclear".into());
    let intent = intent.as_str();
    let causal = compute_causal_levels(&bars);
    let mut chart_actions: Vec<LocalChartAction> = Vec::new();
    let calls = action == "BUY" || action == "SELL";
    if intent == "clear_drawings" {
        chart_actions.push(LocalChartAction::ClearAiDrawings);
    } else if intent == "draw_entry" && calls {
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
            }
        }
    }

    let conf_pct = (confidence * 100.0).round() as i64;
    let grounded_answer = match (intent, causal.as_ref()) {
        ("draw_entry", Some(c)) if calls => {
            let stop = c.atr14 * 1.25 * if action == "BUY" { 1.0 } else { -1.0 };
            let at = c.last_close;
            format!(
                "Drawn {action} plan on {sym} {tf}: entry {}, stop {}, first target {} (1.8 times the risk), second {} (2.5 times). {conf_pct}% via {expert}.",
                fmt_px(at), fmt_px(at - stop), fmt_px(at + stop * 1.8), fmt_px(at + stop * 2.5)
            )
        }
        ("why_signal", Some(c)) if calls => {
            let side = if c.last_close >= c.ema20 { "above" } else { "below" };
            format!("{action} bias on {sym} {tf} at {conf_pct}% via {expert}. Price is {side} EMA20 ({}) with ATR14 {}.", fmt_px(c.ema20), fmt_px(c.atr14))
        }
        _ => {
            if let Some(lines) = reply.as_ref().and_then(|r| r["lines"].as_array()).filter(|l| !l.is_empty()) {
                chart_actions = vec![LocalChartAction::ClearAiDrawings];
                chart_actions.extend(lines.iter().map(|l| LocalChartAction::DrawHLine {
                    id: text(l, "id"),
                    price: num(l, "price"),
                    label: text(l, "label"),
                    colour: text(l, "color"),
                    dashed: l["dashed"].as_bool() == Some(true),
                }));
            }
            reply.as_ref().map(|r| text(r, "answer")).unwrap_or_else(|| "I couldn't work that out on this device. Try again in a moment.".into())
        }
    };

    let guards_line = "Macro, Tilt, Tail, Exec and the news calendar not checked".to_string();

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
        intent: intent.to_string(),
        chart_actions,
        answer: grounded_answer,
    }
}

struct CausalBarLevels {
    last_close: f64,
    atr14: f64,
    ema20: f64,
}

fn fmt_px(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 {
        return "—".into();
    }
    if v >= 500.0 {
        format!("{v:.2}")
    } else if v >= 20.0 {
        format!("{v:.3}")
    } else if v >= 0.01 {
        format!("{v:.5}")
    } else {
        // A coin at 0.00001234 keeps four figures, or its entry and stop read the same.
        let places = (3.0 - v.log10().floor()).clamp(5.0, 15.0) as usize;
        format!("{v:.places$}")
    }
}

/// The answer every app gives to a question, from the shared core. It never says buy or sell.
fn shared_answer(
    prompt: &str,
    symbol: &str,
    timeframe: &str,
    bars: &[Value],
    equity: Option<f64>,
    held: Option<&str>,
    account: Option<&super::engine_state::Snapshot>,
    // The time now and how long ago the last price came, in seconds.
    (now, price_age): (i64, Option<i64>),
    range: Option<&Value>,
) -> Option<Value> {
    let mut ask = json!({
        "op": "answer_question", "prompt": prompt, "symbol": symbol, "timeframe": timeframe,
        "bars": bars, "equity": equity, "held": held,
        "now": now, "price_age_secs": price_age, "utc_offset_mins": super::price_range::utc_offset_mins(),
    });
    if let Some(a) = account {
        add_account(&mut ask, a);
    }
    if let Some(r) = range.filter(|r| r["on"] == true) {
        ask["ranges"] = r["ranges"].clone();
        ask["missing"] = r["missing"].clone();
    }
    call_edge(ask)
}

/// Whether the range may be shown at all.
pub fn range_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| call_edge(json!({ "op": "price_range_on" })) == Some(json!(true)))
}

/// When this market's newest known price came: the broker's, or the public feed's.
pub fn newest_quote_ms(
    symbol: &str,
    account: Option<&super::engine_state::Snapshot>,
    public: Option<super::markets::Quote>,
) -> Option<i64> {
    let broker = account.and_then(|a| a.quote(symbol));
    broker.into_iter().chain(public).map(|q| q.updated_ms).filter(|t| *t > 0).max()
}

/// What the account tells Ask AI: the open trades and the owner's own daily limit. It stays
/// on this PC.
fn add_account(ask: &mut Value, a: &super::engine_state::Snapshot) {
    ask["trades"] = a
        .positions
        .iter()
        .map(|t| {
            json!({ "symbol": t.symbol, "side": if t.buy() { "buy" } else { "sell" }, "price_open": t.entry,
                "sl": t.sl, "tp": t.tp, "profit": t.net })
        })
        .collect();
    ask["currency"] = json!(a.currency);
    if let Some(day) = &a.today {
        let down = (day.for_percent() - a.equity) / day.for_percent().max(1e-9) * 100.0;
        ask["limits"] = json!({ "losses_in_a_row": day.loss_streak.max(0), "max_daily_loss_pct": day.loss_limit_pct,
            "daily_loss_pct": if day.start_equity > 0.0 { down.max(0.0) } else { 0.0 } });
    }
}

fn tf_secs(tf: &str) -> i64 {
    match tf {
        "M1" => 60,
        "M5" => 300,
        "M30" => 1_800,
        "H1" => 3_600,
        "H4" => 14_400,
        "D1" => 86_400,
        "W1" => 604_800,
        "MN1" => 31 * 86_400,
        _ => 900,
    }
}

/// The finished candles. The chart ends with the one still being drawn; the models learned
/// from finished ones.
fn closed_bars<'a>(bars: &'a [Value], tf: &str, now_sec: i64) -> &'a [Value] {
    match bars.last() {
        Some(b) if num(b, "time") as i64 + tf_secs(tf) > now_sec => &bars[..bars.len() - 1],
        _ => bars,
    }
}

/// Why no trade can be called on these candles now, if it cannot (the hub's `no_price_now`).
fn old_prices(bars: &[Value], tf: &str, now_sec: i64) -> Option<String> {
    let secs = tf_secs(tf);
    let age = now_sec - num(bars.last()?, "time") as i64;
    (age > secs + (2 * secs).clamp(1_800, 21_600))
        .then(|| "The newest candle is old, so the market is closed or its prices have stopped.".into())
}

/// Whether the site has a tested model for this market. An unread manifest says nothing.
fn listed(manifest: &Value, norm: &str) -> Option<bool> {
    let list = manifest.get("verified_markets")?.as_array()?;
    Some(list.iter().any(|m| m.as_str() == Some(norm)))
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
    Some(CausalBarLevels {
        last_close,
        atr14,
        ema20,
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

/// The same as `size_guard::CAUTION` in the shared core.
const CAUTION: f64 = 0.922 * 0.958;

/// The most to risk on one trade that is suggested, in percent: the same in every app.
fn suggested_risk(equity: Option<f64>) -> f64 {
    let base = match equity {
        Some(e) if e < 1_000.0 => 0.5,
        Some(e) if e < 5_000.0 => 0.75,
        _ => 1.0,
    };
    (base * CAUTION * 100.0).round() / 100.0
}

pub fn compute_margin_shield(equity: Option<f64>, free_margin: Option<f64>) -> (&'static str, String) {
    let eq = equity.filter(|v| v.is_finite() && *v > 0.0);
    let fm = free_margin.filter(|v| v.is_finite() && *v >= 0.0);
    let cap = suggested_risk(eq);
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

    fn candles(n: i64, last_open: i64) -> Vec<Value> {
        (0..n)
            .map(|i| json!({"time": last_open - (n - 1 - i) * 900, "open": 1.0, "high": 1.1, "low": 0.9, "close": 1.0, "volume": 5.0}))
            .collect()
    }

    #[test]
    fn only_finished_and_recent_candles_make_a_call() {
        let b = candles(70, 900_000);
        assert_eq!(closed_bars(&b, "M15", 900_020).len(), 69);
        assert_eq!(closed_bars(&b, "M15", 900_900).len(), 70);
        assert_eq!(old_prices(&b, "M15", 900_600), None);
        assert!(old_prices(&b, "M15", 986_400).is_some());
    }

    #[test]
    fn v92_intraday_runs_on_device_through_the_shared_core() {
        let bars = candles(70, 900_000);
        let said = shared_answer("Mark support and resistance", "XAUUSD", "M15", &bars, None, None, None, (0, None), None).unwrap();
        assert_eq!((text(&said, "intent").as_str(), said["lines"].as_array().unwrap().len()), ("support_resistance", 3));
        for nothing in ["", "hello", "tell me a joke"] {
            let r = shared_answer(nothing, "XAUUSD", "M15", &bars, None, None, None, (0, None), None).unwrap();
            assert_eq!(text(&r, "intent"), "unclear", "{nothing}");
            assert!(!text(&r, "answer").contains("XAUUSD"));
        }
        let raw = std::fs::read_to_string("../../web/public/models/nexus_v92_intraday.json").unwrap();
        assert!(call_edge(json!({"op": "load_v9_model", "track": "intraday", "model_json": raw})).is_some());
        let ask = json!({"op": "decide_v9_bars", "symbol": "BTCUSD", "track": "intraday", "bars": candles(70, 900_000)});
        let dec = call_edge(ask).expect("v9.2 intraday decision should succeed");
        let act = text(&dec, "action");
        assert!(matches!(act.as_str(), "BUY" | "SELL" | "WAIT"), "{dec}");
        assert_eq!(dec["probs"].as_array().unwrap().len(), 3, "{dec}");
    }

    /// The list every app is held to (crates/talyon-core/src/ask_questions.json).
    #[test]
    fn the_shared_list_of_questions_is_understood_here() {
        let all: Vec<Value> = serde_json::from_str(include_str!("../../../../crates/talyon-core/src/ask_questions.json")).unwrap();
        let bars = candles(70, 900_000);
        for l in &all {
            let now = 900_900 + l["hours_old"].as_i64().unwrap_or(0) * 3_600;
            let r = shared_answer(l["ask"].as_str().unwrap(), "XAUUSD", "M15", &bars, Some(500.0), None, None, (now, None), None).unwrap();
            assert_eq!(text(&r, "intent"), l["intent"].as_str().unwrap(), "{l}");
            // This app does not know their share, so it does not work out a size.
            let says = if l["intent"] == "sizing_risk" { "I don't know how much you risk" } else { l["says"].as_str().unwrap() };
            assert!(text(&r, "answer").contains(says), "{l}: {r}");
        }
    }

    #[test]
    fn my_trade_is_answered_from_the_account() {
        use super::super::engine_state::{Snapshot, Today, Trade};
        let a = Snapshot {
            currency: "GBP".into(),
            equity: 980.0,
            positions: vec![Trade { symbol: "XAUUSD.r".into(), direction: "sell".into(), entry: 1.05, sl: 1.15, tp: 0.8, net: 12.5, ..Trade::default() }],
            today: Some(Today { start_equity: 1_000.0, loss_limit_pct: 2.0, loss_streak: 3, ..Today::default() }),
            ..Snapshot::default()
        };
        let say = |q: &str| text(&shared_answer(q, "XAUUSD", "M15", &candles(70, 900_000), None, None, Some(&a), (900_900, Some(5)), None).unwrap(), "answer");
        assert!(say("Should I close my trade?").starts_with("Your sell on XAUUSD from 1.05000 is at 12.50 GBP. That is up 0.5 times"), "{}", say("Should I close my trade?"));
        let feed = super::super::markets::Quote { updated_ms: 9_000, ..super::super::markets::Quote::new("XAUUSD", 1.0, 1.1) };
        assert_eq!(newest_quote_ms("XAUUSD", Some(&a), Some(feed)), Some(9_000));
        assert_eq!(newest_quote_ms("XAUUSD", None, None), None);
        // The range the engine worked out is used, and only while it is on.
        let r = json!({"on": true, "ranges": [{"symbol": "XAUUSD", "timeframe": "H1", "hours": 24, "price": 1.0, "at": 0, "half_50": 0.05, "half_80": 0.1, "half_95": 0.2, "crosses_close": false}], "missing": []});
        let far = |on: bool| {
            let mut r = r.clone();
            r["on"] = json!(on);
            text(&shared_answer("How far could gold move today?", "XAUUSD", "M15", &candles(70, 900_000), None, None, None, (900_900, None), Some(&r)).unwrap(), "answer")
        };
        assert!(far(true).contains("likely to end within 0.05000 of 1.00000"), "{}", far(true));
        assert!(far(false).starts_with("There is no range"));
        // The candle is still open, but no price has come for two hours.
        let quiet = shared_answer("What's the price?", "XAUUSD", "H4", &candles(70, 900_000), None, None, None, (907_300, Some(7_200)), None).unwrap();
        assert!(text(&quiet, "answer").contains("about 2 hours ago"), "{quiet}");
        assert!(say("I lost three in a row").contains("lost 2.0% today and your limit is 2.0%"));
    }

    #[test]
    fn a_model_that_could_not_be_read_is_tried_again() {
        assert_eq!(listed(&Value::Null, "BTCUSD"), None);
        let m = json!({"verified_markets": ["BTCUSD"]});
        assert_eq!((listed(&m, "BTCUSD"), listed(&m, "XAUUSD")), (Some(true), Some(false)));
    }

    #[test]
    fn small_prices_and_where_to_buy_are_read_like_the_other_apps() {
        assert_eq!(fmt_px(0.00001234), "0.00001234");
    }

    #[test]
    fn margin_shield_blocks_low_headroom() {
        assert_eq!([Some(999.0), Some(1_000.0), Some(5_000.0), None].map(suggested_risk), [0.44, 0.66, 0.88, 0.88]);
        let (status, _) = compute_margin_shield(Some(500.0), Some(110.0));
        assert_eq!(status, "BLOCKED");
        let (ok, _) = compute_margin_shield(Some(500.0), Some(450.0));
        assert_eq!(ok, "PASS");
    }
}
