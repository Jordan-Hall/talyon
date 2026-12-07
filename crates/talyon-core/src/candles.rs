//! Candles: timeframe arithmetic, the live bar builder that turns ticks into
//! bars for every timeframe at once, and the on-disk bar store the chart pages
//! from so scrolling and timeframe switches never wait on the broker.

use crate::model::{Bar, Tick};
#[cfg(not(target_arch = "wasm32"))]
use rusqlite::{Connection, params};
use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Mutex;

pub use crate::timeframe::Timeframe;

/// Floor a unix-seconds time to the start of its bar.
pub fn bucket(time: i64, tf: Timeframe) -> i64 {
    let s = tf.seconds();
    time.div_euclid(s) * s
}

/// Build every timeframe's bars from a tick stream. Bars are keyed on bid, the
/// same convention MT5 uses for its charts.
pub struct LiveBarBuilder {
    symbol: String,
    current: BTreeMap<Timeframe, Bar>,
    /// Timeframes whose forming bar was started part-way through: after a gap
    /// in the ticks (a quiet stream, a restart), so its open and range miss
    /// the start. Such a bar is never stored as the broker's; it is fetched.
    partial: BTreeMap<Timeframe, bool>,
    /// Whether the bar that last closed on each timeframe was partial.
    closed_partial: BTreeMap<Timeframe, bool>,
}

impl LiveBarBuilder {
    pub fn new(symbol: &str) -> Self {
        Self {
            symbol: symbol.to_string(),
            current: BTreeMap::new(),
            partial: BTreeMap::new(),
            closed_partial: BTreeMap::new(),
        }
    }

    /// True when the bar that last closed on [tf] was started part-way through.
    pub fn closed_was_partial(&self, tf: Timeframe) -> bool {
        self.closed_partial.get(&tf).copied().unwrap_or(true)
    }

    /// True when the currently forming bar on [tf] was started part-way through
    /// (e.g. mid-candle after app open or reconnect) and has not been seeded from history.
    pub fn is_partial(&self, tf: Timeframe) -> bool {
        self.partial.get(&tf).copied().unwrap_or(false)
    }

    pub fn symbol(&self) -> &str {
        &self.symbol
    }

    /// Feed one tick; returns `(timeframe, bar, closed)` for every timeframe.
    /// `closed == true` means the returned bar is the one that just finished
    /// (the new bar is then also returned with `closed == false`).
    pub fn on_tick(&mut self, t: &Tick) -> Vec<(Timeframe, Bar, bool)> {
        let mut out = Vec::with_capacity(8);
        let price = t.bid;
        let secs = t.time_ms.div_euclid(1000);
        for tf in Timeframe::ALL {
            let start = bucket(secs, tf);
            match self.current.get_mut(&tf) {
                Some(bar) if bar.time == start => {
                    bar.high = bar.high.max(price);
                    bar.low = bar.low.min(price);
                    bar.close = price;
                    bar.volume += 1.0;
                    out.push((tf, *bar, false));
                }
                Some(bar) if bar.time < start => {
                    out.push((tf, *bar, true));
                    self.closed_partial
                        .insert(tf, self.partial.get(&tf).copied().unwrap_or(true));
                    // Only a bar that follows straight on from the one before saw its own start.
                    let follows = bar.time + tf.seconds() == start;
                    let fresh = Bar {
                        time: start,
                        open: price,
                        high: price,
                        low: price,
                        close: price,
                        volume: 1.0,
                    };
                    *bar = fresh;
                    self.partial.insert(tf, !follows);
                    out.push((tf, fresh, false));
                }
                Some(_) => {
                    // A tick older than the current bar: ignore rather than corrupt.
                }
                None => {
                    let fresh = Bar {
                        time: start,
                        open: price,
                        high: price,
                        low: price,
                        close: price,
                        volume: 1.0,
                    };
                    self.current.insert(tf, fresh);
                    self.partial.insert(tf, true);
                    out.push((tf, fresh, false));
                }
            }
        }
        out
    }

    /// Seed the forming bars from history so the first tick after start does
    /// not begin a bar with a single price.
    /// The newest stored bar, from history. History now loads in the
    /// background, so ticks may have started this bar already: a newer live
    /// bar is kept, and the same bar takes the stored open and the live close
    /// over the wider range.
    pub fn seed(&mut self, tf: Timeframe, bar: Bar) {
        match self.current.get_mut(&tf) {
            Some(live) if live.time > bar.time => {}
            Some(live) if live.time == bar.time => {
                live.open = bar.open;
                live.high = live.high.max(bar.high);
                live.low = live.low.min(bar.low);
                self.partial.insert(tf, false);
            }
            _ => {
                self.current.insert(tf, bar);
                self.partial.insert(tf, false);
            }
        }
    }

    pub fn current(&self, tf: Timeframe) -> Option<Bar> {
        self.current.get(&tf).copied()
    }
}

/// Aggregate M1 (or any finer) bars into `tf`. Input must be sorted by time.
pub fn aggregate(fine: &[Bar], tf: Timeframe) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for b in fine {
        let start = bucket(b.time, tf);
        match out.last_mut() {
            Some(last) if last.time == start => {
                last.high = last.high.max(b.high);
                last.low = last.low.min(b.low);
                last.close = b.close;
                last.volume += b.volume;
            }
            _ => out.push(Bar { time: start, ..*b }),
        }
    }
    out
}

/// The on-disk bar store (SQLite). Not built for the browser, which has no
/// file system and pages candles from the hub instead.
#[cfg(not(target_arch = "wasm32"))]
pub struct BarStore {
    conn: Mutex<Connection>,
}

#[cfg(not(target_arch = "wasm32"))]
impl BarStore {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;",
        )?;
        Self::init(conn)
    }

    pub fn open_memory() -> rusqlite::Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> rusqlite::Result<Self> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS bars(
                symbol TEXT NOT NULL, tf TEXT NOT NULL, time INTEGER NOT NULL,
                open REAL NOT NULL, high REAL NOT NULL, low REAL NOT NULL, close REAL NOT NULL, volume REAL NOT NULL,
                PRIMARY KEY(symbol, tf, time)
            ) WITHOUT ROWID;",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Drop minute bars older than `m1_days` and five-minute bars older than
    /// `m5_days`; hourly and daily bars are a few thousand rows a year and stay.
    /// The engine only builds its studies and charts from recent history, so a
    /// store that kept every minute forever would grow without purpose.
    pub fn prune(&self, now_s: i64, m1_days: i64, m5_days: i64) -> rusqlite::Result<usize> {
        let conn = self.lock();
        let mut n = conn.execute(
            "DELETE FROM bars WHERE tf=?1 AND time<?2",
            params![Timeframe::M1.name(), now_s - m1_days * 86_400],
        )?;
        n += conn.execute(
            "DELETE FROM bars WHERE tf=?1 AND time<?2",
            params![Timeframe::M5.name(), now_s - m5_days * 86_400],
        )?;
        if n > 0 {
            conn.execute_batch("VACUUM;")?;
        }
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(n)
    }

    pub fn upsert(&self, symbol: &str, tf: Timeframe, bars: &[Bar]) -> rusqlite::Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        {
            let mut st = tx.prepare_cached(
                "INSERT INTO bars(symbol,tf,time,open,high,low,close,volume) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
                 ON CONFLICT(symbol,tf,time) DO UPDATE SET open=excluded.open, high=excluded.high, low=excluded.low, close=excluded.close, volume=excluded.volume",
            )?;
            for b in bars {
                st.execute(params![
                    symbol,
                    tf.name(),
                    b.time,
                    b.open,
                    b.high,
                    b.low,
                    b.close,
                    b.volume
                ])?;
            }
        }
        tx.commit()
    }

    /// Bars with `from <= time < to`, ascending, at most `limit` (newest kept).
    pub fn range(
        &self,
        symbol: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
        limit: usize,
    ) -> rusqlite::Result<Vec<Bar>> {
        let conn = self.lock();
        let mut st = conn.prepare_cached(
            "SELECT time,open,high,low,close,volume FROM bars WHERE symbol=?1 AND tf=?2 AND time>=?3 AND time<?4 ORDER BY time DESC LIMIT ?5",
        )?;
        let mut rows: Vec<Bar> = st
            .query_map(
                params![symbol, tf.name(), from, to, limit as i64],
                row_to_bar,
            )?
            .collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// The newest `count` bars strictly before `before` (or all when `None`), ascending.
    pub fn latest(
        &self,
        symbol: &str,
        tf: Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> rusqlite::Result<Vec<Bar>> {
        self.range(symbol, tf, i64::MIN, before.unwrap_or(i64::MAX), count)
    }

    pub fn count(&self, symbol: &str, tf: Timeframe) -> rusqlite::Result<usize> {
        let n: i64 = self.lock().query_row(
            "SELECT COUNT(*) FROM bars WHERE symbol=?1 AND tf=?2",
            params![symbol, tf.name()],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }

    pub fn oldest(&self, symbol: &str, tf: Timeframe) -> rusqlite::Result<Option<i64>> {
        self.lock().query_row(
            "SELECT MIN(time) FROM bars WHERE symbol=?1 AND tf=?2",
            params![symbol, tf.name()],
            |r| r.get::<_, Option<i64>>(0),
        )
    }

    pub fn newest(&self, symbol: &str, tf: Timeframe) -> rusqlite::Result<Option<i64>> {
        self.lock().query_row(
            "SELECT MAX(time) FROM bars WHERE symbol=?1 AND tf=?2",
            params![symbol, tf.name()],
            |r| r.get::<_, Option<i64>>(0),
        )
    }

    /// Windows `[start, end)` inside `[from, to)` where consecutive stored bars
    /// are more than one timeframe apart. Weekend gaps show up too; the caller
    /// decides whether to refetch them (the broker simply returns nothing).
    pub fn gaps(
        &self,
        symbol: &str,
        tf: Timeframe,
        from: i64,
        to: i64,
    ) -> rusqlite::Result<Vec<(i64, i64)>> {
        let bars = self.range(symbol, tf, from, to, usize::MAX)?;
        let step = tf.seconds();
        let mut out = Vec::new();
        let mut prev = from - step;
        for b in &bars {
            if b.time - prev > step {
                out.push((prev + step, b.time));
            }
            prev = b.time;
        }
        if to - prev > step {
            out.push((prev + step, to));
        }
        Ok(out)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn row_to_bar(r: &rusqlite::Row<'_>) -> rusqlite::Result<Bar> {
    Ok(Bar {
        time: r.get(0)?,
        open: r.get(1)?,
        high: r.get(2)?,
        low: r.get(3)?,
        close: r.get(4)?,
        volume: r.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_bar_begun_after_a_gap_in_the_ticks_is_partial_and_one_that_follows_on_is_not() {
        let tick = |s: i64, p: f64| crate::model::Tick {
            symbol: "XAUUSD".into(),
            bid: p,
            ask: p + 0.2,
            time_ms: s * 1000,
            ..Default::default()
        };
        let m15 = Timeframe::parse("M15").unwrap();
        let mut b = LiveBarBuilder::new("XAUUSD");
        b.on_tick(&tick(10 * 900 + 400, 3866.0)); // first tick seen, part-way into a bar
        b.on_tick(&tick(11 * 900 + 5, 3866.5)); // next bar starts: the first one closes
        assert!(b.closed_was_partial(m15), "the first bar missed its start");
        b.on_tick(&tick(12 * 900 + 3, 3867.0)); // this one followed straight on
        assert!(!b.closed_was_partial(m15));
        b.on_tick(&tick(15 * 900 + 3, 3860.0)); // a 30-minute silence: the bar before was fine...
        b.on_tick(&tick(16 * 900 + 3, 3861.0)); // ...but the one begun after the gap was not
        assert!(b.closed_was_partial(m15));
        // A bar seeded from the broker's history is whole.
        let mut s = LiveBarBuilder::new("XAUUSD");
        s.seed(
            m15,
            Bar {
                time: 20 * 900,
                open: 1.0,
                high: 2.0,
                low: 0.5,
                close: 1.5,
                volume: 1.0,
            },
        );
        s.on_tick(&tick(20 * 900 + 600, 1.6));
        s.on_tick(&tick(21 * 900 + 1, 1.7));
        assert!(!s.closed_was_partial(m15));
    }

    use super::*;

    fn tick(secs: i64, bid: f64) -> Tick {
        Tick {
            symbol: "XAUUSD".into(),
            time_ms: secs * 1000,
            bid,
            ask: bid + 0.2,
        }
    }

    #[test]
    fn bucket_floors_to_bar_start() {
        assert_eq!(bucket(1_700_000_059, Timeframe::M1), 1_700_000_040);
        assert_eq!(bucket(1_700_000_059, Timeframe::H1), 1_699_999_200);
        assert_eq!(bucket(-1, Timeframe::M1), -60);
        assert_eq!(Timeframe::parse("m15"), Some(Timeframe::M15));
        assert_eq!(Timeframe::parse("x"), None);
    }

    #[test]
    fn history_arriving_after_the_first_ticks_joins_the_live_bar_and_never_replaces_it() {
        let mut b = LiveBarBuilder::new("XAUUSD");
        let t0 = 1_699_999_800;
        b.on_tick(&tick(t0 + 200, 2001.0));
        b.on_tick(&tick(t0 + 210, 2002.0));
        // The stored bar for the same five minutes, from before the ticks came.
        b.seed(
            Timeframe::M5,
            Bar {
                time: t0,
                open: 1995.0,
                high: 2004.0,
                low: 1994.0,
                close: 1999.0,
                volume: 0.0,
            },
        );
        let m5 = b.current(Timeframe::M5).unwrap();
        assert_eq!(
            (m5.open, m5.high, m5.low, m5.close),
            (1995.0, 2004.0, 1994.0, 2002.0)
        );
        // An older stored bar leaves the live one alone.
        b.seed(
            Timeframe::M5,
            Bar {
                time: t0 - 300,
                open: 1.0,
                high: 1.0,
                low: 1.0,
                close: 1.0,
                volume: 0.0,
            },
        );
        assert_eq!(b.current(Timeframe::M5).unwrap().time, t0);
        assert!(
            !b.is_partial(Timeframe::M5),
            "seeding the forming bar marks it whole"
        );
    }

    #[test]
    fn partial_flag_tracks_mid_bar_start_until_seeded() {
        let mut b = LiveBarBuilder::new("XAUUSD");
        let t0 = 1_699_999_800;
        assert!(!b.is_partial(Timeframe::M5));
        b.on_tick(&tick(t0 + 180, 3638.8));
        assert!(b.is_partial(Timeframe::M5));
        b.seed(
            Timeframe::M5,
            Bar {
                time: t0,
                open: 3642.5,
                high: 3642.8,
                low: 3638.8,
                close: 3639.0,
                volume: 12.0,
            },
        );
        assert!(!b.is_partial(Timeframe::M5));
        let cur = b.current(Timeframe::M5).unwrap();
        assert_eq!(
            (cur.open, cur.high, cur.low, cur.close),
            (3642.5, 3642.8, 3638.8, 3638.8)
        );
    }

    #[test]
    fn builder_closes_m1_and_keeps_m5_open() {
        let mut b = LiveBarBuilder::new("XAUUSD");
        let t0 = 1_699_999_800; // divisible by 300 → aligned M5 start
        b.on_tick(&tick(t0 + 10, 2000.0));
        b.on_tick(&tick(t0 + 30, 2003.0));
        let out = b.on_tick(&tick(t0 + 61, 1999.0));
        let m1: Vec<_> = out
            .iter()
            .filter(|(tf, _, _)| *tf == Timeframe::M1)
            .collect();
        assert_eq!(m1.len(), 2);
        let (_, closed, was_closed) = m1[0];
        assert!(was_closed);
        assert_eq!(
            (closed.open, closed.high, closed.low, closed.close),
            (2000.0, 2003.0, 2000.0, 2003.0)
        );
        let (_, fresh, _) = m1[1];
        assert_eq!(fresh.time, t0 + 60);
        let m5 = b.current(Timeframe::M5).unwrap();
        assert_eq!(m5.time, t0);
        assert_eq!((m5.high, m5.low, m5.close), (2003.0, 1999.0, 1999.0));
        // an out-of-order tick does not corrupt the bar
        b.on_tick(&tick(t0 + 5, 1.0));
        assert_eq!(b.current(Timeframe::M1).unwrap().low, 1999.0);
    }

    #[test]
    fn aggregate_m1_to_h1() {
        let base = 1_699_999_200; // H1-aligned
        let fine: Vec<Bar> = (0..120)
            .map(|i| Bar {
                time: base + i * 60,
                open: i as f64,
                high: i as f64 + 2.0,
                low: i as f64 - 1.0,
                close: i as f64 + 1.0,
                volume: 1.0,
            })
            .collect();
        let h1 = aggregate(&fine, Timeframe::H1);
        assert_eq!(h1.len(), 2);
        assert_eq!(h1[0].time, base);
        assert_eq!(h1[0].open, 0.0);
        assert_eq!(h1[0].high, 61.0);
        assert_eq!(h1[0].low, -1.0);
        assert_eq!(h1[0].close, 60.0);
        assert_eq!(h1[0].volume, 60.0);
        assert_eq!(h1[1].time, base + 3600);
    }

    #[test]
    fn store_pages_and_finds_gaps() {
        let s = BarStore::open_memory().unwrap();
        let base = 1_699_999_200;
        let bars: Vec<Bar> = (0..10)
            .filter(|i| *i != 4 && *i != 5) // two-hour hole
            .map(|i| Bar {
                time: base + i * 3600,
                open: 1.0,
                high: 2.0,
                low: 0.5,
                close: 1.5,
                volume: 3.0,
            })
            .collect();
        s.upsert("XAUUSD", Timeframe::H1, &bars).unwrap();
        assert_eq!(s.count("XAUUSD", Timeframe::H1).unwrap(), 8);
        let latest = s.latest("XAUUSD", Timeframe::H1, 3, None).unwrap();
        assert_eq!(
            latest.iter().map(|b| b.time).collect::<Vec<_>>(),
            vec![base + 7 * 3600, base + 8 * 3600, base + 9 * 3600]
        );
        let before = s
            .latest("XAUUSD", Timeframe::H1, 2, Some(base + 7 * 3600))
            .unwrap();
        assert_eq!(
            before.iter().map(|b| b.time).collect::<Vec<_>>(),
            vec![base + 3 * 3600, base + 6 * 3600]
        );
        let gaps = s
            .gaps("XAUUSD", Timeframe::H1, base, base + 10 * 3600)
            .unwrap();
        assert_eq!(gaps, vec![(base + 4 * 3600, base + 6 * 3600)]);
        // upsert overwrites
        s.upsert(
            "XAUUSD",
            Timeframe::H1,
            &[Bar {
                time: base,
                open: 9.0,
                high: 9.0,
                low: 9.0,
                close: 9.0,
                volume: 1.0,
            }],
        )
        .unwrap();
        assert_eq!(
            s.range("XAUUSD", Timeframe::H1, base, base + 1, 10)
                .unwrap()[0]
                .open,
            9.0
        );
        assert_eq!(s.oldest("XAUUSD", Timeframe::H1).unwrap(), Some(base));
        assert_eq!(s.newest("BTCUSD", Timeframe::H1).unwrap(), None);
    }
}
