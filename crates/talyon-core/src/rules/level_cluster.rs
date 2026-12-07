//! Reversal at a cluster of previous day, week and month levels.
//!
//! The owner's setup: the previous day's high, low and 50%, the previous
//! week's high and low and the previous month's high, low and 50%. Where
//! several of those lines sit close together, orders accumulate, and that is
//! where price most often turns. A cluster is two or more of the chosen lines
//! within `width_atr` ATRs of each other (each line within that distance of
//! its neighbour). The trade is the rejection: the last closed candle comes
//! into the cluster from one side and closes back out on that side. A sell
//! when it came up from below, a buy when it came down from above. The stop
//! goes beyond the cluster (or the candle's extreme, if further); the target
//! is the next cluster the other way, else the next single line.
//!
//! Levels are always the previous calendar period (see `markup::periods`):
//! never a rolling window, never the period still running.

use super::strategy::Signal;
use crate::markup::periods::{Period, PeriodLevel, previous_only};
use crate::model::{Bar, Side};
use serde::{Deserialize, Serialize};

/// The owner's lines: PDH PDL PDM, PWH PWL, PMH PML PMM.
pub fn default_lines() -> Vec<String> {
    ["PDH", "PDL", "PDM", "PWH", "PWL", "PMH", "PML", "PMM"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}
pub fn default_width_atr() -> f64 {
    0.5
}
pub fn default_min_lines() -> u32 {
    2
}

/// Every line name the entry understands.
pub const ALL_LINES: [&str; 9] = [
    "PDH", "PDL", "PDM", "PWH", "PWL", "PWM", "PMH", "PML", "PMM",
];

/// Where a cluster reversal aims when the strategy sets no target of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClusterTarget {
    /// The next cluster the other way, else the next single line.
    #[default]
    NextCluster,
    /// The next single chosen line the other way.
    NextLine,
}

/// One chosen line with its price.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub name: String,
    pub price: f64,
}

/// Lines close enough together to be one zone.
#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    pub lo: f64,
    pub hi: f64,
    pub names: Vec<String>,
}

impl Cluster {
    pub fn mid(&self) -> f64 {
        (self.lo + self.hi) / 2.0
    }
    fn label(&self) -> String {
        self.names.join("+")
    }
}

/// The chosen lines from the previous periods, lowest first.
pub fn lines(levels: &[PeriodLevel], chosen: &[String]) -> Vec<Line> {
    let mut out: Vec<Line> = previous_only(levels)
        .flat_map(|l| l.prices())
        .filter(|(name, price)| {
            price.is_finite() && *price > 0.0 && chosen.iter().any(|c| c.eq_ignore_ascii_case(name))
        })
        .map(|(name, price)| Line { name, price })
        .collect();
    out.sort_by(|a, b| a.price.total_cmp(&b.price));
    // One line per name: the markup sends one previous period of each kind.
    out.dedup_by(|a, b| a.name == b.name);
    out
}

/// Clusters of at least `min_lines` lines, each line within `width` of the
/// next, lowest first.
pub fn clusters(lines: &[Line], width: f64, min_lines: u32) -> Vec<Cluster> {
    let mut out = Vec::new();
    let mut group: Vec<&Line> = Vec::new();
    let flush = |group: &mut Vec<&Line>, out: &mut Vec<Cluster>| {
        if group.len() >= min_lines.max(2) as usize {
            out.push(Cluster {
                lo: group[0].price,
                hi: group[group.len() - 1].price,
                names: group.iter().map(|l| l.name.clone()).collect(),
            });
        }
        group.clear();
    };
    for l in lines {
        if let Some(last) = group.last() {
            if l.price - last.price > width {
                flush(&mut group, &mut out);
            }
        }
        group.push(l);
    }
    flush(&mut group, &mut out);
    out
}

/// The cluster the last closed candle rejected, with the trade's side: it
/// came into the zone from one side (the candle before closed outside it) and
/// closed back out on that same side.
pub fn find<'a>(bars: &[Bar], zones: &'a [Cluster]) -> Option<(Side, &'a Cluster)> {
    let n = bars.len();
    if n < 2 {
        return None;
    }
    let (prev, last) = (&bars[n - 2], &bars[n - 1]);
    for z in zones {
        // Up into it from below, closed back below: sell.
        if prev.close < z.lo && last.high >= z.lo && last.close < z.lo {
            return Some((Side::Sell, z));
        }
        // Down into it from above, closed back above: buy.
        if prev.close > z.hi && last.low <= z.hi && last.close > z.hi {
            return Some((Side::Buy, z));
        }
    }
    None
}

/// The entry's signal: the side, why, and beyond the cluster (or the
/// candle's extreme, if further) as the stop anchor.
pub fn signal(
    bars: &[Bar],
    levels: &[PeriodLevel],
    chosen: &[String],
    width_atr: f64,
    min_lines: u32,
    atr: f64,
) -> Option<Signal> {
    if !(atr > 0.0) {
        return None;
    }
    let zones = clusters(&lines(levels, chosen), width_atr * atr, min_lines);
    let (side, z) = find(bars, &zones)?;
    let last = bars.last()?;
    let anchor = match side {
        Side::Sell => z.hi.max(last.high),
        Side::Buy => z.lo.min(last.low),
    };
    let way = match side {
        Side::Sell => "rejected",
        Side::Buy => "held",
    };
    Some(Signal {
        side,
        reason: format!("{way} the {} cluster", z.label()),
        stop_anchor: anchor,
        target: None,
    })
}

/// The target: the nearest cluster (its near edge) or single line the other
/// way from the entry, at least `min_distance` away.
pub fn target(
    levels: &[PeriodLevel],
    chosen: &[String],
    width_atr: f64,
    min_lines: u32,
    atr: f64,
    side: Side,
    entry: f64,
    min_distance: f64,
    aim: ClusterTarget,
) -> Option<f64> {
    let all = lines(levels, chosen);
    let ahead = |p: f64| (p - entry) * side.sign() >= min_distance.max(0.0);
    let nearest = |ps: &mut dyn Iterator<Item = f64>| {
        ps.filter(|p| ahead(*p))
            .min_by(|a, b| ((a - entry).abs()).total_cmp(&(b - entry).abs()))
    };
    if aim == ClusterTarget::NextCluster && atr > 0.0 {
        let zones = clusters(&all, width_atr * atr, min_lines);
        // The near edge of the next cluster: the first place its orders sit.
        let edge = |z: &Cluster| if side == Side::Buy { z.lo } else { z.hi };
        if let Some(t) = nearest(&mut zones.iter().map(edge)) {
            return Some(t);
        }
    }
    nearest(&mut all.iter().map(|l| l.price))
}

/// History the entry needs on `tf_seconds` candles: the month before the
/// one running, so every line exists.
pub fn bars_needed(chosen: &[String], tf_seconds: i64) -> usize {
    let month = chosen
        .iter()
        .any(|c| c.to_ascii_uppercase().starts_with("PM"));
    let week = chosen
        .iter()
        .any(|c| c.to_ascii_uppercase().starts_with("PW"));
    let days = if month {
        64
    } else if week {
        16
    } else {
        4
    };
    ((days * 86_400 / tf_seconds.max(60)) as usize + 60).min(5_000)
}

/// Why these settings would be refused, in plain words.
pub fn validate(chosen: &[String], width_atr: f64, min_lines: u32) -> Result<(), String> {
    if chosen.len() < 2 {
        return Err("level cluster: choose at least two lines".into());
    }
    if let Some(bad) = chosen
        .iter()
        .find(|c| !ALL_LINES.iter().any(|a| a.eq_ignore_ascii_case(c)))
    {
        return Err(format!("level cluster: unknown line {bad}"));
    }
    if !width_atr.is_finite() || width_atr <= 0.0 || width_atr > 5.0 {
        return Err("level cluster: width more than 0 and at most 5 ATR".into());
    }
    if min_lines < 2 || min_lines as usize > chosen.len() {
        return Err(
            "level cluster: at least 2 lines in a cluster, and no more than are chosen".into(),
        );
    }
    Ok(())
}

/// Which periods the chosen lines read.
pub fn periods(chosen: &[String]) -> Vec<Period> {
    let mut out = Vec::new();
    for (prefix, p) in [
        ("PD", Period::Day),
        ("PW", Period::Week),
        ("PM", Period::Month),
    ] {
        if chosen
            .iter()
            .any(|c| c.to_ascii_uppercase().starts_with(prefix))
        {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(t: i64, open: f64, high: f64, low: f64, close: f64) -> Bar {
        Bar {
            time: t,
            open,
            high,
            low,
            close,
            volume: 1.0,
        }
    }
    fn level(period: Period, high: f64, low: f64) -> PeriodLevel {
        PeriodLevel {
            period,
            current: false,
            start: 0,
            end: 1,
            high,
            low,
            mid: (high + low) / 2.0,
            high_taken: false,
            low_taken: false,
        }
    }
    /// PDH 2050, PDL 2010 (PDM 2030); PWH 2052, PWL 1990; PMH 2100, PML 1960 (PMM 2030).
    fn levels() -> Vec<PeriodLevel> {
        vec![
            level(Period::Day, 2050.0, 2010.0),
            level(Period::Week, 2052.0, 1990.0),
            level(Period::Month, 2100.0, 1960.0),
        ]
    }

    #[test]
    fn lines_near_each_other_form_clusters_and_lone_lines_do_not() {
        let ls = lines(&levels(), &default_lines());
        assert_eq!(ls.len(), 8, "{ls:?}");
        let zs = clusters(&ls, 5.0, 2);
        // PDM and PMM both 2030; PDH 2050 with PWH 2052.
        assert_eq!(zs.len(), 2, "{zs:?}");
        assert_eq!((zs[0].lo, zs[0].hi), (2030.0, 2030.0));
        assert_eq!(zs[1].names, vec!["PDH".to_string(), "PWH".to_string()]);
        assert_eq!((zs[1].lo, zs[1].hi), (2050.0, 2052.0));
        // three lines needed: none
        assert!(clusters(&ls, 5.0, 3).is_empty());
        // a running period is never a line
        let mut cur = levels();
        cur[1].current = true;
        assert!(
            lines(&cur, &default_lines())
                .iter()
                .all(|l| !l.name.starts_with("PW"))
        );
    }

    #[test]
    fn a_rejection_from_below_sells_and_from_above_buys() {
        let lv = levels();
        // up into 2050-2052 from below, closes back under 2050
        let bars = vec![
            bar(0, 2040.0, 2046.0, 2038.0, 2045.0),
            bar(1, 2045.0, 2053.0, 2044.0, 2047.0),
        ];
        let s = signal(&bars, &lv, &default_lines(), 0.5, 2, 10.0).unwrap();
        assert_eq!(s.side, Side::Sell);
        assert_eq!(s.stop_anchor, 2053.0);
        assert_eq!(s.reason, "rejected the PDH+PWH cluster");
        // target: the next cluster below, the 2030 one
        assert_eq!(
            target(
                &lv,
                &default_lines(),
                0.5,
                2,
                10.0,
                Side::Sell,
                2047.0,
                0.0,
                ClusterTarget::NextCluster
            ),
            Some(2030.0)
        );
        // down into 2030 from above, closes back above
        let bars = vec![
            bar(0, 2036.0, 2038.0, 2033.0, 2035.0),
            bar(1, 2035.0, 2036.0, 2028.0, 2034.0),
        ];
        let b = signal(&bars, &lv, &default_lines(), 0.5, 2, 10.0).unwrap();
        assert_eq!((b.side, b.stop_anchor), (Side::Buy, 2028.0));
        // the next cluster up starts at 2050
        assert_eq!(
            target(
                &lv,
                &default_lines(),
                0.5,
                2,
                10.0,
                Side::Buy,
                2034.0,
                0.0,
                ClusterTarget::NextCluster
            ),
            Some(2050.0)
        );
    }

    #[test]
    fn a_close_through_the_cluster_or_no_approach_is_no_signal() {
        let lv = levels();
        let through = vec![
            bar(0, 2040.0, 2046.0, 2038.0, 2045.0),
            bar(1, 2045.0, 2058.0, 2044.0, 2055.0),
        ];
        assert!(
            signal(&through, &lv, &default_lines(), 0.5, 2, 10.0).is_none(),
            "closed beyond: a break, not a rejection"
        );
        let inside = vec![
            bar(0, 2049.0, 2051.0, 2048.0, 2051.0),
            bar(1, 2051.0, 2053.0, 2044.0, 2047.0),
        ];
        assert!(
            signal(&inside, &lv, &default_lines(), 0.5, 2, 10.0).is_none(),
            "already in the zone: no approach"
        );
        let short = vec![
            bar(0, 2040.0, 2046.0, 2038.0, 2045.0),
            bar(1, 2045.0, 2049.0, 2044.0, 2047.0),
        ];
        assert!(
            signal(&short, &lv, &default_lines(), 0.5, 2, 10.0).is_none(),
            "never reached it"
        );
        assert!(
            signal(&short, &lv, &default_lines(), 0.5, 2, 0.0).is_none(),
            "no ATR, no clusters"
        );
    }

    #[test]
    fn next_line_and_a_minimum_distance_pick_the_target() {
        let lv = levels();
        // next single line below 2047 is PDM/PMM 2030; with 20 minimum it is PDL 2010
        assert_eq!(
            target(
                &lv,
                &default_lines(),
                0.5,
                2,
                10.0,
                Side::Sell,
                2047.0,
                0.0,
                ClusterTarget::NextLine
            ),
            Some(2030.0)
        );
        assert_eq!(
            target(
                &lv,
                &default_lines(),
                0.5,
                2,
                10.0,
                Side::Sell,
                2047.0,
                20.0,
                ClusterTarget::NextLine
            ),
            Some(2010.0)
        );
        // no cluster that far: falls back to the next line
        assert_eq!(
            target(
                &lv,
                &default_lines(),
                0.5,
                2,
                10.0,
                Side::Sell,
                2047.0,
                20.0,
                ClusterTarget::NextCluster
            ),
            Some(2010.0)
        );
        // nothing beyond: none
        assert_eq!(
            target(
                &lv,
                &default_lines(),
                0.5,
                2,
                10.0,
                Side::Buy,
                2101.0,
                0.0,
                ClusterTarget::NextCluster
            ),
            None
        );
    }

    #[test]
    fn settings_are_checked_and_history_covers_the_month() {
        assert!(validate(&default_lines(), 0.5, 2).is_ok());
        assert!(validate(&["PDH".into()], 0.5, 2).is_err());
        assert!(validate(&["PDH".into(), "PXX".into()], 0.5, 2).is_err());
        assert!(validate(&default_lines(), 0.0, 2).is_err());
        assert!(validate(&default_lines(), 0.5, 1).is_err());
        assert!(validate(&["PDH".into(), "PWH".into()], 0.5, 3).is_err());
        assert!(bars_needed(&default_lines(), 3600) >= 64 * 24);
        assert_eq!(
            periods(&default_lines()),
            vec![Period::Day, Period::Week, Period::Month]
        );
    }
}
