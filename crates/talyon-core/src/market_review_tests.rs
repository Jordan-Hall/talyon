use super::*;
use crate::market_structure::compute;

fn walk(n: usize, seed: u64) -> Vec<Candle> {
    let mut state = seed;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % 10_000) as f64 / 10_000.0
    };
    let mut price = 2000.0;
    let mut out = Vec::new();
    for i in 0..n {
        let drift = if (i / 40) % 2 == 0 { 0.6 } else { -0.6 };
        let open = price;
        let close = (open + drift + (next() - 0.5) * 8.0).max(1.0);
        let high = open.max(close) + next() * 3.0;
        let low = (open.min(close) - next() * 3.0).max(0.5);
        out.push(Candle {
            time: 1_700_000_000 + i as i64 * 300,
            open,
            high,
            low,
            close,
        });
        price = close;
    }
    out
}

fn fixture_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/trade-review-btc.json")
}

fn fixture() -> (serde_json::Value, Vec<Candle>, Trade) {
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(fixture_path()).unwrap()).unwrap();
    let bars: Vec<Candle> = serde_json::from_value(doc["bars"].clone()).unwrap();
    let trade: Trade = serde_json::from_value(doc["trade"].clone()).unwrap();
    (doc, bars, trade)
}

#[test]
fn prices_read_as_people_write_them() {
    assert_eq!(price_text(85_300.0, 2), "85,300");
    assert_eq!(price_text(85_134.26, 2), "85,134.26");
    assert_eq!(price_text(2650.45, 2), "2,650.45");
    assert_eq!(price_text(1.0842, 5), "1.08420");
    assert_eq!(price_text(999.999, 2), "1,000");
    assert_eq!(price_text(123_456_789.0, 0), "123,456,789");
    assert_eq!(price_text(-41.5, 2), "−41.50");
    assert_eq!(price_text(0.0, 2), "0");
}

#[test]
fn a_truncated_window_yields_exactly_the_marks_known_by_then() {
    for (bars, entry) in [
        (walk(300, 7), 180),
        (walk(260, 99), 150),
        (walk(400, 5), 320),
    ] {
        for buy in [true, false] {
            let trade = Trade {
                buy,
                entry_index: entry,
                exit_index: None,
                entry: bars[entry].close,
                digits: Some(2),
            };
            let full = focus(&bars, &compute(&bars, &Config::default()).unwrap(), &trade).unwrap();
            for k in entry + 1..=bars.len() {
                let part = &bars[..k];
                let prefix =
                    focus(part, &compute(part, &Config::default()).unwrap(), &trade).unwrap();
                let known: Vec<Focus> = full
                    .iter()
                    .filter(|f| f.known_at < k)
                    .map(|f| Focus {
                        until: f.until.filter(|&u| u < k),
                        ..f.clone()
                    })
                    .collect();
                assert_eq!(prefix, known, "k={k} buy={buy}");
            }
        }
    }
}

#[test]
fn setup_is_at_most_five_marks_all_known_by_the_entry_and_the_trade_adds_at_most_four() {
    for seed in 1..40 {
        let bars = walk(320, seed);
        let events = compute(&bars, &Config::default()).unwrap();
        for buy in [true, false] {
            let trade = Trade {
                buy,
                entry_index: 200,
                exit_index: Some(260),
                entry: bars[200].close,
                digits: None,
            };
            let out = focus(&bars, &events, &trade).unwrap();
            let setup: Vec<_> = out.iter().filter(|f| f.setup).collect();
            assert!(setup.len() <= MAX_SETUP_ITEMS);
            assert!(setup.iter().all(|f| f.known_at <= 200));
            let during: Vec<_> = out.iter().filter(|f| !f.setup).collect();
            assert!(during.len() <= MAX_TRADE_ITEMS);
            assert!(during.iter().all(|f| f.known_at > 200 && f.known_at <= 260));
            assert!(out.windows(2).all(|w| w[0].known_at <= w[1].known_at));
            assert!(
                out.iter()
                    .all(|f| f.index <= f.known_at && f.until.is_none_or(|u| u > f.known_at))
            );
            let dir = if buy {
                Direction::Bullish
            } else {
                Direction::Bearish
            };
            // Breaks in the setup: the latest with the trade, and one against only when newer.
            let breaks: Vec<_> = setup
                .iter()
                .filter(|f| matches!(f.kind, FocusKind::Bos | FocusKind::Choch))
                .collect();
            assert!(breaks.len() <= 2);
            if breaks.len() == 2 {
                assert!(breaks.iter().any(|f| f.direction == dir));
            }
            for f in &setup {
                match f.kind {
                    FocusKind::Resistance => assert!(f.price > trade.entry),
                    FocusKind::Support => assert!(f.price < trade.entry),
                    // A buy's sweep is of the lows under it; a sell's of the highs.
                    FocusKind::Sweep => assert_eq!(f.direction == Direction::Bullish, buy),
                    _ => {}
                }
            }
        }
    }
}

#[test]
fn the_fixture_trade_tells_its_story() {
    let (_, bars, trade) = fixture();
    let out = focus(&bars, &compute(&bars, &Config::default()).unwrap(), &trade).unwrap();
    let words: Vec<(bool, &str, &str)> = out
        .iter()
        .map(|f| (f.setup, f.label.as_str(), f.caption.as_str()))
        .collect();
    for f in &out {
        println!(
            "{:>3} {:>3} {:?} {:<18} {}",
            f.index, f.known_at, f.until, f.label, f.caption
        );
    }
    let has = |setup: bool, label: &str| words.iter().any(|w| w.0 == setup && w.1 == label);
    assert!(has(true, "CHoCH ▲"), "{words:?}");
    assert!(has(true, "Swept"), "{words:?}");
    assert!(has(true, "Liquidity"), "{words:?}");
    assert!(has(true, "Resistance") && has(true, "Support"), "{words:?}");
    assert!(has(false, "Now support"), "{words:?}");
    assert!(words.iter().any(|w| !w.0 && w.1 == "BOS ▲"), "{words:?}");
    assert!(words.iter().any(|w| w.2 == "CHoCH ▲ — buyers took control"));
    assert!(
        words.iter().any(|w| w.2 == "Liquidity swept below 84,598"),
        "{words:?}"
    );
}

/// Every host test reads this answer; regenerate with GD_UPDATE_FIXTURES=1.
#[test]
fn the_fixture_answer_is_the_one_the_hosts_test_against() {
    let (mut doc, _, _) = fixture();
    let request = serde_json::json!({"bars": doc["bars"], "trade": doc["trade"]});
    let answer: serde_json::Value =
        serde_json::from_str(&evaluate_json(&request.to_string())).unwrap();
    assert_eq!(answer["ok"], true);
    if std::env::var_os("GD_UPDATE_FIXTURES").is_some() {
        doc["expected"] = answer;
        std::fs::write(
            fixture_path(),
            serde_json::to_string_pretty(&doc).unwrap() + "\n",
        )
        .unwrap();
        return;
    }
    assert_eq!(
        doc["expected"], answer,
        "the fixture's answer is stale: run with GD_UPDATE_FIXTURES=1"
    );
}

#[test]
fn json_carries_the_plain_structure_unchanged_and_refuses_bad_trades() {
    let bars = walk(160, 3);
    let bar_json: Vec<_> = bars.iter().map(|b| serde_json::json!({"time": b.time, "open": b.open, "high": b.high, "low": b.low, "close": b.close})).collect();
    let plain: serde_json::Value = serde_json::from_str(&market_structure::evaluate_json(
        &serde_json::json!({"bars": bar_json}).to_string(),
    ))
    .unwrap();
    let review: serde_json::Value = serde_json::from_str(&evaluate_json(
        &serde_json::json!({"bars": bar_json,
        "trade": {"buy": true, "entry_index": 120, "entry": bars[120].close}})
        .to_string(),
    ))
    .unwrap();
    assert_eq!(review["ok"], true);
    assert_eq!(review["events"], plain["events"]);
    assert!(review["focus"].is_array());
    for trade in [
        serde_json::json!({"buy": true, "entry_index": 160, "entry": 1.0}),
        serde_json::json!({"buy": true, "entry_index": 10, "exit_index": 5, "entry": 1.0}),
        serde_json::json!({"buy": true, "entry_index": 10, "entry": 0.0}),
        serde_json::json!({"buy": true, "entry_index": 10, "entry": 1.0, "digits": 9}),
        serde_json::json!({"buy": true, "entry_index": 10, "entry": 1.0, "extra": 1}),
    ] {
        let raw = evaluate_json(&serde_json::json!({"bars": bar_json, "trade": trade}).to_string());
        assert!(raw.starts_with(r#"{"ok":false"#), "{trade} -> {raw}");
    }
    // The plain study refuses a trade: older hosts never see one.
    assert!(market_structure::evaluate_json(&serde_json::json!({"bars": [], "trade": {"buy": true, "entry_index": 0, "entry": 1.0}}).to_string())
        .starts_with(r#"{"ok":false"#));
    assert!(evaluate_json(&" ".repeat(MAX_INPUT_BYTES + 1)).contains("input_too_large"));
}
