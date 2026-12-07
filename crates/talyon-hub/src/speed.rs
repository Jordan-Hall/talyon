//! How fast the whole desk is, from every phone and the hub itself, so a slow
//! step is seen and fixed rather than felt.
//!
//! Phones post their timings once a minute (`/v1/me/speed`): each order's time
//! to the broker's answer, each signal's time from the hub to the phone, the
//! age of their prices. The hub adds each message's time from the channel's
//! post to the hub. `/v1/platform/speed` summarises them, and the ops watch
//! tells the owners when orders or signals turn slow, and when they recover.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::storage::{Connection, params, q};
use serde::{Deserialize, Serialize};

/// Kept this long; older samples are dropped as new ones arrive.
const KEEP_MS: i64 = 7 * 24 * 3_600_000;
/// Judged over this window, and only with enough samples to mean something.
const WINDOW_MS: i64 = 10 * 60_000;
const MIN_SAMPLES: usize = 3;
/// A slow step is told again at most this often.
const RETELL_MS: i64 = 3_600_000;

/// What is measured, and how slow is too slow at the 95th percentile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// An order sent to the broker's answer, on a phone.
    Order,
    /// A signal from the hub to a phone.
    ToPhone,
    /// A channel's post to the hub (server side).
    ToHub,
    /// How old a phone's price was when it reported.
    PriceAge,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Order, Kind::ToPhone, Kind::ToHub, Kind::PriceAge];
    fn as_str(self) -> &'static str {
        match self {
            Kind::Order => "order",
            Kind::ToPhone => "to_phone",
            Kind::ToHub => "to_hub",
            Kind::PriceAge => "price_age",
        }
    }
    fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }
    /// None: shown, never alerted on (a closed market's prices are old by right).
    fn too_slow_ms(self) -> Option<i64> {
        match self {
            Kind::Order => Some(1_500),
            Kind::ToPhone => Some(5_000),
            Kind::ToHub => Some(5_000),
            Kind::PriceAge => None,
        }
    }
    fn words(self) -> &'static str {
        match self {
            Kind::Order => "Orders",
            Kind::ToPhone => "Signals reaching phones",
            Kind::ToHub => "Signals reaching the hub",
            Kind::PriceAge => "Prices",
        }
    }
}

/// A phone's minute of timings.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct Report {
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub orders_ms: Vec<i64>,
    #[serde(default)]
    pub to_phone_ms: Vec<i64>,
    /// Symbol to age in ms.
    #[serde(default)]
    pub price_age_ms: HashMap<String, i64>,
}

pub fn record(
    c: &Connection,
    user: i64,
    device: &str,
    kind: Kind,
    symbol: &str,
    ms: i64,
    now_ms: i64,
) -> crate::storage::Result<()> {
    if !(0..=3_600_000).contains(&ms) {
        return Ok(());
    }
    c.execute(
        q("INSERT INTO speed_samples (user_id, device, kind, symbol, ms, at_ms) VALUES (?1,?2,?3,?4,?5,?6)",
          "CREATE type::record('speed_samples', $id) SET user_id = $p1, device = $p2, kind = $p3, symbol = $p4, ms = $p5, at_ms = $p6")
        .new_id("speed_samples"),
        params![user, device, kind.as_str(), symbol, ms, now_ms],
    )?;
    Ok(())
}

pub fn record_report(
    c: &Connection,
    user: i64,
    r: &Report,
    now_ms: i64,
) -> crate::storage::Result<()> {
    let device: String = if r.device.trim().is_empty() {
        "phone".into()
    } else {
        r.device.chars().take(60).collect()
    };
    let device = if r.transport.is_empty() {
        device
    } else {
        format!(
            "{device} ({})",
            r.transport.chars().take(20).collect::<String>()
        )
    };
    // One statement for the whole report: on SurrealDB each statement is a
    // round trip under the hub's database lock.
    let mut rows: Vec<(Kind, String, i64)> = Vec::new();
    rows.extend(
        r.orders_ms
            .iter()
            .take(200)
            .map(|ms| (Kind::Order, String::new(), *ms)),
    );
    rows.extend(
        r.to_phone_ms
            .iter()
            .take(200)
            .map(|ms| (Kind::ToPhone, String::new(), *ms)),
    );
    rows.extend(
        r.price_age_ms
            .iter()
            .take(20)
            .map(|(sym, ms)| (Kind::PriceAge, sym.chars().take(20).collect(), *ms)),
    );
    rows.retain(|(_, _, ms)| (0..=3_600_000).contains(ms));
    if !rows.is_empty() {
        let k = rows.len();
        let mut sql = String::from(
            "INSERT INTO speed_samples (user_id, device, kind, symbol, ms, at_ms) VALUES ",
        );
        let mut surql = String::new();
        let mut values: Vec<crate::storage::Value> = Vec::with_capacity(k * 6);
        for (i, (kind, symbol, ms)) in rows.iter().enumerate() {
            let b = i * 6;
            sql.push_str(&format!(
                "{}(?{},?{},?{},?{},?{},?{})",
                if i == 0 { "" } else { "," },
                b + 1,
                b + 2,
                b + 3,
                b + 4,
                b + 5,
                b + 6
            ));
            surql.push_str(&format!(
                "CREATE type::record('speed_samples', $id - {}) SET user_id = $p{}, device = $p{}, kind = $p{}, symbol = $p{}, ms = $p{}, at_ms = $p{};\n",
                k - 1 - i, b + 1, b + 2, b + 3, b + 4, b + 5, b + 6
            ));
            use crate::storage::ToSql;
            values.extend([
                user.to_value(),
                device.to_value(),
                kind.as_str().to_value(),
                symbol.to_value(),
                ms.to_value(),
                now_ms.to_value(),
            ]);
        }
        c.execute(q(sql, surql).new_ids("speed_samples", k as u32), values)?;
    }
    c.execute(
        q(
            "DELETE FROM speed_samples WHERE at_ms < ?1",
            "DELETE speed_samples WHERE at_ms < $p1",
        ),
        [now_ms - KEEP_MS],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Summary {
    pub kind: Kind,
    pub who: String,
    pub count: usize,
    pub p50_ms: i64,
    pub p95_ms: i64,
    pub max_ms: i64,
    /// Second-highest sample in the window; used by [Watch] so one isolated
    /// outlier blip does not fire a slowness alert while typical speed is fine.
    #[serde(skip)]
    pub second_max_ms: i64,
}

fn summarise(kind: Kind, who: String, mut ms: Vec<i64>) -> Option<Summary> {
    if ms.is_empty() {
        return None;
    }
    ms.sort_unstable();
    let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
    let max_ms = *ms.last().unwrap();
    let second_max_ms = if ms.len() >= 2 {
        ms[ms.len() - 2]
    } else {
        max_ms
    };
    Some(Summary {
        kind,
        who,
        count: ms.len(),
        p50_ms: at(0.5),
        p95_ms: at(0.95),
        max_ms,
        second_max_ms,
    })
}

/// Each kind overall ("all") and per device, since `since_ms`.
pub fn summaries(c: &Connection, since_ms: i64) -> crate::storage::Result<Vec<Summary>> {
    let mut st = c.prepare(q(
        "SELECT kind, device, symbol, ms FROM speed_samples WHERE at_ms >= ?1",
        "SELECT VALUE [kind, device, symbol, ms] FROM speed_samples WHERE at_ms >= $p1",
    ))?;
    let mut groups: HashMap<(Kind, String), Vec<i64>> = HashMap::new();
    let rows = st.query_map([since_ms], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    for row in rows {
        let (kind, device, symbol, ms) = row?;
        let Some(kind) = Kind::parse(&kind) else {
            continue;
        };
        let who = if symbol.is_empty() {
            device
        } else {
            format!("{device} · {symbol}")
        };
        groups.entry((kind, "all".into())).or_default().push(ms);
        groups.entry((kind, who)).or_default().push(ms);
    }
    let mut out: Vec<Summary> = groups
        .into_iter()
        .filter_map(|((k, who), ms)| summarise(k, who, ms))
        .collect();
    out.sort_by(|a, b| {
        (a.kind.as_str(), a.who != "all", &a.who).cmp(&(b.kind.as_str(), b.who != "all", &b.who))
    });
    Ok(out)
}

/// Remembers what was told, so a slow step is told once an hour and its
/// recovery once.
#[derive(Default)]
pub struct Watch {
    told: Mutex<HashMap<(Kind, String), i64>>,
}

impl Watch {
    /// What the owners should hear now, judged over the last ten minutes.
    pub fn review(&self, c: &Connection, now_ms: i64) -> crate::storage::Result<Vec<String>> {
        let current: Vec<Summary> = summaries(c, now_ms - WINDOW_MS)?
            .into_iter()
            .filter(|s| s.count >= MIN_SAMPLES && s.who != "all" && !s.who.contains(" · "))
            .collect();
        let mut out = Vec::new();
        let mut told = self.told.lock().unwrap();
        for s in &current {
            let Some(limit) = s.kind.too_slow_ms() else {
                continue;
            };
            let key = (s.kind, s.who.clone());
            if s.p95_ms > limit && s.second_max_ms > limit {
                if told.get(&key).is_none_or(|t| now_ms - t >= RETELL_MS) {
                    out.push(format!(
                        "{} are slow on {}: typical {}, worst {} (last 10 min)",
                        s.kind.words(),
                        s.who,
                        secs(s.p50_ms),
                        secs(s.p95_ms)
                    ));
                    told.insert(key, now_ms);
                }
            } else if told.remove(&key).is_some() {
                out.push(format!(
                    "{} are back to normal on {}: typical {}",
                    s.kind.words(),
                    s.who,
                    secs(s.p50_ms)
                ));
            }
        }
        Ok(out)
    }
}

fn secs(ms: i64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(orders: &[i64]) -> Report {
        Report {
            device: "Pixel".into(),
            transport: "native".into(),
            orders_ms: orders.to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn a_summary_gives_the_typical_and_the_worst() {
        let c = crate::db::open_in_memory().unwrap();
        record_report(&c, 1, &report(&[100, 120, 130, 140, 2000]), 1000).unwrap();
        let all = summaries(&c, 0).unwrap();
        let orders = all
            .iter()
            .find(|s| s.kind == Kind::Order && s.who == "all")
            .unwrap();
        assert_eq!((orders.count, orders.p50_ms, orders.max_ms), (5, 130, 2000));
        assert!(all.iter().any(|s| s.who == "Pixel (native)"));
    }

    #[test]
    fn a_full_report_is_one_insert_with_consecutive_ids() {
        let c = crate::db::open_in_memory().unwrap();
        record(&c, 1, "hub", Kind::ToHub, "", 5, 1000).unwrap();
        let first = c.last_insert_rowid();
        let mut r = report(&[100; 200]);
        r.to_phone_ms = vec![50; 200];
        r.price_age_ms.insert("XAUUSD".into(), 900);
        record_report(&c, 1, &r, 1000).unwrap();
        assert_eq!(c.last_insert_rowid(), first + 401);
        record(&c, 1, "hub", Kind::ToHub, "", 5, 1000).unwrap();
        assert_eq!(
            c.last_insert_rowid(),
            first + 402,
            "the next id follows the batch"
        );
        let all = summaries(&c, 0).unwrap();
        let count = |k: Kind| {
            all.iter()
                .find(|s| s.kind == k && s.who == "all")
                .map(|s| s.count)
        };
        assert_eq!(
            (
                count(Kind::Order),
                count(Kind::ToPhone),
                count(Kind::PriceAge)
            ),
            (Some(200), Some(200), Some(1))
        );
    }

    #[test]
    fn slow_orders_are_told_once_an_hour_and_their_recovery_once() {
        let c = crate::db::open_in_memory().unwrap();
        let w = Watch::default();
        let t0 = 10 * 3_600_000;
        record_report(&c, 1, &report(&[2500, 2600, 2700]), t0).unwrap();
        let told = w.review(&c, t0).unwrap();
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].starts_with("Orders are slow on Pixel (native): typical 2.6 s"),
            "{}",
            told[0]
        );
        assert!(
            w.review(&c, t0 + 60_000).unwrap().is_empty(),
            "not again within the hour"
        );
        record_report(&c, 1, &report(&[100, 110, 120]), t0 + 11 * 60_000).unwrap();
        let back = w.review(&c, t0 + 11 * 60_000).unwrap();
        assert_eq!(back.len(), 1, "{back:?}");
        assert!(
            back[0].starts_with("Orders are back to normal on Pixel (native)"),
            "{}",
            back[0]
        );
    }

    #[test]
    fn a_few_slow_samples_or_old_prices_are_not_an_alert() {
        let c = crate::db::open_in_memory().unwrap();
        let w = Watch::default();
        record_report(&c, 1, &report(&[5000, 5000]), 1000).unwrap();
        let mut r = report(&[]);
        r.price_age_ms.insert("GBPUSD".into(), 600_000);
        record_report(&c, 1, &r, 1000).unwrap();
        assert!(w.review(&c, 1000).unwrap().is_empty());
    }

    #[test]
    fn a_single_outlier_spike_does_not_fire_a_slow_alert() {
        let c = crate::db::open_in_memory().unwrap();
        let w = Watch::default();
        let t0 = 10 * 3_600_000;
        // 8 fast messages (~905 ms median) + 1 single 5.6 s Telegram blip -> no alert.
        for ms in [600, 700, 800, 900, 905, 1100, 1200, 1600, 5600] {
            record(&c, 0, "hub", Kind::ToHub, "", ms, t0).unwrap();
        }
        assert!(
            w.review(&c, t0).unwrap().is_empty(),
            "one isolated blip must not alert"
        );
        // A second slow sample in the same 10-min window DOES alert.
        record(&c, 0, "hub", Kind::ToHub, "", 5800, t0 + 1000).unwrap();
        let told = w.review(&c, t0 + 1000).unwrap();
        assert_eq!(told.len(), 1, "{told:?}");
    }
}
