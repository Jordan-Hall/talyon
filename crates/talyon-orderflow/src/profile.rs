//! Volume profile: volume per price over a range of bars, its point of
//! control and value area, and the developing point of control bar by bar.
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::fixed::floor_to;
use crate::footprint::BarView;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRow {
    pub price: i64,
    pub buy: i64,
    pub sell: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub tick: i64,
    /// Ascending price.
    pub rows: Vec<ProfileRow>,
    pub total: i64,
    /// Most traded price (the lowest one on a tie).
    pub poc: Option<i64>,
    /// Value area: the smallest band around the point of control holding
    /// `value_area_pct` of the volume, grown a level at a time towards the
    /// side with more volume in its next two levels.
    pub val: Option<i64>,
    pub vah: Option<i64>,
}

/// A profile over `bars` on `tick` (a multiple of the bars' own tick).
pub fn build(bars: &[BarView], tick: i64, value_area_pct: u32) -> Profile {
    let tick = tick.max(1);
    let mut m: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
    for b in bars {
        for c in &b.levels {
            let e = m.entry(floor_to(c.price, tick)).or_default();
            e.0 += c.buy;
            e.1 += c.sell;
        }
    }
    let rows: Vec<ProfileRow> = m
        .into_iter()
        .map(|(price, (buy, sell))| ProfileRow { price, buy, sell })
        .collect();
    from_rows(rows, tick, value_area_pct)
}

pub fn from_rows(rows: Vec<ProfileRow>, tick: i64, value_area_pct: u32) -> Profile {
    let vol = |r: &ProfileRow| r.buy + r.sell;
    let total: i64 = rows.iter().map(vol).sum();
    if total <= 0 {
        return Profile {
            tick,
            rows,
            total: 0,
            poc: None,
            val: None,
            vah: None,
        };
    }
    let mut poc_i = 0;
    for (i, r) in rows.iter().enumerate() {
        if vol(r) > vol(&rows[poc_i]) {
            poc_i = i;
        }
    }
    let target = ((total as i128 * value_area_pct.min(100) as i128 + 99) / 100) as i64;
    let (mut lo, mut hi) = (poc_i, poc_i);
    let mut acc = vol(&rows[poc_i]);
    while acc < target && (lo > 0 || hi + 1 < rows.len()) {
        let up: i64 = rows[hi + 1..].iter().take(2).map(vol).sum();
        let down: i64 = rows[..lo].iter().rev().take(2).map(vol).sum();
        // Grow towards the bigger pair; on a tie, upwards.
        if hi + 1 < rows.len() && (up >= down || lo == 0) {
            let n = (rows.len() - 1 - hi).min(2);
            for _ in 0..n {
                hi += 1;
                acc += vol(&rows[hi]);
            }
        } else {
            let n = lo.min(2);
            for _ in 0..n {
                lo -= 1;
                acc += vol(&rows[lo]);
            }
        }
    }
    let poc = Some(rows[poc_i].price);
    let (val, vah) = (Some(rows[lo].price), Some(rows[hi].price));
    Profile {
        tick,
        rows,
        total,
        poc,
        val,
        vah,
    }
}

/// Value area and point of control of one finished session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionLevels {
    pub day_start: i64,
    pub poc: i64,
    pub vah: i64,
    pub val: i64,
    /// No bar of any later session has traded through `poc`.
    pub naked: bool,
}

/// The price range a bar covered: its own high and low, else its cells'.
fn bar_range(b: &BarView) -> Option<(i64, i64)> {
    match (b.low, b.high) {
        (Some(l), Some(h)) => Some((l, h)),
        _ => {
            let lo = b.levels.iter().map(|c| c.price).min()?;
            let hi = b.levels.iter().map(|c| c.price).max()?;
            Some((lo, hi))
        }
    }
}

/// POC / VAH / VAL of every COMPLETE session in `bars` (time order), oldest
/// first. Sessions are `[day_start, day_start + session_ms)` with
/// `day_start = floor((t - offset_ms) / session_ms) * session_ms + offset_ms`.
/// The session holding the newest bar is still running and is never returned.
/// A level is naked while no bar in a later session has touched its POC.
pub fn session_levels(bars: &[BarView], session_ms: i64, offset_ms: i64) -> Vec<SessionLevels> {
    let mut out = Vec::new();
    if session_ms <= 0 || bars.is_empty() {
        return out;
    }
    let start_of = |t: i64| (t - offset_ms).div_euclid(session_ms) * session_ms + offset_ms;
    let mut i = 0;
    while i < bars.len() {
        let day = start_of(bars[i].start_ms);
        let mut j = i;
        while j < bars.len() && start_of(bars[j].start_ms) == day {
            j += 1;
        }
        if j >= bars.len() {
            break;
        } // the running session
        let tick = bars[i..j].iter().map(|b| b.tick).max().unwrap_or(1).max(1);
        let p = build(&bars[i..j], tick, 70);
        if let (Some(poc), Some(vah), Some(val)) = (p.poc, p.vah, p.val) {
            let naked = !bars[j..]
                .iter()
                .filter_map(bar_range)
                .any(|(lo, hi)| lo <= poc && poc <= hi);
            out.push(SessionLevels {
                day_start: day,
                poc,
                vah,
                val,
                naked,
            });
        }
        i = j;
    }
    out
}

/// The point of control after each bar (the developing POC).
pub fn developing_poc(bars: &[BarView], tick: i64) -> Vec<Option<i64>> {
    let tick = tick.max(1);
    let mut m: BTreeMap<i64, i64> = BTreeMap::new();
    let mut out = Vec::with_capacity(bars.len());
    let mut best: Option<(i64, i64)> = None; // (volume, price)
    for b in bars {
        for c in &b.levels {
            let p = floor_to(c.price, tick);
            let e = m.entry(p).or_default();
            *e += c.buy + c.sell;
            let v = *e;
            best = match best {
                Some((bv, bp)) if bv > v || (bv == v && bp < p) => Some((bv, bp)),
                _ => Some((v, p)),
            };
        }
        out.push(best.map(|(_, p)| p));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::footprint::FpCell;
    use alloc::vec;

    fn bar(levels: Vec<(i64, i64, i64)>) -> BarView {
        BarView {
            start_ms: 0,
            dur_ms: 60_000,
            tick: 1,
            open: None,
            high: None,
            low: None,
            close: None,
            buy: 0,
            sell: 0,
            delta: 0,
            cvd: 0,
            trades: 0,
            levels: levels
                .into_iter()
                .map(|(price, buy, sell)| FpCell { price, buy, sell })
                .collect(),
        }
    }

    #[test]
    fn poc_and_value_area() {
        // volumes at 1..=7: 5, 10, 20, 40, 15, 5, 5 (total 100); 70 % = 70.
        let b = bar(vec![
            (1, 5, 0),
            (2, 5, 5),
            (3, 10, 10),
            (4, 20, 20),
            (5, 10, 5),
            (6, 0, 5),
            (7, 5, 0),
        ]);
        let p = build(&[b], 1, 70);
        assert_eq!(p.total, 100);
        assert_eq!(p.poc, Some(4));
        // From 4 (40): up pair 5,6 = 20, down pair 3,2 = 30 → take 3,2 (70).
        assert_eq!((p.val, p.vah), (Some(2), Some(4)));
    }

    #[test]
    fn coarser_tick_and_empty() {
        let b = bar(vec![(10, 1, 0), (11, 1, 0), (25, 0, 1)]);
        let p = build(&[b], 10, 70);
        assert_eq!(
            p.rows,
            vec![
                ProfileRow {
                    price: 10,
                    buy: 2,
                    sell: 0
                },
                ProfileRow {
                    price: 20,
                    buy: 0,
                    sell: 1
                }
            ]
        );
        assert_eq!(p.poc, Some(10));
        let e = build(&[], 1, 70);
        assert_eq!((e.poc, e.val, e.vah, e.total), (None, None, None, 0));
    }

    #[test]
    fn session_levels_only_returns_the_complete_session() {
        let first = sbar(
            0,
            1,
            7,
            vec![
                (1, 5, 0),
                (2, 5, 5),
                (3, 10, 10),
                (4, 20, 20),
                (5, 10, 5),
                (6, 0, 5),
                (7, 5, 0),
            ],
        );
        let running = sbar(1000, 9, 9, vec![(9, 1, 0)]);
        let l = session_levels(&[first, running], 1000, 0);
        assert_eq!(
            l,
            vec![SessionLevels {
                day_start: 0,
                poc: 4,
                vah: 4,
                val: 2,
                naked: true
            }]
        );
    }

    #[test]
    fn session_levels_naked_until_revisited() {
        let s0 = sbar(
            0,
            1,
            7,
            vec![
                (1, 5, 0),
                (2, 5, 5),
                (3, 10, 10),
                (4, 20, 20),
                (5, 10, 5),
                (6, 0, 5),
                (7, 5, 0),
            ],
        );
        let s1 = sbar(1000, 20, 21, vec![(20, 10, 0), (21, 1, 0)]);
        let s2 = sbar(2000, 3, 6, vec![(5, 1, 0)]);
        let l = session_levels(&[s0, s1, s2], 1000, 0);
        assert_eq!(l.len(), 2);
        assert_eq!(
            (l[0].day_start, l[0].poc, l[0].naked),
            (0, 4, false),
            "session three traded through 4"
        );
        assert_eq!(
            (l[1].day_start, l[1].poc, l[1].vah, l[1].val, l[1].naked),
            (1000, 20, 20, 20, true)
        );
    }

    #[test]
    fn session_levels_offset_moves_the_boundary() {
        let bars = [
            sbar(1000, 5, 5, vec![(5, 10, 0)]),
            sbar(1400, 5, 5, vec![(5, 5, 0)]),
            sbar(1600, 8, 8, vec![(8, 1, 0)]),
        ];
        assert!(
            session_levels(&bars, 1000, 0).is_empty(),
            "all three bars are one running session"
        );
        let l = session_levels(&bars, 1000, 500);
        assert_eq!(
            l,
            vec![SessionLevels {
                day_start: 500,
                poc: 5,
                vah: 5,
                val: 5,
                naked: true
            }]
        );
    }

    #[test]
    fn session_levels_empty_input() {
        assert!(session_levels(&[], 1000, 0).is_empty());
    }

    fn sbar(t: i64, low: i64, high: i64, levels: Vec<(i64, i64, i64)>) -> BarView {
        BarView {
            start_ms: t,
            dur_ms: 100,
            tick: 1,
            open: None,
            high: Some(high),
            low: Some(low),
            close: None,
            buy: 0,
            sell: 0,
            delta: 0,
            cvd: 0,
            trades: 0,
            levels: levels
                .into_iter()
                .map(|(price, buy, sell)| FpCell { price, buy, sell })
                .collect(),
        }
    }

    #[test]
    fn developing_poc_moves_with_volume() {
        let bars = [
            bar(vec![(1, 5, 0)]),
            bar(vec![(2, 3, 0)]),
            bar(vec![(2, 3, 0)]),
        ];
        assert_eq!(developing_poc(&bars, 1), vec![Some(1), Some(1), Some(2)]);
    }
}
