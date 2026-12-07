//! Synthetic data only. No host, HTTP client, TDLib loading or broker objects.
use super::*;
use crate::model::*;
use crate::rules::strategy::{Entry, StopMode, Strategy};

#[test]
fn native_gap_retests_require_formation_then_retest_and_inversion() {
    let mut bars: Vec<Bar> = (0..60)
        .map(|i| Bar {
            time: i * 60,
            open: 100.0,
            high: 100.2,
            low: 99.8,
            close: 100.0,
            volume: 0.0,
        })
        .collect();
    bars[56] = Bar {
        time: 56 * 60,
        open: 100.0,
        high: 101.2,
        low: 99.9,
        close: 101.1,
        volume: 0.0,
    };
    bars[57] = Bar {
        time: 57 * 60,
        open: 101.1,
        high: 101.4,
        low: 101.0,
        close: 101.2,
        volume: 0.0,
    };
    bars[58] = Bar {
        time: 58 * 60,
        open: 101.3,
        high: 101.5,
        low: 101.2,
        close: 101.4,
        volume: 0.0,
    };
    bars[59] = Bar {
        time: 59 * 60,
        open: 100.8,
        high: 101.4,
        low: 100.5,
        close: 101.3,
        volume: 0.0,
    };
    let normal = setups::Model {
        setup: setups::Setup::FvgRetest,
        ..Default::default()
    };
    assert_eq!(normal.evaluate(&bars).unwrap().side, Side::Buy);
    let inverse = setups::Model {
        setup: setups::Setup::IfvgRetest,
        ..Default::default()
    };
    assert!(inverse.evaluate(&bars).is_none());
    bars[58] = Bar {
        time: 58 * 60,
        open: 100.3,
        high: 100.4,
        low: 99.8,
        close: 100.0,
        volume: 0.0,
    };
    bars[59] = Bar {
        time: 59 * 60,
        open: 100.4,
        high: 100.8,
        low: 99.6,
        close: 99.9,
        volume: 0.0,
    };
    assert!(normal.evaluate(&bars).is_none());
    assert_eq!(inverse.evaluate(&bars).unwrap().side, Side::Sell);
}
#[test]
fn native_scorecard_excludes_conflicting_netting_ownership() {
    let deals = vec![
        deal(1, DealEntry::In, 1.0, 0.0, -1.0, ""),
        deal(2, DealEntry::Out, 1.0, 5.0, -1.0, ""),
    ];
    let owners = ["channel:1", "channel:2"].map(|source| scorecard::Attribution {
        source: source.into(),
        label: source.into(),
        basket: source.into(),
        symbol: "ALPHA".into(),
        ticket: 20,
    });
    let r = scorecard::calculate(&deals, &[], &owners);
    assert!(r.scores.is_empty());
    assert_eq!(r.unmatched_deals, 2);
}
#[test]
fn native_inbox_keys_same_message_numbers_by_channel() {
    let mut open = crate::signals::inbox::Open::default();
    open.by_message.insert((-1, 42), "one".into());
    open.by_message.insert((-2, 42), "two".into());
    let msg = crate::signals::inbox::Inbound {
        channel_id: -1,
        reply_to: Some(42),
        ..Default::default()
    };
    assert_eq!(open.target(&msg).map(String::as_str), Some("one"));
}
fn fixture() -> portfolio::Request {
    let contracts = ["ALPHA", "BETA"]
        .iter()
        .map(|symbol| portfolio::Contract {
            spec: SymbolSpec {
                symbol: (*symbol).into(),
                digits: 2,
                point: 0.01,
                tick_size: 0.01,
                tick_value: 0.01,
                volume_min: 1.0,
                volume_step: 1.0,
                volume_max: 1.0,
                margin_per_lot: 80.0,
                reference_price: 100.0,
                ..SymbolSpec::xauusd()
            },
            tick_value_profit: 0.01,
            commission_per_lot_per_side: 0.2,
            slippage_ticks: 1.0,
            carry_long_per_day: -0.5,
            carry_short_per_day: -0.5,
            rollover_hour_utc: 0,
            triple_weekday: -1,
        })
        .collect();
    let st = Strategy {
        id: "research".into(),
        enabled: true,
        symbols: vec!["BETA".into(), "ALPHA".into()],
        timeframe: "M1".into(),
        entry: Entry::Research {
            model: setups::Model {
                setup: setups::Setup::DonchianBreakout,
                ..Default::default()
            },
        },
        with_bias_only: false,
        risk_pct: 1.0,
        tp_r: 100.0,
        max_positions: 2,
        cooldown_bars: 0,
        stop: StopMode::Pips { pips: 20.0 },
        session: crate::rules::strategy::Session {
            days: [true; 7],
            ..Default::default()
        },
        ..Default::default()
    };
    let mut ticks = vec![];
    for minute in 0..75 {
        for offset in [0, 1000, 59000] {
            for symbol in ["BETA", "ALPHA"] {
                let bid = 100.0 + minute as f64 * 0.2 + offset as f64 / 59000.0 * 0.02;
                ticks.push(Tick {
                    symbol: symbol.into(),
                    time_ms: 82_800_000 + minute * 60_000 + offset,
                    bid,
                    ask: bid + 0.02,
                });
            }
        }
    }
    portfolio::Request {
        currency: "USD".into(),
        initial_balance: 100.0,
        risk_cap_pct: 100.0,
        stop_out_pct: 50.0,
        max_quote_age_ms: 120_000,
        execution_delay_ms: 0,
        server_offset_seconds: 0,
        trade_from_ms: 0,
        house: None,
        account_management_for_all: false,
        contracts,
        strategies: vec![st],
        ticks,
    }
}
/// The loop the whole quality system turns on: a walk-forward must hand the
/// live engine something it can refuse or accept, and it must declare how many
/// candidates it searched without being asked.
#[test]
fn native_validation_emits_gate_ready_evidence_declaring_its_own_search() {
    let p = fixture();
    let start = p.ticks[0].time_ms;
    let strategies = p.strategies.clone();
    // Three candidates, so the deflation has a real search to account for.
    let candidates: Vec<validation::Candidate> = ["a", "b", "c"]
        .iter()
        .map(|id| validation::Candidate {
            id: (*id).into(),
            strategies: strategies.clone(),
        })
        .collect();
    let request = validation::CompareRequest {
        portfolio: p,
        candidates,
        folds: vec![validation::Window {
            train_start_ms: start,
            train_end_ms: start + 60 * 60000,
            test_end_ms: start + 68 * 60000,
        }],
        holdout_start_ms: start + 70 * 60000,
        minimum_closed_trades: 1,
        stress_multiplier: 2.0,
    };
    let result = validation::run(&request).unwrap();
    let evidence = result
        .evidence
        .expect("a walk-forward with a holdout must produce evidence");

    // The trials count comes from the search itself, not from a caller's claim.
    assert_eq!(evidence.trials, 3, "the search must declare its own width");
    assert_eq!(evidence.equity_assumed, result.initial_balance);
    assert!(
        evidence.produced_ms > 0,
        "evidence must be dated so it can go stale"
    );
    assert_eq!(
        evidence.holdout.closed,
        result.holdout.as_ref().unwrap().trades.len(),
        "the holdout summary must describe the holdout that was actually run"
    );

    // And it is usable: the gate reaches a verdict on it rather than erroring.
    let policy = crate::research::evidence::AdmissionPolicy {
        require_walkforward: true,
        ..Default::default()
    };
    let verdict = crate::research::evidence::admits(Some(&evidence), &policy, evidence.produced_ms);
    // Whichever way this small fixture falls, a refusal must explain itself.
    if let Some(reason) = verdict.reason() {
        assert!(!reason.is_empty(), "a refusal has to say why");
    }
}

#[test]
fn native_validation_rejects_overlapping_holdout_and_keeps_all_trials() {
    let p = fixture();
    let start = p.ticks[0].time_ms;
    let candidate = validation::Candidate {
        id: "breakout".into(),
        strategies: p.strategies.clone(),
    };
    let mut request = validation::CompareRequest {
        portfolio: p,
        candidates: vec![candidate],
        folds: vec![validation::Window {
            train_start_ms: start,
            train_end_ms: start + 60 * 60000,
            test_end_ms: start + 68 * 60000,
        }],
        holdout_start_ms: start + 70 * 60000,
        minimum_closed_trades: 1,
        stress_multiplier: 2.0,
    };
    let result = validation::run(&request).unwrap();
    assert_eq!(result.folds[0].trials.len(), 1);
    assert_eq!(result.selected.as_deref(), Some("breakout"));
    assert!(result.holdout.is_some());
    assert!(result.stressed_holdout.is_some());
    let holdout = result.holdout.unwrap();
    assert!(
        holdout
            .trades
            .iter()
            .all(|t| t.opened_ms >= request.holdout_start_ms)
    );
    request.folds[0].test_end_ms = request.holdout_start_ms + 1;
    assert!(validation::run(&request).is_err());
}
#[test]
fn native_validation_stays_in_cash_when_training_does_not_qualify() {
    let p = fixture();
    let start = p.ticks[0].time_ms;
    let candidate = validation::Candidate {
        id: "breakout".into(),
        strategies: p.strategies.clone(),
    };
    let request = validation::CompareRequest {
        portfolio: p,
        candidates: vec![candidate],
        folds: vec![validation::Window {
            train_start_ms: start,
            train_end_ms: start + 60 * 60000,
            test_end_ms: start + 68 * 60000,
        }],
        holdout_start_ms: start + 70 * 60000,
        minimum_closed_trades: 100,
        stress_multiplier: 2.0,
    };
    let result = validation::run(&request).unwrap();
    assert!(result.selected.is_none());
    assert_eq!(result.final_balance, 100.0);
}
#[test]
fn native_parser_keeps_complete_signals_below_provider_risk_preface() {
    let text = "Keep your size sensible.\nXAUUSD BUY 2000\nSL 1990\nTP 2020";
    assert!(matches!(
        crate::signals::parse::parse(text, &Default::default(), "XAUUSD", 2000.0),
        crate::signals::parse::Intent::Open(_)
    ));
}
#[test]
fn native_portfolio_shares_capital_and_accounts_for_every_cost() {
    let r = portfolio::run(&fixture()).unwrap();
    assert_eq!(
        r.trades.len(),
        1,
        "a second full margin account must not be invented"
    );
    assert_eq!(
        r.trades[0].symbol, "ALPHA",
        "same-time tie break is stable, independent of tick order"
    );
    assert!(r.rejected.get("research:margin").copied().unwrap_or(0) > 0);
    assert!((r.net - r.trades.iter().map(|t| t.net).sum::<f64>()).abs() < 1e-8);
    assert_eq!(r.trades[0].commission, -0.4);
    assert_eq!(r.trades[0].financing, -0.5);
    assert!(r.curve.iter().all(|p| p.margin <= 80.0));
}
#[test]
fn native_portfolio_cost_stress_reduces_identical_candidate_result() {
    let base = fixture();
    let normal = portfolio::run(&base).unwrap();
    let mut costly = base;
    for c in &mut costly.contracts {
        c.commission_per_lot_per_side = 1.0;
        c.slippage_ticks = 4.0;
    }
    let stressed = portfolio::run(&costly).unwrap();
    assert!(stressed.net < normal.net);
}
#[test]
fn native_portfolio_rejects_unsorted_and_unknown_ticks() {
    let mut req = fixture();
    req.ticks.swap(0, 9);
    assert!(portfolio::run(&req).is_err());
    let mut req = fixture();
    req.ticks[0].symbol = "MISSING".into();
    assert!(portfolio::run(&req).is_err());
}
#[test]
fn native_portfolio_never_fills_signal_at_its_observation_tick() {
    let mut req = fixture();
    req.execution_delay_ms = 1500;
    let r = portfolio::run(&req).unwrap();
    assert!(!r.trades.is_empty());
    assert!(r.trades.iter().all(|t| t.opened_ms % 60000 == 59000));
}
fn deal(
    ticket: i64,
    entry: DealEntry,
    volume: f64,
    profit: f64,
    commission: f64,
    comment: &str,
) -> Deal {
    Deal {
        ticket,
        order: 10,
        position_id: 20,
        symbol: "ALPHA".into(),
        side: Side::Buy,
        entry,
        volume,
        price: 100.0,
        profit,
        swap: 0.0,
        commission,
        time: ticket,
        comment: comment.into(),
    }
}
#[test]
fn native_scorecard_counts_entry_fees_and_partial_exits_once() {
    let mut deals = vec![
        deal(1, DealEntry::In, 1.0, 0.0, -2.0, "st:a#receipt"),
        deal(2, DealEntry::Out, 0.4, 4.0, -1.0, "[tp]"),
        deal(3, DealEntry::Out, 0.6, 6.0, -1.0, "[tp]"),
    ];
    deals.push(deals[1].clone());
    let report = scorecard::calculate(&deals, &[], &[]);
    let s = &report.scores[0];
    assert_eq!(s.closed, 1);
    assert_eq!(s.net, 6.0);
    assert_eq!(s.expectancy, Some(6.0));
    assert_eq!(report.duplicate_deals, 1);
    let p = Position {
        ticket: 20,
        volume: 0.6,
        ..Default::default()
    };
    let partial = scorecard::calculate(&deals[..2], &[p], &[]);
    assert_eq!(partial.scores[0].closed, 0);
    assert_eq!(partial.scores[0].open, 1);
}
#[test]
fn native_scorecard_does_not_claim_incomplete_or_reversed_baskets_as_wins() {
    let deals = vec![deal(1, DealEntry::Out, 0.5, 10.0, 0.0, "st:a")];
    let ownership = vec![scorecard::Attribution {
        source: "channel:1".into(),
        label: "sample".into(),
        basket: "basket".into(),
        symbol: "ALPHA".into(),
        ticket: 20,
    }];
    let report = scorecard::calculate(&deals, &[], &ownership);
    assert_eq!(report.scores[0].closed, 0);
    assert_eq!(report.scores[0].incomplete, 1);
    assert_eq!(report.scores[0].net, 10.0);
}
#[test]
fn native_scorecard_does_not_confuse_strategy_id_prefixes() {
    let deals = vec![
        deal(1, DealEntry::In, 1.0, 0.0, -1.0, "st:alpha2#x"),
        deal(2, DealEntry::Out, 1.0, 3.0, -1.0, ""),
    ];
    let st = Strategy {
        id: "alpha".into(),
        ..Default::default()
    };
    assert_eq!(
        crate::rules::strategy::stats(&st, &deals, &[], 0).realised,
        0.0
    );
}
#[test]
fn native_setup_uses_only_supplied_closed_bars() {
    let req = fixture();
    let mut bars: Vec<Bar> = (0..60)
        .map(|i| Bar {
            time: i * 60,
            open: 100.0 + i as f64,
            high: 100.5 + i as f64,
            low: 99.5 + i as f64,
            close: 100.2 + i as f64,
            volume: 0.0,
        })
        .collect();
    let Entry::Research { model } = &req.strategies[0].entry else {
        unreachable!()
    };
    let before = model.evaluate(&bars).unwrap();
    bars.push(Bar {
        time: 3600,
        open: 1.0,
        high: 1.0,
        low: 1.0,
        close: 1.0,
        volume: 0.0,
    });
    assert_eq!(model.evaluate(&bars[..60]), Some(before));
}
#[test]
fn native_signal_journal_survives_reopen_and_never_replays_uncertain_delivery() {
    use crate::signals::{engine_ops::Handled, inbox::Inbound, journal::Receipt};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    let msg = Inbound {
        channel_id: -1,
        message_id: 5,
        text: "buy ALPHA 100 sl 98".into(),
        ..Default::default()
    };
    {
        let db = crate::ledger::Ledger::open(&path).unwrap();
        assert!(matches!(
            db.receive_signal("account", &msg, 1).unwrap(),
            Receipt::Fresh(_)
        ));
    }
    let db = crate::ledger::Ledger::open(&path).unwrap();
    assert!(matches!(
        db.receive_signal("account", &msg, 2).unwrap(),
        Receipt::Previous(Handled::Failed { .. })
    ));
    assert!(matches!(
        db.receive_signal("other account", &msg, 3).unwrap(),
        Receipt::Fresh(_)
    ));
    assert_eq!(db.signal_history("account", 100).unwrap().len(), 1);
}
#[test]
fn conditional_management_is_not_an_immediate_instruction() {
    use crate::signals::parse::{Action, Dialect, Intent, parse};
    for text in [
        "Close half if price reaches 4300",
        "Don't move SL to BE yet",
        "Once TP1 hit cancel layers",
        "When price recovers close all",
    ] {
        assert_eq!(
            parse(text, &Dialect::default(), "XAUUSD", 4200.0),
            Intent::None,
            "{text}"
        );
    }
    assert!(
        matches!(parse("SL if 15 min candle closes below 4190", &Dialect::default(), "XAUUSD", 4200.0), Intent::Manage(actions) if actions == vec![Action::StopOnClose {level:4190.0,minutes:15}])
    );
    assert!(
        matches!(parse("TP1 hit\nMove SL to BE when price reaches 4300", &Dialect::default(), "XAUUSD", 4200.0), Intent::Manage(actions) if !actions.contains(&Action::Breakeven))
    );
}
#[test]
fn native_layer_parser_requires_explicit_action_and_never_acts_on_recaps() {
    use crate::signals::parse::{Dialect, layer_entries};
    assert!(layer_entries("Relayer 98", &Dialect::default(), 2100.0).is_some());
    for text in [
        "Relayer 98 if price drops",
        "Relayer 98 filled",
        "Results: relayer 98",
        "Do not layer 98",
    ] {
        assert!(
            layer_entries(text, &Dialect::default(), 2100.0).is_none(),
            "{text}"
        );
    }
}

/// The house breakeven/trailing reach strategies that do not own their
/// management, and never one with its own exit plan.
#[test]
fn portfolio_applies_house_rules_only_where_live_does() {
    let mut base = fixture();
    // one market, one position, price climbing all the way
    base.contracts.truncate(1);
    base.ticks.retain(|t| t.symbol == "ALPHA");
    base.strategies[0].symbols = vec!["ALPHA".into()];
    base.strategies[0].max_positions = 1;
    base.initial_balance = 10_000.0;
    let plain = portfolio::run(&base).unwrap();
    let t = &plain.trades[0];
    assert_eq!(
        t.stop, t.initial_stop,
        "no house rules given: the stop stays"
    );
    let mut rules = crate::settings::SymbolRules::default();
    rules.breakeven.enabled = true;
    rules.trailing.enabled = true;
    let mut house = base.clone();
    house.house = Some(rules);
    let r = portfolio::run(&house).unwrap();
    let t = &r.trades[0];
    assert!(
        t.stop > t.entry,
        "house breakeven then trailing moved it into profit: {t:?}"
    );
    // the same strategy with its own plan: the house leaves it alone and
    // the plan's own breakeven (at 0.5R, lock 0.05R) is what moves it
    let mut owned = house.clone();
    owned.strategies[0].exits = Some(crate::rules::exits::StrategyExits {
        breakeven_r: 0.5,
        ..Default::default()
    });
    let r = portfolio::run(&owned).unwrap();
    let t = &r.trades[0];
    let risk = (t.entry - t.initial_stop).abs();
    assert!(
        (t.stop - (t.entry + 0.05 * risk)).abs() < 0.011,
        "only the plan's lock: {t:?}"
    );
    // a plan that never triggers: nothing moves at all
    let mut idle = house;
    idle.strategies[0].exits = Some(crate::rules::exits::StrategyExits {
        breakeven_r: 19.0,
        ..Default::default()
    });
    let t = &portfolio::run(&idle).unwrap().trades[0];
    assert_eq!(t.stop, t.initial_stop);
}

/// "Add with the trade" in the replay: adds only once the root is protected
/// and in profit by a step, at most max_adds, the basket never risking more
/// than the root's original risk.
#[test]
fn portfolio_adds_with_the_trade_within_the_roots_risk() {
    // Every add is profit-locked now (owner, 22 Nov): a pyramid with no lock
    // set replays exactly as one locked at break-even.
    let mut base = fixture();
    base.contracts.truncate(1);
    base.ticks.retain(|t| t.symbol == "ALPHA");
    base.strategies[0].symbols = vec!["ALPHA".into()];
    base.strategies[0].max_positions = 1;
    base.initial_balance = 10_000.0;
    base.contracts[0].spec.volume_max = 10.0;
    base.contracts[0].spec.margin_per_lot = 1.0;
    let with = |lock_r: Option<f64>| {
        let mut req = base.clone();
        req.strategies[0].exits = Some(crate::rules::exits::StrategyExits {
            pyramid: Some(crate::rules::layering::WithTrade {
                lock_r,
                ..Default::default()
            }),
            ..Default::default()
        });
        portfolio::run(&req).unwrap().trades
    };
    let unset = with(None);
    assert!(unset.len() >= 2, "adds without breakeven first: {unset:?}");
    assert_eq!(format!("{unset:?}"), format!("{:?}", with(Some(0.0))));
}

/// Profit-locked adds in the replay: no breakeven needed first, and every
/// leg's stop sits where the whole basket still makes the lock.
#[test]
fn portfolio_profit_locked_adds_lock_the_basket() {
    let mut base = fixture();
    base.contracts.truncate(1);
    base.ticks.retain(|t| t.symbol == "ALPHA");
    base.strategies[0].symbols = vec!["ALPHA".into()];
    base.strategies[0].max_positions = 1;
    base.initial_balance = 10_000.0;
    base.contracts[0].spec.volume_max = 10.0;
    base.contracts[0].spec.margin_per_lot = 1.0;
    let mut req = base;
    req.strategies[0].exits = Some(crate::rules::exits::StrategyExits {
        pyramid: Some(crate::rules::layering::WithTrade {
            lock_r: Some(0.0),
            ..Default::default()
        }),
        ..Default::default()
    });
    let r = portfolio::run(&req).unwrap();
    assert!(
        r.trades.len() >= 2,
        "at least one add without breakeven first: {:?}",
        r.trades
    );
    let legs: Vec<crate::rules::layering::Leg> = r
        .trades
        .iter()
        .map(|t| crate::rules::layering::Leg {
            entry: t.entry,
            volume: t.volume,
        })
        .collect();
    let worst = r.trades.iter().map(|t| t.stop).fold(f64::MAX, f64::min);
    assert!(
        crate::rules::layering::basket_net(Side::Buy, &legs, worst) >= -1e-9,
        "the basket's stop locks breakeven or better: {:?}",
        r.trades
    );
}

/// The block-story shape (down, a bullish break of structure, a pullback),
/// raised `lift`, after a rising trend long enough for the breakout's
/// warm-up (49 candles) that opens the fixture's buy near 110, then runs on
/// to 118. Returns the bars and the bullish block above the entry.
fn zone_path(lift: f64) -> (Vec<Bar>, crate::rules::flow::Block) {
    let mut ohlc: Vec<(f64, f64, f64, f64)> = Vec::new();
    for i in 0..50 {
        let p = 100.0 + 0.2 * i as f64;
        ohlc.push((p, p + 0.25, p - 0.05, p + 0.2));
    }
    for k in 0..8 {
        let p = 110.0 + k as f64;
        ohlc.push((p, p + 1.1, p - 0.1, p + 1.0));
    }
    let story = [
        (105.0, 106.0, 104.0, 104.5),
        (104.5, 105.0, 102.0, 102.5),
        (102.5, 103.0, 100.0, 101.0),
        (101.0, 103.5, 100.5, 103.0),
        (103.0, 104.0, 102.5, 103.8),
        (103.8, 104.2, 101.5, 102.0),
        (102.0, 102.5, 100.8, 101.0),
        (101.0, 102.0, 100.6, 101.5),
        (101.5, 104.0, 101.4, 103.9),
        (103.9, 106.0, 103.8, 105.8),
        (105.8, 106.5, 105.0, 106.2),
        (106.2, 106.4, 104.8, 105.0),
    ];
    ohlc.extend(
        story
            .iter()
            .map(|&(o, h, l, c)| (o + lift, h + lift, l + lift, c + lift)),
    );
    let bars: Vec<Bar> = ohlc
        .iter()
        .enumerate()
        .map(|(i, &(open, high, low, close))| Bar {
            time: 82_800 + i as i64 * 60,
            open,
            high,
            low,
            close,
            volume: 0.0,
        })
        .collect();
    let block = crate::rules::flow::blocks(&bars, 2, true, 120)
        .into_iter()
        .find(|b| b.bullish && b.bottom > lift + 99.0)
        .expect("the story makes a fresh bullish block above the trade's entry");
    (bars, block)
}

/// Four bid ticks per bar (open, then the low and high in the candle's
/// order, then the close), so the replay's bars are exactly `bars`.
fn ticks_of(bars: &[Bar]) -> Vec<Tick> {
    bars.iter()
        .flat_map(|b| {
            let path = if b.close >= b.open {
                [b.open, b.low, b.high, b.close]
            } else {
                [b.open, b.high, b.low, b.close]
            };
            path.into_iter()
                .zip([0, 15_000, 30_000, 59_000])
                .map(move |(bid, off)| Tick {
                    symbol: "ALPHA".into(),
                    time_ms: b.time * 1000 + off,
                    bid,
                    ask: bid + 0.02,
                })
        })
        .collect()
}

/// "Add with the trade at the next zone" in the replay: one add after the
/// pullback into the block reacts on a closed candle, none when the candle
/// closes inside it, and the whole basket never nets below 0 at its stop.
#[test]
fn portfolio_adds_at_the_next_zone_only_after_a_reaction_and_never_below_breakeven() {
    let lift = 13.0;
    let (mut bars, b) = zone_path(lift);
    let last = bars.last().unwrap().close;
    let n = bars.len() as i64;
    let at = |k: i64| 82_800 + (n + k) * 60;
    // A pullback towards the block that does not reach it, then the candle into it.
    bars.push(Bar {
        time: at(0),
        open: last,
        high: last + 0.1,
        low: b.top + 0.3,
        close: b.top + 0.4,
        volume: 0.0,
    });
    let run = |reaction: Bar| {
        let mut path = bars.clone();
        path.push(reaction);
        let mut p = reaction.close;
        for k in 2..8 {
            path.push(Bar {
                time: at(k),
                open: p,
                high: p + 0.6,
                low: p - 0.1,
                close: p + 0.5,
                volume: 0.0,
            });
            p += 0.5;
        }
        let mut req = fixture();
        req.contracts.truncate(1);
        req.strategies[0].symbols = vec!["ALPHA".into()];
        req.strategies[0].max_positions = 1;
        req.initial_balance = 10_000.0;
        req.contracts[0].spec.volume_max = 10.0;
        req.contracts[0].spec.margin_per_lot = 1.0;
        req.strategies[0].exits = Some(crate::rules::exits::StrategyExits {
            pyramid: Some(crate::rules::layering::WithTrade::zone()),
            ..Default::default()
        });
        req.ticks = ticks_of(&path);
        (portfolio::run(&req).unwrap(), path)
    };
    // Back out of the block, the trade's way.
    let (r, path) = run(Bar {
        time: at(1),
        open: b.top + 0.4,
        high: b.top + 0.9,
        low: b.top - 0.2,
        close: b.top + 0.8,
        volume: 0.0,
    });
    assert!(
        !r.trades.is_empty(),
        "the breakout opened the trade: {:?}",
        r.rejected
    );
    let root = &r.trades[0];
    assert!(
        root.entry < b.bottom,
        "the block is beyond the entry: {root:?} {b:?}"
    );
    let reacted = path.iter().position(|x| x.time == at(1)).unwrap();
    assert!(
        crate::rules::flow::block_reaction(&path[..=reacted], Side::Buy, root.entry, 2, 120)
            .is_some(),
        "the path reacts at the block"
    );
    assert_eq!(
        r.trades.len(),
        2,
        "the root and one add at the zone: {:?}",
        r.trades
    );
    let add = &r.trades[1];
    assert!(
        add.opened_ms >= at(2) * 1000,
        "the add came after the reaction candle closed: {add:?}"
    );
    assert!(add.entry > b.top, "{add:?}");
    let legs: Vec<crate::rules::layering::Leg> = r
        .trades
        .iter()
        .map(|t| crate::rules::layering::Leg {
            entry: t.entry,
            volume: t.volume,
        })
        .collect();
    let worst = r.trades.iter().map(|t| t.stop).fold(f64::MAX, f64::min);
    assert!(
        crate::rules::layering::basket_net(Side::Buy, &legs, worst) >= -1e-9,
        "the basket's stop is break-even or better: {:?}",
        r.trades
    );
    // The same dip closing inside the block, no reaction: no add.
    let mid = (b.top + b.bottom) / 2.0;
    let (r, _) = run(Bar {
        time: at(1),
        open: b.top + 0.4,
        high: b.top + 0.5,
        low: b.top - 0.2,
        close: mid.max(b.bottom + 0.05),
        volume: 0.0,
    });
    assert_eq!(r.trades.len(), 1, "no reaction, no add: {:?}", r.trades);
}

fn one_market_climbing() -> portfolio::Request {
    let mut base = fixture();
    base.contracts.truncate(1);
    base.ticks.retain(|t| t.symbol == "ALPHA");
    base.strategies[0].symbols = vec!["ALPHA".into()];
    base.strategies[0].max_positions = 1;
    base.initial_balance = 10_000.0;
    base.contracts[0].spec.volume_max = 10.0;
    base.contracts[0].spec.margin_per_lot = 1.0;
    base
}

/// "Take partials" in the replay is what live does: the same function on the
/// same exit price picks the tick and the lots, each step once, and the rest
/// keeps running to its own exit.
#[test]
fn portfolio_takes_each_partial_once_at_the_tick_live_would() {
    use crate::rules::exits::{Partial, PartialStep, StrategyExits, partial_due};
    let mut req = one_market_climbing();
    let plan = StrategyExits {
        partials: vec![
            Partial {
                at_r: 1.0,
                close_pct: 50.0,
            },
            Partial {
                at_r: 2.0,
                close_pct: 25.0,
            },
        ],
        ..Default::default()
    };
    req.strategies[0].exits = Some(plan.clone());
    let r = portfolio::run(&req).unwrap();
    let parts: Vec<&portfolio::Trade> = r.trades.iter().filter(|t| t.reason == "partial").collect();
    let rest: Vec<&portfolio::Trade> = r.trades.iter().filter(|t| t.reason != "partial").collect();
    assert_eq!(
        parts.len(),
        2,
        "each step once, though price stays past both: {:?}",
        r.trades
    );
    assert_eq!(rest.len(), 1, "the rest runs on: {:?}", r.trades);
    let (entry, initial, opened) = (rest[0].entry, rest[0].initial_stop, rest[0].opened_ms);
    let base: f64 = r.trades.iter().map(|t| t.volume).sum();
    assert!(base >= 4.0, "big enough to split: {:?}", r.trades);
    let spec = &req.contracts[0].spec;
    let risk = (entry - initial).abs();
    // Walk the ticks as live would see them, with the live function.
    let (mut taken, mut volume) = (0usize, base);
    for q in req.ticks.iter().filter(|q| q.time_ms > opened) {
        let Some(step) = partial_due(
            &plan,
            taken,
            spec,
            Side::Buy,
            entry,
            risk,
            base,
            volume,
            q.bid,
        ) else {
            continue;
        };
        let PartialStep::Close {
            step,
            lots,
            all: false,
        } = step
        else {
            panic!("{step:?}")
        };
        let t = parts[step];
        assert_eq!(
            t.closed_ms, q.time_ms,
            "step {step} at the first tick past {}R",
            plan.partials[step].at_r
        );
        assert!(
            (t.volume - lots).abs() < 1e-9,
            "step {step}: {} lots, live {lots}",
            t.volume
        );
        assert!(q.bid - entry >= plan.partials[step].at_r * risk - 1e-9);
        assert!(
            (t.exit - (q.bid - 0.01)).abs() < 1e-9,
            "at that tick's price less slippage"
        );
        assert_eq!(t.entry, entry);
        taken += 1;
        volume -= lots;
    }
    assert_eq!(taken, 2);
    assert!(
        (rest[0].volume - volume).abs() < 1e-9,
        "what is left closes at its own exit"
    );
    assert!(rest[0].closed_ms > parts[1].closed_ms);
    // Shares of the opening lots: 50% then 25%, floored to the lot step.
    assert_eq!(parts[0].volume, (base * 0.5).floor());
    assert_eq!(parts[1].volume, (base * 0.25).floor());
}

/// Set to the account's Trade management (or every strategy, by the
/// account's switch): the strategy's own breakeven and partials are kept but
/// not used, and the house breakeven and trailing run instead. Never both.
#[test]
fn portfolio_replays_the_accounts_trade_management_instead_of_the_strategys_own() {
    use crate::rules::exits::{Partial, StrategyExits};
    use crate::rules::strategy::Management;
    let mut base = one_market_climbing();
    base.strategies[0].exits = Some(StrategyExits {
        breakeven_r: 0.5,
        partials: vec![Partial {
            at_r: 1.0,
            close_pct: 50.0,
        }],
        ..Default::default()
    });
    let mut rules = crate::settings::SymbolRules::default();
    rules.breakeven.enabled = true;
    rules.trailing.enabled = true;
    base.house = Some(rules);
    // Its own: the partial is taken and only its own lock moves the stop.
    let own = portfolio::run(&base).unwrap();
    assert!(
        own.trades.iter().any(|t| t.reason == "partial"),
        "{:?}",
        own.trades
    );
    let last = own.trades.last().unwrap();
    let risk = (last.entry - last.initial_stop).abs();
    assert!(
        (last.stop - (last.entry + 0.05 * risk)).abs() < 0.011,
        "its own lock only: {last:?}"
    );
    // The account's: no partial, and the house rules trail it well past that lock.
    let mut account = base.clone();
    account.strategies[0].management = Management::Account;
    let acc = portfolio::run(&account).unwrap();
    assert_eq!(acc.trades.len(), 1, "no strategy partial: {:?}", acc.trades);
    let t = &acc.trades[0];
    assert!(
        t.stop > t.entry + 0.05 * risk + 0.011,
        "house breakeven then trailing: {t:?}"
    );
    // The account-wide switch does the same to a strategy set to its own...
    let mut all = base.clone();
    all.account_management_for_all = true;
    let every = portfolio::run(&all).unwrap();
    assert_eq!(every.trades.len(), 1);
    assert_eq!(every.trades[0].stop, t.stop);
    assert_eq!(every.trades[0].net, t.net);
    // ...and with no house rules given, the account's leaves the stop alone.
    let mut bare = account;
    bare.house = None;
    let t = &portfolio::run(&bare).unwrap().trades[0];
    assert_eq!(t.stop, t.initial_stop);
}

/// A candle from its open and close, a little wick either side.
fn oc(time: i64, open: f64, close: f64) -> Bar {
    Bar {
        time,
        open,
        high: open.max(close) + 0.2,
        low: open.min(close) - 0.2,
        close,
        volume: 0.0,
    }
}
fn closes_to_bars(closes: &[f64], step: i64) -> Vec<Bar> {
    closes
        .iter()
        .enumerate()
        .map(|(i, c)| oc(i as i64 * step, if i == 0 { *c } else { closes[i - 1] }, *c))
        .collect()
}

#[test]
fn rsi_pullback_buys_a_sharp_dip_above_the_long_average_only() {
    let model = setups::Model {
        setup: setups::Setup::RsiPullback,
        slow: 50,
        ..Default::default()
    };
    let mut closes: Vec<f64> = (0..117).map(|i| 100.0 + 0.5 * i as f64).collect();
    // Still rising: the 2-candle RSI is high, no buy.
    assert!(model.evaluate(&closes_to_bars(&closes, 86_400)).is_none());
    // Three falling closes, still above the 50 average.
    closes.extend([156.0, 154.0, 152.0]);
    let bars = closes_to_bars(&closes, 86_400);
    let s = model.evaluate(&bars).unwrap();
    assert_eq!(s.side, Side::Buy);
    assert_eq!(s.stop_anchor, bars.last().unwrap().low);
    // The same dip under the average is not bought (and not sold: RSI is low).
    let mut falling: Vec<f64> = (0..117).map(|i| 200.0 - 0.5 * i as f64).collect();
    falling.extend([140.0, 138.0, 136.0]);
    assert!(model.evaluate(&closes_to_bars(&falling, 86_400)).is_none());
}

#[test]
fn consecutive_pullback_and_long_only_behave_as_specified() {
    let model = setups::Model {
        setup: setups::Setup::ConsecutivePullback,
        slow: 50,
        long_only: true,
        ..Default::default()
    };
    let mut up: Vec<f64> = (0..60).map(|i| 100.0 + 1.0 * i as f64).collect();
    assert!(model.evaluate(&closes_to_bars(&up, 86_400)).is_none());
    // Three consecutive down closes still above the 50-bar average -> Buy.
    up.extend([158.0, 156.0, 154.0]);
    let s = model.evaluate(&closes_to_bars(&up, 86_400)).unwrap();
    assert_eq!(s.side, Side::Buy);

    // Three up closes below the 50-bar average -> suppressed because long_only = true.
    let mut down: Vec<f64> = (0..60).map(|i| 200.0 - 1.0 * i as f64).collect();
    down.extend([142.0, 144.0, 146.0]);
    assert!(model.evaluate(&closes_to_bars(&down, 86_400)).is_none());
    // With long_only = false, the same bear-market bounce triggers Sell.
    let both = setups::Model {
        long_only: false,
        ..model
    };
    assert_eq!(
        both.evaluate(&closes_to_bars(&down, 86_400)).unwrap().side,
        Side::Sell
    );
}

#[test]
fn turn_of_month_buys_the_last_trading_day_of_the_month_above_the_average() {
    let model = setups::Model {
        setup: setups::Setup::TurnOfMonth,
        slow: 50,
        long_only: true,
        ..Default::default()
    };
    // Daily candles from Thursday 1 Jan 1970 (day 0), rising.
    let rising = |days: usize| {
        closes_to_bars(
            &(0..days)
                .map(|i| 100.0 + 0.5 * i as f64)
                .collect::<Vec<_>>(),
            86_400,
        )
    };
    // Day 57 is Friday 27 Feb 1970: the next weekday, Monday 2 Mar, is in a new month.
    let s = model.evaluate(&rising(58)).unwrap();
    assert_eq!(s.side, Side::Buy);
    assert!(model.evaluate(&rising(57)).is_none(), "Thursday 26 Feb");
    assert!(model.evaluate(&rising(56)).is_none(), "Wednesday 25 Feb");
    assert!(
        model.evaluate(&rising(59)).is_none(),
        "a Saturday candle is no trading day"
    );
    // Day 89 is Tuesday 31 Mar 1970: a weekday month end.
    assert_eq!(model.evaluate(&rising(90)).unwrap().side, Side::Buy);
    assert!(model.evaluate(&rising(89)).is_none(), "Monday 30 Mar");
    // Below the slow average there is no buy, and it never sells.
    let falling: Vec<f64> = (0..58).map(|i| 200.0 - 0.5 * i as f64).collect();
    assert!(model.evaluate(&closes_to_bars(&falling, 86_400)).is_none());
    let both = setups::Model {
        long_only: false,
        ..model
    };
    assert!(both.evaluate(&closes_to_bars(&falling, 86_400)).is_none());
}

#[test]
fn ibs_reversion_buys_a_close_near_the_low_above_the_average() {
    let model = setups::Model {
        setup: setups::Setup::IbsReversion,
        slow: 50,
        long_only: true,
        ..Default::default()
    };
    let up: Vec<f64> = (0..60).map(|i| 100.0 + 1.0 * i as f64).collect();
    let mut bars = closes_to_bars(&up, 86_400);
    let t = bars.last().unwrap().time + 86_400;
    // range 150-160, close 151: IBS 0.1, above the 50 average -> Buy
    bars.push(Bar {
        time: t,
        open: 159.0,
        high: 160.0,
        low: 150.0,
        close: 151.0,
        volume: 0.0,
    });
    let s = model.evaluate(&bars).unwrap();
    assert_eq!(s.side, Side::Buy);
    assert_eq!(s.stop_anchor, 150.0);
    // close 153: IBS 0.3, no trade
    bars.last_mut().unwrap().close = 153.0;
    assert!(model.evaluate(&bars).is_none());
    // A close near the high below the average sells only without long_only.
    let down: Vec<f64> = (0..60).map(|i| 200.0 - 1.0 * i as f64).collect();
    let mut bars = closes_to_bars(&down, 86_400);
    let t = bars.last().unwrap().time + 86_400;
    bars.push(Bar {
        time: t,
        open: 131.0,
        high: 140.0,
        low: 130.0,
        close: 139.0,
        volume: 0.0,
    });
    assert!(model.evaluate(&bars).is_none());
    let both = setups::Model {
        long_only: false,
        ..model
    };
    assert_eq!(both.evaluate(&bars).unwrap().side, Side::Sell);
}

fn squeeze_closes(shrinking: bool) -> Vec<f64> {
    (0..199)
        .map(|i| {
            let k = if i < 100 {
                0.0
            } else {
                (i - 100) as f64 / 98.0
            };
            let amp = if shrinking {
                3.0 - 2.95 * k
            } else {
                0.05 + 2.95 * k
            };
            100.0 + if i % 2 == 0 { amp } else { -amp }
        })
        .collect()
}

#[test]
fn bollinger_squeeze_trades_the_first_close_outside_the_narrowest_bands() {
    let model = setups::Model {
        setup: setups::Setup::BollingerSqueeze,
        ..Default::default()
    };
    let mut closes = squeeze_closes(true);
    closes.push(103.0);
    let s = model.evaluate(&closes_to_bars(&closes, 3600)).unwrap();
    assert_eq!(s.side, Side::Buy);
    assert!((s.stop_anchor - 100.0).abs() < 0.5, "middle band: {s:?}");
    let mut down = squeeze_closes(true);
    down.push(97.0);
    assert_eq!(
        model.evaluate(&closes_to_bars(&down, 3600)).unwrap().side,
        Side::Sell
    );
    // Bands that are widening are no squeeze.
    let mut wide = squeeze_closes(false);
    wide.push(110.0);
    assert!(model.evaluate(&closes_to_bars(&wide, 3600)).is_none());
}

fn inside_bar_path(last_close: f64, inside_high: f64) -> Vec<Bar> {
    let mut bars: Vec<Bar> = (0..57)
        .map(|i| oc(i * 14_400, 99.5 + 0.5 * i as f64, 100.0 + 0.5 * i as f64))
        .collect();
    bars.push(Bar {
        time: 57 * 14_400,
        open: 127.0,
        high: 130.0,
        low: 126.0,
        close: 129.0,
        volume: 0.0,
    });
    bars.push(Bar {
        time: 58 * 14_400,
        open: 128.5,
        high: inside_high,
        low: 127.0,
        close: 128.0,
        volume: 0.0,
    });
    bars.push(Bar {
        time: 59 * 14_400,
        open: 128.5,
        high: last_close.max(128.5) + 0.3,
        low: 128.2,
        close: last_close,
        volume: 0.0,
    });
    bars
}

#[test]
fn inside_bar_breakout_needs_the_inside_candle_the_break_and_the_trend() {
    let model = setups::Model {
        setup: setups::Setup::InsideBarBreakout,
        fast: 20,
        slow: 50,
        ..Default::default()
    };
    let s = model.evaluate(&inside_bar_path(130.5, 129.0)).unwrap();
    assert_eq!(s.side, Side::Buy);
    assert_eq!(s.stop_anchor, 126.0, "the mother candle's low");
    // No close beyond the mother's high yet.
    assert!(model.evaluate(&inside_bar_path(129.8, 129.0)).is_none());
    // The candle before was not inside the mother.
    assert!(model.evaluate(&inside_bar_path(130.5, 130.4)).is_none());
    // A break of the low against the rising trend is not sold.
    let mut against = inside_bar_path(125.5, 129.0);
    against[59].low = 125.3;
    assert!(model.evaluate(&against).is_none());
}

#[test]
fn session_breakout_trades_the_first_close_beyond_the_opening_range_in_new_york_time() {
    // 15 July 2026: New York is on summer time, so 09:30 there is 13:30 UTC.
    let open = 20_649_i64 * 86_400 + 810 * 60;
    let model = setups::Model {
        setup: setups::Setup::SessionBreakout,
        session_start_utc: 570,
        session_range_minutes: 15,
        session_zone: crate::rulebook::Zone::NewYork,
        ..Default::default()
    };
    let mut bars: Vec<Bar> = (-60..0).map(|i| oc(open + i * 300, 100.0, 100.1)).collect();
    for i in 0..3 {
        bars.push(Bar {
            time: open + i * 300,
            open: 100.0,
            high: 101.0,
            low: 99.0,
            close: 100.0,
            volume: 0.0,
        });
    }
    bars.push(oc(open + 3 * 300, 100.0, 100.5));
    bars.push(oc(open + 4 * 300, 100.5, 101.5));
    let s = model.evaluate(&bars).unwrap();
    assert_eq!(s.side, Side::Buy);
    assert_eq!(s.stop_anchor, 99.0, "the other side of the range");
    // On the UTC clock 09:30 is long before these candles: no range, no trade.
    let fixed = setups::Model {
        session_zone: crate::rulebook::Zone::Fixed,
        ..model.clone()
    };
    assert!(fixed.evaluate(&bars).is_none());
    // Only the first break of the day.
    bars.push(oc(open + 5 * 300, 101.5, 102.0));
    assert!(model.evaluate(&bars).is_none());
}

/// 15 July 2026, New York on summer time: its 09:30 cash open is 13:30 UTC.
const NY_OPEN_15_JUL_2026: i64 = 20_649 * 86_400 + 810 * 60;

fn opening_drive_path(drive_close: f64, through: i64) -> Vec<Bar> {
    let step = 1_800;
    let mut bars: Vec<Bar> = (-160..0)
        .map(|i| oc(NY_OPEN_15_JUL_2026 + i * step, 100.0, 100.0))
        .collect();
    bars.push(oc(NY_OPEN_15_JUL_2026, 100.0, drive_close));
    for i in 1..=through {
        bars.push(oc(NY_OPEN_15_JUL_2026 + i * step, drive_close, drive_close));
    }
    bars
}

#[test]
fn opening_drive_trades_the_side_of_the_first_half_hour_at_the_chosen_minute() {
    let model = setups::Model {
        setup: setups::Setup::OpeningDrive,
        session_start_utc: 570,
        session_range_minutes: 30,
        session_zone: crate::rulebook::Zone::NewYork,
        ..Default::default()
    };
    let s = model.evaluate(&opening_drive_path(101.0, 0)).unwrap();
    assert_eq!(
        s.side,
        Side::Buy,
        "up from the prior close at the drive's end"
    );
    assert_eq!(s.stop_anchor, 99.8, "the session's low so far");
    assert_eq!(
        model.evaluate(&opening_drive_path(99.0, 0)).unwrap().side,
        Side::Sell
    );
    // Under min_gap_atr ATRs is no drive.
    assert!(model.evaluate(&opening_drive_path(100.01, 0)).is_none());
    // Only the candle that ends at the entry minute trades.
    assert!(model.evaluate(&opening_drive_path(101.0, 1)).is_none());
    // The last half hour of the cash day: 15:30 New York is 11 candles later.
    let late = setups::Model {
        entry_after_minutes: 360,
        ..model.clone()
    };
    assert!(late.evaluate(&opening_drive_path(101.0, 0)).is_none());
    assert_eq!(
        late.evaluate(&opening_drive_path(101.0, 11)).unwrap().side,
        Side::Buy
    );
}

fn silver_bullet_path(sweep_low: f64) -> Vec<Bar> {
    // 10:00 New York is 14:00 UTC that day.
    let start = NY_OPEN_15_JUL_2026 + 30 * 60;
    let step = 300;
    let mut bars: Vec<Bar> = (-160..0)
        .map(|i| oc(start + i * step, 100.0, 100.1))
        .collect();
    let bar = |i: i64, open: f64, high: f64, low: f64, close: f64| Bar {
        time: start + i * step,
        open,
        high,
        low,
        close,
        volume: 0.0,
    };
    bars.push(bar(0, 100.0, 100.1, sweep_low, 99.5));
    bars.push(bar(1, 99.5, 100.6, 99.3, 100.4));
    bars.push(bar(2, 100.4, 101.7, 100.2, 101.5));
    bars.push(bar(3, 101.5, 102.0, 101.0, 101.8));
    // Back into the gap (100.6 to 101.0) and closed above it.
    bars.push(bar(4, 101.0, 101.4, 100.8, 101.3));
    bars
}

#[test]
fn silver_bullet_needs_the_sweep_then_a_retest_of_a_gap_formed_in_the_window() {
    let model = setups::Model {
        setup: setups::Setup::SilverBullet,
        session_start_utc: 600,
        session_range_minutes: 60,
        session_zone: crate::rulebook::Zone::NewYork,
        ..Default::default()
    };
    let s = model.evaluate(&silver_bullet_path(99.0)).unwrap();
    assert_eq!(
        s.side,
        Side::Buy,
        "sell-side liquidity taken, bullish gap retested"
    );
    assert_eq!(s.stop_anchor, 99.0, "the sweep's low");
    // No sweep of the six hours' low (99.8): no trade.
    assert!(model.evaluate(&silver_bullet_path(99.9)).is_none());
    // On the UTC clock the window is hours away.
    let fixed = setups::Model {
        session_zone: crate::rulebook::Zone::Fixed,
        ..model.clone()
    };
    assert!(fixed.evaluate(&silver_bullet_path(99.0)).is_none());
}
