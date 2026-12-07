//! Fills the tick store from the broker's tick history, on a client of its
//! own: never the engine's, never under the engine lock, and never from a
//! request the UI waits on. It runs in its own process (`gd-ticks fill`).
//!
//! The broker answers newest day first, from today back to the first day
//! asked for, two or three days an answer (about 5 MB, under a second on a
//! demo, November 2026): a day N months back costs every day in between. Each
//! whole day is written as it arrives with the broker's descriptor for it, and
//! a later fill sends those descriptors back so the broker skips the days
//! already held. Today is never written: it is not over. Once a walk
//! finishes, days in the span it covered that the broker sent nothing for
//! (weekends, holidays) are written empty, so a replay reads them as held,
//! with no ticks. A stopped walk writes none: its span is not known whole.
use super::ticks::{DayDescriptor, Tick, TickStore};
use broker_wire_session::client::{Client, TickWalk};
use broker_wire_session::protocol::tick_history::TickCache;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// What a fill did.
#[derive(Debug, Clone, Default)]
pub struct FillReport {
    pub days_written: usize,
    pub ticks_written: usize,
    pub bytes_written: usize,
    /// Answers the broker sent.
    pub answers: usize,
    /// The oldest and newest day written (broker days since 1970).
    pub oldest: Option<i64>,
    pub newest: Option<i64>,
    /// The broker said it has no older days before the walk reached the
    /// first day asked for.
    pub ran_out: bool,
}

fn to_cache(d: DayDescriptor) -> TickCache {
    TickCache {
        date: d.date,
        time: d.time,
        size: d.size,
        flags: d.flags,
        crc: d.crc,
    }
}
fn from_cache(c: &TickCache) -> DayDescriptor {
    DayDescriptor {
        date: c.date,
        time: c.time,
        size: c.size,
        flags: c.flags,
        crc: c.crc,
    }
}

/// Fills `symbol` back to `oldest_day` (broker days since 1970), writing every
/// whole day before `today`. `stop` ends it between answers; `check` runs
/// after each answer (a memory cap, a progress line) and ends it on `Err`.
pub fn fill(
    client: &mut Client,
    store: &TickStore,
    symbol: &str,
    oldest_day: i64,
    today: i64,
    stop: &AtomicBool,
    mut check: impl FnMut(&FillReport) -> Result<(), String>,
) -> Result<FillReport, String> {
    let held: Vec<TickCache> = store
        .descriptors(symbol)
        .into_iter()
        .filter(|(day, _)| *day < today)
        .map(|(_, d)| to_cache(d))
        .collect();
    let mut walk =
        TickWalk::new(symbol.to_string(), oldest_day, held).map_err(|e| e.to_string())?;
    let mut report = FillReport::default();
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(report);
        }
        let Some(step) = walk.advance(client).map_err(|e| e.to_string())? else {
            client
                .poll(Duration::from_millis(20))
                .map_err(|e| e.to_string())?;
            continue;
        };
        report.answers += 1;
        for day in step.days {
            if day.day >= today || day.day < oldest_day {
                continue;
            }
            let ticks: Vec<Tick> = day
                .ticks
                .iter()
                .map(|t| Tick {
                    time_ms: t.time_ms,
                    bid: t.bid,
                    ask: t.ask,
                })
                .collect();
            report.bytes_written +=
                store.save_day(symbol, day.day, &ticks, from_cache(&day.cache))?;
            report.days_written += 1;
            report.ticks_written += ticks.len();
            report.oldest = Some(report.oldest.map_or(day.day, |o| o.min(day.day)));
            report.newest = Some(report.newest.map_or(day.day, |n| n.max(day.day)));
        }
        check(&report)?;
        if step.finished {
            // The walk has now covered every day from today back to the
            // oldest it reached (earlier walks did the same), so a day in
            // that span with no file is one the broker holds no ticks for.
            let held = store.days(symbol);
            if let Some(first) = held.iter().copied().find(|d| *d >= oldest_day) {
                for empty in first..today {
                    if held.binary_search(&empty).is_err() {
                        report.bytes_written +=
                            store.save_day(symbol, empty, &[], DayDescriptor::default())?;
                    }
                }
            }
            report.ran_out = report.oldest.is_none_or(|o| o > oldest_day)
                && !store.days(symbol).iter().any(|d| *d <= oldest_day);
            return Ok(report);
        }
    }
}
