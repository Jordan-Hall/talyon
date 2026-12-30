//! `stop_warning_rate <archive> <repaired archive> <year> <market>...`: how often each warning beside a stop would
//! show, over a year of recorded prices, for stops of 0.5 to 3 usual 15-minute candles. Prints counts only.
use std::{collections::BTreeMap, path::PathBuf};
use talyon_core::{
    model::Bar,
    price_range,
    rules::ticks::decode_day,
    stop_warning::{Look, warnings},
};

const STOPS: [f64; 5] = [0.5, 1.0, 1.5, 2.0, 3.0];

fn add(out: &mut Vec<Bar>, secs: i64, t: i64, mid: f64) {
    let start = t.div_euclid(secs) * secs;
    match out.last_mut() {
        Some(b) if b.time == start => {
            b.high = b.high.max(mid);
            b.low = b.low.min(mid);
            b.close = mid;
            b.volume += 1.0;
        }
        _ => out.push(Bar {
            time: start,
            open: mid,
            high: mid,
            low: mid,
            close: mid,
            volume: 1.0,
        }),
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (old, new, year) = (PathBuf::from(&a[1]), PathBuf::from(&a[2]), &a[3]);
    let mut total: BTreeMap<String, [u64; 5]> = BTreeMap::new();
    let mut asked = 0u64;
    for market in &a[4..] {
        let mut names: Vec<String> = std::fs::read_dir(old.join(market))
            .unwrap()
            .filter_map(|f| f.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with(year.as_str()))
            .collect();
        names.sort();
        let (mut m15, mut h1, mut spreads) = (Vec::new(), Vec::new(), Vec::new());
        for n in names {
            let better = new.join(market).join(&n);
            let path = if better.exists() {
                better
            } else {
                old.join(market).join(&n)
            };
            let Ok((ticks, _)) = decode_day(&std::fs::read(path).unwrap()) else {
                continue;
            };
            for t in ticks {
                // The archive is on the broker's clock.
                let broker = t.time_ms.div_euclid(1000);
                let s = broker
                    - if talyon_core::chart_frame::us_summer_time(broker - 10_800) {
                        10_800
                    } else {
                        7_200
                    };
                let mid = (t.bid + t.ask) / 2.0;
                add(&mut m15, 900, s, mid);
                add(&mut h1, 3_600, s, mid);
                spreads.resize(m15.len(), 0.0);
                spreads[m15.len() - 1] = t.ask - t.bid;
            }
        }
        // The broker's day: New York plus seven hours.
        let mut d1: Vec<Bar> = Vec::new();
        for b in &h1 {
            let off = if talyon_core::chart_frame::us_summer_time(b.time) {
                10_800
            } else {
                7_200
            };
            let day = (b.time + off).div_euclid(86_400) * 86_400 - off;
            match d1.last_mut() {
                Some(d) if (d.time - day).abs() < 7_200 => {
                    d.high = d.high.max(b.high);
                    d.low = d.low.min(b.low);
                    d.close = b.close;
                }
                _ => d1.push(Bar { time: day, ..*b }),
            }
        }
        let (mut here, mut n, mut none) = (BTreeMap::<String, [u64; 5]>::new(), 0u64, 0u64);
        let mut whys: BTreeMap<String, u64> = BTreeMap::new();
        for i in (400..m15.len()).step_by(4) {
            let now = m15[i].time + 900;
            let bars = &m15[i + 1 - 400..=i];
            let atr = bars[386..].iter().map(|b| b.high - b.low).sum::<f64>() / 14.0;
            let hi = h1.partition_point(|b| b.time + 3_600 <= now);
            let di = d1.partition_point(|b| b.time + 86_400 <= now);
            let hours = &h1[hi.saturating_sub(1_000)..hi];
            let ranges: Vec<_> = price_range::HOURS
                .iter()
                .map(|&(h, tf)| {
                    (
                        h,
                        price_range::range(
                            market,
                            tf,
                            h,
                            if tf == "M15" { bars } else { hours },
                            now,
                            None,
                            Some(m15[i].close),
                        ),
                    )
                })
                .collect();
            n += 1;
            for (h, r) in &ranges {
                if let Err(w) = r {
                    *whys
                        .entry(format!(
                            "{h}h: {}",
                            w.split(['.', ',']).next().unwrap_or("")
                        ))
                        .or_default() += 1;
                }
            }
            none += u64::from(ranges[0].1.is_err());
            for (k, times) in STOPS.iter().enumerate() {
                let stop = atr * times;
                for (h, r) in &ranges {
                    if r.as_ref()
                        .is_ok_and(|r| price_range::stop_note(r, stop).is_some())
                    {
                        here.entry(format!("range {h}h")).or_default()[k] += 1;
                    }
                }
                let look = Look {
                    symbol: market,
                    m15: bars,
                    h1: hours,
                    d1: &d1[di.saturating_sub(300)..di],
                    now,
                    spread: spreads[i],
                };
                for w in warnings(&look, Some(stop)) {
                    here.entry(w.id.into()).or_default()[k] += 1;
                }
            }
        }
        asked += n;
        println!(
            "{market}: {n} times asked, no 1 hour range {:.1}%",
            100.0 * none as f64 / n.max(1) as f64
        );
        for (w, x) in &whys {
            println!("  none {:4.1}% {w}", 100.0 * *x as f64 / n.max(1) as f64);
        }
        for (k, v) in here {
            println!(
                "  {k:10} {}",
                v.map(|x| format!("{:5.1}%", 100.0 * x as f64 / n as f64))
                    .join(" ")
            );
            for (t, x) in total.entry(k).or_default().iter_mut().zip(v) {
                *t += x;
            }
        }
    }
    println!("ALL, {asked} times, stops of {STOPS:?} usual 15-minute candles");
    for (k, v) in total {
        println!(
            "  {k:10} {}",
            v.map(|x| format!("{:5.1}%", 100.0 * x as f64 / asked as f64))
                .join(" ")
        );
    }
}
