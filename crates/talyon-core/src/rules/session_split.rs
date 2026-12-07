//! B2: "Split by session". One copy of a strategy per market session, each
//! with its own painted UK hours and its own stop, target and risk to tune.
//! The copies are listed under the original (`Strategy::split_from`), start
//! off, and are backtested together on one account ([`super::strategy::backtest_group`]),
//! never holding more than the original's `max_positions` at once. Live, the
//! engine counts every sibling's positions against that same limit.

use super::strategy::{Session, Strategy};

/// The sessions a strategy is split into: key, name, and the blocks of the
/// UK hours grid (see [`super::strategy::UK_BLOCKS`]) each covers. Together
/// they cover the whole day once.
pub const SPLIT_SESSIONS: [(&str, &str, u8); 4] = [
    ("asia", "Asia", 0b1_0001),
    ("london", "London", 0b0_0010),
    ("overlap", "London and New York", 0b0_0100),
    ("new-york", "New York", 0b0_1000),
];

/// The UK hours a strategy trades, as a grid: its painted hours, or every
/// block of each day it trades when it keeps a broker-clock window.
fn base_hours(s: &Session) -> [u8; 7] {
    s.uk_hours.unwrap_or_else(|| {
        let any_day = s.days.iter().any(|d| *d);
        std::array::from_fn(|d| if !any_day || s.days[d] { 0b1_1111 } else { 0 })
    })
}

/// What [`split`] made: the copies, and anything the owner should know.
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    pub copies: Vec<Strategy>,
    pub notes: Vec<String>,
}

/// The session copies of `original`, given every strategy saved (`all`).
/// Each copy keeps every setting of the original, with the hours narrowed
/// to its session; sessions the original never trades in are skipped.
/// Refused, in plain words, for a copy, or when copies already exist.
pub fn split(original: &Strategy, all: &[Strategy]) -> Result<Split, String> {
    if !original.split_from.is_empty() {
        return Err("This is already a session copy. Split the original instead.".into());
    }
    if all.iter().any(|s| s.split_from == original.id) {
        return Err(
            "This strategy is already split by session. Delete its copies to split it again."
                .into(),
        );
    }
    let base = base_hours(&original.session);
    let mut notes = Vec::new();
    if original.session.uk_hours.is_none()
        && original.session.start_minute != original.session.end_minute
    {
        notes.push("Its hours were set on the broker's clock. Each copy now uses UK hours for its session instead.".into());
    }
    let mut copies = Vec::new();
    for (key, label, blocks) in SPLIT_SESSIONS {
        let hours: [u8; 7] = std::array::from_fn(|d| base[d] & blocks);
        if hours.iter().all(|h| *h == 0) {
            continue;
        }
        let id = format!("{}-{key}", original.id);
        if all.iter().any(|s| s.id == id) {
            return Err(format!("A strategy called {id} already exists."));
        }
        copies.push(Strategy {
            id,
            name: format!("{} · {label}", original.name),
            enabled: false,
            alert: false,
            evidence: None,
            split_from: original.id.clone(),
            session: Session {
                uk_hours: Some(hours),
                ..original.session
            },
            ..original.clone()
        });
    }
    if copies.len() < 2 {
        return Err(
            "This strategy trades in only one session, so there is nothing to split.".into(),
        );
    }
    Ok(Split { copies, notes })
}

/// The original and its copies, the original first (the group a backtest
/// runs together). Copies whose original is gone are a group of their own.
pub fn group_of<'a>(id: &str, all: &'a [Strategy]) -> Vec<&'a Strategy> {
    let root = all
        .iter()
        .find(|s| s.id == id)
        .map(|s| {
            if s.split_from.is_empty() {
                s.id.as_str()
            } else {
                s.split_from.as_str()
            }
        })
        .unwrap_or(id);
    let mut out: Vec<&Strategy> = all.iter().filter(|s| s.id == root).collect();
    out.extend(all.iter().filter(|s| s.split_from == root));
    out
}

/// The ids whose open positions count against `st`'s limit live: itself
/// and, for a split strategy, every sibling copy (not the original, which
/// trades all day and keeps its own limit).
pub fn shares_limit_with<'a>(st: &'a Strategy, all: &'a [Strategy]) -> Vec<&'a str> {
    if st.split_from.is_empty() {
        return vec![st.id.as_str()];
    }
    all.iter()
        .filter(|s| s.id == st.id || s.split_from == st.split_from)
        .map(|s| s.id.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::structure::{StructureEvent, StructureKind};
    use crate::markup::{Bias, Markup};
    use crate::model::Bar;
    use crate::model::SymbolSpec;
    use crate::rules::strategy::{BacktestOptions, StopMode, backtest_group, uk_block};

    fn original() -> Strategy {
        Strategy {
            id: "bos".into(),
            name: "Break".into(),
            enabled: true,
            alert: true,
            risk_pct: 1.0,
            tp_r: 1.0,
            max_positions: 1,
            with_bias_only: false,
            cooldown_bars: 0,
            stop: StopMode::Pips { pips: 60.0 },
            session: Session {
                start_minute: 0,
                end_minute: 0,
                days: [true; 7],
                uk_hours: None,
            },
            ..Default::default()
        }
    }

    #[test]
    fn a_split_makes_one_copy_per_session_off_and_grouped_under_the_original() {
        let o = original();
        let s = split(&o, std::slice::from_ref(&o)).unwrap();
        assert_eq!(
            s.copies.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["bos-asia", "bos-london", "bos-overlap", "bos-new-york"]
        );
        assert_eq!(s.copies[1].name, "Break · London");
        assert!(
            s.copies
                .iter()
                .all(|c| !c.enabled && !c.alert && c.split_from == "bos" && c.evidence.is_none())
        );
        // Together the copies cover exactly the original's hours, once.
        for d in 0..7 {
            let union = s.copies.iter().fold(0u8, |m, c| {
                let h = c.session.uk_hours.unwrap()[d];
                assert_eq!(m & h, 0);
                m | h
            });
            assert_eq!(union, 0b1_1111);
        }
        assert!(
            s.notes.is_empty(),
            "an all-day window means the same in UK hours"
        );
        // Not twice, and not a copy.
        let mut all = vec![o.clone()];
        all.extend(s.copies.clone());
        assert!(split(&o, &all).unwrap_err().contains("already split"));
        assert!(
            split(&s.copies[0], &all)
                .unwrap_err()
                .contains("already a session copy")
        );
        assert_eq!(group_of("bos-london", &all).len(), 5);
        assert_eq!(group_of("bos", &all)[0].id, "bos");
        assert_eq!(shares_limit_with(&s.copies[0], &all).len(), 4);
        assert_eq!(shares_limit_with(&o, &all), vec!["bos"]);
    }

    #[test]
    fn a_split_keeps_only_the_sessions_the_original_trades() {
        // London and the overlap, weekdays only.
        let day = 0b0_0110u8;
        let o = Strategy {
            session: Session {
                uk_hours: Some([day, day, day, day, day, 0, 0]),
                ..original().session
            },
            ..original()
        };
        let s = split(&o, &[]).unwrap();
        assert_eq!(s.copies.len(), 2);
        assert_eq!(s.copies[0].session.uk_hours, Some([2, 2, 2, 2, 2, 0, 0]));
        // One session only: nothing to split.
        let one = Strategy {
            session: Session {
                uk_hours: Some([2; 7]),
                ..o.session
            },
            ..o.clone()
        };
        assert!(split(&one, &[]).is_err());
        // A broker-clock window is noted.
        let window = Strategy {
            session: Session {
                start_minute: 480,
                end_minute: 1020,
                ..original().session
            },
            ..original()
        };
        assert_eq!(split(&window, &[]).unwrap().notes.len(), 1);
    }

    // Monday 12 Jan 2026 00:00 UTC (winter: UK time is UTC).
    const MONDAY: i64 = 1_768_176_000;

    #[test]
    fn a_split_group_never_holds_more_than_the_limit_and_each_copy_keeps_to_its_hours() {
        // A week of hourly gold candles on a fixed zig-zag: a break signal on
        // every candle, a 6 dollar stop and target, so trades close within a
        // few candles and entries collide across sessions.
        let bars: Vec<Bar> = (0..24 * 7)
            .map(|i| {
                let wave = [0.0, 4.0, 9.0, 5.0, 1.0, -4.0, -8.0, -3.0];
                let c = 2000.0 + wave[i % 8] + (i / 8) as f64 * 0.5;
                let o = 2000.0 + wave[(i + 7) % 8] + (i / 8) as f64 * 0.5;
                Bar {
                    time: MONDAY + i as i64 * 3600,
                    open: o,
                    high: o.max(c) + 1.5,
                    low: o.min(c) - 1.5,
                    close: c,
                    volume: 1.0,
                }
            })
            .collect();
        let markup_at = |w: &[Bar]| {
            let i = w.len() - 1;
            Markup {
                symbol: "XAUUSD".into(),
                timeframe: "H1".into(),
                atr: 4.0,
                swings: vec![],
                trend_lines: vec![],
                levels: vec![],
                gaps: vec![],
                structure: vec![StructureEvent {
                    index: i,
                    time: w[i].time,
                    price: w[i].low,
                    bullish: w[i].close >= w[i].open,
                    kind: StructureKind::Bos,
                }],
                fib: None,
                sessions: vec![],
                periods: vec![],
                bias: Bias {
                    direction: "ranging".into(),
                    strength: 0.5,
                    summary: String::new(),
                },
            }
        };
        let o = original();
        let copies = split(&o, &[]).unwrap().copies;
        for cap in [1u32, 2] {
            let opts = BacktestOptions {
                max_trades: usize::MAX,
                ..Default::default()
            };
            let g = backtest_group(
                &copies,
                cap,
                &o.session,
                "XAUUSD",
                "H1",
                &bars,
                &SymbolSpec::xauusd(),
                markup_at,
                0,
                1,
                &opts,
            );
            assert!(
                g.combined.trades > 10,
                "the fixture trades: {}",
                g.combined.trades
            );
            assert!(g.peak_open <= cap, "peak {} over {cap}", g.peak_open);
            // Rebuilt from the trade list: never more than the limit open at once.
            let spans: Vec<(i64, i64)> = g
                .combined
                .sample
                .iter()
                .map(|t| {
                    (
                        t.entry_time,
                        if t.outcome == "open" {
                            i64::MAX
                        } else {
                            t.exit_time
                        },
                    )
                })
                .collect();
            for (at, _) in &spans {
                let open = spans.iter().filter(|(a, b)| a <= at && at < b).count();
                assert!(
                    open as u32 <= cap,
                    "{open} open at {at} with a limit of {cap}"
                );
            }
            // Each copy signals only inside its own UK hours.
            for t in &g.combined.sample {
                let c = copies
                    .iter()
                    .find(|c| c.id == t.strategy)
                    .expect("every trade names its copy");
                let (day, block) = uk_block(t.time);
                assert!(
                    c.session.uk_hours.unwrap()[day] & (1 << block) != 0,
                    "{} traded at {} (block {block})",
                    c.id,
                    t.time
                );
            }
            assert!(
                copies
                    .iter()
                    .filter(|c| g.combined.sample.iter().any(|t| t.strategy == c.id))
                    .count()
                    >= 3,
                "most sessions trade"
            );
            assert_eq!(g.parts.len(), 4);
            assert_eq!(
                g.parts.iter().map(|p| p.trades).sum::<usize>(),
                g.combined.trades
            );
            if cap == 1 {
                assert!(
                    g.parts
                        .iter()
                        .any(|p| p.blocked.get("MaxPositions").copied().unwrap_or(0) > 0),
                    "the shared limit refused some entries"
                );
            }
        }
    }
}
