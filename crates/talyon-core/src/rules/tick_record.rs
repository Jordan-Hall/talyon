//! Keeps the ticks the desk streams in the tick store (`ticks`), so the
//! backtest can later walk them ("Real ticks"). Off by default (the
//! `record_ticks` setting, with a `tick_store` folder).
//!
//! The tick path pays one atomic load when off, and when on a `try_send` of
//! the tick into a bounded queue: no lock, no disk, no waiting. A full queue
//! drops the tick and counts it. One background thread owns everything else:
//! it holds each market's current broker day in memory and, when the day
//! turns, writes it as a day file, but only when the day was recorded whole
//! (recording since before the day began, with nothing dropped and no long
//! silence) and the store has no file for that day yet. A part day is never
//! written: in the store a file means the whole day is there.

use super::ticks::{DayDescriptor, Tick, TickStore};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};

/// Ticks the queue holds before new ones are dropped.
pub const QUEUE: usize = 65_536;
/// A silence this long inside one broker day means ticks were missed (a lost
/// connection): that day is not written.
pub const MAX_SILENCE_MS: i64 = 30 * 60 * 1000;
/// The longest quiet spell across a day's turn that is still the market's
/// daily break.
pub const MAX_TURN_SILENCE_MS: i64 = 2 * 3600 * 1000;

enum Msg {
    /// Start recording into this store (`None`: stop; days held are dropped).
    Store(Option<PathBuf>),
    /// A tick in UTC, and the broker clock's offset from UTC in seconds.
    Tick {
        symbol: String,
        tick: Tick,
        offset: i64,
    },
    /// Write what is due and answer (tests).
    #[cfg(test)]
    Sync(SyncSender<()>),
}

/// See the module docs. One per engine.
#[derive(Default)]
pub struct TickRecorder {
    on: AtomicBool,
    dropped: std::sync::Arc<AtomicU64>,
    tx: OnceLock<SyncSender<Msg>>,
}

impl std::fmt::Debug for TickRecorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TickRecorder")
            .field("on", &self.on.load(Ordering::Relaxed))
            .field("dropped", &self.dropped())
            .finish()
    }
}

impl TickRecorder {
    /// Records into `store` from now on, or stops with `None`. Cheap to call
    /// on every settings save.
    pub fn configure(&self, store: Option<PathBuf>) {
        let on = store.is_some();
        if !on && self.tx.get().is_none() {
            return;
        }
        let tx = self.tx.get_or_init(|| {
            let (tx, rx) = sync_channel(QUEUE);
            let dropped = std::sync::Arc::clone(&self.dropped);
            let _ = std::thread::Builder::new()
                .name("gd-tick-record".into())
                .spawn(move || writer(rx, dropped));
            tx
        });
        // Blocking here is fine: settings saves are not on the tick path.
        let _ = tx.send(Msg::Store(store));
        self.on.store(on, Ordering::Release);
    }

    /// The tick path's call: never blocks, never touches the disk.
    #[inline]
    pub fn record(&self, symbol: &str, tick: Tick, offset_seconds: i64) {
        if !self.on.load(Ordering::Acquire) {
            return;
        }
        let Some(tx) = self.tx.get() else { return };
        match tx.try_send(Msg::Tick {
            symbol: symbol.to_string(),
            tick,
            offset: offset_seconds,
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Ticks dropped because the queue was full.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    fn sync(&self) {
        let (tx, rx) = sync_channel(1);
        if let Some(q) = self.tx.get() {
            let _ = q.send(Msg::Sync(tx));
            let _ = rx.recv();
        }
    }
}

/// One market's day being recorded.
struct Day {
    day: i64,
    ticks: Vec<Tick>,
    /// Recorded from before the day began, nothing missed so far.
    whole: bool,
}

fn writer(rx: Receiver<Msg>, dropped: std::sync::Arc<AtomicU64>) {
    let mut seen_dropped = dropped.load(Ordering::Relaxed);
    let mut store: Option<TickStore> = None;
    let mut days: HashMap<String, Day> = HashMap::new();
    // Days are only whole when recording began before them: the first day
    // each market is seen is never written.
    while let Ok(msg) = rx.recv() {
        match msg {
            Msg::Store(next) => {
                days.clear();
                store = next.map(TickStore::new);
            }
            Msg::Tick {
                symbol,
                tick,
                offset,
            } => {
                let Some(store) = store.as_ref() else {
                    continue;
                };
                // A tick dropped on the way: no day held now is whole.
                let now_dropped = dropped.load(Ordering::Relaxed);
                if now_dropped != seen_dropped {
                    seen_dropped = now_dropped;
                    for d in days.values_mut() {
                        d.whole = false;
                    }
                }
                let broker_ms = tick.time_ms + offset * 1000;
                let day = broker_ms.div_euclid(86_400_000);
                let at = Tick {
                    time_ms: broker_ms,
                    ..tick
                };
                match days.get_mut(&symbol) {
                    None => {
                        days.insert(
                            symbol,
                            Day {
                                day,
                                ticks: vec![at],
                                whole: false,
                            },
                        );
                    }
                    Some(d) if day == d.day => {
                        let last = d.ticks.last().map_or(broker_ms, |t| t.time_ms);
                        if broker_ms < last {
                            continue;
                        } // out of order: keep the file sorted
                        if broker_ms - last > MAX_SILENCE_MS {
                            d.whole = false;
                        }
                        if d.ticks.len() >= super::ticks::MAX_DAY_TICKS {
                            d.whole = false;
                        } else {
                            d.ticks.push(at);
                        }
                    }
                    Some(d) if day > d.day => {
                        // A long silence across the turn (beyond the daily
                        // break, and not a closed weekend) means both days lost ticks.
                        let last = d.ticks.last().map_or(broker_ms, |t| t.time_ms);
                        let closed = weekend_between(d.day, day);
                        let silent = !closed && broker_ms - last > MAX_TURN_SILENCE_MS;
                        let next = Day {
                            day,
                            ticks: vec![at],
                            whole: (day == d.day + 1 || closed) && !silent,
                        };
                        let mut done = std::mem::replace(d, next);
                        if silent {
                            done.whole = false;
                        }
                        if done.whole
                            && !done.ticks.is_empty()
                            && !store.day_path(&symbol, done.day).exists()
                        {
                            if let Err(e) = store.save_day(
                                &symbol,
                                done.day,
                                &done.ticks,
                                DayDescriptor::default(),
                            ) {
                                tracing::warn!(target: "talyon_core::ticks", "recording {symbol}: {e}");
                            }
                        }
                    }
                    Some(_) => {} // an older day: ignore
                }
            }
            #[cfg(test)]
            Msg::Sync(done) => {
                let _ = done.send(());
            }
        }
    }
}

/// Whether every day strictly between `a` and `b` (days since 1970) is a
/// Saturday or Sunday: a market closed for the weekend missed nothing.
fn weekend_between(a: i64, b: i64) -> bool {
    // 1 Jan 1970 was a Thursday: day 2 is a Saturday.
    (a + 1..b).all(|d| matches!((d + 4).rem_euclid(7), 0 | 6))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("gd-tick-record-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        p
    }
    const DAY: i64 = 86_400_000;
    // Monday 12 Jan 2026 00:00 UTC, in days since 1970.
    const MON: i64 = 20_465;

    #[test]
    fn off_by_default_and_without_a_store_nothing_is_kept() {
        let r = TickRecorder::default();
        r.record(
            "XAUUSD",
            Tick {
                time_ms: 0,
                bid: 1.0,
                ask: 1.1,
            },
            0,
        );
        assert!(r.tx.get().is_none(), "no thread until turned on");
        r.configure(None);
        assert!(r.tx.get().is_none());
    }

    #[test]
    fn only_whole_days_are_written_and_never_over_a_file() {
        let root = tmp("whole");
        let r = TickRecorder::default();
        r.configure(Some(root.clone()));
        let t = |day: i64, ms: i64, bid: f64| Tick {
            time_ms: day * DAY + ms,
            bid,
            ask: bid + 0.3,
        };
        // Starts part-way through Monday: Monday is not written.
        for m in 0..10 {
            r.record(
                "XAUUSD",
                t(MON, DAY - 6_000_000 + m * 600_000, 2000.0 + m as f64),
                0,
            );
        }
        // All of Tuesday, a tick every 10 minutes, broker clock 2 hours ahead
        // (the UTC times are 2 hours earlier).
        for m in 0..144 {
            r.record(
                "XAUUSD",
                t(MON + 1, m * 600_000 - 7_200_000, 2010.0),
                2 * 3600,
            );
        }
        // Wednesday has a 2 hour silence: not written.
        r.record("XAUUSD", t(MON + 2, 0, 2011.0), 0);
        r.record("XAUUSD", t(MON + 2, 7_300_000, 2012.0), 0);
        // Thursday starts: Wednesday is judged.
        r.record("XAUUSD", t(MON + 3, 1_000, 2013.0), 0);
        r.sync();
        let store = TickStore::new(&root);
        assert_eq!(store.days("XAUUSD"), vec![MON + 1]);
        let tue = store.load_day("XAUUSD", MON + 1).unwrap().unwrap();
        assert_eq!(tue.len(), 144);
        assert_eq!(tue[0].time_ms, (MON + 1) * DAY, "kept on the broker clock");
        assert!((tue[0].ask - 2010.3).abs() < 1e-9);
        r.configure(None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_weekend_does_not_break_a_whole_day() {
        assert!(weekend_between(MON - 3, MON), "Friday to Monday");
        assert!(!weekend_between(MON, MON + 2));
        assert!(weekend_between(MON, MON + 1));
    }
}
