//! Natural-language Pine Script v5 generator for strategies and charting indicators.
//!
//! Turns a plain-English trading or charting description into clean, non-repainting,
//! compile-verified Pine Script v5 with `input.int`/`input.float` parameters so the
//! Studio's real-tick backtester, chart overlay, and CSCV parameter sweep work
//! immediately. Every generated script is validated by `crate::check()` before returning.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedPine {
    pub title: String,
    /// `"strategy"` or `"indicator"`
    pub kind: String,
    pub source: String,
    /// Plain-English summary of every block the generator included.
    pub summary: Vec<String>,
    /// Notes on defaults or non-repainting safety.
    pub notes: Vec<String>,
}

fn lower_tokens(prompt: &str) -> Vec<String> {
    prompt
        .to_lowercase()
        .replace(['\u{2019}', '\''], "")
        .split(|c: char| !c.is_alphanumeric() && c != '.')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn has_any(lower: &str, words: &[&str]) -> bool {
    words.iter().any(|w| lower.contains(w))
}

fn has_tok(toks: &[String], words: &[&str]) -> bool {
    toks.iter().any(|t| words.contains(&t.as_str()))
}

/// Extract integer lengths associated with an indicator keyword (e.g. `"ema 9 21 50"`, `"9/21 ema"`, `"20 bar"`).
fn extract_int_list_near(toks: &[String], anchor_words: &[&str], min: i32, max: i32) -> Vec<i32> {
    let mut out = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        // Handle fused forms like "ema20", "sma200", "rsi14"
        for a in anchor_words {
            if let Some(rest) = t.strip_prefix(a) {
                if let Ok(v) = rest.parse::<i32>() {
                    if (min..=max).contains(&v) && !out.contains(&v) {
                        out.push(v);
                    }
                }
            }
            if let Some(rest) = t.strip_suffix(a) {
                if let Ok(v) = rest.parse::<i32>() {
                    if (min..=max).contains(&v) && !out.contains(&v) {
                        out.push(v);
                    }
                }
            }
        }
        if anchor_words.contains(&t.as_str()) {
            // Look backwards up to 3 tokens (skipping "and" / "period")
            let mut back = Vec::new();
            let mut j = i;
            let mut skips = 0;
            while j > 0 && skips < 4 {
                j -= 1;
                skips += 1;
                let w = toks[j].as_str();
                if let Ok(v) = w.parse::<i32>() {
                    if (min..=max).contains(&v) {
                        back.push(v);
                    }
                } else if !matches!(
                    w,
                    "and" | "or" | "period" | "bar" | "bars" | "candle" | "candles"
                ) {
                    break;
                }
            }
            back.reverse();
            for v in back {
                if !out.contains(&v) {
                    out.push(v);
                }
            }
            // Look forwards up to 5 tokens for sequences like "ema 9, 21, 50 and 200"
            let mut k = i + 1;
            let mut steps = 0;
            while k < toks.len() && steps < 6 {
                steps += 1;
                let w = toks[k].as_str();
                if let Ok(v) = w.parse::<i32>() {
                    if (min..=max).contains(&v) && !out.contains(&v) {
                        out.push(v);
                    }
                } else if !matches!(w, "and" | "or" | "period" | "len" | "length") {
                    break;
                }
                k += 1;
            }
        }
    }
    out
}

fn extract_float_near(toks: &[String], anchor_words: &[&str], min: f64, max: f64) -> Option<f64> {
    for (i, t) in toks.iter().enumerate() {
        for a in anchor_words {
            if let Some(rest) = t.strip_suffix(a) {
                if let Ok(v) = rest.parse::<f64>() {
                    if v >= min && v <= max {
                        return Some(v);
                    }
                }
            }
        }
        if anchor_words.contains(&t.as_str()) {
            if i > 0 {
                if let Ok(v) = toks[i - 1].trim_end_matches('x').parse::<f64>() {
                    if v >= min && v <= max {
                        return Some(v);
                    }
                }
            }
            if i + 1 < toks.len() {
                if let Ok(v) = toks[i + 1].trim_end_matches('x').parse::<f64>() {
                    if v >= min && v <= max {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

fn extract_rr(prompt: &str, toks: &[String]) -> Option<f64> {
    // Look for "1:3", "1:2.5"
    for part in prompt.split_whitespace() {
        let p = part.trim_matches(|c: char| !c.is_alphanumeric() && c != ':' && c != '.');
        if let Some((a, b)) = p.split_once(':') {
            if a == "1" {
                if let Ok(v) = b.parse::<f64>() {
                    if (0.5..=15.0).contains(&v) {
                        return Some(v);
                    }
                }
            }
        }
    }
    // Look for "2.5r", "3r"
    for t in toks {
        if let Some(num) = t.strip_suffix('r') {
            if let Ok(v) = num.parse::<f64>() {
                if (0.5..=15.0).contains(&v) {
                    return Some(v);
                }
            }
        }
    }
    extract_float_near(toks, &["rr", "target", "tp", "reward"], 0.5, 15.0)
}

fn extract_htf(lower: &str, toks: &[String]) -> Option<&'static str> {
    if has_tok(toks, &["d1", "daily"])
        && has_any(lower, &["htf", "higher", "trend", "bias", "filter"])
    {
        return Some("D");
    }
    if has_tok(toks, &["h4", "4h"]) && has_any(lower, &["htf", "higher", "trend", "bias", "filter"])
    {
        return Some("240");
    }
    if has_tok(toks, &["h1", "1h", "hourly"])
        && has_any(lower, &["htf", "higher", "trend", "bias", "filter"])
    {
        return Some("60");
    }
    if has_any(
        lower,
        &["higher timeframe", "htf", "multi timeframe", "mtf"],
    ) {
        return Some("60");
    }
    None
}

fn detect_session(lower: &str) -> Option<(&'static str, i32, i32)> {
    if lower.contains("london") && (lower.contains("new york") || lower.contains("ny")) {
        Some(("London + NY", 7, 21))
    } else if lower.contains("london") {
        Some(("London", 7, 16))
    } else if lower.contains("new york")
        || lower.contains(" ny ")
        || lower.ends_with(" ny")
        || lower.starts_with("ny ")
    {
        Some(("New York", 13, 21))
    } else if lower.contains("asia") || lower.contains("tokyo") {
        Some(("Asia", 0, 8))
    } else {
        None
    }
}

fn is_indicator_request(lower: &str, toks: &[String]) -> bool {
    let wants_indicator = has_tok(
        toks,
        &[
            "indicator",
            "plot",
            "overlay",
            "chart",
            "ribbon",
            "oscillator",
            "draw",
            "display",
        ],
    ) || has_any(
        lower,
        &[
            "charting",
            "chart indicator",
            "show on chart",
            "plot on chart",
        ],
    );
    let wants_strategy = has_tok(
        toks,
        &[
            "strategy",
            "backtest",
            "buy",
            "sell",
            "long",
            "short",
            "entry",
            "entries",
            "stop",
            "target",
            "tp",
            "sl",
            "trade",
            "trades",
            "trading",
            "breakout",
            "sweep",
            "reversion",
            "pullback",
            "cross",
            "crossover",
            "orb",
            "bos",
            "choch",
        ],
    ) || has_any(lower, &["opening range", "risk reward", "trailing"]);
    wants_indicator && !wants_strategy
}

fn build_indicator(prompt: &str, lower: &str, toks: &[String]) -> GeneratedPine {
    let want_ema =
        has_tok(toks, &["ema", "emas", "ribbon", "ma"]) || has_any(lower, &["moving average"]);
    let want_sma = has_tok(toks, &["sma", "smas"]);
    let want_vwap = has_tok(toks, &["vwap"]);
    let want_vwap_bands =
        want_vwap && has_tok(toks, &["band", "bands", "sigma", "stdev", "deviation"]);
    let want_bb = has_tok(toks, &["bollinger", "bb", "squeeze"]);
    let want_squeeze = has_tok(toks, &["squeeze", "keltner", "kc"]);
    let want_supertrend = has_tok(toks, &["supertrend"]) || has_any(lower, &["super trend"]);
    let want_levels = has_tok(
        toks,
        &[
            "level",
            "levels",
            "high",
            "low",
            "highs",
            "lows",
            "swing",
            "swings",
            "liquidity",
            "bos",
            "structure",
            "support",
            "resistance",
            "channel",
            "donchian",
        ],
    );
    let want_rsi = has_tok(toks, &["rsi"]);
    let want_macd = has_tok(toks, &["macd"]);

    let has_overlay_item = want_ema
        || want_sma
        || want_vwap
        || want_bb
        || want_squeeze
        || want_supertrend
        || want_levels;

    // Pure oscillator pane (RSI or MACD alone)
    if !has_overlay_item && (want_rsi || want_macd) {
        if want_macd && !want_rsi {
            let src = r#"//@version=5
indicator("MACD Momentum", overlay=false)

fastLen = input.int(12, "Fast length", minval=2, maxval=100)
slowLen = input.int(26, "Slow length", minval=5, maxval=200)
sigLen  = input.int(9, "Signal length", minval=2, maxval=50)

[macdLine, signalLine, histLine] = ta.macd(close, fastLen, slowLen, sigLen)

plot(macdLine, "MACD", color=color.blue, linewidth=2)
plot(signalLine, "Signal", color=color.orange, linewidth=2)
plot(histLine, "Histogram", color=color.teal)
hline(0, "Zero", color=color.gray)
"#;
            return GeneratedPine {
                title: "MACD Momentum".into(),
                kind: "indicator".into(),
                source: src.into(),
                summary: vec![
                    "Plots MACD (12, 26, 9) line, signal line, histogram and zero line".into(),
                    "Separate oscillator pane (overlay=false)".into(),
                ],
                notes: vec![
                    "Non-repainting Pine v5 indicator; tune lengths in the Tune tab.".into(),
                ],
            };
        }
        let rsi_len = extract_int_list_near(toks, &["rsi"], 2, 100)
            .first()
            .copied()
            .unwrap_or(14);
        let src = format!(
            r#"//@version=5
indicator("RSI ({rsi_len}) Zones", overlay=false)

rsiLen = input.int({rsi_len}, "RSI length", minval=2, maxval=100)
obLvl  = input.int(70, "Overbought", minval=55, maxval=95)
osLvl  = input.int(30, "Oversold", minval=5, maxval=45)

r = ta.rsi(close, rsiLen)

plot(r, "RSI", color=color.purple, linewidth=2)
hline(70, "Overbought", color=color.red)
hline(50, "Midline", color=color.gray)
hline(30, "Oversold", color=color.green)
bgcolor(r >= obLvl ? color.new(color.red, 86) : r <= osLvl ? color.new(color.green, 86) : na)
"#
        );
        return GeneratedPine {
            title: format!("RSI ({rsi_len}) Zones"),
            kind: "indicator".into(),
            source: src,
            summary: vec![
                format!("Plots RSI({rsi_len}) with 70 / 50 / 30 levels"),
                "Shades overbought and oversold zones".into(),
            ],
            notes: vec!["Non-repainting Pine v5 oscillator.".into()],
        };
    }

    // Composable on-chart overlay indicator
    let mut parts: Vec<String> = Vec::new();
    let mut inputs = String::new();
    let mut calc = String::new();
    let mut plots = String::new();
    let mut summary = Vec::new();

    let default_combo = !has_overlay_item;

    if want_ema || want_sma || default_combo {
        let is_sma = want_sma && !want_ema;
        let fn_name = if is_sma { "ta.sma" } else { "ta.ema" };
        let label = if is_sma { "SMA" } else { "EMA" };
        let mut lens = extract_int_list_near(toks, &["ema", "emas", "sma", "smas", "ma"], 2, 500);
        if lens.is_empty() {
            lens = if has_tok(toks, &["ribbon"]) {
                vec![9, 21, 50, 200]
            } else {
                vec![20, 50, 200]
            };
        }
        lens.truncate(4);
        let colors = ["color.aqua", "color.blue", "color.orange", "color.yellow"];
        for (idx, len) in lens.iter().enumerate() {
            let n = idx + 1;
            inputs.push_str(&format!(
                "maLen{n} = input.int({len}, \"{label} {n}\", minval=2, maxval=500)\n"
            ));
            calc.push_str(&format!("ma{n} = {fn_name}(close, maLen{n})\n"));
            let w = if idx == lens.len() - 1 { 2 } else { 1 };
            plots.push_str(&format!(
                "plot(ma{n}, \"{label} {len}\", color={}, linewidth={w})\n",
                colors[idx % colors.len()]
            ));
        }
        let joined = lens
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join(" / ");
        parts.push(format!("{label} {joined}"));
        summary.push(format!("Plots {label} ribbon ({joined})"));
    }

    if want_vwap || default_combo {
        calc.push_str("vw = ta.vwap(hlc3)\n");
        plots.push_str("plot(vw, \"VWAP\", color=color.yellow, linewidth=2)\n");
        if want_vwap_bands {
            inputs
                .push_str("vwDevLen = input.int(20, \"VWAP band window\", minval=5, maxval=100)\n");
            inputs.push_str(
                "vwMult   = input.float(2.0, \"VWAP band sigma\", minval=1.0, maxval=4.0)\n",
            );
            calc.push_str("vwSd = ta.stdev(close, vwDevLen)\nvwUp = vw + vwSd * vwMult\nvwLo = vw - vwSd * vwMult\n");
            plots.push_str("plot(vwUp, \"VWAP +2s\", color=color.red)\nplot(vwLo, \"VWAP -2s\", color=color.green)\n");
            parts.push("VWAP Bands".into());
            summary.push("Plots intraday VWAP with ±2σ deviation bands".into());
        } else {
            parts.push("VWAP".into());
            summary.push("Plots intraday VWAP".into());
        }
    }

    if want_bb || want_squeeze {
        inputs.push_str("bbLen  = input.int(20, \"Bollinger length\", minval=5, maxval=200)\n");
        inputs.push_str("bbMult = input.float(2.0, \"Bollinger mult\", minval=0.5, maxval=5.0)\n");
        calc.push_str("[bbMid, bbUp, bbLo] = ta.bb(close, bbLen, bbMult)\n");
        plots.push_str("plot(bbUp, \"BB Upper\", color=color.blue)\nplot(bbLo, \"BB Lower\", color=color.blue)\n");
        if want_squeeze {
            inputs
                .push_str("kcMult = input.float(1.5, \"Keltner mult\", minval=0.5, maxval=4.0)\n");
            calc.push_str("[kcMid, kcUp, kcLo] = ta.kc(close, bbLen, kcMult)\ninSqueeze = bbUp < kcUp and bbLo > kcLo\n");
            plots.push_str("bgcolor(inSqueeze ? color.new(color.yellow, 84) : na)\n");
            parts.push("BB/KC Squeeze".into());
            summary.push("Highlights Bollinger-inside-Keltner volatility squeezes".into());
        } else {
            parts.push("Bollinger".into());
            summary.push("Plots Bollinger Bands (20, 2.0)".into());
        }
    }

    if want_supertrend {
        let atr_len = extract_int_list_near(toks, &["atr"], 2, 100)
            .first()
            .copied()
            .unwrap_or(10);
        let factor =
            extract_float_near(toks, &["factor", "mult", "multiplier"], 0.5, 10.0).unwrap_or(3.0);
        inputs.push_str(&format!(
            "stAtrLen = input.int({atr_len}, \"SuperTrend ATR\", minval=2, maxval=100)\n"
        ));
        inputs.push_str(&format!(
            "stFactor = input.float({factor:.1}, \"SuperTrend Factor\", minval=0.5, maxval=10.0)\n"
        ));
        calc.push_str("[stVal, stDir] = ta.supertrend(stFactor, stAtrLen)\n");
        plots.push_str("plot(stDir < 0 ? stVal : na, \"SuperTrend Up\", color=color.green, linewidth=2)\nplot(stDir > 0 ? stVal : na, \"SuperTrend Down\", color=color.red, linewidth=2)\n");
        parts.push("SuperTrend".into());
        summary.push(format!(
            "Plots SuperTrend (factor {factor:.1}, ATR {atr_len})"
        ));
    }

    if want_levels {
        let look = extract_int_list_near(
            toks,
            &[
                "bar", "bars", "swing", "swings", "lookback", "channel", "level", "levels",
            ],
            5,
            200,
        )
        .first()
        .copied()
        .unwrap_or(20);
        inputs.push_str(&format!(
            "lvlLen = input.int({look}, \"Structure high/low bars\", minval=5, maxval=200)\n"
        ));
        calc.push_str("lvlHi = ta.highest(high, lvlLen)[1]\nlvlLo = ta.lowest(low, lvlLen)[1]\nlvlMid = (lvlHi + lvlLo) * 0.5\n");
        plots.push_str("plot(lvlHi, \"Range High\", color=color.red)\nplot(lvlMid, \"Midpoint\", color=color.gray)\nplot(lvlLo, \"Range Low\", color=color.green)\n");
        parts.push(format!("{look}-bar Levels"));
        summary.push(format!(
            "Plots rolling {look}-bar liquidity highs, lows, and midpoint"
        ));
    }

    let title = if parts.is_empty() {
        "Chart Overlay".to_string()
    } else {
        parts.join(" + ")
    };

    let source =
        format!("//@version=5\nindicator(\"{title}\", overlay=true)\n\n{inputs}\n{calc}\n{plots}");

    let mut notes = vec![
        "Non-repainting Pine v5 chart overlay. Tap Test to render it directly on your chart."
            .into(),
    ];
    if default_combo && !prompt.trim().is_empty() {
        notes.push("Tip: name specific overlays like \"EMA 9 21 50\", \"VWAP bands\", \"SuperTrend\", \"BB squeeze\", or \"20 bar levels\".".into());
    }

    GeneratedPine {
        title,
        kind: "indicator".into(),
        source,
        summary,
        notes,
    }
}

fn build_strategy(prompt: &str, lower: &str, toks: &[String]) -> GeneratedPine {
    let want_strong_close = has_any(
        lower,
        &[
            "strong close",
            "displacement",
            "confirm",
            "confirmed",
            "confirmation",
            "strong candle",
            "conviction",
        ],
    );
    let want_vwap_filter = has_tok(toks, &["vwap"])
        && !has_any(
            lower,
            &["vwap reversion", "vwap mean", "vwap band", "fade vwap"],
        );
    let want_trailing = has_any(lower, &["trail", "trailing", "let it run", "runner"]);
    let htf = extract_htf(lower, toks);
    let session = detect_session(lower);
    let sl_atr = extract_float_near(toks, &["atr", "stop", "sl"], 0.4, 8.0).unwrap_or(1.5);
    let rr = extract_rr(prompt, toks).unwrap_or(2.5);

    let mut summary = Vec::new();
    let mut notes = vec!["All inputs are exposed as input.int / input.float so you can tune and run CSCV overfit checks.".into()];

    // Detect archetype
    let is_sweep = has_any(
        lower,
        &[
            "sweep",
            "stop hunt",
            "liquidity",
            "failed break",
            "fakeout",
            "reclaim",
        ],
    );
    let is_orb = has_any(
        lower,
        &[
            "opening range",
            "orb",
            "london breakout",
            "ny breakout",
            "session breakout",
        ],
    );
    let is_squeeze = has_any(lower, &["squeeze", "keltner", "bollinger breakout"]);
    let is_supertrend = has_tok(toks, &["supertrend"]) || has_any(lower, &["super trend"]);
    let is_vwap_rev = has_tok(toks, &["vwap"])
        && has_any(
            lower,
            &[
                "reversion",
                "mean",
                "fade",
                "band",
                "bands",
                "sigma",
                "bounce",
            ],
        );
    let is_rsi = has_tok(toks, &["rsi"])
        && !has_any(
            lower,
            &["ema cross", "sma cross", "crossover", "breakout", "sweep"],
        );
    let is_ma_cross = has_any(lower, &["cross", "crossover", "crossunder"])
        && has_tok(toks, &["ema", "sma", "ma", "average", "moving"]);
    let is_pullback = has_any(lower, &["pullback", "dip", "retest", "trend continuation"]);
    let is_bos_breakout = has_any(
        lower,
        &[
            "bos",
            "choch",
            "structure",
            "breakout",
            "donchian",
            "channel",
        ],
    );

    // Shared confirmation / session / HTF helpers injected cleanly into every strategy
    let mut extra_inputs = String::new();
    let mut extra_calc = String::new();
    let mut extra_plots = String::new();
    let mut long_gates = Vec::new();
    let mut short_gates = Vec::new();

    if let Some(htf_tf) = htf {
        extra_inputs.push_str(&format!(
            "htfTf    = input.timeframe(\"{htf_tf}\", \"Higher timeframe\")\n"
        ));
        extra_inputs
            .push_str("htfLen   = input.int(50, \"HTF trend EMA\", minval=10, maxval=300)\n");
        extra_calc.push_str(
            "htfEma   = request.security(syminfo.tickerid, htfTf, ta.ema(close, htfLen))\n",
        );
        extra_plots.push_str("plot(htfEma, \"HTF Trend EMA\", color=color.yellow, linewidth=2)\n");
        long_gates.push("close > htfEma".to_string());
        short_gates.push("close < htfEma".to_string());
        summary.push(format!("Higher-timeframe bias filter ({htf_tf} EMA 50)"));
    } else if has_any(lower, &["200 ema", "ema 200", "200ema", "trend filter"]) && !is_rsi {
        extra_inputs
            .push_str("trendLen = input.int(200, \"Trend filter EMA\", minval=20, maxval=400)\n");
        extra_calc.push_str("trendEma = ta.ema(close, trendLen)\n");
        extra_plots.push_str("plot(trendEma, \"EMA 200\", color=color.yellow, linewidth=2)\n");
        long_gates.push("close > trendEma".to_string());
        short_gates.push("close < trendEma".to_string());
        summary.push("Trend filter: 200 EMA alignment".into());
    }

    if want_vwap_filter && !is_orb {
        extra_calc.push_str("vwFilter = ta.vwap(hlc3)\n");
        extra_plots.push_str("plot(vwFilter, \"VWAP\", color=color.yellow)\n");
        long_gates.push("close > vwFilter".to_string());
        short_gates.push("close < vwFilter".to_string());
        summary.push("Intraday VWAP side confirmation".into());
    }

    if want_strong_close {
        extra_calc.push_str("barRange   = math.max(high - low, 0.00001)\n");
        extra_calc.push_str("strongBull = close > open and (close - open) >= barRange * 0.55 and close >= high - barRange * 0.25\n");
        extra_calc.push_str("strongBear = close < open and (open - close) >= barRange * 0.55 and close <= low + barRange * 0.25\n");
        long_gates.push("strongBull".to_string());
        short_gates.push("strongBear".to_string());
        summary
            .push("Candle confirmation: strong displacement close (body ≥ 55%, outer 25%)".into());
    }

    if let Some((sess_name, start_h, end_h)) = session {
        extra_inputs.push_str(&format!("sessStart = input.int({start_h}, \"{sess_name} start hour (UTC)\", minval=0, maxval=23)\n"));
        extra_inputs.push_str(&format!(
            "sessEnd   = input.int({end_h}, \"{sess_name} end hour (UTC)\", minval=1, maxval=24)\n"
        ));
        extra_calc.push_str("inSession = hour >= sessStart and hour < sessEnd\n");
        long_gates.push("inSession".to_string());
        short_gates.push("inSession".to_string());
        summary.push(format!(
            "Session window: {sess_name} ({start_h:02}:00–{end_h:02}:00 UTC)"
        ));
    }

    let extra_long = if long_gates.is_empty() {
        String::new()
    } else {
        format!(" and {}", long_gates.join(" and "))
    };
    let extra_short = if short_gates.is_empty() {
        String::new()
    } else {
        format!(" and {}", short_gates.join(" and "))
    };

    let (title, body) = if is_sweep {
        let look =
            extract_int_list_near(toks, &["bar", "bars", "sweep", "lookback", "swing"], 5, 100)
                .first()
                .copied()
                .unwrap_or(20);
        summary.insert(
            0,
            format!("Entry: {look}-bar liquidity sweep & reclaim close back inside range"),
        );
        summary.push(format!("Risk: swing stop + 0.5 ATR pad, target {rr:.1}R"));
        let src = format!(
            r#"//@version=5
strategy("AI Liquidity Sweep & Reclaim", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

sweepLen = input.int({look}, "Sweep lookback", minval=5, maxval=100)
atrLen   = input.int(14, "ATR length", minval=5, maxval=50)
slPad    = input.float(0.5, "Stop buffer (ATR)", minval=0.1, maxval=3.0)
rrTarget = input.float({rr:.1}, "Target R:R", minval=0.8, maxval=10.0)
{extra_inputs}
prevHi = ta.highest(high, sweepLen)[1]
prevLo = ta.lowest(low, sweepLen)[1]
atrVal = ta.atr(atrLen)
{extra_calc}
bullSweep = low < prevLo and close > prevLo and close > open{extra_long}
bearSweep = high > prevHi and close < prevHi and close < open{extra_short}

plot(prevHi, "Liquidity High", color=color.red)
plot(prevLo, "Liquidity Low", color=color.green)
{extra_plots}
if bullSweep and strategy.position_size == 0
    stopPx = low - atrVal * slPad
    risk   = math.max(close - stopPx, atrVal * 0.5)
    strategy.entry("Sweep Long", strategy.long, comment="Liquidity sweep buy")
    strategy.exit("Long Exit", "Sweep Long", stop=close - risk, limit=close + risk * rrTarget)

if bearSweep and strategy.position_size == 0
    stopPx = high + atrVal * slPad
    risk   = math.max(stopPx - close, atrVal * 0.5)
    strategy.entry("Sweep Short", strategy.short, comment="Liquidity sweep sell")
    strategy.exit("Short Exit", "Sweep Short", stop=close + risk, limit=close - risk * rrTarget)
"#
        );
        ("AI Liquidity Sweep & Reclaim".to_string(), src)
    } else if is_orb {
        let range_bars = extract_int_list_near(toks, &["bar", "bars", "range", "orb"], 2, 40)
            .first()
            .copied()
            .unwrap_or(6);
        summary.insert(
            0,
            format!("Entry: {range_bars}-bar opening range breakout aligned with VWAP"),
        );
        summary.push(format!(
            "Risk: opposite range or {sl_atr:.1} ATR cap, target {rr:.1}R"
        ));
        let src = format!(
            r#"//@version=5
strategy("AI Opening Range & VWAP", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

rangeBars = input.int({range_bars}, "Opening range bars", minval=2, maxval=40)
slMult    = input.float({sl_atr:.1}, "Stop cap (ATR)", minval=0.5, maxval=5.0)
rrTarget  = input.float({rr:.1}, "Target R:R", minval=0.8, maxval=10.0)
{extra_inputs}
orHi   = ta.highest(high, rangeBars)[1]
orLo   = ta.lowest(low, rangeBars)[1]
vw     = ta.vwap(hlc3)
atrVal = ta.atr(14)
{extra_calc}
plot(orHi, "Range High", color=color.green)
plot(orLo, "Range Low", color=color.red)
plot(vw, "VWAP", color=color.yellow, linewidth=2)
{extra_plots}
if ta.crossover(close, orHi) and close > vw{extra_long} and strategy.position_size == 0
    stopPx = math.min(orLo, close - atrVal * slMult)
    risk   = math.max(close - stopPx, atrVal * 0.5)
    strategy.entry("ORB Long", strategy.long, comment="ORB buy")
    strategy.exit("ORB Long Exit", "ORB Long", stop=close - risk, limit=close + risk * rrTarget)

if ta.crossunder(close, orLo) and close < vw{extra_short} and strategy.position_size == 0
    stopPx = math.max(orHi, close + atrVal * slMult)
    risk   = math.max(stopPx - close, atrVal * 0.5)
    strategy.entry("ORB Short", strategy.short, comment="ORB sell")
    strategy.exit("ORB Short Exit", "ORB Short", stop=close + risk, limit=close - risk * rrTarget)
"#
        );
        ("AI Opening Range & VWAP".to_string(), src)
    } else if is_squeeze {
        let len = extract_int_list_near(toks, &["bollinger", "bb", "squeeze", "length"], 5, 100)
            .first()
            .copied()
            .unwrap_or(20);
        summary.insert(
            0,
            format!("Entry: Bollinger/Keltner ({len}) squeeze release with EMA 50 momentum"),
        );
        summary.push(format!("Risk: {sl_atr:.1} ATR stop, {rr:.1}R target"));
        let src = format!(
            r#"//@version=5
strategy("AI Volatility Squeeze Breakout", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

len    = input.int({len}, "Channel length", minval=8, maxval=100)
bbMult = input.float(2.0, "Bollinger mult", minval=1.0, maxval=4.0)
kcMult = input.float(1.5, "Keltner mult", minval=0.8, maxval=3.5)
slMult = input.float({sl_atr:.1}, "Stop (ATR)", minval=0.5, maxval=5.0)
rrMult = input.float({rr:.1}, "Target R:R", minval=1.0, maxval=10.0)
{extra_inputs}
[bbMid, bbUp, bbLo] = ta.bb(close, len, bbMult)
[kcMid, kcUp, kcLo] = ta.kc(close, len, kcMult)
ema50  = ta.ema(close, 50)
atrVal = ta.atr(14)
{extra_calc}
inSqueeze = bbUp < kcUp and bbLo > kcLo
fired     = inSqueeze[1] and not inSqueeze
momUp     = close > bbMid and close > ema50 and close > open{extra_long}
momDown   = close < bbMid and close < ema50 and close < open{extra_short}

plot(ema50, "EMA 50", color=color.orange, linewidth=2)
plot(bbUp, "BB Upper", color=color.blue)
plot(bbLo, "BB Lower", color=color.blue)
bgcolor(inSqueeze ? color.new(color.yellow, 86) : na)
{extra_plots}
if fired and momUp and strategy.position_size == 0
    risk = atrVal * slMult
    strategy.entry("Squeeze Long", strategy.long, comment="Squeeze buy")
    strategy.exit("Squeeze Long Exit", "Squeeze Long", stop=close - risk, limit=close + risk * rrMult)

if fired and momDown and strategy.position_size == 0
    risk = atrVal * slMult
    strategy.entry("Squeeze Short", strategy.short, comment="Squeeze sell")
    strategy.exit("Squeeze Short Exit", "Squeeze Short", stop=close + risk, limit=close - risk * rrMult)
"#
        );
        ("AI Volatility Squeeze Breakout".to_string(), src)
    } else if is_supertrend {
        let atr_len = extract_int_list_near(toks, &["atr"], 2, 100)
            .first()
            .copied()
            .unwrap_or(10);
        let factor =
            extract_float_near(toks, &["factor", "mult", "multiplier"], 0.5, 10.0).unwrap_or(3.0);
        summary.insert(
            0,
            format!("Entry: SuperTrend flip (factor {factor:.1}, ATR {atr_len})"),
        );
        summary.push(format!(
            "Risk: protective {sl_atr:.1} ATR stop, flips on SuperTrend reversal"
        ));
        let src = format!(
            r#"//@version=5
strategy("AI SuperTrend Follower", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

atrPeriod = input.int({atr_len}, "SuperTrend ATR", minval=2, maxval=100)
factor    = input.float({factor:.1}, "SuperTrend Factor", minval=0.5, maxval=10.0)
slMult    = input.float({sl_atr:.1}, "Protective stop (ATR)", minval=0.5, maxval=6.0)
{extra_inputs}
[st, dir] = ta.supertrend(factor, atrPeriod)
atrVal    = ta.atr(14)
{extra_calc}
plot(dir < 0 ? st : na, "Up Trend", color=color.green, linewidth=2)
plot(dir > 0 ? st : na, "Down Trend", color=color.red, linewidth=2)
{extra_plots}
if ta.change(dir) < 0{extra_long}
    strategy.entry("ST Long", strategy.long, comment="SuperTrend buy")
    strategy.exit("ST Long SL", "ST Long", stop=close - atrVal * slMult)

if ta.change(dir) > 0{extra_short}
    strategy.entry("ST Short", strategy.short, comment="SuperTrend sell")
    strategy.exit("ST Short SL", "ST Short", stop=close + atrVal * slMult)
"#
        );
        ("AI SuperTrend Follower".to_string(), src)
    } else if is_vwap_rev {
        let sigma =
            extract_float_near(toks, &["sigma", "stdev", "band", "bands"], 1.0, 4.0).unwrap_or(2.0);
        summary.insert(
            0,
            format!("Entry: VWAP ±{sigma:.1}σ mean reversion gated by ADX range filter"),
        );
        summary.push(format!(
            "Risk: {sl_atr:.1} ATR hard stop, target back to VWAP"
        ));
        let src = format!(
            r#"//@version=5
strategy("AI VWAP Band Mean Reversion", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

devLen  = input.int(20, "Deviation window", minval=5, maxval=100)
devMult = input.float({sigma:.1}, "Band width (sigma)", minval=1.0, maxval=4.0)
adxMax  = input.float(24.0, "Max ADX (range filter)", minval=12.0, maxval=40.0)
slMult  = input.float({sl_atr:.1}, "Hard stop (ATR)", minval=0.5, maxval=5.0)
{extra_inputs}
vw      = ta.vwap(hlc3)
sd      = ta.stdev(close, devLen)
upper   = vw + sd * devMult
lower   = vw - sd * devMult
atrVal  = ta.atr(14)
[dp, dm, adxVal] = ta.dmi(14, 14)
ranging = adxVal <= adxMax
{extra_calc}
plot(vw, "VWAP", color=color.yellow, linewidth=2)
plot(upper, "VWAP Upper", color=color.red)
plot(lower, "VWAP Lower", color=color.green)
{extra_plots}
if ranging and close < lower and close > open{extra_long} and strategy.position_size == 0
    strategy.entry("Fade Long", strategy.long, comment="VWAP lower reclaim")
    strategy.exit("Fade Long Exit", "Fade Long", stop=close - atrVal * slMult, limit=vw)

if ranging and close > upper and close < open{extra_short} and strategy.position_size == 0
    strategy.entry("Fade Short", strategy.short, comment="VWAP upper rejection")
    strategy.exit("Fade Short Exit", "Fade Short", stop=close + atrVal * slMult, limit=vw)
"#
        );
        ("AI VWAP Band Mean Reversion".to_string(), src)
    } else if is_rsi {
        let rsi_len = extract_int_list_near(toks, &["rsi"], 2, 50)
            .first()
            .copied()
            .unwrap_or(14);
        let os = if rsi_len <= 4 { 10.0 } else { 30.0 };
        let ob = if rsi_len <= 4 { 90.0 } else { 70.0 };
        summary.insert(
            0,
            format!("Entry: RSI({rsi_len}) pullback ({os:.0}/{ob:.0}) aligned with 200 EMA trend"),
        );
        summary.push(format!(
            "Risk: {sl_atr:.1} ATR stop, exits on SMA(5) snapback"
        ));
        let src = format!(
            r#"//@version=5
strategy("AI RSI({rsi_len}) Trend Pullback", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

rsiLen   = input.int({rsi_len}, "RSI length", minval=2, maxval=50)
trendLen = input.int(200, "Trend EMA", minval=50, maxval=400)
fastExit = input.int(5, "Snapback SMA", minval=2, maxval=25)
rsiBuy   = input.float({os:.1}, "Oversold buy", minval=2.0, maxval=45.0)
rsiSell  = input.float({ob:.1}, "Overbought sell", minval=55.0, maxval=98.0)
slMult   = input.float({sl_atr:.1}, "Protective stop (ATR)", minval=0.8, maxval=6.0)
{extra_inputs}
trend  = ta.ema(close, trendLen)
exitMa = ta.sma(close, fastExit)
rVal   = ta.rsi(close, rsiLen)
atrVal = ta.atr(14)
{extra_calc}
plot(trend, "EMA 200", color=color.yellow, linewidth=2)
plot(exitMa, "Exit SMA(5)", color=color.aqua)
{extra_plots}
if close > trend and rVal < rsiBuy{extra_long} and strategy.position_size == 0
    strategy.entry("RSI Long", strategy.long, comment="RSI dip buy")
    strategy.exit("RSI Long SL", "RSI Long", stop=close - atrVal * slMult)

if strategy.position_size > 0 and close > exitMa
    strategy.close("RSI Long", comment="Snapback exit")

if close < trend and rVal > rsiSell{extra_short} and strategy.position_size == 0
    strategy.entry("RSI Short", strategy.short, comment="RSI spike sell")
    strategy.exit("RSI Short SL", "RSI Short", stop=close + atrVal * slMult)

if strategy.position_size < 0 and close < exitMa
    strategy.close("RSI Short", comment="Snapback exit")
"#
        );
        (format!("AI RSI({rsi_len}) Trend Pullback"), src)
    } else if is_ma_cross {
        let is_sma = has_tok(toks, &["sma", "smas"]) && !has_tok(toks, &["ema", "emas"]);
        let fn_name = if is_sma { "ta.sma" } else { "ta.ema" };
        let label = if is_sma { "SMA" } else { "EMA" };
        let mut lens = extract_int_list_near(
            toks,
            &[
                "ema",
                "emas",
                "sma",
                "smas",
                "ma",
                "average",
                "cross",
                "crossover",
            ],
            2,
            400,
        );
        lens.sort_unstable();
        lens.dedup();
        let (fast, slow) = match lens.as_slice() {
            [a, b, ..] if a < b => (*a, *b),
            _ => (9, 21),
        };
        summary.insert(0, format!("Entry: {label} {fast}/{slow} crossover"));
        summary.push(format!("Risk: {sl_atr:.1} ATR stop, {rr:.1}R target"));
        let src = format!(
            r#"//@version=5
strategy("AI {label} {fast}/{slow} Cross", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

fastLen = input.int({fast}, "Fast {label}", minval=2, maxval=200)
slowLen = input.int({slow}, "Slow {label}", minval=5, maxval=500)
atrLen  = input.int(14, "ATR length", minval=2, maxval=100)
slMult  = input.float({sl_atr:.1}, "Stop (ATR)", minval=0.5, maxval=8.0)
rrMult  = input.float({rr:.1}, "Target R:R", minval=0.8, maxval=12.0)
{extra_inputs}
fast   = {fn_name}(close, fastLen)
slow   = {fn_name}(close, slowLen)
atrVal = ta.atr(atrLen)
{extra_calc}
plot(fast, "Fast {label}", color=color.blue, linewidth=2)
plot(slow, "Slow {label}", color=color.orange, linewidth=2)
{extra_plots}
if ta.crossover(fast, slow){extra_long} and strategy.position_size == 0
    risk = atrVal * slMult
    strategy.entry("Long", strategy.long, comment="{label} cross buy")
    strategy.exit("Long Exit", "Long", stop=close - risk, limit=close + risk * rrMult)

if ta.crossunder(fast, slow){extra_short} and strategy.position_size == 0
    risk = atrVal * slMult
    strategy.entry("Short", strategy.short, comment="{label} cross sell")
    strategy.exit("Short Exit", "Short", stop=close + risk, limit=close - risk * rrMult)
"#
        );
        (format!("AI {label} {fast}/{slow} Cross"), src)
    } else if is_pullback {
        let mut lens = extract_int_list_near(toks, &["ema", "sma", "ma"], 5, 200);
        lens.sort_unstable();
        lens.dedup();
        let (fast, slow) = match lens.as_slice() {
            [a, b, ..] if a < b => (*a, *b),
            _ => (20, 50),
        };
        summary.insert(
            0,
            format!("Entry: EMA {fast}/{slow} trend pullback reclaiming EMA {fast}"),
        );
        summary.push(format!("Risk: {sl_atr:.1} ATR stop, {rr:.1}R target"));
        let src = format!(
            r#"//@version=5
strategy("AI Trend Pullback ({fast}/{slow})", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

fastLen = input.int({fast}, "Pullback EMA", minval=5, maxval=100)
slowLen = input.int({slow}, "Trend EMA", minval=15, maxval=300)
slMult  = input.float({sl_atr:.1}, "Stop (ATR)", minval=0.5, maxval=6.0)
rrMult  = input.float({rr:.1}, "Target R:R", minval=0.8, maxval=10.0)
{extra_inputs}
fast   = ta.ema(close, fastLen)
slow   = ta.ema(close, slowLen)
atrVal = ta.atr(14)
{extra_calc}
bullPb = fast > slow and low[1] <= fast[1] and close > fast and close > open{extra_long}
bearPb = fast < slow and high[1] >= fast[1] and close < fast and close < open{extra_short}

plot(fast, "EMA {fast}", color=color.blue, linewidth=2)
plot(slow, "EMA {slow}", color=color.orange, linewidth=2)
{extra_plots}
if bullPb and strategy.position_size == 0
    risk = atrVal * slMult
    strategy.entry("PB Long", strategy.long, comment="Pullback buy")
    strategy.exit("PB Long Exit", "PB Long", stop=close - risk, limit=close + risk * rrMult)

if bearPb and strategy.position_size == 0
    risk = atrVal * slMult
    strategy.entry("PB Short", strategy.short, comment="Pullback sell")
    strategy.exit("PB Short Exit", "PB Short", stop=close + risk, limit=close - risk * rrMult)
"#
        );
        (format!("AI Trend Pullback ({fast}/{slow})"), src)
    } else {
        // Default / BOS / Channel Breakout strategy with ADX regime filter & optional trailing channel exit
        let look = extract_int_list_near(
            toks,
            &["bar", "bars", "breakout", "channel", "lookback"],
            5,
            100,
        )
        .first()
        .copied()
        .unwrap_or(20);
        let title_label = if is_bos_breakout {
            "AI Confirmed BOS Breakout"
        } else {
            "AI Confirmed Trend Breakout"
        };
        summary.insert(
            0,
            format!("Entry: {look}-bar structure/channel breakout with EMA 100 & ADX(14) ≥ 20"),
        );
        let exit_block = if want_trailing {
            summary.push(format!(
                "Exit: {sl_atr:.1} ATR initial stop + 10-bar trailing channel exit"
            ));
            r#"hiExit  = ta.highest(high, 10)[1]
loExit  = ta.lowest(low, 10)[1]
if trending and close > regime and close > hiEntry and strategy.position_size <= 0{LONG_GATE}
    strategy.entry("BOS Long", strategy.long, comment="Confirmed BOS buy")
    strategy.exit("BOS Long SL", "BOS Long", stop=close - atrVal * slMult)

if trending and close < regime and close < loEntry and strategy.position_size >= 0{SHORT_GATE}
    strategy.entry("BOS Short", strategy.short, comment="Confirmed BOS sell")
    strategy.exit("BOS Short SL", "BOS Short", stop=close + atrVal * slMult)

if strategy.position_size > 0 and close < loExit
    strategy.close("BOS Long", comment="Trail exit")
if strategy.position_size < 0 and close > hiExit
    strategy.close("BOS Short", comment="Trail exit")"#
        } else {
            summary.push(format!("Risk: {sl_atr:.1} ATR stop, {rr:.1}R target"));
            r#"if trending and close > regime and close > hiEntry and strategy.position_size == 0{LONG_GATE}
    risk = atrVal * slMult
    strategy.entry("BOS Long", strategy.long, comment="Confirmed BOS buy")
    strategy.exit("BOS Long Exit", "BOS Long", stop=close - risk, limit=close + risk * rrMult)

if trending and close < regime and close < loEntry and strategy.position_size == 0{SHORT_GATE}
    risk = atrVal * slMult
    strategy.entry("BOS Short", strategy.short, comment="Confirmed BOS sell")
    strategy.exit("BOS Short Exit", "BOS Short", stop=close + risk, limit=close - risk * rrMult)"#
        };
        let exit_code = exit_block
            .replace("{LONG_GATE}", &extra_long)
            .replace("{SHORT_GATE}", &extra_short);
        let src = format!(
            r#"//@version=5
strategy("{title_label}", overlay=true, initial_capital=10000, default_qty_type=strategy.percent_of_equity, default_qty_value=10)

breakLen = input.int({look}, "Breakout bars", minval=5, maxval=100)
trendLen = input.int(100, "Regime EMA", minval=20, maxval=300)
adxMin   = input.float(20.0, "Minimum ADX", minval=10.0, maxval=45.0)
slMult   = input.float({sl_atr:.1}, "Stop (ATR)", minval=0.5, maxval=6.0)
rrMult   = input.float({rr:.1}, "Target R:R", minval=0.8, maxval=10.0)
{extra_inputs}
hiEntry = ta.highest(high, breakLen)[1]
loEntry = ta.lowest(low, breakLen)[1]
regime  = ta.ema(close, trendLen)
atrVal  = ta.atr(14)
[dp, dm, adxVal] = ta.dmi(14, 14)
trending = adxVal >= adxMin
{extra_calc}
plot(regime, "Regime EMA", color=color.orange, linewidth=2)
plot(hiEntry, "Breakout High", color=color.teal)
plot(loEntry, "Breakout Low", color=color.maroon)
{extra_plots}
{exit_code}
"#
        );
        (title_label.to_string(), src)
    };

    if !want_strong_close && !is_supertrend {
        notes.push("Tip: add \"with strong close\" or \"London session\" or \"H1 trend filter\" to tighten entries.".into());
    }

    GeneratedPine {
        title,
        kind: "strategy".into(),
        source: body,
        summary,
        notes,
    }
}

/// Generate a compile-verified Pine Script v5 strategy or charting indicator from plain English.
pub fn generate_pine(prompt: &str) -> GeneratedPine {
    let trimmed = prompt.trim();
    let lower = trimmed.to_lowercase();
    let toks = lower_tokens(trimmed);
    let mut generated = if is_indicator_request(&lower, &toks) {
        build_indicator(trimmed, &lower, &toks)
    } else {
        build_strategy(trimmed, &lower, &toks)
    };

    // Compile-verify every generated script so the Studio never gets broken Pine syntax.
    if let Err(err) = crate::check(&generated.source) {
        generated
            .notes
            .push(format!("Fallback applied after compiler check: {err}"));
        let fallback = crate::examples::examples()
            .into_iter()
            .next()
            .expect("built-in examples exist");
        generated.title = fallback.name.to_string();
        generated.kind = fallback.kind.to_string();
        generated.source = fallback.source.to_string();
    }
    generated
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bar, Limits, RunRequest, run};

    fn sample_bars(n: usize) -> Vec<Bar> {
        let mut p: f64 = 2600.0;
        (0..n)
            .map(|i| {
                let wave = (i as f64 * 0.13).sin() * 14.0 + (i as f64 * 0.04).cos() * 8.0;
                let o: f64 = p;
                let c: f64 = 2600.0 + i as f64 * 0.35 + wave;
                let h = o.max(c) + 4.5;
                let l = o.min(c) - 4.5;
                p = c;
                Bar {
                    time: 1_760_000_000 + (i as i64) * 900,
                    open: o,
                    high: h,
                    low: l,
                    close: c,
                    volume: 100.0 + (i % 30) as f64 * 5.0,
                }
            })
            .collect()
    }

    #[test]
    fn every_strategy_and_indicator_prompt_compiles_and_runs_cleanly() {
        let prompts = [
            "EMA 9 and 21 crossover strategy with strong close and 3R target",
            "Liquidity sweep 20 bar reversal with H1 trend filter and 2.5R target",
            "BOS breakout 20 bars with strong close, London session and trailing exit",
            "VWAP 2 sigma mean reversion strategy",
            "Opening range 6 bar breakout with VWAP and 1.5 ATR stop",
            "SuperTrend factor 3 ATR 10 trend follower above 200 EMA",
            "Bollinger Keltner squeeze breakout strategy",
            "RSI 2 dip buyer above 200 EMA",
            "Trend pullback 20 and 50 EMA with VWAP confirmation",
            "Plot EMA 9, 21, 50 and 200 with VWAP and 20 bar levels indicator",
            "Chart indicator with Bollinger squeeze and SuperTrend",
            "Plot RSI 14 indicator",
            "Plot MACD indicator",
        ];
        let bars = sample_bars(260);
        for p in prompts {
            let out = generate_pine(p);
            crate::check(&out.source)
                .unwrap_or_else(|e| panic!("prompt {p:?} failed check: {e}\n{}", out.source));
            let req = RunRequest {
                source: out.source.clone(),
                symbol: "XAUUSD".into(),
                tf: "M15".into(),
                bars: bars.clone(),
                ..Default::default()
            };
            let res = run(&req, &Limits::default());
            assert!(
                res.error.is_none(),
                "prompt {p:?} runtime error: {:?}",
                res.error
            );
            assert!(!out.summary.is_empty(), "prompt {p:?} missing summary");
        }
    }

    #[test]
    fn preserves_user_numbers_and_modifiers() {
        let out = generate_pine(
            "EMA 12 and 26 crossover with strong close, London session, 1.8 ATR stop, 1:3 target",
        );
        assert_eq!(out.kind, "strategy");
        assert!(out.source.contains("input.int(12"), "{}", out.source);
        assert!(out.source.contains("input.int(26"), "{}", out.source);
        assert!(out.source.contains("1.8"), "{}", out.source);
        assert!(out.source.contains("3.0"), "{}", out.source);
        assert!(out.source.contains("strongBull"), "{}", out.source);
        assert!(out.source.contains("inSession"), "{}", out.source);

        let ind = generate_pine("Chart indicator plotting EMA 10, 30, 100 and VWAP bands");
        assert_eq!(ind.kind, "indicator");
        assert!(ind.source.contains("input.int(10"), "{}", ind.source);
        assert!(ind.source.contains("input.int(30"), "{}", ind.source);
        assert!(ind.source.contains("input.int(100"), "{}", ind.source);
        assert!(ind.source.contains("vwUp"), "{}", ind.source);
    }
}
