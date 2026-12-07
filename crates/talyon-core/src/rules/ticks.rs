//! Real ticks for the backtest: a compressed store on disk, one file per
//! symbol per broker day, and what the replay reads from it.
//!
//! A day file (`<root>/<SYMBOL>/<YYYY-MM-DD>.ticks`, broker calendar day):
//!
//! ```text
//! "GDTK" version(1) digits(1)
//! descriptor: date u16, time i32, size i32, flags u16, crc u32 (LE; zero when unknown)
//! count (varint)
//! count x [ time delta ms, bid delta points, spread delta points ]  (zigzag varints)
//! ```
//!
//! Times are broker-clock milliseconds (the clock MT5 stamps ticks with);
//! prices are whole points at `digits`. Deltas from the tick before (the
//! first from zero) keep a busy gold day near 2 MB, about the size the broker
//! sends it in. The descriptor is the broker's own for that day: sent back on
//! a later fill, it has the broker skip the day (see `tick_fill`).
//!
//! A day file exists only once the day is whole; a day the broker holds no
//! ticks for (a weekend) is a file with none, so "covered" and "no ticks
//! that day" are told apart.
use super::dst::{BrokerZone, server_offset_at};
use crate::model::Bar;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// One price change: when, and both sides of the book.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tick {
    /// Milliseconds since 1970: broker clock in the store, UTC from a
    /// [`TickSource`].
    pub time_ms: i64,
    pub bid: f64,
    pub ask: f64,
}

/// The broker's descriptor of one day of ticks, kept so a later fill can have
/// the broker skip the day. All zero when unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DayDescriptor {
    pub date: u16,
    pub time: i32,
    pub size: i32,
    pub flags: u16,
    pub crc: u32,
}

const MAGIC: &[u8; 4] = b"GDTK";
const VERSION: u8 = 1;
const HEADER: usize = 4 + 1 + 1 + 16;
/// A day holds at most this many ticks (a busy gold day is about 500,000).
pub const MAX_DAY_TICKS: usize = 5_000_000;

/// The fewest decimals (up to 8) every price here is a whole number of.
pub fn digits_of(ticks: &[Tick]) -> u8 {
    (0..=8u8)
        .find(|d| {
            let scale = 10f64.powi(i32::from(*d));
            ticks.iter().all(|t| {
                [t.bid, t.ask]
                    .iter()
                    .all(|p| ((p * scale).round() - p * scale).abs() < 1e-6)
            })
        })
        .unwrap_or(8)
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}
fn put_signed(out: &mut Vec<u8>, v: i64) {
    put_varint(out, ((v << 1) ^ (v >> 63)) as u64);
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}
impl Reader<'_> {
    fn varint(&mut self) -> Result<u64, String> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *self.data.get(self.at).ok_or("tick file cut short")?;
            self.at += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err("tick file varint too long".into())
    }
    fn signed(&mut self) -> Result<i64, String> {
        let v = self.varint()?;
        Ok(((v >> 1) as i64) ^ -((v & 1) as i64))
    }
}

/// One day's ticks (broker clock, oldest first) as a day file's bytes.
/// Ticks without both sides are dropped.
pub fn encode_day(ticks: &[Tick], descriptor: DayDescriptor) -> Vec<u8> {
    let ticks: Vec<Tick> = ticks
        .iter()
        .copied()
        .filter(|t| t.bid > 0.0 && t.ask > 0.0)
        .collect();
    let digits = digits_of(&ticks);
    let scale = 10f64.powi(i32::from(digits));
    let mut out = Vec::with_capacity(HEADER + 8 + ticks.len() * 4);
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.push(digits);
    out.extend_from_slice(&descriptor.date.to_le_bytes());
    out.extend_from_slice(&descriptor.time.to_le_bytes());
    out.extend_from_slice(&descriptor.size.to_le_bytes());
    out.extend_from_slice(&descriptor.flags.to_le_bytes());
    out.extend_from_slice(&descriptor.crc.to_le_bytes());
    put_varint(&mut out, ticks.len() as u64);
    let (mut time, mut bid, mut spread) = (0i64, 0i64, 0i64);
    for t in &ticks {
        let b = (t.bid * scale).round() as i64;
        let s = (t.ask * scale).round() as i64 - b;
        put_signed(&mut out, t.time_ms - time);
        put_signed(&mut out, b - bid);
        put_signed(&mut out, s - spread);
        (time, bid, spread) = (t.time_ms, b, s);
    }
    out
}

/// The descriptor a day file carries, from its header alone.
pub fn decode_descriptor(data: &[u8]) -> Result<DayDescriptor, String> {
    if data.len() < HEADER || &data[..4] != MAGIC {
        return Err("not a tick file".into());
    }
    if data[4] != VERSION {
        return Err(format!("tick file version {} unknown", data[4]));
    }
    let u16_at = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]);
    let i32_at = |i: usize| i32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
    Ok(DayDescriptor {
        date: u16_at(6),
        time: i32_at(8),
        size: i32_at(12),
        flags: u16_at(16),
        crc: i32_at(18) as u32,
    })
}

/// A day file's ticks and descriptor.
pub fn decode_day(data: &[u8]) -> Result<(Vec<Tick>, DayDescriptor), String> {
    let descriptor = decode_descriptor(data)?;
    let digits = data[5];
    if digits > 8 {
        return Err("tick file digits out of range".into());
    }
    let scale = 10f64.powi(i32::from(digits));
    let mut r = Reader { data, at: HEADER };
    let count = r.varint()? as usize;
    if count > MAX_DAY_TICKS {
        return Err("tick file holds too many ticks".into());
    }
    let mut out = Vec::with_capacity(count);
    let (mut time, mut bid, mut spread) = (0i64, 0i64, 0i64);
    for _ in 0..count {
        time += r.signed()?;
        bid += r.signed()?;
        spread += r.signed()?;
        out.push(Tick {
            time_ms: time,
            bid: bid as f64 / scale,
            ask: (bid + spread) as f64 / scale,
        });
    }
    if r.at != data.len() {
        return Err("tick file has bytes past its ticks".into());
    }
    Ok((out, descriptor))
}

/// Calendar date of days since 1970.
pub fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Days since 1970 of a calendar date.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// `YYYY-MM-DD` of days since 1970.
pub fn day_name(day: i64) -> String {
    let (y, m, d) = civil(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970 of a `YYYY-MM-DD`.
pub fn parse_day(s: &str) -> Option<i64> {
    let mut it = s.trim().splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (it.next()??, it.next()??, it.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

/// The on-disk store: `<root>/<SYMBOL>/<YYYY-MM-DD>.ticks`.
#[derive(Debug, Clone)]
pub struct TickStore {
    root: PathBuf,
}

impl TickStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn symbol_dir(&self, symbol: &str) -> PathBuf {
        let safe: String = symbol
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.root.join(safe)
    }
    pub fn day_path(&self, symbol: &str, day: i64) -> PathBuf {
        self.symbol_dir(symbol)
            .join(format!("{}.ticks", day_name(day)))
    }

    /// Writes a whole day (broker clock), replacing any file for it. The file
    /// appears only once fully written.
    pub fn save_day(
        &self,
        symbol: &str,
        day: i64,
        ticks: &[Tick],
        descriptor: DayDescriptor,
    ) -> Result<usize, String> {
        let dir = self.symbol_dir(symbol);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let bytes = encode_day(ticks, descriptor);
        let path = self.day_path(symbol, day);
        let part = path.with_extension("ticks.part");
        std::fs::write(&part, &bytes).map_err(|e| format!("{}: {e}", part.display()))?;
        std::fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(bytes.len())
    }

    /// A day's ticks (broker clock), or `None` when the store has no file for it.
    pub fn load_day(&self, symbol: &str, day: i64) -> Result<Option<Vec<Tick>>, String> {
        let path = self.day_path(symbol, day);
        match std::fs::read(&path) {
            Ok(bytes) => decode_day(&bytes)
                .map(|(t, _)| Some(t))
                .map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// The days held for a symbol, oldest first.
    pub fn days(&self, symbol: &str) -> Vec<i64> {
        let Ok(dir) = std::fs::read_dir(self.symbol_dir(symbol)) else {
            return Vec::new();
        };
        let mut days: Vec<i64> = dir
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                e.file_name()
                    .to_str()
                    .and_then(|n| n.strip_suffix(".ticks"))
                    .and_then(parse_day)
            })
            .collect();
        days.sort_unstable();
        days
    }

    /// Each held day's descriptor (header only), skipping unknown ones.
    pub fn descriptors(&self, symbol: &str) -> Vec<(i64, DayDescriptor)> {
        self.days(symbol)
            .into_iter()
            .filter_map(|day| {
                use std::io::Read;
                let mut head = [0u8; HEADER];
                std::fs::File::open(self.day_path(symbol, day))
                    .ok()?
                    .read_exact(&mut head)
                    .ok()?;
                decode_descriptor(&head)
                    .ok()
                    .filter(|d| d.crc != 0 || d.size != 0)
                    .map(|d| (day, d))
            })
            .collect()
    }
}

/// Where a replay reads ticks from.
pub trait TickSource: std::fmt::Debug {
    /// The ticks from `from` up to `to` (UTC seconds), oldest first, with
    /// UTC times; `None` when there are no ticks for the whole span (the
    /// replay then walks M1 candles, or the whole candle).
    fn ticks(&self, from: i64, to: i64) -> Option<Vec<Tick>>;
}

/// Ticks held in memory (UTC), covering `[from, to)` seconds.
#[derive(Debug, Clone)]
pub struct MemoryTicks {
    pub ticks: Vec<Tick>,
    pub from: i64,
    pub to: i64,
}

impl TickSource for MemoryTicks {
    fn ticks(&self, from: i64, to: i64) -> Option<Vec<Tick>> {
        if from < self.from || to > self.to {
            return None;
        }
        let a = self.ticks.partition_point(|t| t.time_ms < from * 1000);
        let b = self.ticks.partition_point(|t| t.time_ms < to * 1000);
        Some(self.ticks[a..b].to_vec())
    }
}

/// A symbol's ticks read from the store, a day at a time, keeping the last
/// few days read. The store's clock is the broker's; `server_offset` (UTC to
/// broker seconds, as the bars were converted with) turns it into UTC.
#[derive(Debug)]
pub struct StoredTicks {
    store: TickStore,
    symbol: String,
    zone: BrokerZone,
    /// The spread put around each mid, instead of the one the source quoted.
    spread: Option<f64>,
    held: RefCell<VecDeque<(i64, Option<Rc<Vec<Tick>>>)>>,
    /// Errors met reading day files (each such day reads as missing).
    pub errors: RefCell<Vec<String>>,
}

impl StoredTicks {
    pub fn new(store: TickStore, symbol: &str, server_offset: i64) -> Self {
        Self::zoned(store, symbol, BrokerZone::Fixed(server_offset), None)
    }
    /// Reads a store whose broker clock follows `zone`, as the long archive's
    /// does; a `spread` (price units) replaces the quoted one around the mid.
    pub fn zoned(store: TickStore, symbol: &str, zone: BrokerZone, spread: Option<f64>) -> Self {
        Self {
            store,
            symbol: symbol.into(),
            zone,
            spread,
            held: RefCell::new(VecDeque::new()),
            errors: RefCell::new(Vec::new()),
        }
    }
    fn day(&self, day: i64) -> Option<Rc<Vec<Tick>>> {
        if let Some((_, t)) = self.held.borrow().iter().find(|(d, _)| *d == day) {
            return t.clone();
        }
        let loaded = match self.store.load_day(&self.symbol, day) {
            Ok(t) => t.map(Rc::new),
            Err(e) => {
                self.errors.borrow_mut().push(e);
                None
            }
        };
        let mut held = self.held.borrow_mut();
        if held.len() >= 3 {
            held.pop_front();
        }
        held.push_back((day, loaded.clone()));
        loaded
    }
}

impl TickSource for StoredTicks {
    fn ticks(&self, from: i64, to: i64) -> Option<Vec<Tick>> {
        if from >= to {
            return Some(Vec::new());
        }
        let offset = server_offset_at(from, self.zone);
        let (bf, bt) = ((from + offset) * 1000, (to + offset) * 1000);
        let mut out = Vec::new();
        for day in bf.div_euclid(86_400_000)..=(bt - 1).div_euclid(86_400_000) {
            let ticks = self.day(day)?;
            let a = ticks.partition_point(|t| t.time_ms < bf);
            let b = ticks.partition_point(|t| t.time_ms < bt);
            out.extend(ticks[a..b].iter().map(|t| Tick {
                time_ms: t.time_ms - offset * 1000,
                ..with_spread(t, self.spread)
            }));
        }
        Some(out)
    }
}

/// The tick with `spread` around its mid, or as it was quoted.
pub fn with_spread(t: &Tick, spread: Option<f64>) -> Tick {
    match spread {
        Some(s) => {
            let mid = (t.bid + t.ask) / 2.0;
            Tick {
                bid: mid - s / 2.0,
                ask: mid + s / 2.0,
                ..*t
            }
        }
        None => *t,
    }
}

/// Candles of `seconds` from ticks (UTC, oldest first), on the bid, with each
/// candle's open time on the UTC clock shifted by `offset` (the broker's day
/// boundaries for D1 when `offset` is the server offset).
pub fn bars_from_ticks(ticks: &[Tick], seconds: i64, offset: i64) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for t in ticks {
        let s = t.time_ms.div_euclid(1000);
        let open = (s + offset).div_euclid(seconds) * seconds - offset;
        match out.last_mut() {
            Some(b) if b.time == open => {
                b.high = b.high.max(t.bid);
                b.low = b.low.min(t.bid);
                b.close = t.bid;
                b.volume += 1.0;
            }
            _ => out.push(Bar {
                time: open,
                open: t.bid,
                high: t.bid,
                low: t.bid,
                close: t.bid,
                volume: 1.0,
            }),
        }
    }
    out
}

/// One job at a time on a store: held while the job runs, gone when dropped.
/// A lock left by a crashed job is removed by hand (the file names its pid).
#[derive(Debug)]
pub struct JobLock {
    path: PathBuf,
}

impl JobLock {
    pub fn take(root: &Path, job: &str) -> Result<Self, String> {
        std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
        let path = root.join(".gd-ticks.lock");
        use std::io::Write;
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                let _ = writeln!(f, "{} {job}", std::process::id());
                Ok(Self { path })
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let who = std::fs::read_to_string(&path).unwrap_or_default();
                Err(format!(
                    "another tick job holds {} ({}); one job at a time",
                    path.display(),
                    who.trim()
                ))
            }
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
}
impl Drop for JobLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The process's resident memory in MB, where the system says (Linux).
pub fn resident_mb() -> Option<u64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * 4096 / (1024 * 1024))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(ms: i64, bid: f64, ask: f64) -> Tick {
        Tick {
            time_ms: ms,
            bid,
            ask,
        }
    }

    #[test]
    fn a_day_file_reads_back_what_was_written() {
        let ticks = vec![
            t(1_000, 2650.12, 2650.30),
            t(1_000, 2650.15, 2650.31),
            t(1_250, 2649.98, 2650.20),
            t(86_399_999, 2655.01, 2655.40),
        ];
        let d = DayDescriptor {
            date: 29040,
            time: 1_794_787_200,
            size: 2_000_000,
            flags: 52,
            crc: 0xdead_beef,
        };
        let bytes = encode_day(&ticks, d);
        assert_eq!(bytes[5], 2, "gold is two decimals");
        let (back, desc) = decode_day(&bytes).unwrap();
        assert_eq!(desc, d);
        assert_eq!(back.len(), 4);
        for (a, b) in back.iter().zip(&ticks) {
            assert_eq!(a.time_ms, b.time_ms);
            assert!((a.bid - b.bid).abs() < 1e-9 && (a.ask - b.ask).abs() < 1e-9);
        }
        // A one-sided tick is dropped; a cut file is refused.
        assert_eq!(
            decode_day(&encode_day(&[t(5, 0.0, 1.0)], d))
                .unwrap()
                .0
                .len(),
            0
        );
        assert!(decode_day(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn a_busy_day_packs_to_a_few_bytes_a_tick() {
        let ticks: Vec<Tick> = (0..100_000)
            .map(|i| {
                let bid = 2650.0 + ((i * 7) % 300) as f64 / 100.0;
                t(i * 150, bid, bid + 0.20 + (i % 3) as f64 / 100.0)
            })
            .collect();
        let bytes = encode_day(&ticks, DayDescriptor::default());
        assert!(bytes.len() < ticks.len() * 6, "{} bytes", bytes.len());
    }

    #[test]
    fn the_store_reads_days_on_the_utc_clock_and_misses_days_it_lacks() {
        let dir = tempfile::tempdir().unwrap();
        let store = TickStore::new(dir.path());
        let day = parse_day("2026-11-16").unwrap();
        // 01:00 and 02:30 broker time, broker two hours ahead of UTC.
        let b0 = day * 86_400_000;
        store
            .save_day(
                "XAUUSD",
                day,
                &[t(b0 + 3_600_000, 1.0, 1.1), t(b0 + 9_000_000, 2.0, 2.1)],
                DayDescriptor {
                    crc: 7,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(store.days("XAUUSD"), vec![day]);
        assert_eq!(store.descriptors("XAUUSD")[0].1.crc, 7);
        let src = StoredTicks::new(store.clone(), "XAUUSD", 7200);
        let utc0 = day * 86_400 - 7200;
        let got = src.ticks(utc0, utc0 + 3 * 3600).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].time_ms, (utc0 + 3600) * 1000);
        // Reaching into the day before, which is not stored: no ticks for the span.
        assert!(src.ticks(utc0 - 60, utc0 + 60).is_none());
        // A broker clock that follows New York: three hours ahead in July, two in November.
        let july = parse_day("2026-07-16").unwrap();
        store
            .save_day(
                "XAUUSD",
                july,
                &[t(july * 86_400_000 + 3_600_000, 1.0, 1.5)],
                DayDescriptor::default(),
            )
            .unwrap();
        let src = StoredTicks::zoned(
            store.clone(),
            "XAUUSD",
            BrokerZone::NewYorkServer,
            Some(0.2),
        );
        let got = src.ticks(july * 86_400 - 10_800, july * 86_400).unwrap();
        assert_eq!(got[0].time_ms, (july * 86_400 - 7200) * 1000);
        assert!((got[0].bid - 1.15).abs() < 1e-9 && (got[0].ask - 1.35).abs() < 1e-9);
        assert_eq!(
            src.ticks(utc0, utc0 + 3 * 3600).unwrap()[0].time_ms,
            (utc0 + 3600) * 1000
        );
        let _lock = JobLock::take(dir.path(), "test").unwrap();
        assert!(JobLock::take(dir.path(), "second").is_err());
    }
}
