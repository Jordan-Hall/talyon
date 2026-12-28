//! The JSON the iOS app's decoding tests read (ios/DeskKitTests/Fixtures),
//! produced here from the engine's own types so the fixtures cannot drift
//! from what the API serves. The test fails when a committed fixture differs;
//! `GD_WRITE_FIXTURES=1 cargo test -p gd-core --lib api_fixtures` rewrites them.
use crate::engine::{DailyTargetState, EngineStatus, StateResponse};
use crate::ledger::LeaseInfo;
use crate::model::*;
use crate::signals::engine_ops::Handled;
use crate::signals::inbox::Inbound;
use crate::signals::journal::Record;
use crate::transport::Capabilities;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;

const ROWANS: i64 = -1_001_234_567_890;

fn spec(
    symbol: &str,
    reference: f64,
    tick_value: f64,
    volume_max: f64,
    contract: f64,
    margin: f64,
) -> SymbolSpec {
    SymbolSpec {
        reference_price: reference,
        symbol: symbol.into(),
        digits: 2,
        point: 0.01,
        tick_size: 0.01,
        tick_value,
        volume_min: 0.01,
        volume_step: 0.01,
        volume_max,
        contract_size: contract,
        stops_level_points: 0,
        freeze_level_points: 0,
        margin_per_lot: margin,
        swap: None,
    }
}

fn state() -> StateResponse {
    let account = AccountSnapshot {
        login: 51_234_567,
        account_mode: Some("demo".into()),
        server: "VantageInternational-Demo".into(),
        currency: "GBP".into(),
        balance: 10_000.0,
        equity: 10_020.9,
        margin: 562.75,
        margin_free: 9_458.15,
        margin_level: 1_780.6,
        positions: vec![
            Position {
                ticket: 900_001,
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.1,
                price_open: 2650.5,
                sl: 2640.0,
                tp: 2670.0,
                profit: 15.3,
                swap: -1.2,
                commission: -0.7,
                time_open: 1_789_380_000,
                comment: "Omegas Pulses 4203".into(),
                magic: 0,
            },
            Position {
                ticket: 900_002,
                symbol: "BTCUSD".into(),
                side: Side::Sell,
                volume: 0.05,
                price_open: 65_000.0,
                sl: 66_000.0,
                tp: 63_000.0,
                profit: 7.9,
                swap: 0.0,
                commission: -0.4,
                time_open: 1_789_383_600,
                comment: "AUTO h1_breakout_v1".into(),
                magic: 7,
            },
        ],
        orders: vec![Order {
            ticket: 900_010,
            symbol: "XAUUSD".into(),
            kind: OrderKind::BuyLimit,
            volume: 0.2,
            price: 2640.0,
            sl: 2630.0,
            tp: 2660.0,
            time_setup: 1_789_384_000,
            comment: "mobile".into(),
            stop_limit: 0.0,
            expiry: 0,
        }],
        specs: HashMap::from([
            (
                "XAUUSD".to_string(),
                spec("XAUUSD", 2655.0, 0.79, 100.0, 100.0, 530.25),
            ),
            (
                "BTCUSD".to_string(),
                spec("BTCUSD", 64_800.0, 0.0079, 10.0, 1.0, 32.5),
            ),
        ]),
        quotes: HashMap::from([
            (
                "XAUUSD".to_string(),
                Tick {
                    symbol: "XAUUSD".into(),
                    time_ms: 1_789_384_100_000,
                    bid: 2652.03,
                    ask: 2652.25,
                },
            ),
            (
                "BTCUSD".to_string(),
                Tick {
                    symbol: "BTCUSD".into(),
                    time_ms: 1_789_384_100_000,
                    bid: 64_780.0,
                    ask: 64_800.0,
                },
            ),
        ]),
        timestamp_ms: 1_789_384_100_500,
        server_utc_offset_seconds: Some(10_800),
    };
    let engine = EngineStatus {
        engine_id: "desk".into(),
        armed: true,
        lease: Some(LeaseInfo {
            engine_id: "desk".into(),
            acquired_ms: 1_789_380_000_000,
            heartbeat_ms: 1_789_384_100_000,
            expires_ms: 1_789_384_130_000,
        }),
        lease_mine: true,
        transport: "bridge".into(),
        capabilities: Capabilities {
            ticks: true,
            history: true,
            deals: true,
            orders: true,
        },
        transport_up: true,
        broker_error: None,
        stale_ms: Some(120),
        uncertain: vec![
            "sig-trail-900001-1".into(),
            "mobile-close-900002".into(),
            "sig-trail-900001-2".into(),
        ],
        version: "0.1.0".into(),
        transport_notice: None,
        find_only: false,
    };
    let daily_target = Some(DailyTargetState {
        day: "2026-09-26".into(),
        start_equity: 10_000.0,
        gain_pct: 0.125,
        target_pct: 2.0,
        hit: false,
        mode: "stop".into(),
    });
    StateResponse {
        account,
        engine,
        daily_target,
        today: None,
        trade_groups: Vec::new(),
        unfinished: Vec::new(),
    }
}

fn bars() -> Vec<Bar> {
    vec![
        Bar {
            time: 1_789_376_400,
            open: 2645.2,
            high: 2649.8,
            low: 2644.1,
            close: 2648.1,
            volume: 1_102.0,
        },
        Bar {
            time: 1_789_380_000,
            open: 2648.1,
            high: 2653.4,
            low: 2646.9,
            close: 2652.0,
            volume: 1_234.0,
        },
        Bar {
            time: 1_789_383_600,
            open: 2652.0,
            high: 2652.6,
            low: 2649.3,
            close: 2650.7,
            volume: 987.0,
        },
    ]
}

#[allow(clippy::too_many_arguments)]
fn deal(
    ticket: i64,
    position_id: i64,
    symbol: &str,
    side: Side,
    entry: DealEntry,
    volume: f64,
    price: f64,
    profit: f64,
    commission: f64,
    time: i64,
    comment: &str,
) -> Deal {
    Deal {
        ticket,
        order: ticket - 100_000,
        position_id,
        symbol: symbol.into(),
        side,
        entry,
        volume,
        price,
        profit,
        swap: 0.0,
        commission,
        time,
        comment: comment.into(),
    }
}

fn deals() -> Vec<Deal> {
    vec![
        // Gold from a signal: half taken at the target, half stopped.
        deal(
            800_001,
            900_003,
            "XAUUSD",
            Side::Buy,
            DealEntry::In,
            0.2,
            2630.0,
            0.0,
            -0.7,
            1_789_300_000,
            "Omegas Pulses 4190",
        ),
        deal(
            800_002,
            900_003,
            "XAUUSD",
            Side::Sell,
            DealEntry::Out,
            0.1,
            2640.0,
            7.9,
            -0.35,
            1_789_310_000,
            "[tp 2640.00]",
        ),
        deal(
            800_003,
            900_003,
            "XAUUSD",
            Side::Sell,
            DealEntry::Out,
            0.1,
            2625.0,
            -3.95,
            -0.35,
            1_789_320_000,
            "[sl 2625.00]",
        ),
        // Bitcoin from a strategy, closed by hand.
        deal(
            800_010,
            900_004,
            "BTCUSD",
            Side::Sell,
            DealEntry::In,
            0.05,
            65_500.0,
            0.0,
            -0.4,
            1_789_350_000,
            "AUTO h1_breakout_v1",
        ),
        deal(
            800_011,
            900_004,
            "BTCUSD",
            Side::Buy,
            DealEntry::Out,
            0.05,
            65_000.0,
            19.75,
            -0.4,
            1_789_360_000,
            "",
        ),
        // Still open: no exit, so not in the history.
        deal(
            800_020,
            900_001,
            "XAUUSD",
            Side::Buy,
            DealEntry::In,
            0.1,
            2650.5,
            0.0,
            -0.7,
            1_789_380_000,
            "Omegas Pulses 4203",
        ),
    ]
}

fn inbound(message_id: i64, reply_to: Option<i64>, at_ms: i64, text: &str) -> Inbound {
    Inbound {
        source: None,
        channel_id: ROWANS,
        channel: "Omegas Pulses".into(),
        message_id,
        reply_to,
        edited: false,
        at_ms,
        text: text.into(),
        voice: false,
        topic_id: None,
        topic: None,
        late: false,
    }
}

fn record(id: i64, message: Inbound, result: Value) -> Record {
    Record {
        id,
        received_ms: message.at_ms + 400,
        message,
        result,
    }
}

fn handled(h: Handled) -> Value {
    serde_json::to_value(h).unwrap()
}

fn signal_history() -> Vec<Record> {
    vec![
        record(
            42,
            inbound(
                4203,
                None,
                1_789_383_999_000,
                "GOLD BUY NOW 2650-2648 SL 2640 TP 2660",
            ),
            handled(Handled::Placed {
                id: "bkt-7".into(),
                channel: "Omegas Pulses".into(),
                summary: "BUY ×2 XAUUSD @ 2650.00  SL 2640.00  TP 2660.00".into(),
                awaiting: false,
            }),
        ),
        record(
            41,
            inbound(4202, Some(4190), 1_789_380_000_000, "move SL to entry"),
            handled(Handled::Managed {
                id: "bkt-6".into(),
                what: "stop moved to entry".into(),
            }),
        ),
        record(
            40,
            inbound(4201, None, 1_789_370_000_000, "Good morning traders"),
            handled(Handled::Ignored {
                reason: "no_side".into(),
            }),
        ),
        record(
            39,
            inbound(4200, None, 1_789_360_000_000, "SELL LIMIT 2672"),
            handled(Handled::Failed {
                reason: "entry replaced by a newer message".into(),
            }),
        ),
        record(
            38,
            inbound(4199, None, 1_789_350_000_000, "SELL GOLD 2671 SL 2680"),
            handled(Handled::Queued {
                id: "sig-3".into(),
                channel: "Omegas Pulses".into(),
                summary: "SELL XAUUSD @ 2671.00  SL 2680.00".into(),
            }),
        ),
        // What the journal serves for a message whose processing was cut short.
        record(
            37,
            inbound(4198, None, 1_789_340_000_000, "BUY BTC 64000"),
            json!({"outcome": "uncertain", "reason": "processing interrupted; reconcile before replay"}),
        ),
    ]
}

fn sorted(v: Value) -> Value {
    match v {
        Value::Object(m) => {
            let b: std::collections::BTreeMap<String, Value> =
                m.into_iter().map(|(k, v)| (k, sorted(v))).collect();
            Value::Object(b.into_iter().collect())
        }
        Value::Array(a) => Value::Array(a.into_iter().map(sorted).collect()),
        other => other,
    }
}

#[test]
fn ios_fixtures_match_what_the_engine_serves() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ios/DeskKitTests/Fixtures");
    let fixtures: [(&str, Value); 4] = [
        ("state.json", serde_json::to_value(state()).unwrap()),
        ("bars.json", serde_json::to_value(bars()).unwrap()),
        ("deals.json", serde_json::to_value(deals()).unwrap()),
        (
            "signal_history.json",
            serde_json::to_value(signal_history()).unwrap(),
        ),
    ];
    let write = std::env::var_os("GD_WRITE_FIXTURES").is_some();
    for (name, value) in fixtures {
        let path = dir.join(name);
        let value = sorted(value);
        if write {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, serde_json::to_string_pretty(&value).unwrap() + "\n").unwrap();
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let committed: Value =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            committed, value,
            "{name} differs from the engine's JSON; rerun with GD_WRITE_FIXTURES=1"
        );
    }
}
