//! A scored lean from what the desk can already measure.
//!
//! Every point comes from a field on [`Sight`]. Missing data is listed in
//! `unseen` and does not vote. A hard block (stale quote, blown spread,
//! high-impact news, a day-loss limit that stops every new trade, or an
//! opposite position while hedging is off) forces [`Stance::StandAside`]
//! even when the votes agree. This never sizes a trade and never sends one.

use serde::{Deserialize, Serialize};

pub const CAUTION: &str = "A scored lean from the measurements below. It is not an order, not a forecast, and not financial advice. You decide whether to trade.";

/// Optional readings the chart does not compute itself (order flow, macro, the journal's hour).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Extras {
    /// Buyers lifting offers when positive, sellers hitting bids when negative, in -1..=1.
    pub orderflow: Option<f64>,
    /// Positive when the macro reading supports this symbol (for gold: falling real yields).
    pub macro_bias: Option<f64>,
    /// This UTC hour's closed-trade expectancy in R, from the journal.
    pub hour_expectancy_r: Option<f64>,
    #[serde(default)]
    pub headlines: Vec<String>,
    #[serde(default)]
    pub headlines_checked: bool,
    #[serde(default)]
    pub prints: Vec<Print>,
    #[serde(default)]
    pub announcements_checked: bool,
    #[serde(default)]
    pub calendar_checked: bool,
}

/// A release that has printed a number, compared with its forecast.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Print {
    pub name: String,
    pub currency: String,
    pub surprise: f64,
    pub seconds_ago: i64,
}

/// Everything the decision is allowed to see. Absent fields are unseen, not guessed.
#[derive(Debug, Clone, Default)]
pub struct Sight {
    pub symbol: String,
    pub price: f64,
    pub quote_age_ms: Option<i64>,
    /// (ask - bid) / price. None when the quote has no bid and ask.
    pub spread_frac: Option<f64>,
    /// "bullish", "bearish", or anything else (no vote).
    pub structure: String,
    /// Scanner confluence, -100..=100.
    pub confluence: Option<i32>,
    pub rsi: Option<f64>,
    pub squeeze: bool,
    /// Last closed H4 candle: 1 up, -1 down, 0 none.
    pub h4_dir: i8,
    /// A sweep that closed back: 1 bought the lows, -1 sold the highs, 0 none.
    pub sweep: i8,
    /// Last finished session: 1 closed above it, -1 below it, 0 inside or unknown.
    pub session_break: i8,
    pub news_name: Option<String>,
    pub news_seconds: Option<i64>,
    pub news_high: bool,
    /// Today's equity change as a percent of the day's start.
    pub day_pnl_pct: Option<f64>,
    /// Stops every new trade when the day is down by this percent. 0 means off.
    pub day_loss_limit_pct: f64,
    pub day_loss_stops_all: bool,
    pub loss_streak: u32,
    /// "buy" or "sell" when this symbol already has a position.
    pub open_side: Option<String>,
    pub hedging_allowed: bool,
    pub orderflow: Option<f64>,
    pub macro_bias: Option<f64>,
    pub hour_utc: Option<u8>,
    pub hour_expectancy_r: Option<f64>,
    pub labels: Vec<ChartLabel>,
    pub calendar_checked: bool,
    pub headlines: Vec<String>,
    pub headlines_checked: bool,
    pub prints: Vec<Print>,
    pub announcements_checked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stance {
    LeanBuy,
    LeanSell,
    StandAside,
    /// No trained trading model is loaded. A checklist is not a call.
    Untrained,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Factor {
    pub name: &'static str,
    pub points: i32,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub symbol: String,
    pub stance: Stance,
    /// Signed votes, clamped to -100..=100. Positive leans buy.
    pub score: i32,
    pub confidence: u8,
    pub factors: Vec<Factor>,
    /// Data this lean wanted and did not have.
    pub unseen: Vec<String>,
    /// Why a lean was refused. Empty when nothing blocked it.
    pub blocks: Vec<String>,
    pub summary: String,
    pub caution: &'static str,
    /// Always false: the decision does not send.
    pub sends_orders: bool,
    pub headlines: Vec<String>,
    pub announcements: Vec<String>,
    /// "trade-softmax" once a model has been trained, otherwise "untrained".
    pub model: String,
    pub p_buy: f64,
    pub p_sell: f64,
    pub p_flat: f64,
    /// Structures and patterns on the chart now: breaks, order blocks, gaps, support and resistance.
    #[serde(default)]
    pub labels: Vec<ChartLabel>,
}

/// One mark the decision is looking at. Names follow the usual structure set
/// (break of structure, change of character, order block, fair value gap, support, resistance).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartLabel {
    pub kind: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<f64>,
}

/// Probabilities from the trained trading model. Absent means it has not been trained.
#[derive(Debug, Clone, Copy)]
pub struct ModelView {
    pub p_buy: f64,
    pub p_sell: f64,
    pub p_flat: f64,
    pub samples: usize,
}

fn clamp_unit(v: f64) -> f64 {
    if !v.is_finite() {
        0.0
    } else {
        v.clamp(-1.0, 1.0)
    }
}

fn vote(factors: &mut Vec<Factor>, name: &'static str, points: i32, detail: String) {
    if points != 0 {
        factors.push(Factor {
            name,
            points,
            detail,
        });
    }
}

/// Optional calibrated gate & verification metadata from a Nexus v5 / Evidence-Gated model.
#[derive(Debug, Clone)]
pub struct ModelGateMeta {
    pub model_name: String,
    pub gate_prob: f64,
    pub gate_gap: f64,
    pub evidence_pass: bool,
    pub evidence_reason: String,
}

pub fn decide(sight: &Sight, model: Option<ModelView>) -> Decision {
    decide_with_meta(sight, model, None)
}

pub fn decide_with_meta(
    sight: &Sight,
    model: Option<ModelView>,
    meta: Option<&ModelGateMeta>,
) -> Decision {
    let mut factors = Vec::new();
    let mut unseen = Vec::new();
    let mut blocks = Vec::new();

    match sight.structure.as_str() {
        "bullish" => vote(
            &mut factors,
            "structure",
            28,
            "Swings are higher highs and higher lows.".into(),
        ),
        "bearish" => vote(
            &mut factors,
            "structure",
            -28,
            "Swings are lower highs and lower lows.".into(),
        ),
        _ => unseen.push("no clear swing structure".into()),
    }

    match sight.confluence {
        Some(s) => {
            let points = (s.clamp(-100, 100) as i64 * 25 / 100) as i32;
            if points != 0 {
                vote(
                    &mut factors,
                    "confluence",
                    points,
                    format!("Trend, averages and RSI score {s}."),
                );
            }
        }
        None => unseen.push("confluence (needs about 30 closed candles)".into()),
    }

    if let Some(rsi) = sight.rsi.filter(|r| r.is_finite()) {
        if rsi >= 75.0 {
            vote(
                &mut factors,
                "rsi",
                -8,
                format!("RSI {rsi:.0} is stretched on the upside."),
            );
        } else if rsi <= 25.0 {
            vote(
                &mut factors,
                "rsi",
                8,
                format!("RSI {rsi:.0} is stretched on the downside."),
            );
        }
    }

    match sight.h4_dir {
        1 => vote(
            &mut factors,
            "h4",
            8,
            "The last four-hour candle closed up.".into(),
        ),
        -1 => vote(
            &mut factors,
            "h4",
            -8,
            "The last four-hour candle closed down.".into(),
        ),
        _ => unseen.push("four-hour candle".into()),
    }
    match sight.sweep {
        1 => vote(
            &mut factors,
            "sweep",
            12,
            "Price swept a low and closed back above it.".into(),
        ),
        -1 => vote(
            &mut factors,
            "sweep",
            -12,
            "Price swept a high and closed back below it.".into(),
        ),
        _ => {}
    }
    match sight.session_break {
        1 => vote(
            &mut factors,
            "session",
            8,
            "Price is above the last finished session.".into(),
        ),
        -1 => vote(
            &mut factors,
            "session",
            -8,
            "Price is below the last finished session.".into(),
        ),
        _ => {}
    }
    if sight.squeeze {
        factors.push(Factor {
            name: "squeeze",
            points: 0,
            detail: "Bollinger bands are inside Keltner channels: a squeeze, no direction.".into(),
        });
    }

    match sight.orderflow.map(clamp_unit) {
        Some(v) if v.abs() >= 0.2 => {
            let points = (v * 15.0).round() as i32;
            vote(
                &mut factors,
                "orderflow",
                points,
                format!("Order flow {v:+.2} (positive means buyers lifting)."),
            );
        }
        Some(_) => {}
        None => unseen.push("order flow".into()),
    }
    match sight.macro_bias.map(clamp_unit) {
        Some(v) if v.abs() >= 0.2 => {
            let points = (v * 10.0).round() as i32;
            vote(
                &mut factors,
                "macro",
                points,
                format!("Macro reading {v:+.2} for this symbol."),
            );
        }
        Some(_) => {}
        None => unseen.push("macro (yields, dollar, positioning)".into()),
    }
    match sight.hour_expectancy_r.filter(|r| r.is_finite()) {
        Some(r) if r.abs() >= 0.15 => {
            let points = if r > 0.0 { 8 } else { -8 };
            vote(
                &mut factors,
                "journal_hour",
                points,
                format!("This UTC hour's closed trades expectancy is {r:+.2}R."),
            );
        }
        Some(_) => {}
        None => unseen.push("journal expectancy for this hour".into()),
    }

    if sight.price <= 0.0 || !sight.price.is_finite() {
        blocks.push("No price.".into());
    }
    match sight.quote_age_ms {
        Some(age) if age > 20_000 => blocks.push(format!("Quote is {age} ms old.")),
        None => unseen.push("quote age".into()),
        Some(_) => {}
    }
    if let Some(frac) = sight.spread_frac {
        if frac > 0.001 {
            blocks.push(format!("Spread is {:.3}% of price.", frac * 100.0));
        }
    } else {
        unseen.push("bid/ask spread".into());
    }
    if sight.news_high {
        if let (Some(name), Some(secs)) = (&sight.news_name, sight.news_seconds) {
            if secs.abs() <= 300 {
                let when = if secs >= 0 {
                    format!("in {} min", secs / 60)
                } else {
                    format!("{} min ago", -secs / 60)
                };
                blocks.push(format!("High-impact news: {name} {when}."));
            }
        }
    } else if sight.news_name.is_none() && !sight.calendar_checked {
        unseen.push(UNSEEN_CALENDAR.into());
    } else if sight.news_name.is_none() && sight.calendar_checked {
        factors.push(Factor {
            name: "calendar",
            points: 0,
            detail: "The calendar was read and had no events.".into(),
        });
    }
    if !sight.headlines_checked {
        unseen.push(UNSEEN_HEADLINES.into());
    } else {
        let points = headline_points(&sight.symbol, &sight.headlines);
        let listed = sight
            .headlines
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ");
        if points != 0 {
            vote(
                &mut factors,
                "headlines",
                points,
                format!("Headlines lean {points:+}: {listed}"),
            );
        } else if listed.is_empty() {
            factors.push(Factor {
                name: "headlines",
                points: 0,
                detail: "No headlines came back.".into(),
            });
        } else {
            factors.push(Factor {
                name: "headlines",
                points: 0,
                detail: format!("Headlines did not agree: {listed}"),
            });
        }
    }
    if !sight.announcements_checked {
        unseen.push(UNSEEN_ANNOUNCEMENTS.into());
    } else {
        let points = announcement_points(&sight.symbol, &sight.prints);
        if points != 0 {
            let name = sight
                .prints
                .first()
                .map(|p| p.name.as_str())
                .unwrap_or("release");
            vote(
                &mut factors,
                "announcements",
                points,
                format!("{name} has printed (surprise vote {points:+})."),
            );
        } else {
            factors.push(Factor {
                name: "announcements",
                points: 0,
                detail: "No fresh high-impact print.".into(),
            });
        }
    }
    if sight.day_loss_stops_all && sight.day_loss_limit_pct > 0.0 {
        if let Some(pnl) = sight.day_pnl_pct {
            if pnl <= -sight.day_loss_limit_pct {
                blocks.push(format!(
                    "Day is {pnl:.2}%, past the {limit:.2}% loss limit.",
                    pnl = pnl,
                    limit = sight.day_loss_limit_pct
                ));
            }
        }
    }
    if sight.loss_streak >= 3 {
        factors.push(Factor {
            name: "streak",
            points: 0,
            detail: format!("{} losses in a row today.", sight.loss_streak),
        });
    }

    let headlines = sight.headlines.clone();
    let announcements = sight
        .prints
        .iter()
        .map(|p| format!("{} {} surprise {:+}", p.currency, p.name, p.surprise))
        .collect();
    let Some(call) = model.filter(|m| {
        m.samples > 0 && m.p_buy.is_finite() && m.p_sell.is_finite() && m.p_flat.is_finite()
    }) else {
        return Decision {
            symbol: sight.symbol.clone(),
            stance: Stance::Untrained,
            score: 0,
            confidence: 0,
            factors,
            unseen,
            blocks,
            summary: format!(
                "{}: No tested model covers this market or timeframe, so there is no view on buying or selling.",
                sight.symbol
            ),
            caution: CAUTION,
            sends_orders: false,
            headlines,
            announcements,
            model: "untrained".into(),
            p_buy: 0.0,
            p_sell: 0.0,
            p_flat: 0.0,
            labels: sight.labels.clone(),
        };
    };

    let want_buy = call.p_buy >= call.p_sell && call.p_buy >= call.p_flat;
    let want_sell = call.p_sell > call.p_buy && call.p_sell >= call.p_flat;
    if let Some(open) = sight.open_side.as_deref() {
        let opposite = (want_buy && open == "sell") || (want_sell && open == "buy");
        if opposite && !sight.hedging_allowed {
            blocks.push(format!("A {open} is already open and hedging is off."));
        }
    }
    let top = call.p_buy.max(call.p_sell).max(call.p_flat);
    let second = if want_buy {
        call.p_sell.max(call.p_flat)
    } else if want_sell {
        call.p_buy.max(call.p_flat)
    } else {
        call.p_buy.max(call.p_sell)
    };
    let blocked = !blocks.is_empty();
    let gate_p = meta.map(|m| m.gate_prob).unwrap_or(0.45);
    let gate_g = meta.map(|m| m.gate_gap).unwrap_or(0.08);
    let evidence_ok = meta.map(|m| m.evidence_pass).unwrap_or(true);
    let mut blocks = blocks;
    if !evidence_ok {
        if let Some(m) = meta {
            blocks.push(format!(
                "Model {} is gated to WAIT ({}).",
                m.model_name, m.evidence_reason
            ));
        }
    }
    let blocked = blocked || !evidence_ok;
    let called = top >= gate_p && top - second >= gate_g;
    let stance = if blocked || !called {
        Stance::StandAside
    } else if want_buy {
        Stance::LeanBuy
    } else if want_sell {
        Stance::LeanSell
    } else {
        Stance::StandAside
    };
    let score = ((call.p_buy - call.p_sell) * 100.0).round() as i32;
    let confidence = if blocked {
        0
    } else {
        (top * 100.0).round().clamp(0.0, 100.0) as u8
    };
    let model_label = meta
        .map(|m| m.model_name.clone())
        .unwrap_or_else(|| "trade-softmax".into());
    let summary = match stance {
        Stance::LeanBuy => format!(
            "{} {} buy {:.0}%.",
            sight.symbol,
            model_label,
            call.p_buy * 100.0
        ),
        Stance::LeanSell => format!(
            "{} {} sell {:.0}%.",
            sight.symbol,
            model_label,
            call.p_sell * 100.0
        ),
        Stance::StandAside if blocked => format!("{} stands aside: {}.", sight.symbol, blocks[0]),
        Stance::StandAside => format!(
            "{} {} is flat (buy {:.0}%, sell {:.0}%, flat {:.0}%).",
            sight.symbol,
            model_label,
            call.p_buy * 100.0,
            call.p_sell * 100.0,
            call.p_flat * 100.0
        ),
        Stance::Untrained => format!("{}: {}", sight.symbol, crate::nexus_v9_use::NOT_COVERED),
    };
    Decision {
        symbol: sight.symbol.clone(),
        stance,
        score,
        confidence,
        factors,
        unseen,
        blocks,
        summary,
        caution: CAUTION,
        sends_orders: false,
        headlines,
        announcements,
        model: model_label,
        p_buy: call.p_buy,
        p_sell: call.p_sell,
        p_flat: call.p_flat,
        labels: sight.labels.clone(),
    }
}

/// What the chart markup can hand the label list. Empty fields are left off.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub price: f64,
    /// "bos", "choch" or "mss", and whether the break was up.
    pub structure: Option<(&'static str, bool, f64)>,
    pub support: Option<(f64, u32)>,
    pub resistance: Option<(f64, u32)>,
    /// Bullish, high, low.
    pub order_block: Option<(bool, f64, f64)>,
    /// Bullish, inverted, low, high.
    pub fair_value_gap: Option<(bool, bool, f64, f64)>,
    /// True when price is in the premium half of the last swing leg.
    pub premium: Option<bool>,
    /// "M" or "W".
    pub pattern: Option<&'static str>,
    pub session: Option<String>,
}

fn px(v: f64) -> String {
    let digits = if v.abs() >= 100.0 {
        2
    } else if v.abs() >= 20.0 {
        3
    } else {
        5
    };
    format!("{v:.digits$}")
}

pub fn structure_labels(seen: &Seen) -> Vec<ChartLabel> {
    let mut out = Vec::new();
    if let Some((kind, up, price)) = seen.structure {
        let name = match kind {
            "choch" => "CHoCH",
            "mss" => "MSS",
            _ => "BOS",
        };
        let way = if up { "up" } else { "down" };
        out.push(ChartLabel {
            kind: kind.into(),
            text: format!("{name} {way} through {}", px(price)),
            price: Some(price),
        });
    }
    if let Some((price, touches)) = seen.support {
        out.push(ChartLabel {
            kind: "support".into(),
            text: format!("Support {} · {touches} touches", px(price)),
            price: Some(price),
        });
    }
    if let Some((price, touches)) = seen.resistance {
        out.push(ChartLabel {
            kind: "resistance".into(),
            text: format!("Resistance {} · {touches} touches", px(price)),
            price: Some(price),
        });
    }
    if let Some((bull, hi, lo)) = seen.order_block {
        let side = if bull { "Bullish" } else { "Bearish" };
        out.push(ChartLabel {
            kind: "order_block".into(),
            text: format!("{side} order block {}–{}", px(lo), px(hi)),
            price: Some((lo + hi) / 2.0),
        });
    }
    if let Some((bull, inverted, lo, hi)) = seen.fair_value_gap {
        let side = if bull { "Bullish" } else { "Bearish" };
        let extra = if inverted { " inverted" } else { "" };
        out.push(ChartLabel {
            kind: "fair_value_gap".into(),
            text: format!("{side}{extra} fair value gap {}–{}", px(lo), px(hi)),
            price: Some((lo + hi) / 2.0),
        });
    }
    if let Some(premium) = seen.premium {
        out.push(ChartLabel {
            kind: if premium { "premium" } else { "discount" }.into(),
            text: if premium {
                "Price is in premium of the last swing".into()
            } else {
                "Price is in discount of the last swing".into()
            },
            price: None,
        });
    }
    if let Some(name) = seen.pattern {
        let text = if name == "M" {
            "M pattern (double top)"
        } else {
            "W pattern (double bottom)"
        };
        out.push(ChartLabel {
            kind: "pattern".into(),
            text: text.into(),
            price: None,
        });
    }
    if let Some(session) = &seen.session {
        out.push(ChartLabel {
            kind: "session".into(),
            text: session.clone(),
            price: None,
        });
    }
    out
}

pub const UNSEEN_CALENDAR: &str = "economic calendar";
pub const UNSEEN_HEADLINES: &str = "headlines";
pub const UNSEEN_ANNOUNCEMENTS: &str = "fresh announcements";
pub const MAX_LOOPS: usize = 3;

/// What the small on-device model is allowed to say. Root rule is `root`.
pub const GRAMMAR: &str = "root ::= \"accept\" | \"fetch\" ws source\nws ::= \" \"\nsource ::= \"calendar\" | \"headlines\" | \"announcements\"\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Calendar,
    Headlines,
    Announcements,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Calendar => "calendar",
            Source::Headlines => "headlines",
            Source::Announcements => "announcements",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Accept,
    Fetch(Source),
}

impl Ask {
    pub fn words(self) -> String {
        match self {
            Ask::Accept => "accept".into(),
            Ask::Fetch(s) => format!("fetch {}", s.as_str()),
        }
    }
}

/// The on-device model's reply. Anything that is not a fetch is accept, so a ramble cannot loop.
pub fn parse_ask(text: &str) -> Ask {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_ascii_lowercase();
    let line = line.trim_matches(|c: char| c == '"' || c == '`' || c == '.');
    match line {
        "fetch calendar" => Ask::Fetch(Source::Calendar),
        "fetch headlines" => Ask::Fetch(Source::Headlines),
        "fetch announcements" => Ask::Fetch(Source::Announcements),
        _ => Ask::Accept,
    }
}

pub fn fallback_ask(unseen: &[String], fetched: &[Source]) -> Ask {
    let want = [
        (Source::Calendar, UNSEEN_CALENDAR),
        (Source::Announcements, UNSEEN_ANNOUNCEMENTS),
        (Source::Headlines, UNSEEN_HEADLINES),
    ];
    for (src, key) in want {
        if fetched.contains(&src) {
            continue;
        }
        if unseen.iter().any(|u| u.contains(key)) {
            return Ask::Fetch(src);
        }
    }
    Ask::Accept
}

pub fn controller_prompt(decision: &Decision) -> String {
    let mut out = String::new();
    out.push_str(&decision.summary);
    out.push('\n');
    for f in &decision.factors {
        out.push_str(&format!("- {} ({:+}): {}\n", f.name, f.points, f.detail));
    }
    if !decision.blocks.is_empty() {
        out.push_str("Blocked: ");
        out.push_str(&decision.blocks.join(" "));
        out.push('\n');
    }
    if !decision.unseen.is_empty() {
        out.push_str("Not seen yet: ");
        out.push_str(&decision.unseen.join(", "));
        out.push('\n');
    }
    out.push_str("You control data gathering only. You do not change the score and you do not send an order. ");
    out.push_str("Reply with exactly one line: accept, or fetch calendar, or fetch headlines, or fetch announcements.");
    out
}

/// Compact token state prompt for the local [`crate::trade_lm::TradeLm`] review controller.
/// Fits cleanly inside its context window without trailing boilerplate.
pub fn lm_state_prompt(decision: &Decision) -> String {
    let sym: String = decision
        .symbol
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let stance = match decision.stance {
        Stance::LeanBuy => "leanbuy",
        Stance::LeanSell => "leansell",
        Stance::StandAside => "standaside",
        Stance::Untrained => "untrained",
    };
    let blocked = if decision.blocks.is_empty() {
        "no"
    } else {
        "yes"
    };
    let mut missing = Vec::new();
    if decision.unseen.iter().any(|u| u.contains(UNSEEN_CALENDAR)) {
        missing.push("calendar");
    }
    if decision
        .unseen
        .iter()
        .any(|u| u.contains(UNSEEN_ANNOUNCEMENTS))
    {
        missing.push("announcements");
    }
    if decision.unseen.iter().any(|u| u.contains(UNSEEN_HEADLINES)) {
        missing.push("headlines");
    }
    if missing.is_empty() {
        missing.push("none");
    }
    format!(
        "state sym {} stance {} blocked {} unseen {} act",
        if sym.is_empty() { "xauusd" } else { &sym },
        stance,
        blocked,
        missing.join(" ")
    )
}

fn likes_strong_usd(symbol: &str) -> bool {
    let up: String = symbol
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_uppercase();
    matches!(up.as_str(), "USDJPY" | "USDCAD" | "USDCHF")
}

fn headline_tilt(title: &str) -> i32 {
    let t = title.to_ascii_lowercase();
    let hawk = [
        "rate hike",
        "hikes rates",
        "yields rise",
        "yields rose",
        "dollar rises",
        "dollar firms",
        "stronger dollar",
        "hotter inflation",
        "cpi beats",
        "beats forecast",
    ];
    let dove = [
        "rate cut",
        "cuts rates",
        "yields fall",
        "yields fell",
        "dollar falls",
        "dollar weakens",
        "weaker dollar",
        "cooling inflation",
        "cpi misses",
        "misses forecast",
    ];
    let mut n = 0;
    if hawk.iter().any(|w| t.contains(w)) {
        n += 1;
    }
    if dove.iter().any(|w| t.contains(w)) {
        n -= 1;
    }
    n
}

/// Signed points from headlines. Positive supports a long in `symbol`.
pub fn headline_points(symbol: &str, titles: &[String]) -> i32 {
    let mut net = 0i32;
    for title in titles.iter().take(8) {
        net += headline_tilt(title);
    }
    let net = net.clamp(-2, 2);
    if net.abs() < 2 {
        return 0;
    }
    let signed = if likes_strong_usd(symbol) { net } else { -net };
    signed * 4
}

fn figure(raw: &str) -> Option<f64> {
    let t = raw.trim().trim_end_matches('%').replace(',', "");
    if t.is_empty() {
        return None;
    }
    let (mult, bare) = if t.ends_with('K') || t.ends_with('k') {
        (1e3, &t[..t.len() - 1])
    } else if t.ends_with('M') || t.ends_with('m') {
        (1e6, &t[..t.len() - 1])
    } else {
        (1.0, t.as_str())
    };
    bare.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .map(|n| n * mult)
}

pub fn fresh_prints(events: &[crate::calendar::Event], symbol: &str, now_secs: i64) -> Vec<Print> {
    let currencies = crate::calendar::news_currencies(symbol);
    let mut out = Vec::new();
    for e in events {
        if !e.importance.eq_ignore_ascii_case("high") {
            continue;
        }
        if let Some(list) = currencies.as_ref() {
            if !list.iter().any(|c| e.currency.eq_ignore_ascii_case(c)) {
                continue;
            }
        }
        let ago = now_secs - e.timestamp as i64;
        if !(0..=6 * 3600).contains(&ago) {
            continue;
        }
        let (Some(actual), Some(forecast)) = (
            e.actual.as_deref().and_then(figure),
            e.forecast.as_deref().and_then(figure),
        ) else {
            continue;
        };
        let surprise = actual - forecast;
        if surprise == 0.0 {
            continue;
        }
        out.push(Print {
            name: e.name.clone(),
            currency: e.currency.clone(),
            surprise,
            seconds_ago: ago,
        });
    }
    out
}

/// Whether the calendar can say how a recent release came out: false when a high-impact one
/// for [symbol] is past and carries no figure. The free weekly feed never sends the figures,
/// and "no surprise" would be a guess there.
pub fn figures_known(events: &[crate::calendar::Event], symbol: &str, now_secs: i64) -> bool {
    let currencies = crate::calendar::news_currencies(symbol);
    !events.iter().any(|e| {
        e.importance.eq_ignore_ascii_case("high")
            && currencies
                .as_ref()
                .is_none_or(|list| list.iter().any(|c| e.currency.eq_ignore_ascii_case(c)))
            && (0..=6 * 3600).contains(&(now_secs - e.timestamp as i64))
            && e.forecast.as_deref().and_then(figure).is_some()
            && e.actual.as_deref().and_then(figure).is_none()
    })
}

fn currency_pair_effect(symbol: &str, currency: &str) -> i32 {
    let up: String = symbol
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_uppercase();
    let cur = currency.trim().to_ascii_uppercase();
    if up.len() >= 6 && cur.len() == 3 {
        let base = &up[..3];
        let quote = &up[3..6];
        if cur == base {
            return 1;
        }
        if cur == quote {
            return -1;
        }
    }
    if cur == "USD" {
        return if likes_strong_usd(symbol) { 1 } else { -1 };
    }
    0
}

/// Releases where a higher number is bad for the currency: more people out of work.
fn higher_is_weaker(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["unemployment", "jobless", "claimant count"]
        .iter()
        .any(|w| n.contains(w))
}

pub fn announcement_points(symbol: &str, prints: &[Print]) -> i32 {
    let mut net = 0i32;
    for p in prints.iter().take(4) {
        let stronger = (p.surprise > 0.0) != higher_is_weaker(&p.name);
        let sign = if stronger { 1 } else { -1 };
        let dir = currency_pair_effect(symbol, &p.currency);
        net += sign * dir;
    }
    net.clamp(-2, 2) * 6
}

pub fn rss_titles(xml: &str) -> Vec<String> {
    let mut titles = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<title>") {
        rest = &rest[start + 7..];
        let Some(end) = rest.find("</title>") else {
            break;
        };
        let raw = &rest[..end];
        rest = &rest[end + 8..];
        let text = decode_xml(raw.trim());
        if text.is_empty() || text.contains("Google News") {
            continue;
        }
        titles.push(text);
        if titles.len() == 8 {
            break;
        }
    }
    titles
}

fn decode_xml(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn query_for(symbol: &str) -> String {
    let up: String = symbol
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_uppercase();
    if up.contains("XAU") || up == "GOLD" {
        "gold price Federal Reserve".into()
    } else if up.contains("XAG") {
        "silver price Federal Reserve".into()
    } else if up.contains("BTC") {
        "bitcoin price".into()
    } else if up.is_empty() {
        "markets".into()
    } else {
        format!("{up} market")
    }
}

fn encode_query(q: &str) -> String {
    let mut out = String::new();
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Google News RSS titles for this symbol. Empty when the feed cannot be read.
pub async fn fetch_headlines(symbol: &str) -> Result<Vec<String>, String> {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(8))
            .user_agent("talyon-decision/1.0")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    });
    let url = format!(
        "https://news.google.com/rss/search?q={}&hl=en-GB&gl=GB&ceid=GB:en",
        encode_query(&query_for(symbol))
    );
    let bytes = client
        .get(&url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .bytes()
        .await
        .map_err(|e| e.to_string())?;
    if bytes.len() > 200_000 {
        return Err("headlines too large".into());
    }
    Ok(rss_titles(&String::from_utf8_lossy(&bytes)))
}

#[derive(Debug, Clone, Serialize)]
pub struct Review {
    pub decision: Decision,
    pub done: bool,
    pub prompt: String,
    pub grammar: &'static str,
    /// What the gap controller would do next, when the model is not loaded.
    pub fallback: String,
    pub fetched: Vec<String>,
    pub asks: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bought() -> ModelView {
        ModelView {
            p_buy: 0.72,
            p_sell: 0.14,
            p_flat: 0.14,
            samples: 80,
        }
    }
    fn sold() -> ModelView {
        ModelView {
            p_buy: 0.12,
            p_sell: 0.74,
            p_flat: 0.14,
            samples: 80,
        }
    }

    fn gold() -> Sight {
        Sight {
            symbol: "XAUUSD".into(),
            price: 4100.0,
            quote_age_ms: Some(500),
            spread_frac: Some(0.00008),
            structure: "bullish".into(),
            confluence: Some(80),
            rsi: Some(58.0),
            h4_dir: 1,
            sweep: 1,
            news_name: Some("CPI".into()),
            news_seconds: Some(3600),
            news_high: true,
            hedging_allowed: false,
            hour_utc: Some(14),
            ..Sight::default()
        }
    }

    #[test]
    fn aligned_readings_lean_buy() {
        let d = decide(&gold(), Some(bought()));
        assert_eq!(d.stance, Stance::LeanBuy);
        assert_eq!(d.model, "trade-softmax");
        assert!(d.score >= 28);
        assert!(!d.sends_orders);
        assert!(
            d.factors
                .iter()
                .any(|f| f.name == "structure" && f.points == 28)
        );
    }

    #[test]
    fn high_impact_news_blocks_the_lean() {
        let mut s = gold();
        s.news_seconds = Some(120);
        let d = decide(&s, Some(bought()));
        assert_eq!(d.stance, Stance::StandAside);
        assert!(d.blocks.iter().any(|b| b.contains("CPI")));
        assert_eq!(d.confidence, 0);
    }

    #[test]
    fn day_loss_limit_blocks() {
        let mut s = gold();
        s.day_pnl_pct = Some(-2.4);
        s.day_loss_limit_pct = 2.0;
        s.day_loss_stops_all = true;
        let d = decide(&s, Some(bought()));
        assert_eq!(d.stance, Stance::StandAside);
        assert!(d.blocks.iter().any(|b| b.contains("loss limit")));
    }

    #[test]
    fn stale_quote_and_wide_spread_block() {
        let mut s = gold();
        s.quote_age_ms = Some(60_000);
        s.spread_frac = Some(0.004);
        let d = decide(&s, Some(bought()));
        assert_eq!(d.stance, Stance::StandAside);
        assert!(d.blocks.len() >= 2);
    }

    #[test]
    fn one_reading_is_not_enough() {
        let s = Sight {
            symbol: "EURUSD".into(),
            price: 1.1,
            quote_age_ms: Some(100),
            spread_frac: Some(0.0001),
            structure: "bullish".into(),
            news_name: Some("none".into()),
            ..Sight::default()
        };
        let d = decide(&s, None);
        assert_eq!(d.stance, Stance::Untrained);
        assert_eq!(d.model, "untrained");
    }

    #[test]
    fn opposite_position_blocks_when_hedging_is_off() {
        let mut s = gold();
        s.structure = "bearish".into();
        s.confluence = Some(-80);
        s.h4_dir = -1;
        s.sweep = -1;
        s.open_side = Some("buy".into());
        let d = decide(&s, Some(sold()));
        assert_eq!(d.stance, Stance::StandAside);
        assert!(d.blocks.iter().any(|b| b.contains("hedging")));
    }

    #[test]
    fn labels_name_the_structures_on_the_chart() {
        let labels = structure_labels(&Seen {
            price: 4100.0,
            structure: Some(("choch", true, 4094.2)),
            support: Some((4088.0, 3)),
            resistance: Some((4112.5, 2)),
            order_block: Some((true, 4098.0, 4094.0)),
            fair_value_gap: Some((false, true, 4104.0, 4108.0)),
            premium: Some(true),
            pattern: Some("M"),
            session: Some("Inside the London range".into()),
        });
        let kinds: Vec<_> = labels.iter().map(|l| l.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "choch",
                "support",
                "resistance",
                "order_block",
                "fair_value_gap",
                "premium",
                "pattern",
                "session"
            ]
        );
        assert!(labels[0].text.contains("CHoCH up"));
        assert!(labels[3].text.contains("Bullish order block"));
        assert!(labels[4].text.contains("inverted"));
    }

    #[test]
    fn model_reply_is_only_accept_or_one_fetch() {
        assert_eq!(parse_ask("accept"), Ask::Accept);
        assert_eq!(parse_ask("fetch headlines"), Ask::Fetch(Source::Headlines));
        assert_eq!(parse_ask("buy gold now"), Ask::Accept);
    }

    #[test]
    fn gap_controller_asks_for_what_is_missing_then_stops() {
        let unseen = vec![
            UNSEEN_CALENDAR.into(),
            UNSEEN_ANNOUNCEMENTS.into(),
            UNSEEN_HEADLINES.into(),
        ];
        assert_eq!(fallback_ask(&unseen, &[]), Ask::Fetch(Source::Calendar));
        assert_eq!(
            fallback_ask(&unseen, &[Source::Calendar]),
            Ask::Fetch(Source::Announcements)
        );
        assert_eq!(
            fallback_ask(
                &unseen,
                &[Source::Calendar, Source::Announcements, Source::Headlines]
            ),
            Ask::Accept
        );
    }

    #[test]
    fn two_hawkish_headlines_lean_against_gold() {
        let titles = vec![
            "Dollar firms as yields rise before the Fed".into(),
            "Hotter inflation: CPI beats forecast".into(),
        ];
        assert!(headline_points("XAUUSD", &titles) < 0);
        assert_eq!(
            headline_points("XAUUSD", &["Gold steady on the day".into()]),
            0
        );
    }

    #[test]
    fn rss_skips_the_feed_title_and_decodes() {
        let xml = "<channel><title>Google News</title><item><title>Gold slips &amp; yields rise</title></item></channel>";
        assert_eq!(
            rss_titles(xml),
            vec!["Gold slips & yields rise".to_string()]
        );
    }

    #[test]
    fn a_hot_usd_print_leans_against_gold() {
        let prints = fresh_prints(
            &[crate::calendar::Event {
                name: "CPI".into(),
                currency: "USD".into(),
                importance: "high".into(),
                timestamp: 1_000.0,
                forecast: Some("0.2".into()),
                previous: None,
                actual: Some("0.4".into()),
            }],
            "XAUUSD",
            1_600,
        );
        assert_eq!(prints.len(), 1);
        assert!(announcement_points("XAUUSD", &prints) < 0);
        assert!(announcement_points("USDJPY", &prints) > 0);
    }

    #[test]
    fn more_people_out_of_work_is_a_weaker_currency() {
        let claims = [Print {
            name: "Unemployment Claims".into(),
            currency: "USD".into(),
            surprise: 20_000.0,
            seconds_ago: 600,
        }];
        assert!(announcement_points("XAUUSD", &claims) > 0);
        assert!(announcement_points("USDJPY", &claims) < 0);
        let payrolls = [Print {
            name: "Non-Farm Employment Change".into(),
            ..claims[0].clone()
        }];
        assert!(announcement_points("XAUUSD", &payrolls) < 0);
    }

    #[test]
    fn a_release_with_no_figure_is_unknown_not_quiet() {
        let mut cpi = crate::calendar::Event {
            name: "CPI".into(),
            currency: "USD".into(),
            importance: "high".into(),
            timestamp: 1_000.0,
            forecast: Some("0.2%".into()),
            ..Default::default()
        };
        assert!(!figures_known(std::slice::from_ref(&cpi), "XAUUSD", 1_600));
        assert!(figures_known(std::slice::from_ref(&cpi), "XAUUSD", 900));
        assert!(figures_known(std::slice::from_ref(&cpi), "EURGBP", 1_600));
        cpi.actual = Some("0.2%".into());
        assert!(figures_known(std::slice::from_ref(&cpi), "XAUUSD", 1_600));
        assert!(figures_known(&[], "XAUUSD", 1_600));
    }

    #[test]
    fn announcement_respects_base_and_quote_currency() {
        let eur_hot = [Print {
            name: "ECB CPI".into(),
            currency: "EUR".into(),
            surprise: 0.3,
            seconds_ago: 600,
        }];
        assert!(announcement_points("EURUSD", &eur_hot) > 0);
        assert!(announcement_points("EURGBP", &eur_hot) > 0);
        assert_eq!(announcement_points("USDJPY", &eur_hot), 0);
        let jpy_hot = [Print {
            name: "BOJ".into(),
            currency: "JPY".into(),
            surprise: 0.2,
            seconds_ago: 600,
        }];
        assert!(announcement_points("USDJPY", &jpy_hot) < 0);
    }
}
