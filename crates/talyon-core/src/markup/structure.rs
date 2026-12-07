//! Market structure from the swing sequence.
//!
//! * **BOS** (break of structure): a close beyond the most recent swing in the
//!   direction of the prevailing trend.
//! * **CHoCH** (change of character): the first close beyond the most recent
//!   opposing swing, i.e. against the prevailing trend.
//! * **MSS** (market structure shift): the first BOS in the new direction after
//!   a CHoCH, confirming the reversal.
//!
//! A swing is only considered "known" once its confirming bars have printed,
//! so labels never use information from the future.

use super::swings::Swing;
use crate::model::Bar;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StructureKind {
    Bos,
    Choch,
    Mss,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StructureEvent {
    pub index: usize,
    pub time: i64,
    /// The swing price that was broken.
    pub price: f64,
    pub bullish: bool,
    pub kind: StructureKind,
}

#[derive(Clone, Copy, PartialEq)]
enum Trend {
    None,
    Up,
    Down,
}

pub fn structure(bars: &[Bar], swings: &[Swing]) -> Vec<StructureEvent> {
    let mut out = Vec::new();
    if bars.is_empty() || swings.is_empty() {
        return out;
    }
    // Confirmation lag: a swing at index i is visible from the first swing's
    // "right" width on; approximate with the gap to the next bar the detector
    // would need, which is the same for all swings (use 3 as the default).
    let lag = 3usize;
    let mut next_swing = 0usize;
    let mut last_high: Option<(f64, usize)> = None;
    let mut last_low: Option<(f64, usize)> = None;
    let mut trend = Trend::None;
    let mut awaiting_mss: Option<bool> = None; // Some(bullish) after a CHoCH

    for (i, bar) in bars.iter().enumerate() {
        while next_swing < swings.len() && swings[next_swing].index + lag <= i {
            let s = &swings[next_swing];
            if s.high {
                last_high = Some((s.price, s.index));
            } else {
                last_low = Some((s.price, s.index));
            }
            next_swing += 1;
        }
        if let Some((h_price, _)) = last_high {
            if bar.close > h_price {
                let (kind, new_trend) = match trend {
                    Trend::Down => (StructureKind::Choch, Trend::Up),
                    _ => (
                        if awaiting_mss == Some(true) {
                            StructureKind::Mss
                        } else {
                            StructureKind::Bos
                        },
                        Trend::Up,
                    ),
                };
                awaiting_mss = match kind {
                    StructureKind::Choch => Some(true),
                    _ => None,
                };
                trend = new_trend;
                out.push(StructureEvent {
                    index: i,
                    time: bar.time,
                    price: h_price,
                    bullish: true,
                    kind,
                });
                last_high = None;
                continue;
            }
        }
        if let Some((l_price, _)) = last_low {
            if bar.close < l_price {
                let (kind, new_trend) = match trend {
                    Trend::Up => (StructureKind::Choch, Trend::Down),
                    _ => (
                        if awaiting_mss == Some(false) {
                            StructureKind::Mss
                        } else {
                            StructureKind::Bos
                        },
                        Trend::Down,
                    ),
                };
                awaiting_mss = match kind {
                    StructureKind::Choch => Some(false),
                    _ => None,
                };
                trend = new_trend;
                out.push(StructureEvent {
                    index: i,
                    time: bar.time,
                    price: l_price,
                    bullish: false,
                    kind,
                });
                last_low = None;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::swings::swings;
    use crate::markup::testbars::*;

    #[test]
    fn uptrend_then_reversal_gives_bos_choch_mss() {
        // rising zigzag (BOS x N), then a falling zigzag (CHoCH, then MSS, then BOS)
        let mut path = zigzag(100.0, 1.0, 6, 3, 4);
        let top = *path.last().unwrap();
        let down = zigzag(top, 1.0, 3, 6, 4);
        path.extend_from_slice(&down[1..]);
        let bars = from_path(&path);
        let sw = swings(&bars, 2, 2);
        let ev = structure(&bars, &sw);
        let kinds: Vec<(StructureKind, bool)> = ev.iter().map(|e| (e.kind, e.bullish)).collect();
        assert!(kinds.contains(&(StructureKind::Bos, true)), "{kinds:?}");
        let choch = ev
            .iter()
            .position(|e| e.kind == StructureKind::Choch && !e.bullish)
            .expect("bearish CHoCH");
        let mss = ev
            .iter()
            .position(|e| e.kind == StructureKind::Mss && !e.bullish)
            .expect("bearish MSS");
        assert!(mss > choch);
        assert!(ev[choch].index > ev[0].index);
        // no lookahead: every event index is after the swing it broke plus lag
        for e in &ev {
            let s = sw
                .iter()
                .find(|s| (s.price - e.price).abs() < 1e-9 && s.index < e.index)
                .unwrap();
            assert!(e.index >= s.index + 3);
        }
    }
}
