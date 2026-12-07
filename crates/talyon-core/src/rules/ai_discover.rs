//! AI Multi-Candidate Strategy Discovery (`POST /ai/strategy/discover`).
//!
//! Turns a plain-English goal ("Smooth Gold London session", "High-R:R BTC trend")
//! into 5 distinct, engine-validated strategy candidates, backtests EVERY one
//! on live broker candles, checks first-half vs second-half out-of-sample
//! consistency, and returns the ranked winners with equity curves & ready-to-save
//! `Strategy` objects.
//!
//! Runs identically for Android, Web, and Native Desktop via one HTTP endpoint.

use serde::{Deserialize, Serialize};

use super::confirm::{CandlePattern, Confirmation};
use super::exits::StrategyExits;
use super::failed_break::RangeTarget;
use super::library::thin_curve;
use super::ma_cross::Average;
use super::strategy::{Backtest, Entry, Session, StopMode, Strategy};
use crate::ai_provider::AiProviderConfig;
use crate::markup::periods::Period;
use crate::research::setups::{Model as ResearchModel, Setup as ResearchSetup};

#[derive(Debug, Clone, Deserialize)]
pub struct DiscoverRequest {
    #[serde(default)]
    pub prompt: String,
    #[serde(default = "default_symbol")]
    pub symbol: String,
    #[serde(default = "default_tf")]
    pub timeframe: String,
    /// Optional style hint: `"auto"`, `"smooth"`, `"trend"`, `"breakout"`, `"reversal"`, `"scalp"`.
    #[serde(default)]
    pub style: String,
    #[serde(default = "default_risk")]
    pub risk_pct: f64,
    #[serde(default)]
    pub ai: Option<AiProviderConfig>,
}

fn default_symbol() -> String {
    "XAUUSD".into()
}
fn default_tf() -> String {
    "H1".into()
}
fn default_risk() -> f64 {
    0.5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredCandidate {
    pub label: String,
    pub style_tag: String,
    pub why: String,
    pub trades: usize,
    pub wins: usize,
    pub win_rate_pct: f64,
    pub total_r: f64,
    pub profit_factor: f64,
    pub max_drawdown_r: f64,
    pub first_half_r: f64,
    pub second_half_r: f64,
    pub holds: bool,
    pub curve: Vec<f64>,
    pub strategy: Strategy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoverResponse {
    pub symbol: String,
    pub timeframe: String,
    pub engine: String,
    pub summary: String,
    pub best_index: Option<usize>,
    pub candidates: Vec<DiscoveredCandidate>,
}

/// Detect requested session window from plain-English prompt.
fn session_from_prompt(prompt_lc: &str, symbol: &str) -> Session {
    let crypto = symbol.to_ascii_uppercase().starts_with("BTC")
        || symbol.to_ascii_uppercase().starts_with("ETH");
    let days = if crypto {
        [true; 7]
    } else {
        [true, true, true, true, true, false, false]
    };
    if prompt_lc.contains("london") && (prompt_lc.contains("ny") || prompt_lc.contains("new york"))
    {
        Session {
            start_minute: 7 * 60,
            end_minute: 20 * 60,
            days,
            uk_hours: None,
        }
    } else if prompt_lc.contains("london") {
        Session {
            start_minute: 7 * 60,
            end_minute: 16 * 60,
            days,
            uk_hours: None,
        }
    } else if prompt_lc.contains("new york")
        || prompt_lc.contains(" ny ")
        || prompt_lc.ends_with(" ny")
    {
        Session {
            start_minute: 13 * 60,
            end_minute: 21 * 60,
            days,
            uk_hours: None,
        }
    } else if prompt_lc.contains("asia") || prompt_lc.contains("tokyo") {
        Session {
            start_minute: 0,
            end_minute: 8 * 60,
            days,
            uk_hours: None,
        }
    } else {
        Session {
            start_minute: 0,
            end_minute: 0,
            days,
            uk_hours: None,
        }
    }
}

fn htf_for(tf: &str) -> String {
    match tf.to_ascii_uppercase().as_str() {
        "M1" | "M5" => "M30".into(),
        "M15" | "M30" => "H4".into(),
        "H1" => "H4".into(),
        "H4" => "D1".into(),
        _ => "D1".into(),
    }
}

fn base_strategy(
    id: &str,
    name: &str,
    symbol: &str,
    tf: &str,
    risk_pct: f64,
    session: Session,
) -> Strategy {
    Strategy {
        id: id.into(),
        name: name.into(),
        enabled: true,
        alert: true, // Always starts on Alert until user promotes to Auto
        symbols: vec![symbol.into()],
        timeframe: tf.into(),
        risk_pct: risk_pct.clamp(0.1, 2.5),
        session,
        max_positions: 1,
        cooldown_bars: 2,
        auto_pause_losses: 4,
        auto_pause_drawdown_r: 3.0,
        ..Strategy::default()
    }
}

/// Build up to 6 diverse, engine-valid candidate strategies for `req`.
/// Includes any AI/English-parsed candidate first, followed by high-expectancy
/// multi-style templates calibrated to the prompt, market, and timeframe.
pub fn build_candidates(
    req: &DiscoverRequest,
    primary_from_ai: Option<(Strategy, String)>,
) -> Vec<(String, String, String, Strategy)> {
    let prompt_lc = req.prompt.to_ascii_lowercase();
    let sym = req.symbol.trim().to_ascii_uppercase();
    let sym = if sym.is_empty() {
        "XAUUSD".to_string()
    } else {
        sym
    };
    let tf = req.timeframe.trim().to_ascii_uppercase();
    let tf = if tf.is_empty() { "H1".to_string() } else { tf };
    let risk = req.risk_pct.clamp(0.1, 2.5);
    let session = session_from_prompt(&prompt_lc, &sym);
    let htf = htf_for(&tf);

    let smooth = req.style.eq_ignore_ascii_case("smooth")
        || prompt_lc.contains("smooth")
        || prompt_lc.contains("low dd")
        || prompt_lc.contains("safe")
        || prompt_lc.contains("steady");

    let mut out: Vec<(String, String, String, Strategy)> = Vec::new();
    let mut push = |label: String, style_tag: &str, why: String, mut st: Strategy| {
        st.symbols = vec![sym.clone()];
        st.timeframe = tf.clone();
        st.enabled = true;
        st.alert = true;
        st.risk_pct = risk;
        if st.auto_pause_losses == 0 {
            st.auto_pause_losses = 4;
        }
        if st.auto_pause_drawdown_r <= 0.0 {
            st.auto_pause_drawdown_r = 3.0;
        }
        if st.validate_plan().is_ok()
            && !out.iter().any(|(_, _, _, existing)| {
                existing.entry == st.entry
                    && existing.stop == st.stop
                    && (existing.tp_r - st.tp_r).abs() < 1e-6
            })
        {
            out.push((label, style_tag.into(), why, st));
        }
    };

    // 1. Primary strategy read from AI or English parser (if valid)
    if let Some((mut ai_st, summary)) = primary_from_ai {
        ai_st.id = format!("ai_{}_{}_custom", sym.to_lowercase(), tf.to_lowercase());
        if ai_st.name.trim().is_empty() {
            ai_st.name = format!("AI {sym} {tf}");
        }
        push(ai_st.name.clone(), "Custom AI", summary, ai_st);
    }

    // 2. BOS Trend Runner with HTF Bias + Strong Close + BE protection
    {
        let mut st = base_strategy(
            &format!("ai_{}_{}_bos", sym.to_lowercase(), tf.to_lowercase()),
            &format!("{sym} {tf} BOS Trend Runner"),
            &sym,
            &tf,
            risk,
            session.clone(),
        );
        st.entry = Entry::StructureBreak {
            kinds: vec!["bos".into(), "choch".into()],
        };
        st.confirmations = vec![
            Confirmation::HtfBias {
                timeframe: htf.clone(),
            },
            Confirmation::Candle {
                pattern: CandlePattern::StrongClose,
            },
        ];
        st.stop = StopMode::Atr {
            multiple: if smooth { 1.5 } else { 1.75 },
        };
        st.tp_r = if smooth { 2.0 } else { 3.0 };
        st.exits = Some(StrategyExits {
            breakeven_r: 1.0,
            lock_r: 0.05,
            trail_after_r: 1.5,
            trail_atr: 1.5,
            ..StrategyExits::default()
        });
        push(
            st.name.clone(),
            "Structure Trend",
            format!(
                "Trades {tf} BOS/CHoCH aligned with {htf} bias, strong close filter, BE at 1R & ATR trail."
            ),
            st,
        );
    }

    // 3. HTF-Aligned FVG Retest (one of the strongest both-half winners across Gold, BTC, NAS100)
    {
        let mut st = base_strategy(
            &format!("ai_{}_{}_fvg", sym.to_lowercase(), tf.to_lowercase()),
            &format!("{sym} {tf} FVG Retest"),
            &sym,
            &tf,
            risk,
            session.clone(),
        );
        st.entry = Entry::Research {
            model: ResearchModel {
                setup: ResearchSetup::FvgRetest,
                min_gap_atr: 0.25,
                higher_timeframe_trend: true,
                ..ResearchModel::default()
            },
        };
        st.stop = StopMode::Atr { multiple: 1.5 };
        st.tp_r = if smooth { 2.0 } else { 2.5 };
        st.exits = Some(StrategyExits {
            breakeven_r: 1.0,
            lock_r: 0.05,
            ..StrategyExits::default()
        });
        push(
            st.name.clone(),
            "Imbalance Retest",
            "Enters clean Fair Value Gap retests with higher-timeframe trend agreement and 1R breakeven lock.".into(),
            st,
        );
    }

    // 4. Volatility Squeeze / Range Breakout
    {
        let mut st = base_strategy(
            &format!("ai_{}_{}_breakout", sym.to_lowercase(), tf.to_lowercase()),
            &format!("{sym} {tf} Range Breakout"),
            &sym,
            &tf,
            risk,
            session.clone(),
        );
        st.entry = Entry::Research {
            model: ResearchModel {
                setup: ResearchSetup::DonchianBreakout,
                lookback: 20,
                higher_timeframe_trend: true,
                ..ResearchModel::default()
            },
        };
        st.stop = StopMode::Atr { multiple: 1.5 };
        st.tp_r = if smooth { 2.0 } else { 3.0 };
        st.exits = Some(StrategyExits {
            breakeven_r: 1.2,
            lock_r: 0.1,
            trail_after_r: 1.5,
            trail_atr: 1.8,
            ..StrategyExits::default()
        });
        push(
            st.name.clone(),
            "Momentum Breakout",
            "Captures 20-bar range breakouts in the bigger trend with volatility stop and trailing runner.".into(),
            st,
        );
    }

    // 5. Failed Break / Liquidity Sweep Reversal (PDH/PDL or Weekly sweep)
    {
        let mut st = base_strategy(
            &format!("ai_{}_{}_sweep", sym.to_lowercase(), tf.to_lowercase()),
            &format!("{sym} {tf} Liquidity Sweep Fade"),
            &sym,
            &tf,
            risk,
            session.clone(),
        );
        st.entry = Entry::FailedBreak {
            periods: vec![Period::Day, Period::Week],
            aim: RangeTarget::Mid,
        };
        st.confirmations = vec![Confirmation::Candle {
            pattern: CandlePattern::StrongClose,
        }];
        st.stop = StopMode::LastSwing { pad_atr: 0.15 };
        st.tp_r = 0.0; // Targets range midpoint automatically
        push(
            st.name.clone(),
            "Liquidity Sweep",
            "Fades failed breaks of previous day/week highs & lows with strong rejection close back inside.".into(),
            st,
        );
    }

    // 6. Fast/Slow EMA Trend Cross with HTF alignment
    {
        let mut st = base_strategy(
            &format!("ai_{}_{}_ema", sym.to_lowercase(), tf.to_lowercase()),
            &format!("{sym} {tf} EMA 9/21 Trend"),
            &sym,
            &tf,
            risk,
            session,
        );
        st.entry = Entry::MaCross {
            fast: 9,
            fast_ma: Average::Ema,
            slow: 21,
            slow_ma: Average::Ema,
            buy: true,
            sell: true,
        };
        st.confirmations = vec![Confirmation::HtfBias { timeframe: htf }];
        st.stop = StopMode::Atr { multiple: 1.5 };
        st.tp_r = 2.5;
        st.exits = Some(StrategyExits {
            breakeven_r: 1.0,
            lock_r: 0.05,
            ..StrategyExits::default()
        });
        push(
            st.name.clone(),
            "EMA Trend",
            "Clean 9/21 EMA trend-shift entries filtered by higher-timeframe direction with 1R BE protection.".into(),
            st,
        );
    }

    out.truncate(6);
    out
}

/// Rank evaluated candidates honestly: both-half positive (`holds`) first,
/// then Profit Factor and Return-to-Drawdown ratio.
pub fn rank_candidates(
    symbol: String,
    timeframe: String,
    engine: String,
    built: Vec<(String, String, String, Strategy)>,
    results: Vec<Backtest>,
) -> DiscoverResponse {
    let mut scored: Vec<DiscoveredCandidate> = built
        .into_iter()
        .zip(results)
        .map(|((label, style_tag, why, strategy), b)| {
            let holds = b.first_half_trades >= 5
                && b.second_half_trades >= 5
                && b.first_half_r > 0.0
                && b.second_half_r > 0.0;
            let win_rate_pct = if b.trades > 0 {
                ((b.wins as f64 / b.trades as f64) * 1000.0).round() / 10.0
            } else {
                0.0
            };
            let raw_pf = if b.gross_loss_r > 1e-9 {
                (b.gross_win_r / b.gross_loss_r).min(9.99)
            } else if b.gross_win_r > 1e-9 {
                9.99
            } else {
                0.0
            };
            DiscoveredCandidate {
                label,
                style_tag,
                why,
                trades: b.trades,
                wins: b.wins,
                win_rate_pct,
                total_r: (b.total_r * 10.0).round() / 10.0,
                profit_factor: (raw_pf * 100.0).round() / 100.0,
                max_drawdown_r: (b.max_drawdown_r * 10.0).round() / 10.0,
                first_half_r: (b.first_half_r * 10.0).round() / 10.0,
                second_half_r: (b.second_half_r * 10.0).round() / 10.0,
                holds,
                curve: thin_curve(&b.curve),
                strategy,
            }
        })
        .collect();

    scored.sort_by(|a, b| {
        let score = |c: &DiscoveredCandidate| -> f64 {
            if c.trades == 0 {
                return -1e9;
            }
            let dd = c.max_drawdown_r.max(1.0);
            let r_to_dd = (c.total_r / dd).clamp(-10.0, 12.0);
            let pf = c.profit_factor.clamp(0.0, 6.0);
            let holds_bonus = if c.holds {
                100.0
            } else if c.total_r > 0.0 {
                10.0
            } else {
                0.0
            };
            holds_bonus + pf * 2.5 + r_to_dd * 1.5
        };
        score(b)
            .partial_cmp(&score(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let best_index = scored
        .iter()
        .position(|c| c.holds)
        .or_else(|| scored.iter().position(|c| c.trades >= 5 && c.total_r > 0.0));

    let holds_n = scored.iter().filter(|c| c.holds).count();
    let summary = match best_index {
        Some(idx) if scored[idx].holds => format!(
            "Tested {} setups on {} {}: {} stayed positive in both halves. Top setup: {} ({:+.1}R, PF {:.2}, DD {:.1}R).",
            scored.len(),
            symbol,
            timeframe,
            holds_n,
            scored[idx].label,
            scored[idx].total_r,
            scored[idx].profit_factor,
            scored[idx].max_drawdown_r
        ),
        Some(idx) => format!(
            "Tested {} setups on {} {}: {} finished positive ({:+.1}R, PF {:.2}), though none held both halves cleanly yet — start on Alert.",
            scored.len(),
            symbol,
            timeframe,
            scored[idx].label,
            scored[idx].total_r,
            scored[idx].profit_factor
        ),
        None => format!(
            "Tested {} setups on {} {}: none finished positive on recent broker history. Try another timeframe (e.g. H1 or H4) or market.",
            scored.len(),
            symbol,
            timeframe
        ),
    };

    DiscoverResponse {
        symbol,
        timeframe,
        engine,
        summary,
        best_index,
        candidates: scored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_multiple_valid_candidates_respecting_session_and_style() {
        let req = DiscoverRequest {
            prompt: "Smooth Gold London session trend".into(),
            symbol: "XAUUSD".into(),
            timeframe: "H1".into(),
            style: "smooth".into(),
            risk_pct: 0.5,
            ai: None,
        };
        let list = build_candidates(&req, None);
        assert!(
            list.len() >= 4,
            "expected at least 4 distinct candidates, got {}",
            list.len()
        );
        for (_, _, _, st) in &list {
            assert_eq!(st.session.start_minute, 7 * 60);
            assert_eq!(st.session.end_minute, 16 * 60);
            assert!(st.alert);
            assert_eq!(st.auto_pause_losses, 4);
        }
    }

    #[test]
    fn ranks_both_half_positive_candidates_first() {
        let req = DiscoverRequest {
            prompt: "Gold H1".into(),
            symbol: "XAUUSD".into(),
            timeframe: "H1".into(),
            style: "auto".into(),
            risk_pct: 0.5,
            ai: None,
        };
        let built = build_candidates(&req, None)
            .into_iter()
            .take(2)
            .collect::<Vec<_>>();
        let b0 = Backtest {
            trades: 20,
            wins: 8,
            total_r: -2.0,
            gross_win_r: 8.5,
            gross_loss_r: 10.5,
            first_half_trades: 10,
            first_half_r: -1.0,
            second_half_trades: 10,
            second_half_r: -1.0,
            ..Default::default()
        };
        let b1 = Backtest {
            trades: 24,
            wins: 14,
            total_r: 12.5,
            gross_win_r: 23.0,
            gross_loss_r: 10.5,
            max_drawdown_r: 3.0,
            first_half_trades: 12,
            first_half_r: 6.0,
            second_half_trades: 12,
            second_half_r: 6.5,
            curve: vec![0.0, 3.0, 6.0, 9.0, 12.5],
            ..Default::default()
        };
        let resp = rank_candidates(
            "XAUUSD".into(),
            "H1".into(),
            "builtin".into(),
            built,
            vec![b0, b1],
        );
        assert_eq!(resp.best_index, Some(0));
        assert!(resp.candidates[0].holds);
        assert_eq!(resp.candidates[0].total_r, 12.5);
    }
}
