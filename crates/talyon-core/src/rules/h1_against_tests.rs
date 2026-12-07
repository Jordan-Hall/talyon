use super::*;

fn long(entry: f64, risk: f64, opened: i64) -> Watch {
    Watch {
        ticket: 1,
        symbol: "BTCUSD".into(),
        side: Side::Buy,
        entry,
        risk,
        opened,
        peak_r: 0.0,
    }
}

#[test]
fn closes_on_an_hourly_close_through_the_entry_after_a_quarter_r() {
    let mut w = long(100.0, 10.0, 0);
    // +0.2R, an H1 close below the entry: not armed yet.
    assert!(!step(&mut w, 102.0, 102.0, Some((3_600, 99.0))));
    // +0.3R with the same bar: armed, and that bar is against -> close.
    assert!(step(&mut w, 103.0, 103.0, Some((3_600, 99.0))));
    // A bar that closed on our side never closes it.
    let mut w = long(100.0, 10.0, 0);
    assert!(!step(&mut w, 103.0, 103.0, Some((3_600, 101.0))));
    // A bar that closed before the fill does not count.
    let mut w = long(100.0, 10.0, 7_200);
    assert!(!step(&mut w, 103.0, 103.0, Some((7_200, 90.0))));
    // A short mirrors it, on the ask.
    let mut s = Watch {
        side: Side::Sell,
        ..long(100.0, 10.0, 0)
    };
    assert!(
        !step(&mut s, 96.0, 97.6, Some((3_600, 101.0))),
        "ask 97.6 is +0.24R"
    );
    assert!(step(&mut s, 96.0, 97.4, Some((3_600, 101.0))));
}

#[test]
fn the_peak_is_stored_in_steps_as_the_desk_persists_it() {
    let mut w = long(100.0, 10.0, 0);
    step(&mut w, 100.4, 100.4, None);
    assert!(w.peak_r == 0.0, "0.04R is not more than one step");
    step(&mut w, 102.4, 102.4, None);
    assert!((w.peak_r - 0.24).abs() < 1e-12);
    // 0.27R decides on 0.27 but is not stored (not > 0.24 + 0.05)...
    assert!(step(&mut w, 102.7, 102.7, Some((3_600, 99.0))));
    let mut w2 = long(100.0, 10.0, 0);
    step(&mut w2, 102.4, 102.4, None);
    step(&mut w2, 102.7, 102.7, None);
    assert!((w2.peak_r - 0.24).abs() < 1e-12);
    // ...so once price falls back, the stored 0.24 does not arm it.
    assert!(!step(&mut w2, 100.5, 100.5, Some((3_600, 99.0))));
}

#[test]
fn a_position_without_a_protective_stop_is_not_watched() {
    let p = crate::model::Position {
        ticket: 9,
        symbol: "BTCUSD".into(),
        side: Side::Buy,
        price_open: 100.0,
        sl: 0.0,
        time_open: 5,
        ..Default::default()
    };
    assert!(watch(&p).is_none());
    let p = crate::model::Position { sl: 90.0, ..p };
    assert_eq!(watch(&p).unwrap().risk, 10.0);
    let p = crate::model::Position { sl: 105.0, ..p };
    assert!(watch(&p).is_none(), "a stop beyond the entry is not a risk");
}

// ---- parity with the live desk ------------------------------------------------

#[derive(serde::Deserialize)]
struct Fixture {
    symbols: std::collections::BTreeMap<String, SymbolData>,
}
#[derive(serde::Deserialize)]
struct SymbolData {
    spread: f64,
    h1: Vec<[i64; 2]>,
    m5: Vec<[i64; 5]>,
    trades: Vec<Trade>,
}
#[derive(serde::Deserialize)]
struct Trade {
    time: i64,
    side: String,
    entry: String,
    stop_distance: String,
    exit: i64,
    reason: String,
    #[serde(default)]
    peak_r: Option<String>,
    #[serde(default)]
    h1_close_r: Option<String>,
}

fn f(bits: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(bits, 16).unwrap())
}

/// The same walk as scripts/h1_against_parity.py: quotes from M5 bars (open,
/// nearer extreme, other extreme, close), the broker's stop and target first,
/// then one management pass on each quote.
fn walk(
    t: &Trade,
    spread: f64,
    m5: &[[i64; 5]],
    h1: &[(i64, f64)],
    max_days: i64,
) -> (i64, &'static str, Option<(f64, f64)>) {
    let side = if t.side == "buy" {
        Side::Buy
    } else {
        Side::Sell
    };
    let (entry, distance) = (f(&t.entry), f(&t.stop_distance));
    let (stop, target) = if side == Side::Buy {
        (entry - distance, entry + 3.0 * distance)
    } else {
        (entry + distance, entry - 3.0 * distance)
    };
    let opened = t.time + 3_600;
    let mut w = Watch {
        ticket: 1,
        symbol: "BTCUSD".into(),
        side,
        entry,
        risk: distance,
        opened,
        peak_r: 0.0,
    };
    let half = spread / 2.0;
    let start = m5.partition_point(|b| b[0] < opened);
    for b in &m5[start..] {
        if b[0] >= opened + max_days * 86_400 {
            break;
        }
        let (o, h, l, c) = (
            b[1] as f64 / 100.0,
            b[2] as f64 / 100.0,
            b[3] as f64 / 100.0,
            b[4] as f64 / 100.0,
        );
        let (first, second) = if c >= o { (l, h) } else { (h, l) };
        for (ts, mid) in [
            (b[0], o),
            (b[0] + 100, first),
            (b[0] + 200, second),
            (b[0] + 300, c),
        ] {
            let (bid, ask) = (mid - half, mid + half);
            if side == Side::Buy {
                if bid <= stop {
                    return (ts, "stop", None);
                }
                if bid >= target {
                    return (ts, "target", None);
                }
            } else {
                if ask >= stop {
                    return (ts, "stop", None);
                }
                if ask <= target {
                    return (ts, "target", None);
                }
            }
            let i = h1.partition_point(|(closed, _)| *closed <= ts);
            let last = i.checked_sub(1).map(|i| h1[i]);
            let before = w.peak_r;
            if step(&mut w, bid, ask, last) {
                let peak = before.max(current_r(&w, bid, ask));
                let (_, close) = last.unwrap();
                let against = if side == Side::Buy {
                    close - entry
                } else {
                    entry - close
                } / distance;
                return (ts, "h1_against", Some((peak, against)));
            }
        }
    }
    (0, "open", None)
}

#[test]
fn exits_at_the_same_moment_as_the_live_desk() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/h1_against_parity.json");
    let raw = std::fs::read_to_string(&path).unwrap();
    let max_days: i64 = serde_json::from_str::<serde_json::Value>(&raw).unwrap()["max_days"]
        .as_i64()
        .unwrap();
    let fixture: Fixture = serde_json::from_str(&raw).unwrap();
    let (mut trades, mut h1_exits) = (0usize, 0usize);
    for (symbol, data) in &fixture.symbols {
        let h1: Vec<(i64, f64)> = data
            .h1
            .iter()
            .map(|r| (r[0], r[1] as f64 / 100.0))
            .collect();
        for t in &data.trades {
            let (exit, reason, detail) = walk(t, data.spread, &data.m5, &h1, max_days);
            let ctx = format!("{symbol} {} {} entry {}", t.time, t.side, f(&t.entry));
            assert_eq!((exit, reason), (t.exit, t.reason.as_str()), "{ctx}");
            if let (Some((peak, against)), Some(p), Some(a)) = (detail, &t.peak_r, &t.h1_close_r) {
                assert_eq!(peak.to_bits(), f(p).to_bits(), "{ctx}: peak R");
                assert_eq!(against.to_bits(), f(a).to_bits(), "{ctx}: H1 close R");
            }
            trades += 1;
            if reason == "h1_against" {
                h1_exits += 1;
            }
        }
    }
    assert!(
        trades > 200 && h1_exits > 100,
        "the fixture exercises the exit ({trades} trades, {h1_exits} by the rule)"
    );
    eprintln!(
        "h1_against parity: {trades} trades, identical exit time and reason; {h1_exits} closed by the rule"
    );
}
