//! Automatic chart markup: swing points, trend lines, support/resistance
//! zones and market structure (BOS / CHoCH / MSS), plus a small ranker that
//! orders trend-line candidates by how much the user has historically kept
//! lines like them. All pure functions over bars.

use self::config::MarkupConfig;
use crate::model::{Bar, SymbolSpec};
use serde::{Deserialize, Serialize};

pub mod config;
pub mod fib;
pub mod fib_rsi;
pub mod gaps;
pub mod label;
pub mod levels;
pub mod periods;
pub mod ranker;
pub mod sessions;
pub mod structure;
pub mod swings;
pub mod trendlines;

pub use fib::{Fib, fib};
pub use fib_rsi::{FibRsiConfig, FibRsiSignal, fib_rsi};
pub use levels::{Level, levels};
pub use periods::{Period, PeriodLevel, periods};
pub use ranker::Ranker;
pub use sessions::{SessionRange, sessions};
pub use structure::{StructureEvent, StructureKind, structure};
pub use swings::{Swing, swings};
pub use trendlines::{TrendLine, trend_lines};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Markup {
    pub symbol: String,
    pub timeframe: String,
    pub atr: f64,
    pub swings: Vec<Swing>,
    pub trend_lines: Vec<TrendLine>,
    pub levels: Vec<Level>,
    #[serde(default)]
    pub gaps: Vec<gaps::FairValueGap>,
    pub structure: Vec<StructureEvent>,
    /// Retracement of the latest completed swing leg, when there is one.
    #[serde(default)]
    pub fib: Option<Fib>,
    /// The high and low of each recent trading session, newest first.
    #[serde(default)]
    pub sessions: Vec<SessionRange>,
    /// Previous and current day, week and month high, low and middle, from
    /// the broker's daily candles. Empty when no daily candles were given
    /// (see `with_periods`).
    #[serde(default)]
    pub periods: Vec<PeriodLevel>,
    /// Which way the market is going on this timeframe.
    pub bias: Bias,
}

impl Markup {
    /// Add the day/week/month levels from daily candles. Kept apart from
    /// `compute` because the chart's own bars (M5, H1) are the wrong
    /// candles for them: a week's high needs the week's days.
    pub fn with_periods(mut self, daily: &[Bar]) -> Self {
        self.periods = periods::periods(daily, None);
        self
    }

    /// [`Markup::with_periods`] for the live chart: `now` (unix seconds UTC) lets
    /// a closed newest candle, such as Friday's over a weekend, count as a
    /// finished period instead of the one still running.
    pub fn with_periods_at(mut self, daily: &[Bar], now: i64) -> Self {
        self.periods = periods::periods_at(daily, None, Some(now));
        self
    }
}

/// Market direction: the last structure break gives the direction, the recent
/// swing labels (HH/HL vs LH/LL) give how convincing it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Bias {
    /// "bullish", "bearish" or "ranging"
    pub direction: String,
    /// 0..1 — share of the last swings agreeing with the direction.
    pub strength: f64,
    /// Human summary, e.g. "Bullish — HH/HL, last break BOS↑".
    pub summary: String,
}

pub fn bias(swings: &[Swing], structure: &[StructureEvent]) -> Bias {
    let recent: Vec<&Swing> = swings.iter().rev().take(6).collect();
    let up = recent
        .iter()
        .filter(|s| s.label == "HH" || s.label == "HL")
        .count() as f64;
    let down = recent
        .iter()
        .filter(|s| s.label == "LH" || s.label == "LL")
        .count() as f64;
    let labelled = up + down;
    let last = structure.last();
    let (direction, strength) = match last {
        Some(e) if e.bullish => ("bullish", if labelled > 0.0 { up / labelled } else { 0.5 }),
        Some(_) => (
            "bearish",
            if labelled > 0.0 { down / labelled } else { 0.5 },
        ),
        None if up > down && labelled >= 3.0 => ("bullish", up / labelled),
        None if down > up && labelled >= 3.0 => ("bearish", down / labelled),
        None => ("ranging", 0.0),
    };
    let direction = if direction != "ranging" && strength < 0.5 {
        "ranging"
    } else {
        direction
    };
    let break_txt = match last {
        Some(e) => format!(
            "last break {}{}",
            format!("{:?}", e.kind).to_uppercase(),
            if e.bullish { "↑" } else { "↓" }
        ),
        None => "no structure break yet".to_string(),
    };
    let swing_txt = match direction {
        "bullish" => "HH/HL",
        "bearish" => "LH/LL",
        _ => "mixed swings",
    };
    let cap = |s: &str| {
        let mut c = s.chars();
        match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => String::new(),
        }
    };
    Bias {
        direction: direction.into(),
        strength,
        summary: format!("{} — {}, {}", cap(direction), swing_txt, break_txt),
    }
}

/// Average true range over the last `period` bars (simple mean).
pub fn atr(bars: &[Bar], period: usize) -> f64 {
    if bars.len() < 2 {
        return bars.first().map(|b| b.high - b.low).unwrap_or(0.0);
    }
    let start = bars.len().saturating_sub(period.max(1));
    let mut sum = 0.0;
    let mut n = 0.0;
    for i in start.max(1)..bars.len() {
        let prev_close = bars[i - 1].close;
        let tr = (bars[i].high - bars[i].low)
            .max((bars[i].high - prev_close).abs())
            .max((bars[i].low - prev_close).abs());
        sum += tr;
        n += 1.0;
    }
    if n == 0.0 { 0.0 } else { sum / n }
}

/// Where a trend line sits at a given bar, extended along its own slope.
fn project(l: &crate::markup::trendlines::TrendLine, index: usize) -> f64 {
    if l.i2 == l.i1 {
        return l.p2;
    }
    let slope = (l.p2 - l.p1) / (l.i2 as f64 - l.i1 as f64);
    l.p2 + slope * (index as f64 - l.i2 as f64)
}

pub fn compute(
    symbol: &str,
    timeframe: &str,
    bars: &[Bar],
    spec: &SymbolSpec,
    cfg: &MarkupConfig,
    ranker: &Ranker,
) -> Markup {
    let atr = atr(bars, cfg.atr_period);
    let sw = swings(bars, cfg.swing_left, cfg.swing_right);
    let mut tl = trend_lines(bars, &sw, atr, 200);
    for l in tl.iter_mut() {
        l.score = ranker.score(&l.features);
    }
    // Anything too far from price is dropped before the best are kept, so the
    // shortlist is the best *nearby* markup rather than the best of everything.
    let last_close = bars.last().map(|b| b.close).unwrap_or(0.0);
    let reach = if cfg.max_distance_atr > 0.0 && atr > 0.0 {
        atr * cfg.max_distance_atr
    } else {
        f64::INFINITY
    };
    let last_index = bars.len().saturating_sub(1);
    // Trend lines get a tighter bound than levels: a horizontal level six ATR
    // away will still be where it was when price returns, but a sloped line
    // that far off is diving away every bar, and projecting it draws a long
    // ray through empty space. Three such lines filled the shortlist on BTC
    // while the one line actually at the money was ranked fourth and cut.
    let line_reach = if cfg.max_line_distance_atr > 0.0 && atr > 0.0 {
        atr * cfg.max_line_distance_atr
    } else {
        reach
    };
    tl.retain(|l| (project(l, last_index) - last_close).abs() <= line_reach);
    tl.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    tl.truncate(cfg.max_trend_lines);
    let mut lv = levels(bars, &sw, spec, atr * cfg.level_tolerance_atr, usize::MAX);
    lv.retain(|l| (l.price - last_close).abs() <= reach);
    // Keep the strongest levels, not the cheapest ones. `levels` hands back a
    // price-ordered list because that is the order a chart wants to draw, so
    // truncating it directly would throw away the best-scored zones purely for
    // sitting high on the chart. Pick by score, then put price order back.
    lv.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    lv.truncate(cfg.max_levels);
    lv.sort_by(|a, b| {
        a.price
            .partial_cmp(&b.price)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let st = structure(bars, &sw);
    let b = bias(&sw, &st);
    let gaps = gaps::gaps(
        bars,
        crate::timeframe::Timeframe::parse(timeframe)
            .map(|tf| tf.seconds())
            .unwrap_or(0),
        spec.point,
        cfg.fvg_stale_bars,
    );
    // How far back price has actually travelled since the leg ended decides
    // which retracement levels count as tested, so it is measured over the
    // bars after the leg rather than taken from the last close.
    let last_close = bars.last().map(|b| b.close).unwrap_or(0.0);
    let leg_end = sw.last().map(|s| s.index).unwrap_or(0);
    let up_leg = sw.last().is_some_and(|s| s.high);
    let extreme_since = bars
        .get(leg_end + 1..)
        .filter(|rest| !rest.is_empty())
        .map(|rest| {
            if up_leg {
                rest.iter().map(|b| b.low).fold(f64::INFINITY, f64::min)
            } else {
                rest.iter()
                    .map(|b| b.high)
                    .fold(f64::NEG_INFINITY, f64::max)
            }
        });
    let fb = fib::fib(&sw, last_close, extreme_since, spec);
    let ses = sessions::today(bars);
    Markup {
        symbol: symbol.into(),
        timeframe: timeframe.into(),
        atr,
        swings: sw,
        trend_lines: tl,
        levels: lv,
        gaps,
        structure: st,
        fib: fb,
        sessions: ses,
        periods: Vec::new(),
        bias: b,
    }
}

#[cfg(test)]
pub(crate) mod testbars {
    use crate::model::Bar;

    /// Bars whose closes follow `path`, with a small symmetric wick.
    pub fn from_path(path: &[f64]) -> Vec<Bar> {
        path.iter()
            .enumerate()
            .map(|(i, &c)| {
                let o = if i == 0 { c } else { path[i - 1] };
                // Asymmetric wicks so a peak bar's high beats the next bar's.
                let up = c >= o;
                let high = o.max(c) + if up { 0.3 } else { 0.1 };
                let low = o.min(c) - if up { 0.1 } else { 0.3 };
                Bar {
                    time: 1_700_000_000 + i as i64 * 60,
                    open: o,
                    high,
                    low,
                    close: c,
                    volume: 1.0,
                }
            })
            .collect()
    }

    /// A zigzag: up `up` bars by `step`, down `down` bars, repeated.
    pub fn zigzag(start: f64, step: f64, up: usize, down: usize, cycles: usize) -> Vec<f64> {
        let mut p = start;
        let mut out = vec![p];
        for _ in 0..cycles {
            for _ in 0..up {
                p += step;
                out.push(p);
            }
            for _ in 0..down {
                p -= step;
                out.push(p);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::testbars::*;
    use super::*;

    #[test]
    fn atr_is_mean_true_range() {
        let bars = from_path(&[10.0, 11.0, 12.0, 11.0]);
        // each bar: high-low = |move| + 0.4
        assert!((atr(&bars, 3) - 1.4).abs() < 1e-9);
        assert_eq!(atr(&[], 5), 0.0);
    }

    /// Levels and lines far from price are clutter: they cannot be traded
    /// against today and they crowd out the ones that can.
    #[test]
    fn a_sloped_line_is_held_to_a_tighter_distance_than_a_level() {
        // A horizontal level six ATR away is still a level: price may come
        // back to it and it will be where it was. A sloped line that far away
        // is diving further off every bar, and drawing it projects a long ray
        // through empty space.
        let mut path: Vec<f64> = zigzag(100.0, 1.0, 8, 5, 6);
        path.extend(zigzag(100.0, 1.0, 8, 5, 6).iter().map(|v| v - 40.0));
        let bars = from_path(&path);
        let spec = SymbolSpec::xauusd();
        let ranker = Ranker::default_weights();
        let last = bars.last().unwrap().close;
        let last_index = bars.len() - 1;

        let cfg = MarkupConfig {
            max_distance_atr: 6.0,
            max_line_distance_atr: 1.5,
            ..MarkupConfig::default()
        };
        let m = compute("XAUUSD", "M5", &bars, &spec, &cfg, &ranker);
        let bound = m.atr * 1.5;
        for l in &m.trend_lines {
            let at_now = project(l, last_index);
            assert!(
                (at_now - last).abs() <= bound + 1e-9,
                "line projects to {at_now}, {} from {last}, bound {bound}",
                (at_now - last).abs(),
            );
        }
        // Loosening it back to the level bound lets the far ones return, so
        // the setting is doing the work rather than something else.
        let loose = MarkupConfig {
            max_distance_atr: 6.0,
            max_line_distance_atr: 6.0,
            ..MarkupConfig::default()
        };
        assert!(
            compute("XAUUSD", "M5", &bars, &spec, &loose, &ranker)
                .trend_lines
                .len()
                >= m.trend_lines.len()
        );
    }

    #[test]
    fn zero_means_trend_lines_share_the_level_bound() {
        let bars = from_path(&zigzag(100.0, 1.0, 8, 5, 6));
        let spec = SymbolSpec::xauusd();
        let ranker = Ranker::default_weights();
        let shared = MarkupConfig {
            max_distance_atr: 3.0,
            max_line_distance_atr: 0.0,
            ..MarkupConfig::default()
        };
        let same = MarkupConfig {
            max_distance_atr: 3.0,
            max_line_distance_atr: 3.0,
            ..MarkupConfig::default()
        };
        assert_eq!(
            compute("XAUUSD", "M5", &bars, &spec, &shared, &ranker).trend_lines,
            compute("XAUUSD", "M5", &bars, &spec, &same, &ranker).trend_lines,
        );
    }

    #[test]
    fn markup_far_from_price_is_dropped() {
        // A long fall: early swings sit far above where price ends up.
        let mut path: Vec<f64> = zigzag(100.0, 1.0, 8, 5, 6);
        path.extend(zigzag(100.0, 1.0, 8, 5, 6).iter().map(|v| v - 40.0));
        let bars = from_path(&path);
        let spec = SymbolSpec::xauusd();
        let ranker = Ranker::default_weights();

        let unlimited = MarkupConfig {
            max_distance_atr: 0.0,
            ..MarkupConfig::default()
        };
        let near = MarkupConfig {
            max_distance_atr: 3.0,
            ..MarkupConfig::default()
        };
        let all = compute("XAUUSD", "M5", &bars, &spec, &unlimited, &ranker);
        let close = compute("XAUUSD", "M5", &bars, &spec, &near, &ranker);

        let last = bars.last().unwrap().close;
        let reach = all.atr * 3.0;
        assert!(all.atr > 0.0);
        for l in &close.levels {
            assert!(
                (l.price - last).abs() <= reach + 1e-9,
                "level {} is {} from {last}",
                l.price,
                (l.price - last).abs()
            );
        }
        assert!(close.levels.len() <= all.levels.len());
    }

    #[test]
    fn the_strongest_levels_survive_the_cut_not_the_cheapest() {
        // A long rising zigzag leaves levels at many prices, the best-scored of
        // them near the top. `levels` hands back a price-ordered list, so a
        // truncation that forgets to re-order by score keeps the bottom of the
        // chart and throws the strongest zones away.
        let bars = from_path(&zigzag(100.0, 1.0, 8, 5, 12));
        let spec = SymbolSpec::xauusd();
        let ranker = Ranker::default_weights();
        let wide = MarkupConfig {
            max_levels: 50,
            max_distance_atr: 0.0,
            ..MarkupConfig::default()
        };
        let tight = MarkupConfig {
            max_levels: 3,
            max_distance_atr: 0.0,
            ..MarkupConfig::default()
        };

        let all = compute("XAUUSD", "M5", &bars, &spec, &wide, &ranker);
        let few = compute("XAUUSD", "M5", &bars, &spec, &tight, &ranker);
        assert!(all.levels.len() > 3, "need a real shortlist to cut down");

        let mut best = all.levels.clone();
        best.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap());
        let mut want: Vec<f64> = best.iter().take(3).map(|l| l.price).collect();
        want.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let got: Vec<f64> = few.levels.iter().map(|l| l.price).collect();
        assert_eq!(
            got, want,
            "kept the cheapest levels rather than the strongest"
        );
        // and what is returned is still in price order, which is how it is drawn
        assert!(
            got.windows(2).all(|w| w[0] <= w[1]),
            "levels should reach the chart in price order"
        );
    }

    #[test]
    fn compute_runs_end_to_end() {
        let bars = from_path(&zigzag(100.0, 1.0, 8, 5, 6));
        let m = compute(
            "XAUUSD",
            "M5",
            &bars,
            &SymbolSpec::xauusd(),
            &MarkupConfig::default(),
            &Ranker::default_weights(),
        );
        assert!(!m.swings.is_empty());
        assert!(!m.trend_lines.is_empty());
        assert!(!m.levels.is_empty());
        assert!(!m.structure.is_empty());
        assert!(m.trend_lines.len() <= MarkupConfig::default().max_trend_lines);
    }

    #[test]
    fn bias_follows_structure_and_swings() {
        let up = from_path(&zigzag(100.0, 1.0, 8, 4, 6));
        let m = compute(
            "XAUUSD",
            "M5",
            &up,
            &SymbolSpec::xauusd(),
            &MarkupConfig::default(),
            &Ranker::default_weights(),
        );
        assert_eq!(m.bias.direction, "bullish", "{:?}", m.bias);
        assert!(m.bias.strength >= 0.5);
        assert!(m.bias.summary.starts_with("Bullish"));
        let down = from_path(&zigzag(100.0, 1.0, 4, 8, 6));
        let m = compute(
            "XAUUSD",
            "M5",
            &down,
            &SymbolSpec::xauusd(),
            &MarkupConfig::default(),
            &Ranker::default_weights(),
        );
        assert_eq!(m.bias.direction, "bearish", "{:?}", m.bias);
        assert_eq!(bias(&[], &[]).direction, "ranging");
    }
}
