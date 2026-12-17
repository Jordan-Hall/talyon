//! The strategy watch: for each watched strategy and market, how near price is
//! to the strategy's trigger, as a home-screen widget shows it. Pure: the
//! engine passes stored bars, the latest price and the pending alerts, and
//! nothing here asks the broker or places anything.
//!
//! Nearness is `1 - distance / ATR`, held between 0 and 1: 1 at the trigger,
//! 0 a full ATR or more away. It says how close price is to the line the
//! strategy watches, not that a setup will come.

use super::h1_breakout;
use super::level_cluster;
use super::strategy::{Entry, RunMode, Strategy, StrategyAlert};
use crate::markup::periods::{Period, PeriodLevel, periods_at, previous_only};
use crate::model::{Bar, Side};
use serde::{Deserialize, Serialize};

/// From this nearness on, a strategy is "near" its setup.
pub const NEAR: f64 = 0.7;
/// Most rows the watch returns.
pub const MAX_ROWS: usize = 20;
/// Bars of the strategy's timeframe the watch reads (stored only).
pub const WATCH_BARS: usize = 120;

/// One strategy on one market.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchRow {
    pub id: String,
    pub name: String,
    pub symbol: String,
    /// "auto" | "alert".
    pub mode: String,
    /// "setup" (an alert waits to be placed), "near", "waiting" or "off"
    /// (an Auto strategy while trading is off: it places nothing).
    pub state: String,
    pub nearness: f64,
    /// One line for the widget.
    pub line: String,
    /// The pending alert, for a "setup".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert_id: Option<String>,
}

/// How far price stands from a strategy's trigger, and what that trigger is.
#[derive(Debug, Clone, PartialEq)]
pub struct Distance {
    pub distance: f64,
    pub what: String,
}

/// 1 at the trigger, 0 a full ATR or more away; 0 without a usable ATR.
pub fn nearness(distance: f64, atr: f64) -> f64 {
    if !(distance.is_finite() && atr.is_finite() && atr > 0.0) {
        return 0.0;
    }
    (1.0 - distance.abs() / atr).clamp(0.0, 1.0)
}

fn price_words(p: f64, digits: u32) -> String {
    format!("{:.*}", digits.min(8) as usize, p)
}

/// The H1 breakout: the high and low of the last `lookback` bars, which the
/// next close has to clear. The nearer one counts.
pub fn breakout(m: &h1_breakout::Model, bars: &[Bar], price: f64, digits: u32) -> Option<Distance> {
    if m.lookback == 0 || bars.len() < m.lookback || !(price > 0.0) {
        return None;
    }
    let window = &bars[bars.len() - m.lookback..];
    let high = window
        .iter()
        .map(|b| b.high)
        .fold(f64::NEG_INFINITY, f64::max);
    let low = window.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
    if !(high.is_finite() && low.is_finite()) {
        return None;
    }
    let n = m.lookback;
    Some(if high - price <= price - low {
        Distance {
            distance: (high - price).max(0.0),
            what: format!("{n}-bar high {}", price_words(high, digits)),
        }
    } else {
        Distance {
            distance: (price - low).max(0.0),
            what: format!("{n}-bar low {}", price_words(low, digits)),
        }
    })
}

fn period_words(p: Period) -> &'static str {
    match p {
        Period::Day => "day",
        Period::Week => "week",
        Period::Month => "month",
    }
}

/// The failed break: the nearest previous high or low of the chosen periods,
/// which price has to break and come back inside.
pub fn failed_break(
    levels: &[PeriodLevel],
    periods: &[Period],
    price: f64,
    digits: u32,
) -> Option<Distance> {
    if !(price > 0.0) {
        return None;
    }
    previous_only(levels)
        .filter(|l| periods.contains(&l.period))
        .flat_map(|l| {
            [
                (
                    l.high,
                    format!("previous {}'s high", period_words(l.period)),
                ),
                (l.low, format!("previous {}'s low", period_words(l.period))),
            ]
        })
        .filter(|(p, _)| p.is_finite() && *p > 0.0)
        .map(|(p, name)| Distance {
            distance: (p - price).abs(),
            what: format!("{name} {}", price_words(p, digits)),
        })
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
}

/// The level cluster: the nearest zone of chosen lines (0 inside it).
pub fn cluster(
    levels: &[PeriodLevel],
    chosen: &[String],
    width_atr: f64,
    min_lines: u32,
    atr: f64,
    price: f64,
    digits: u32,
) -> Option<Distance> {
    if !(price > 0.0 && atr > 0.0) {
        return None;
    }
    level_cluster::clusters(
        &level_cluster::lines(levels, chosen),
        width_atr * atr,
        min_lines,
    )
    .into_iter()
    .map(|z| {
        let d = if price < z.lo {
            z.lo - price
        } else if price > z.hi {
            price - z.hi
        } else {
            0.0
        };
        Distance {
            distance: d,
            what: format!(
                "{} zone {}",
                z.names.join("+"),
                price_words(z.mid(), digits)
            ),
        }
    })
    .min_by(|a, b| a.distance.total_cmp(&b.distance))
}

/// The moving-average cross: the gap between the two averages on the last
/// candle and whether it is closing. `None` with too little history, or when
/// the next cross is one the strategy does not take (fast above slow and no
/// sells, or below and no buys).
#[derive(Debug, Clone, PartialEq)]
pub struct MaGap {
    pub gap: f64,
    pub closing: bool,
    pub what: String,
}

pub fn ma_gap(
    bars: &[Bar],
    fast_ma: super::ma_cross::Average,
    fast: u32,
    slow_ma: super::ma_cross::Average,
    slow: u32,
    buy: bool,
    sell: bool,
    digits: u32,
) -> Option<MaGap> {
    let ((f0, f1), (s0, s1)) = super::ma_cross::lines(bars, fast_ma, fast, slow_ma, slow)?;
    let above = f1 > s1;
    if (above && !sell) || (!above && !buy) {
        return None;
    }
    let gap = (f1 - s1).abs();
    let closing = gap < (f0 - s0).abs();
    let (fname, sname) = (
        format!("{} {fast}", fast_ma.short()),
        format!("{} {slow}", slow_ma.short()),
    );
    let side = if above { "above" } else { "below" };
    let trend = if closing { "closing" } else { "widening" };
    Some(MaGap {
        gap,
        closing,
        what: format!(
            "{fname} {} {side} {sname}, {trend}",
            price_words(gap, digits)
        ),
    })
}

/// Nearness for a moving-average cross: near (0.7) with the averages within
/// 0.1 ATR and closing; a widening gap is never near.
pub fn ma_nearness(g: &MaGap, atr: f64) -> f64 {
    let n = nearness(g.gap * 3.0, atr);
    if g.closing { n } else { n.min(NEAR - 0.2) }
}

/// What the engine knows about one strategy on one market.
pub struct WatchInput<'a> {
    pub strategy: &'a Strategy,
    pub symbol: &'a str,
    /// The strategy's timeframe, stored bars, oldest first (the forming one may be last).
    pub bars: &'a [Bar],
    /// Stored broker D1 for the previous day/week/month levels.
    pub daily: &'a [Bar],
    /// The latest price; the last close when absent.
    pub price: Option<f64>,
    pub digits: u32,
    pub armed: bool,
    pub alerts: &'a [StrategyAlert],
    pub now_ms: i64,
}

pub fn row(i: &WatchInput) -> WatchRow {
    let st = i.strategy;
    let mode = st.mode();
    let mut out = WatchRow {
        id: st.id.clone(),
        name: st.name.clone(),
        symbol: i.symbol.to_string(),
        mode: match mode {
            RunMode::Auto => "auto",
            RunMode::Alert => "alert",
            RunMode::Off => "off",
        }
        .into(),
        state: "waiting".into(),
        nearness: 0.0,
        line: "Waiting for a setup".into(),
        alert_id: None,
    };
    if mode == RunMode::Off {
        out.state = "off".into();
        out.line = "Switched off".into();
        return out;
    }
    // A setup waiting for "Place this trade" comes first.
    if let Some(a) = i.alerts.iter().rev().find(|a| {
        a.strategy_id == st.id
            && a.symbol.eq_ignore_ascii_case(i.symbol)
            && a.decided.is_none()
            && a.expires_ms > i.now_ms
    }) {
        let way = if a.side == Side::Buy {
            "\u{25B2} Buy"
        } else {
            "\u{25BC} Sell"
        };
        out.state = "setup".into();
        out.nearness = 1.0;
        out.line = format!(
            "Setup found: {way} {} at about {}",
            a.volume,
            price_words(a.price, i.digits)
        );
        out.alert_id = Some(a.id.clone());
        return out;
    }
    let price = i
        .price
        .filter(|p| p.is_finite() && *p > 0.0)
        .or_else(|| i.bars.last().map(|b| b.close))
        .unwrap_or(0.0);
    let atr = h1_breakout::atr(i.bars);
    let levels = || periods_at(i.daily, Some(price), Some(i.now_ms / 1000));
    let distance = match &st.entry {
        Entry::H1Breakout { model } => breakout(model, i.bars, price, i.digits),
        Entry::FailedBreak { periods, .. } => failed_break(&levels(), periods, price, i.digits),
        Entry::LevelCluster {
            lines,
            width_atr,
            min_lines,
            ..
        } => cluster(
            &levels(),
            lines,
            *width_atr,
            *min_lines,
            atr,
            price,
            i.digits,
        ),
        Entry::MaCross {
            fast,
            fast_ma,
            slow,
            slow_ma,
            buy,
            sell,
        } => {
            if let Some(g) = ma_gap(
                i.bars, *fast_ma, *fast, *slow_ma, *slow, *buy, *sell, i.digits,
            ) {
                out.nearness = ma_nearness(&g, atr);
                out.state = if out.nearness >= NEAR {
                    "near"
                } else {
                    "waiting"
                }
                .into();
                out.line = g.what;
            }
            None
        }
        Entry::Pine { .. } => {
            out.state = "waiting".into();
            out.line = "Watching custom Pine script".into();
            None
        }
        Entry::Smt { peer, inverted, .. } => {
            out.state = "waiting".into();
            let rel = if *inverted { "inverse" } else { "correlated" };
            out.line = format!("Watching SMT divergence against {rel} {peer}");
            None
        }
        // Other entries have no single line to measure from yet.
        _ => None,
    };
    if let Some(d) = distance {
        out.nearness = nearness(d.distance, atr);
        out.state = if out.nearness >= NEAR {
            "near"
        } else {
            "waiting"
        }
        .into();
        out.line = if d.distance <= 0.0 {
            format!("At the {}", d.what)
        } else {
            format!("{} from the {}", price_words(d.distance, i.digits), d.what)
        };
    }
    if mode == RunMode::Auto && !i.armed {
        out.state = "off".into();
        out.line = format!("Trading is off, so nothing is placed \u{00B7} {}", out.line);
    }
    out
}

fn rank(state: &str) -> u8 {
    match state {
        "setup" => 0,
        "near" => 1,
        "waiting" => 2,
        _ => 3,
    }
}

/// Setups first, then nearest first; "off" last. Ties keep their order.
pub fn sort(rows: &mut Vec<WatchRow>) {
    rows.sort_by(|a, b| {
        rank(&a.state)
            .cmp(&rank(&b.state))
            .then(b.nearness.total_cmp(&a.nearness))
    });
    rows.truncate(MAX_ROWS);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::BrokerCommand;

    fn bar(t: i64, o: f64, h: f64, l: f64, c: f64) -> Bar {
        Bar {
            time: t,
            open: o,
            high: h,
            low: l,
            close: c,
            volume: 1.0,
        }
    }

    /// 20 H1 bars ranging 100..110, each with a true range of 2.
    fn ranging() -> Vec<Bar> {
        (0..20)
            .map(|i| {
                let mid = 101.0 + (i % 9) as f64;
                bar(i * 3600, mid, mid + 1.0, mid - 1.0, mid)
            })
            .collect()
    }

    fn strategy(entry: Entry, enabled: bool, alert: bool) -> Strategy {
        let mut s = Strategy {
            id: "s1".into(),
            name: "Breakout".into(),
            enabled,
            symbols: vec!["XAUUSD".into()],
            timeframe: "H1".into(),
            ..Strategy::default()
        };
        s.entry = entry;
        s.alert = alert;
        s
    }

    fn input<'a>(
        st: &'a Strategy,
        bars: &'a [Bar],
        price: f64,
        armed: bool,
        alerts: &'a [StrategyAlert],
    ) -> WatchInput<'a> {
        WatchInput {
            strategy: st,
            symbol: "XAUUSD",
            bars,
            daily: &[],
            price: Some(price),
            digits: 2,
            armed,
            alerts,
            now_ms: 1_000_000,
        }
    }

    #[test]
    fn nearness_is_one_at_the_line_and_zero_an_atr_away() {
        assert_eq!(nearness(0.0, 2.0), 1.0);
        assert!((nearness(0.5, 2.0) - 0.75).abs() < 1e-12);
        assert!((nearness(-0.5, 2.0) - 0.75).abs() < 1e-12);
        assert_eq!(nearness(2.0, 2.0), 0.0);
        assert_eq!(nearness(9.0, 2.0), 0.0);
        assert_eq!(nearness(1.0, 0.0), 0.0);
        assert_eq!(nearness(f64::NAN, 2.0), 0.0);
    }

    #[test]
    fn breakout_measures_to_the_nearer_edge_of_the_range() {
        let bars = ranging();
        let m = h1_breakout::Model::default();
        let d = breakout(&m, &bars, 109.5, 2).unwrap();
        assert!(d.what.contains("12-bar high"), "{}", d.what);
        assert!(
            (d.distance - (bars[8..].iter().map(|b| b.high).fold(0.0, f64::max) - 109.5)).abs()
                < 1e-9
        );
        let d = breakout(&m, &bars, 100.5, 2).unwrap();
        assert!(d.what.contains("12-bar low"), "{}", d.what);
        assert!(breakout(&m, &bars[..5], 105.0, 2).is_none());
    }

    #[test]
    fn breakout_near_the_high_is_near() {
        let bars = ranging();
        let st = strategy(
            Entry::H1Breakout {
                model: h1_breakout::Model::default(),
            },
            true,
            true,
        );
        let high = bars[8..].iter().map(|b| b.high).fold(0.0, f64::max);
        let r = row(&input(&st, &bars, high - 0.2, true, &[]));
        assert_eq!(r.state, "near");
        assert!(r.nearness > 0.85 && r.nearness <= 1.0, "{}", r.nearness);
        assert!(
            r.line.starts_with("0.20 from the 12-bar high"),
            "{}",
            r.line
        );
        assert_eq!(r.mode, "alert");
        let far = row(&input(&st, &bars, 105.0, true, &[]));
        assert_eq!(far.state, "waiting");
    }

    fn level(period: Period, high: f64, low: f64) -> PeriodLevel {
        PeriodLevel {
            period,
            current: false,
            start: 0,
            end: 86_400,
            high,
            low,
            mid: (high + low) / 2.0,
            high_taken: false,
            low_taken: false,
        }
    }

    #[test]
    fn failed_break_measures_to_the_nearest_chosen_level() {
        let levels = vec![
            level(Period::Week, 120.0, 90.0),
            level(Period::Day, 106.0, 104.0),
        ];
        let d = failed_break(&levels, &[Period::Week], 118.5, 2).unwrap();
        assert!((d.distance - 1.5).abs() < 1e-9);
        assert_eq!(d.what, "previous week's high 120.00");
        // The day's lines are not chosen.
        let d = failed_break(&levels, &[Period::Week], 105.0, 2).unwrap();
        assert!((d.distance - 15.0).abs() < 1e-9);
        let current = PeriodLevel {
            current: true,
            ..level(Period::Week, 105.5, 90.0)
        };
        assert!(
            failed_break(&[current], &[Period::Week], 105.0, 2).is_none(),
            "a current period is never a level"
        );
    }

    #[test]
    fn cluster_is_zero_inside_the_zone() {
        let levels = vec![
            level(Period::Day, 110.0, 100.0),
            level(Period::Week, 110.4, 95.0),
        ];
        let lines: Vec<String> = level_cluster::ALL_LINES
            .iter()
            .map(|s| s.to_string())
            .collect();
        let inside = cluster(&levels, &lines, 0.5, 2, 2.0, 110.2, 2).unwrap();
        assert_eq!(inside.distance, 0.0);
        assert!(inside.what.contains("PDH+PWH"), "{}", inside.what);
        let below = cluster(&levels, &lines, 0.5, 2, 2.0, 109.0, 2).unwrap();
        assert!((below.distance - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_pending_alert_is_a_setup_with_its_id() {
        let bars = ranging();
        let st = strategy(
            Entry::H1Breakout {
                model: h1_breakout::Model::default(),
            },
            true,
            true,
        );
        let cmd = BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.01,
            sl: 99.0,
            tp: 112.0,
            comment: String::new(),
        };
        let alert = StrategyAlert {
            id: "st:s1:XAUUSD:H1:1".into(),
            strategy_id: "s1".into(),
            name: "Breakout".into(),
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.01,
            price: 105.3,
            sl: 99.0,
            tp: 112.0,
            at_ms: 0,
            expires_ms: 2_000_000,
            command: cmd,
            decided: None,
        };
        let alerts = vec![alert.clone()];
        let r = row(&input(&st, &bars, 105.0, true, &alerts));
        assert_eq!(r.state, "setup");
        assert_eq!(r.alert_id.as_deref(), Some("st:s1:XAUUSD:H1:1"));
        assert_eq!(r.nearness, 1.0);
        // Expired or decided: not a setup.
        let gone = vec![StrategyAlert {
            expires_ms: 999_999,
            ..alert.clone()
        }];
        assert_ne!(row(&input(&st, &bars, 105.0, true, &gone)).state, "setup");
        let decided = vec![StrategyAlert {
            decided: Some("placed".into()),
            ..alert
        }];
        assert_ne!(
            row(&input(&st, &bars, 105.0, true, &decided)).state,
            "setup"
        );
    }

    #[test]
    fn auto_while_disarmed_is_off() {
        let bars = ranging();
        let st = strategy(
            Entry::H1Breakout {
                model: h1_breakout::Model::default(),
            },
            true,
            false,
        );
        let r = row(&input(&st, &bars, 105.0, false, &[]));
        assert_eq!(r.state, "off");
        assert_eq!(r.mode, "auto");
        assert!(r.line.starts_with("Trading is off"), "{}", r.line);
        // An alert keeps watching while trading is off.
        let alert = strategy(
            Entry::H1Breakout {
                model: h1_breakout::Model::default(),
            },
            true,
            true,
        );
        assert_ne!(row(&input(&alert, &bars, 105.0, false, &[])).state, "off");
    }

    #[test]
    fn ma_cross_is_near_when_the_averages_close_in_and_never_when_they_widen() {
        use super::super::ma_cross::Average;
        // Rising 1 a candle for 30, then falling 0.5 a candle: the 3 SMA comes back down towards the 5 SMA.
        let mut closes: Vec<f64> = (0..30).map(|i| 100.0 + i as f64).collect();
        for k in 1..=2 {
            closes.push(129.0 - 0.5 * k as f64);
        }
        let bars: Vec<Bar> = closes
            .iter()
            .enumerate()
            .map(|(i, c)| bar(i as i64 * 3600, *c, c + 1.0, c - 1.0, *c))
            .collect();
        let g = ma_gap(&bars, Average::Sma, 3, Average::Sma, 5, true, true, 2).unwrap();
        assert!(g.closing, "{g:?}");
        assert!(
            g.what.contains("above") && g.what.contains("closing"),
            "{}",
            g.what
        );
        assert!(
            ma_nearness(
                &MaGap {
                    gap: 0.1,
                    closing: true,
                    what: String::new()
                },
                1.0
            ) >= NEAR
        );
        assert!(
            ma_nearness(
                &MaGap {
                    gap: 0.0,
                    closing: false,
                    what: String::new()
                },
                1.0
            ) < NEAR
        );
        // Fast above slow and the strategy takes no sells: no cross to wait for.
        assert!(ma_gap(&bars, Average::Sma, 3, Average::Sma, 5, true, false, 2).is_none());
        // Still rising: the gap widens.
        let up: Vec<Bar> = (0..30)
            .map(|i| {
                let c = 100.0 + (i * i) as f64 * 0.1;
                bar(i * 3600, c, c + 1.0, c - 1.0, c)
            })
            .collect();
        assert!(
            !ma_gap(&up, Average::Sma, 3, Average::Sma, 5, true, true, 2)
                .unwrap()
                .closing
        );
    }

    #[test]
    fn other_entries_wait_for_a_setup() {
        let bars = ranging();
        let st = strategy(Entry::default(), true, true);
        let r = row(&input(&st, &bars, 105.0, true, &[]));
        assert_eq!(r.state, "waiting");
        assert_eq!(r.line, "Waiting for a setup");
        assert_eq!(r.nearness, 0.0);
        let off = strategy(Entry::default(), false, false);
        assert_eq!(row(&input(&off, &bars, 105.0, true, &[])).state, "off");
    }

    #[test]
    fn setups_first_then_nearest_and_off_last() {
        let mk = |id: &str, state: &str, n: f64| WatchRow {
            id: id.into(),
            name: id.into(),
            symbol: "X".into(),
            mode: "alert".into(),
            state: state.into(),
            nearness: n,
            line: String::new(),
            alert_id: None,
        };
        let mut rows = vec![
            mk("a", "waiting", 0.2),
            mk("b", "off", 0.9),
            mk("c", "near", 0.8),
            mk("d", "setup", 1.0),
            mk("e", "near", 0.95),
        ];
        sort(&mut rows);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["d", "e", "c", "a", "b"]);
    }
}
