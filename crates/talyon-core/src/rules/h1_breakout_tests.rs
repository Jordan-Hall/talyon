use super::*;
use crate::model::{BrokerCommand, SymbolSpec};
use crate::rules::strategy::{self, Blocked, Entry, Guards, Strategy};

fn bar(time: i64, o: f64, h: f64, l: f64, c: f64) -> Bar {
    Bar {
        time,
        open: o,
        high: h,
        low: l,
        close: c,
        volume: 1.0,
    }
}

/// A steady H1 climb (so H4 is bullish), quiet for the last 13 bars, then a
/// close well above the quiet range.
fn rising_then_break(n: usize) -> Vec<Bar> {
    let mut out = Vec::new();
    let mut price = 60_000.0;
    for i in 0..n {
        let t = i as i64 * 3600;
        if i + 14 >= n && i + 1 < n {
            out.push(bar(t, price, price + 40.0, price - 40.0, price));
        } else if i + 1 == n {
            out.push(bar(t, price, price + 160.0, price - 10.0, price + 150.0));
        } else {
            out.push(bar(t, price, price + 60.0, price - 20.0, price + 40.0));
            price += 40.0;
        }
    }
    out
}

#[test]
fn presets_carry_the_desks_live_parameters() {
    let btc = Model::btc();
    assert_eq!(
        (
            btc.lookback,
            btc.stop_atr,
            btc.h4,
            btc.max_mom_atr,
            btc.min_stop,
            btc.max_spread_fraction
        ),
        (12, 1.5, H4Filter::NotAgainst, 3.0, 65.0, 0.10)
    );
    assert!(
        btc.continuous && !Model::gold().continuous,
        "BTC trades every hour; gold has daily and weekend breaks"
    );
    let mut h1: Vec<Bar> = (0..20).map(|i| bar(i * 3600, 1.0, 1.0, 1.0, 1.0)).collect();
    assert!(!recent_gap(&h1));
    h1.remove(15);
    assert!(recent_gap(&h1));
    h1.remove(1);
    assert!(
        recent_gap(&h1[..14]) && !recent_gap(&h1[2..14]),
        "only the bars the decision reads"
    );
    let gold = Model::gold();
    assert_eq!(
        (
            gold.lookback,
            gold.stop_atr,
            gold.h4,
            gold.max_mom_atr,
            gold.min_stop
        ),
        (12, 1.0, H4Filter::With, 0.0, 3.5)
    );
    let st = preset(BTC_ID, "BTCUSD").unwrap();
    assert!(!st.enabled, "off until the owner turns it on");
    assert_eq!(st.tag(), "st:h1_breakout");
    assert_eq!(
        (
            st.timeframe.as_str(),
            st.tp_r,
            st.cooldown_bars,
            st.with_bias_only
        ),
        ("H1", 3.0, 0, false)
    );
    assert_eq!(st.session.days, [true; 7], "BTC trades weekends");
    assert!(
        st.owns_management(),
        "house breakeven/trailing would change the replayed exits"
    );
    let g = preset(GOLD_ID, "XAUUSD").unwrap();
    assert_eq!(g.tag(), "st:gold_breakout_h1");
    assert!(
        !GOLD_ID.contains(BTC_ID) && !BTC_ID.contains(GOLD_ID),
        "daily results match strategies by tag substring"
    );
    assert!(
        !g.tag().contains(&st.tag()),
        "daily P&L is matched by tag substring"
    );
    assert!(preset("other", "X").is_none());
}

#[test]
fn the_phones_entry_json_round_trips_with_its_extra_keys() {
    // Exactly what the Android Entry serialises: every field, kind-specific or not.
    let json = r#"{"kind":"h1_breakout","kinds":["bos","choch"],"min_touches":2,"min_score":0.5,
        "model":{"lookback":12,"stop_atr":1.5,"h4":"not_against","max_mom_atr":3.0,"max_bar_atr":0.0,"min_stop":65.0,"max_spread_fraction":0.1,"continuous":true},
        "small_account":{}}"#;
    let entry: Entry = serde_json::from_str(json).unwrap();
    assert_eq!(
        entry,
        Entry::H1Breakout {
            model: Model::btc()
        }
    );
    let partial: Entry =
        serde_json::from_str(r#"{"kind":"h1_breakout","model":{"stop_atr":1.0}}"#).unwrap();
    assert_eq!(
        partial,
        Entry::H1Breakout {
            model: Model {
                stop_atr: 1.0,
                ..Model::default()
            }
        }
    );
}

#[test]
fn a_close_above_the_range_with_the_h4_trend_is_a_long() {
    let h1 = rising_then_break(560);
    let b = evaluate_h1(&Model::default(), &h1, 0).expect("breakout");
    assert_eq!((b.side, b.h4), (Side::Buy, Trend::Bull));
    assert!(b.close > b.range_high);
    assert_eq!(b.stop_distance, (atr(&h1) * 1.5).max(0.0));
    // One bar earlier, inside the range: nothing.
    assert!(evaluate_h1(&Model::default(), &h1[..h1.len() - 1], 0).is_none());
}

#[test]
fn the_h4_filter_and_the_momentum_cap_decide_like_the_desk() {
    // Mirror the climb into a fall: H4 bearish, last bar breaks UP.
    let up = rising_then_break(560);
    let top = 200_000.0;
    let mut down: Vec<Bar> = up
        .iter()
        .map(|b| {
            bar(
                b.time,
                top - b.open,
                top - b.low,
                top - b.high,
                top - b.close,
            )
        })
        .collect();
    let last = down.last_mut().unwrap();
    *last = bar(
        last.time,
        last.open,
        last.open + 160.0,
        last.open - 10.0,
        last.open + 150.0,
    );
    assert!(
        evaluate(
            &Model::default(),
            &down,
            &resample_h4(&down, 0, last_close(&down))
        )
        .is_none(),
        "long against a bear H4"
    );
    assert!(
        evaluate_h1(&Model::btc(), &down, 0).is_none(),
        "not_against still refuses a long into a bear H4"
    );
    // With the trend, a momentum cap below the move skips it.
    let capped = Model {
        max_mom_atr: 0.1,
        ..Model::default()
    };
    assert!(evaluate_h1(&capped, &up, 0).is_none());
    // Too little history: the desk has no context and takes nothing.
    assert!(evaluate_h1(&Model::default(), &up[up.len() - 200..], 0).is_none());
}
fn last_close(h1: &[Bar]) -> i64 {
    h1.last().unwrap().time + 3600
}

#[test]
fn h4_buckets_follow_the_broker_clock() {
    let h1: Vec<Bar> = (0..12)
        .map(|i| {
            bar(
                i * 3600,
                1.0 + i as f64,
                2.0 + i as f64,
                0.5,
                1.5 + i as f64,
            )
        })
        .collect();
    let utc = resample_h4(&h1, 0, 12 * 3600);
    assert_eq!(
        utc.iter().map(|b| b.time).collect::<Vec<_>>(),
        vec![0, 14_400, 28_800]
    );
    // Server UTC+3: H4 starts at 01:00, 05:00, 09:00 UTC; 00:00 and 09:00-12:00 are partial/forming.
    let server = resample_h4(&h1, 3 * 3600, 12 * 3600);
    assert_eq!(
        server.iter().map(|b| b.time).collect::<Vec<_>>(),
        vec![-3 * 3600, 3600, 5 * 3600]
    );
    assert_eq!(
        (server[1].open, server[1].high, server[1].close),
        (2.0, 6.0, 5.5)
    );
    // A forming bucket is never used.
    assert_eq!(resample_h4(&h1, 0, 11 * 3600).len(), 2);
}

fn breakout_strategy() -> Strategy {
    Strategy {
        enabled: true,
        ..preset(BTC_ID, "BTCUSD").unwrap()
    }
}

#[test]
fn plan_enters_at_the_quote_and_measures_stop_and_target_from_it() {
    let st = breakout_strategy();
    let h1 = rising_then_break(560);
    let sig = strategy::breakout_signal(&Model::btc(), &h1, 0).unwrap();
    let last = *h1.last().unwrap();
    let b = evaluate_h1(&Model::btc(), &h1, 0).unwrap();
    let (bid, ask) = (last.close - 2.0, last.close + 2.0);
    let g = Guards {
        equity: 10_000.0,
        quote: Some((bid, ask)),
        ..Default::default()
    };
    let BrokerCommand::Market {
        side,
        sl,
        tp,
        comment,
        volume,
        ..
    } = strategy::plan(&st, &sig, &last, &SymbolSpec::btcusd(), 0.0, &g).unwrap()
    else {
        panic!("market")
    };
    let want = levels(&b, bid, ask, 3.0);
    assert_eq!((side, comment.as_str()), (Side::Buy, "st:h1_breakout"));
    assert!(
        sl <= want.stop + 1e-9 && want.stop - sl < 0.01 + 1e-9,
        "stop rounded outward to the tick: {sl} vs {}",
        want.stop
    );
    assert!(
        (tp - want.target).abs() <= 0.005 + 1e-9,
        "target to the nearest tick: {tp} vs {}",
        want.target
    );
    assert!(volume > 0.0);
    // Spread above 10% of the stop distance: the desk skips it, so does the phone.
    let wide = b.stop_distance * 0.11;
    let g = Guards {
        quote: Some((last.close, last.close + wide)),
        ..g
    };
    assert_eq!(
        strategy::plan(&st, &sig, &last, &SymbolSpec::btcusd(), 0.0, &g),
        Err(Blocked::SpreadTooWide)
    );
}

#[test]
fn the_h1_against_option_round_trips_and_an_older_install_reads_as_the_presets() {
    let list = vec![
        preset(BTC_ID, "BTCUSD").unwrap(),
        preset(GOLD_ID, "XAUUSD").unwrap(),
    ];
    let json = serde_json::to_value(&list[0]).unwrap();
    assert!(json["exit_h1_against"].is_null());
    assert!(
        json.get("silence_posts").is_none(),
        "the hub posts it silenced are gone, and so is the option"
    );
    // An install from before: no h1 option, and the retired silencing option still in the file.
    let mut old = json.clone();
    old.as_object_mut().unwrap().remove("exit_h1_against");
    old.as_object_mut()
        .unwrap()
        .insert("silence_posts".into(), serde_json::json!("channel"));
    let old: Strategy = serde_json::from_value(old).unwrap();
    assert!(old.h1_against_exit(), "BTC: on, as the live desk runs it");
    assert!(
        !preset(GOLD_ID, "XAUUSD").unwrap().h1_against_exit(),
        "gold: off"
    );
    assert!(
        !Strategy {
            exit_h1_against: Some(false),
            ..old.clone()
        }
        .h1_against_exit(),
        "the owner's choice wins"
    );
}

// ---- parity with the Python desk ------------------------------------------

#[derive(serde::Deserialize)]
struct Fixture {
    symbols: std::collections::BTreeMap<String, SymbolData>,
}
#[derive(serde::Deserialize)]
struct SymbolData {
    spread: f64,
    h1: Vec<[i64; 5]>,
    h4: Vec<[i64; 5]>,
    cases: Vec<Case>,
}
#[derive(serde::Deserialize)]
struct Case {
    name: String,
    model: Model,
    tp_r: f64,
    evaluated: usize,
    #[serde(default)]
    refires: usize,
    signals: Vec<Expected>,
}
#[derive(serde::Deserialize, Debug)]
struct Expected {
    time: i64,
    side: String,
    h4: String,
    atr: String,
    stop_distance: String,
    range_high: String,
    range_low: String,
    entry: String,
    stop: String,
    target: String,
}

fn from_cents(r: &[i64; 5]) -> Bar {
    // Integer cents / 100 is the correctly rounded double, as Python's float("123.45").
    bar(
        r[0],
        r[1] as f64 / 100.0,
        r[2] as f64 / 100.0,
        r[3] as f64 / 100.0,
        r[4] as f64 / 100.0,
    )
}
fn f(bits: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(bits, 16).unwrap())
}

/// Python decisions vs Rust decisions on the same bars, every H1 close.
/// Returns (cases, signals, h4 resample mismatches) for the report.
fn check_parity(path: &std::path::Path) -> (usize, usize, usize) {
    let fixture: Fixture = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let (mut cases, mut total, mut h4_mismatch) = (0, 0, 0);
    for (symbol, data) in &fixture.symbols {
        let h1: Vec<Bar> = data.h1.iter().map(from_cents).collect();
        let h4: Vec<Bar> = data.h4.iter().map(from_cents).collect();
        let spec = if symbol == "BTCUSD" {
            SymbolSpec::btcusd()
        } else {
            SymbolSpec::xauusd()
        };
        let half = data.spread / 2.0;
        for case in &data.cases {
            cases += 1;
            assert_eq!(
                case.evaluated,
                h1.len(),
                "{symbol} {}: evaluated every H1 close",
                case.name
            );
            let mut got = Vec::new();
            let mut vetoed = 0usize;
            for i in 0..h1.len() {
                let closed_at = h1[i].time + 3600;
                let h4_now: Vec<Bar> = h4
                    .iter()
                    .filter(|b| b.time + 14_400 <= closed_at)
                    .copied()
                    .collect();
                let rust = evaluate(&case.model, &h1[..=i], &h4_now);
                // The live path rebuilds H4 from H1 itself; count where that differs.
                if rust.as_ref().map(|b| (b.side, b.time))
                    != evaluate_h1(&case.model, &h1[..=i], 0).map(|b| (b.side, b.time))
                {
                    h4_mismatch += 1;
                }
                // The desk's spread veto runs on the quote; the engine applies it in plan().
                if let Some(b) = rust {
                    if spread_ok(&case.model, &b, data.spread) {
                        got.push((i, b));
                    } else {
                        vetoed += 1;
                        let st = Strategy {
                            enabled: true,
                            entry: Entry::H1Breakout {
                                model: case.model.clone(),
                            },
                            ..preset(BTC_ID, symbol).unwrap()
                        };
                        let sig = strategy::breakout_signal(&case.model, &h1[..=i], 0).unwrap();
                        let g = Guards {
                            equity: 1_000_000.0,
                            quote: Some((h1[i].close - half, h1[i].close + half)),
                            ..Default::default()
                        };
                        assert_eq!(
                            strategy::plan(&st, &sig, &h1[i], &spec, 0.0, &g),
                            Err(Blocked::SpreadTooWide)
                        );
                    }
                }
            }
            let want_times: Vec<i64> = case.signals.iter().map(|w| w.time).collect();
            let extra: Vec<String> = got
                .iter()
                .filter(|(_, b)| !want_times.contains(&b.time))
                .map(|(_, b)| {
                    format!(
                        "{} {:?} close={} atr={} dist={} h4={:?} spread_frac={:.4}",
                        b.time,
                        b.side,
                        b.close,
                        b.atr,
                        b.stop_distance,
                        b.h4,
                        data.spread / b.stop_distance
                    )
                })
                .take(20)
                .collect();
            let missing: Vec<i64> = want_times
                .iter()
                .filter(|t| !got.iter().any(|(_, b)| b.time == **t))
                .copied()
                .take(20)
                .collect();
            assert_eq!(
                got.len(),
                case.signals.len(),
                "{symbol} {}: signal count; rust only {extra:#?}; python only {missing:?}",
                case.name
            );
            for ((i, b), want) in got.iter().zip(&case.signals) {
                let ctx = format!("{symbol} {} at {}", case.name, want.time);
                assert_eq!(b.time, want.time, "{ctx}");
                assert_eq!(
                    if b.side == Side::Buy { "buy" } else { "sell" },
                    want.side,
                    "{ctx}"
                );
                assert_eq!(format!("{:?}", b.h4).to_lowercase(), want.h4, "{ctx}");
                assert_eq!(b.atr.to_bits(), f(&want.atr).to_bits(), "{ctx} atr");
                assert_eq!(
                    b.stop_distance.to_bits(),
                    f(&want.stop_distance).to_bits(),
                    "{ctx} stop distance"
                );
                assert_eq!(
                    b.range_high.to_bits(),
                    f(&want.range_high).to_bits(),
                    "{ctx}"
                );
                assert_eq!(b.range_low.to_bits(), f(&want.range_low).to_bits(), "{ctx}");
                let close = h1[*i].close;
                let (bid, ask) = (close - half, close + half);
                assert!(spread_ok(&case.model, b, ask - bid));
                let lv = levels(b, bid, ask, case.tp_r);
                assert_eq!(lv.entry.to_bits(), f(&want.entry).to_bits(), "{ctx} entry");
                assert_eq!(lv.stop.to_bits(), f(&want.stop).to_bits(), "{ctx} stop");
                assert_eq!(
                    lv.target.to_bits(),
                    f(&want.target).to_bits(),
                    "{ctx} target"
                );
                // The order the engine would send: the same levels on the broker's tick grid.
                let st = Strategy {
                    enabled: true,
                    entry: Entry::H1Breakout {
                        model: case.model.clone(),
                    },
                    tp_r: case.tp_r,
                    ..preset(BTC_ID, symbol).unwrap()
                };
                let sig = strategy::breakout_signal(&case.model, &h1[..=*i], 0).unwrap();
                let g = Guards {
                    equity: 1_000_000.0,
                    quote: Some((bid, ask)),
                    ..Default::default()
                };
                let BrokerCommand::Market { side, sl, tp, .. } =
                    strategy::plan(&st, &sig, &h1[*i], &spec, 0.0, &g).unwrap()
                else {
                    panic!("{ctx}")
                };
                assert_eq!(side, b.side, "{ctx}");
                let tick = spec.tick_size;
                assert!(
                    (sl - lv.stop).abs() < tick + 1e-6
                        && (if side == Side::Buy {
                            sl <= lv.stop + 1e-6
                        } else {
                            sl >= lv.stop - 1e-6
                        }),
                    "{ctx} stop {sl} vs desk {}",
                    lv.stop
                );
                assert!(
                    (tp - lv.target).abs() <= tick / 2.0 + 1e-6,
                    "{ctx} target {tp} vs desk {}",
                    lv.target
                );
            }
            total += got.len();
            eprintln!(
                "{symbol} {}: {} H1 closes, {} entries identical, {vetoed} breakouts skipped by the spread veto on both sides, {} desk re-reads of an earlier bar (journal-dropped) excluded",
                case.name,
                h1.len(),
                got.len(),
                case.refires
            );
        }
    }
    (cases, total, h4_mismatch)
}

#[test]
fn python_and_rust_take_the_same_trades_on_the_same_bars() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/h1_breakout_parity.json");
    let (cases, signals, mismatch) = check_parity(&path);
    assert_eq!(cases, 3);
    assert!(
        signals > 300,
        "the fixture exercises hundreds of entries ({signals})"
    );
    eprintln!(
        "h1_breakout parity: {cases} cases, {signals} identical entries; H4-from-H1 differs from the replay's H4 on {mismatch} closes"
    );
}

/// The same check on any fixture, e.g. a full year:
/// GD_H1_PARITY=path cargo test -p gd-core h1_breakout_parity_any -- --ignored --nocapture
#[test]
#[ignore]
fn h1_breakout_parity_any() {
    let path = std::env::var("GD_H1_PARITY").expect("GD_H1_PARITY");
    let (cases, signals, mismatch) = check_parity(std::path::Path::new(&path));
    eprintln!(
        "h1_breakout parity: {cases} cases, {signals} identical entries; H4-from-H1 differs from the replay's H4 on {mismatch} closes"
    );
}
