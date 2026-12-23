use super::*;

fn draft() -> Draft {
    Draft {
        symbol: "XAUUSD".into(),
        side: Some(Side::Buy),
        entries: vec![2000.0],
        stop: Some(1990.0),
        targets: vec![2020.0],
        size_multiple: 1.0,
        ..Default::default()
    }
}
#[test]
fn hundred_dollars_preserves_hundred_pip_stop_at_minimum_lot() {
    let p = plan(
        &draft(),
        &ChannelConfig::risk_sized(-1, "test"),
        &SymbolSpec::xauusd(),
        100.0,
        2000.0,
        true,
    )
    .unwrap();
    assert_eq!(p.stop, 1990.0);
    assert_eq!(p.legs[0].volume, 0.01);
    assert!((p.risk_cash - 10.0).abs() < 1e-9);
    assert!(p.over_budget);
    assert!((p.risk_pct - 10.0).abs() < 1e-9);
}
#[test]
fn every_layer_is_kept_only_when_the_owner_opts_in() {
    // 17 Sep: a three-layer post on a small account became three minimum-lot
    // legs. By default the budget trims it to one; keeping every layer is an
    // explicit setting (signals_keep_all_layers).
    let mut d = draft();
    d.entries = vec![2000.0, 1998.0, 1996.0];
    let trimmed = plan(
        &d,
        &ChannelConfig::risk_sized(-1, "test"),
        &SymbolSpec::xauusd(),
        100.0,
        2000.0,
        false,
    )
    .unwrap();
    assert_eq!(trimmed.legs.len(), 1);
    assert_eq!(trimmed.dropped_legs, 2);
    assert!((trimmed.risk_cash - 10.0).abs() < 1e-9);
    let p = plan(
        &d,
        &ChannelConfig::risk_sized(-1, "test"),
        &SymbolSpec::xauusd(),
        100.0,
        2000.0,
        true,
    )
    .unwrap();
    assert_eq!(p.legs.len(), 3);
    assert_eq!(p.dropped_legs, 0);
    assert!((p.risk_cash - 24.0).abs() < 1e-9);
}
#[test]
fn a_stop_must_be_valid_for_every_layer_before_any_are_sent() {
    let mut d = draft();
    d.entries = vec![2000.0, 1980.0];
    assert_eq!(
        plan(
            &d,
            &ChannelConfig::risk_sized(-1, "test"),
            &SymbolSpec::xauusd(),
            100.0,
            2000.0,
            true
        ),
        Err(Refusal::StopWrongSide)
    );
}
#[test]
fn zero_or_nan_budgets_do_not_promote_to_the_minimum() {
    for equity in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(
            plan(
                &draft(),
                &ChannelConfig::risk_sized(-1, "test"),
                &SymbolSpec::xauusd(),
                equity,
                2000.0,
                true
            )
            .is_err()
        );
    }
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.risk_pct = 0.0;
    assert!(plan(&draft(), &cfg, &SymbolSpec::xauusd(), 100.0, 2000.0, true).is_err());
}
#[test]
fn lots_are_not_quantised_to_two_decimals() {
    let spec = SymbolSpec {
        volume_min: 0.001,
        volume_step: 0.001,
        ..SymbolSpec::xauusd()
    };
    let p = plan(
        &draft(),
        &ChannelConfig::risk_sized(-1, "test"),
        &spec,
        620.0,
        2000.0,
        true,
    )
    .unwrap();
    assert!((p.legs[0].volume - 0.003).abs() < 1e-10);
    assert!((p.risk_cash - 3.0).abs() < 1e-9);
}
#[test]
fn a_zero_max_layers_does_not_panic_during_range_planning() {
    let mut d = draft();
    d.entries = vec![1998.0, 2000.0];
    d.entry_is_range = true;
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.max_layers = 0;
    let p = plan(&d, &cfg, &SymbolSpec::xauusd(), 100.0, 2000.0, true).unwrap();
    assert_eq!(p.legs.len(), 1);
}
#[test]
fn explicit_hard_stop_is_the_protective_stop() {
    let mut d = draft();
    d.hard_stop = Some(1980.0);
    let p = plan(
        &d,
        &ChannelConfig::risk_sized(-1, "test"),
        &SymbolSpec::xauusd(),
        100.0,
        2000.0,
        true,
    )
    .unwrap();
    assert_eq!(p.stop, 1980.0);
    assert!(!p.stop_assumed);
}

#[test]
fn a_target_inside_the_entry_zone_is_dropped_not_the_whole_signal() {
    // A sell zone whose first targets sit inside it.
    // TP1 and TP2 sit inside the zone, so they are behind the 3047 leg. The
    // signal used to be refused outright; now the unreachable targets are
    // dropped and the trade is placed on the ones that are ahead of every leg.
    let d = Draft {
        symbol: "XAUUSD".into(),
        side: Some(Side::Sell),
        entries: vec![3055.0, 3047.0],
        stop: Some(3058.0),
        targets: vec![3049.0, 3047.0, 3045.0, 3037.0, 3033.0],
        size_multiple: 1.0,
        ..Default::default()
    };
    let p = plan(
        &d,
        &ChannelConfig::risk_sized(-1, "test"),
        &SymbolSpec::xauusd(),
        5_000.0,
        3053.0,
        true,
    )
    .unwrap();
    assert_eq!(
        p.targets,
        vec![3045.0, 3037.0, 3033.0],
        "only targets ahead of every leg survive"
    );
    assert_eq!(p.legs.len(), 2, "both zone legs are still placed");
}

#[test]
fn a_signal_with_no_target_ahead_of_the_entry_is_refused_by_name() {
    // Nothing to drop down to: every target is behind the entry. The refusal
    // should say that, not blame the entry distance.
    let d = Draft {
        symbol: "XAUUSD".into(),
        side: Some(Side::Sell),
        entries: vec![3047.0],
        stop: Some(3058.0),
        targets: vec![3049.0, 3053.0],
        size_multiple: 1.0,
        ..Default::default()
    };
    let why = plan(
        &d,
        &ChannelConfig::risk_sized(-1, "test"),
        &SymbolSpec::xauusd(),
        5_000.0,
        3053.0,
        true,
    )
    .unwrap_err();
    assert_eq!(why, Refusal::NoTargetAhead);
}

#[test]
fn a_close_instruction_reaches_every_open_trade_on_that_channel() {
    use crate::signals::inbox::{Inbound, Open, Outcome, decide};
    use crate::signals::parse::Action;
    // "Close now" with two of the channel's trades open reaches both; picking
    // neither would hold them over the weekend close.
    let mut cfg = ChannelConfig::risk_sized(-1001234567891, "Scalps Room");
    cfg.mode = crate::signals::Mode::Auto;
    cfg.follow_management = true;
    let mut open = Open::default();
    open.latest.insert(cfg.id, "bkt-b".into());
    open.counts.insert(cfg.id, 2);
    open.by_channel
        .insert(cfg.id, vec!["bkt-a".into(), "bkt-b".into()]);
    let msg = Inbound {
        channel_id: cfg.id,
        message_id: 517,
        text: "Not holding into the weekend, close now at -20".into(),
        ..Default::default()
    };
    let out = decide(
        &msg,
        Some(&cfg),
        &SymbolSpec::xauusd(),
        5_000.0,
        &[],
        &open,
        3053.0,
        true,
    );
    match out {
        Outcome::ManageAll { baskets, actions } => {
            assert_eq!(baskets.len(), 2, "both of the channel's trades are closed");
            assert!(actions.contains(&Action::CloseAll));
        }
        other => panic!("expected every basket to be closed, got {other:?}"),
    }
}

#[test]
fn an_ambiguous_tweak_with_several_trades_open_is_still_refused() {
    use crate::signals::inbox::{Ignored, Inbound, Open, Outcome, decide};
    // The guard that exists for good reason: "move the stop" with two trades
    // on names neither of them, and guessing would move the wrong one.
    let mut cfg = ChannelConfig::risk_sized(-1001234567891, "Scalps Room");
    cfg.mode = crate::signals::Mode::Auto;
    cfg.follow_management = true;
    let mut open = Open::default();
    open.counts.insert(cfg.id, 2);
    open.by_channel
        .insert(cfg.id, vec!["bkt-a".into(), "bkt-b".into()]);
    let msg = Inbound {
        channel_id: cfg.id,
        message_id: 518,
        text: "move sl to 3063".into(),
        ..Default::default()
    };
    let out = decide(
        &msg,
        Some(&cfg),
        &SymbolSpec::xauusd(),
        5_000.0,
        &[],
        &open,
        3053.0,
        true,
    );
    assert_eq!(out, Outcome::Ignore(Ignored::NothingToManage));
}

#[test]
fn commentary_with_no_entry_stop_or_target_is_not_a_trade() {
    use crate::signals::parse::{Intent, parse};
    // Chart commentary that argues for sells and also says "buy".
    let text = "Those areas still stand.\n\nThe yellow lines mark H4 support and resistance.\n\n\
        Shaded blocks are 15m areas.\n\nEither way works: buy or sell at the areas shown.\n\n\
        While price holds under 3078 on the 15m, sells are favoured";
    assert_eq!(
        parse(text, &Default::default(), "XAUUSD", 3053.0),
        Intent::None
    );
}

#[test]
fn commentary_that_argues_both_ways_is_still_not_a_trade() {
    use crate::signals::parse::{Intent, parse};
    // It names no entry, no stop and no target, and says either side works.
    let vip = "Same areas as before. Either way works: buy or sell at the areas shown.         Under 3078 on the 15m I lean to selling";
    assert_eq!(
        parse(vip, &Default::default(), "XAUUSD", 3053.0),
        Intent::None
    );
}

/// A bare "BUY NOW" is a heads-up, not the order: the full signal follows and
/// is what gets placed. Taking the heads-up at market would open a second
/// basket beside it.
#[test]
fn a_bare_now_heads_up_waits_for_the_order_that_follows() {
    use crate::signals::parse::{Intent, parse};
    let d = Default::default();
    for text in ["Sell Gold Now", "Buy Gold Now", "SELL NOW", "Risky buy now"] {
        assert_eq!(parse(text, &d, "XAUUSD", 3043.0), Intent::None, "{text:?}");
    }
    // The order that follows it is read in full.
    assert!(matches!(
        parse(
            "48 SELL
relayer 51,54
SL 58
TP1 45 / TP2 42",
            &d,
            "XAUUSD",
            3043.0
        ),
        Intent::Open(_)
    ));
}

/// And what the same audit shows must stay refused: sentences that happen to
/// hold a direction and "now", results, and commentary arguing both ways.
#[test]
fn talk_containing_a_direction_and_now_is_still_not_an_order() {
    use crate::signals::parse::{Intent, parse};
    let d = Default::default();
    for text in [
        "The sell area got tagged and rejected, I am finished for now",
        "One day I will just type 'sell now' and leave it at that",
        "TP4 done, that risk free buy made 70 pips",
        "Buy running 25 pips",
        "Relayer now if you are still in, again @ 51",
        "Same areas as before. Either way works: buy or sell at the areas shown. Under 3078 on the 15m I lean to selling",
    ] {
        assert!(
            !matches!(parse(text, &d, "XAUUSD", 3043.0), Intent::Open(_)),
            "{text:?} was read as an order"
        );
    }
}

#[test]
fn watchlists_questions_and_results_without_a_stop_are_not_orders() {
    use crate::signals::parse::{Intent, parse};
    let d = Default::default();
    for text in [
        "Who took the 56/59 sell zone then?",
        "Did anyone get the 12/18 sell?\n540 pips\nand a bounce off the 42 buy zone after",
        "Away for an hour.\nSell zone is 51/54\nBuy zone 33/30",
        "+150 pips off the buy zone 3140-41\n\n+90 pips off the sell zone 3162-65",
        "Anyone in the 2953-2960 buy zone is running 55 pips",
        "Good job we skipped that sell, the buy zone did the work.",
    ] {
        assert!(
            !matches!(parse(text, &d, "XAUUSD", 3143.0), Intent::Open(_)),
            "{text:?} was read as an order"
        );
    }
}

#[test]
fn a_one_sided_order_with_a_stop_still_reads_even_with_a_question_in_it() {
    use crate::signals::parse::{Intent, parse};
    let d = Default::default();
    let text = "Sell gold 3062-3069\nSL 3070\nTP1 3060\nTP2 3058\nAll set?";
    assert!(matches!(parse(text, &d, "XAUUSD", 3063.0), Intent::Open(_)));
    assert!(matches!(
        parse("Buy 81", &d, "XAUUSD", 3183.0),
        Intent::Open(_)
    ));
}

#[test]
#[ignore = "diagnostic: prints how shorthand scalp calls are read"]
fn print_shorthand_readings() {
    use crate::signals::parse::parse;
    for text in [
        "10 sell limit, wait for it",
        "Selling 92",
        "39 buy now\n36 re\nTake 43 please",
        "54 sell limit with a 90 pip sl",
        "3013\nSell",
        "45 sell here / 48 re / Take 42",
    ] {
        println!(
            "{text:?} -> {:?}",
            parse(text, &Default::default(), "XAUUSD", 3103.0)
        );
    }
}

#[test]
fn talking_a_trade_through_is_read_as_management() {
    use crate::signals::parse::{Action, Intent, layer_entries, parse};
    let d: crate::signals::parse::Dialect = Default::default();
    let manage = |t: &str| match parse(t, &d, "XAUUSD", 3043.0) {
        Intent::Manage(a) => a,
        other => panic!("{t:?} was not read as management: {other:?}"),
    };
    // A breakeven rule, written the way scalp channels write it.
    assert!(manage("+35 move SL to B/E").contains(&Action::Breakeven));
    // Close it.
    for t in [
        "Everyone out of this trade please",
        "out of that one now",
        "US open is close, let's collect",
        "2 layers out with a gain",
        "Candles look heavy, collect here at +10",
    ] {
        assert!(manage(t).contains(&Action::CloseAll), "{t:?}");
    }
    // A target for the open trade.
    assert_eq!(manage("Collect 67"), vec![Action::SetTargets(vec![3067.0])]);
    // Pull what has not filled.
    assert!(manage("Cancel, price is sliding").contains(&Action::CancelPending));
    // Paid, left to the trader: protect it rather than close it.
    assert!(
        manage("Under both entries now, collect when happy or leave to run")
            .contains(&Action::Breakeven)
    );
    // Layers: price after the word, price first, and a bare "Relayer" at market.
    assert_eq!(
        layer_entries("Relayer 39", &d, 3043.0).map(|l| l.0),
        Some(vec![3039.0])
    );
    assert_eq!(
        layer_entries("Re layered 38.5", &d, 3043.0).map(|l| l.0),
        Some(vec![3038.5])
    );
    assert_eq!(
        layer_entries("Relayer", &d, 3043.0).map(|l| l.0),
        Some(vec![])
    );
    assert_eq!(
        layer_entries("Relayer again now", &d, 3043.0).map(|l| l.0),
        Some(vec![])
    );
    // Still not layers.
    assert!(layer_entries("Relayer now if you are still in, again @ 51", &d, 3043.0).is_none());
    assert!(layer_entries("90 pips from the top layer", &d, 3043.0).is_none());
}

#[test]
fn the_rest_of_the_talk_through() {
    use crate::signals::parse::{Action, Intent, layer_entries, parse};
    let d: crate::signals::parse::Dialect = Default::default();
    let manage = |t: &str, d: &crate::signals::parse::Dialect| match parse(t, d, "XAUUSD", 3043.0) {
        Intent::Manage(a) => a,
        other => panic!("{t:?} was not read as management: {other:?}"),
    };
    assert!(manage("Let\u{2019}s collect, 15 pips up", &d).contains(&Action::CloseAll));
    assert!(
        manage("Taking partials here to secure it", &d)
            .contains(&Action::PartialClose { fraction: 0.5 })
    );
    assert!(manage("Now completely risk free", &d).contains(&Action::Breakeven));
    assert!(manage("Out at 94", &d).contains(&Action::CloseAll));
    assert_eq!(
        layer_entries("Third layer in", &d, 3043.0).map(|l| l.0),
        Some(vec![])
    );
    // A question about partials is not an instruction to take them.
    let asked = parse(
        "Did anyone take partials after that update?",
        &d,
        "XAUUSD",
        3043.0,
    );
    assert!(
        !matches!(asked, Intent::Manage(ref a) if a.contains(&Action::PartialClose { fraction: 0.5 }))
    );
}

#[test]
fn our_ladder_lays_layers_behind_a_single_entry_on_the_calls_stop() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.ladder_layers = 3;
    cfg.layer_gap_pips = 30.0;
    let d = Draft {
        symbol: "XAUUSD".into(),
        side: Some(Side::Sell),
        entries: vec![3102.0],
        stop: Some(3112.0),
        targets: vec![3098.0],
        size_multiple: 1.0,
        ..Default::default()
    };
    let p = plan(&d, &cfg, &SymbolSpec::xauusd(), 100_000.0, 3101.0, true).unwrap();
    let entries: Vec<f64> = p.legs.iter().map(|l| l.entry).collect();
    assert_eq!(
        entries,
        vec![3102.0, 3105.0, 3108.0],
        "30 pips apart, deeper for a sell"
    );
    assert_eq!(p.stop, 3112.0, "every layer shares the call's stop");
    // Off by default: one entry stays one entry.
    let one = plan(
        &d,
        &ChannelConfig::risk_sized(-1, "test"),
        &SymbolSpec::xauusd(),
        100_000.0,
        3101.0,
        true,
    )
    .unwrap();
    assert_eq!(one.legs.len(), 1);
}

#[test]
fn deeper_layers_can_carry_more_lots_inside_the_same_basket_budget() {
    // The first, smallest leg carries the most distance to the stop.
    let d = Draft {
        symbol: "XAUUSD".into(),
        side: Some(Side::Sell),
        entries: vec![3062.0, 3065.0, 3068.0],
        stop: Some(3070.0),
        targets: vec![3060.0],
        size_multiple: 1.0,
        ..Default::default()
    };
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.layer_weights = vec![1.0, 2.0, 2.0];
    let p = plan(&d, &cfg, &SymbolSpec::xauusd(), 100.0, 3061.0, true).unwrap();
    let lots: Vec<f64> = p.legs.iter().map(|l| l.volume).collect();
    assert_eq!(lots, vec![0.01, 0.02, 0.02]);
    // 0.01 x 80 pips + 0.02 x 50 + 0.02 x 20 at $0.10 a pip per 0.01 lot.
    assert!(
        (p.risk_cash - (8.0 + 10.0 + 4.0)).abs() < 1e-6,
        "risk {}",
        p.risk_cash
    );
}

#[test]
fn the_basket_total_counts_each_layer_in_lots_of_the_first() {
    use crate::signals::basket::{Leg, total_units_pips};
    // 0.01 at 3189, 0.02 at 3186, 0.03 at 3183; price back to 3187.
    let legs = [
        Leg {
            ticket: 1,
            entry: 3189.0,
            volume: 0.01,
            stop: 0.0,
        },
        Leg {
            ticket: 2,
            entry: 3186.0,
            volume: 0.02,
            stop: 0.0,
        },
        Leg {
            ticket: 3,
            entry: 3183.0,
            volume: 0.03,
            stop: 0.0,
        },
    ];
    // -20 x1 + 10 x2 + 40 x3 = +120 pips in 0.01 units: the basket is up.
    assert!((total_units_pips(&legs, 3187.0, Side::Buy, 0.1) - 120.0).abs() < 1e-6);
}

#[test]
fn an_offset_on_a_market_call_is_a_limit_that_far_better() {
    let d = Draft {
        symbol: "XAUUSD".into(),
        side: Some(Side::Buy),
        market: true,
        stop: Some(3013.0),
        targets: vec![3053.0],
        size_multiple: 1.0,
        ..Default::default()
    };
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.entry_offset_pips = 30.0;
    // With its stated stop kept where it is, the offset would squeeze it, so
    // the call stays a market order.
    let kept = plan(&d, &cfg, &SymbolSpec::xauusd(), 100_000.0, 3033.0, true).unwrap();
    assert!(kept.legs[0].entry <= 0.0);
    assert_eq!(kept.stop, 3013.0);
    cfg.offset_moves_stop = true;
    let p = plan(&d, &cfg, &SymbolSpec::xauusd(), 100_000.0, 3033.0, true).unwrap();
    assert_eq!(
        p.legs[0].entry, 3030.0,
        "30 pips under the market for a buy"
    );
    assert_eq!(p.stop, 3010.0, "the stop keeps its 20 pips of room");
    // No offset: still a market order.
    let at_market = plan(
        &d,
        &ChannelConfig::risk_sized(-1, "test"),
        &SymbolSpec::xauusd(),
        100_000.0,
        3033.0,
        true,
    )
    .unwrap();
    assert!(at_market.legs[0].entry <= 0.0);
}

#[test]
fn the_lot_rule_sizes_by_balance_and_holds_the_risk_to_five_percent() {
    let cfg = ChannelConfig::new(-1, "test");
    let mut d = draft();
    d.stop = Some(1998.0);
    let near = plan(&d, &cfg, &SymbolSpec::xauusd(), 10_000.0, 2000.0, true).unwrap();
    assert_eq!(
        near.legs[0].volume, 1.0,
        "0.01 lots per 100 of 10,000 is 1 lot"
    );
    assert!(near.risk_cash <= 500.0 + 1e-9, "{}", near.risk_cash);
    let far = plan(
        &draft(),
        &cfg,
        &SymbolSpec::xauusd(),
        10_000.0,
        2000.0,
        true,
    )
    .unwrap();
    assert!(
        far.legs[0].volume < 1.0 && (far.risk_cash - 500.0).abs() < 1.0,
        "{:?} {}",
        far.legs,
        far.risk_cash
    );
}

/// A bare call is the block's trade when its price is in the zone the block
/// states, not only near the price this channel picks from it: a call at one
/// edge of the zone, with the block taken at the middle, is 25 pips from that
/// middle and still one trade.
#[test]
fn a_bare_call_inside_the_blocks_zone_is_that_trade() {
    use crate::signals::{Leg, Plan, Side};
    let plan = Plan {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        legs: vec![Leg {
            entry: 2905.5,
            volume: 0.01,
        }],
        stop: 2898.0,
        targets: vec![2912.0],
        stop_assumed: false,
        risk_cash: 10.0,
        dropped_legs: 0,
        over_budget: false,
        risk_pct: 0.0,
        source: None,
        zone: Some([2903.0, 2908.0]),
    };
    for (price, same) in [
        (2908.0, true),
        (2910.5, true),
        (2900.5, true),
        (2911.5, false),
        (2893.0, false),
    ] {
        assert_eq!(plan.completes_bare(price, 0.1, 2908.0), same, "{price}");
    }
    // A plan with no stated zone matches near its first entry only.
    let plain = Plan {
        zone: None,
        ..plan.clone()
    };
    assert!(plain.completes_bare(2908.0, 0.1, 2908.0));
    assert!(!plain.completes_bare(2909.0, 0.1, 2908.0));
}

/// Mistyped entries more than 2% from market or stops beyond max_stop_pips are refused.
#[test]
fn extreme_entry_and_stop_typos_are_refused() {
    use crate::model::Side;
    use crate::signals::parse::Draft;
    use crate::signals::{ChannelConfig, Refusal, plan};
    let cfg = ChannelConfig::risk_sized(-1001000000001, "ALPHA FORUM");
    let spec = crate::model::SymbolSpec::xauusd();
    let call = |side, entries: Vec<f64>, stop, target| Draft {
        symbol: "XAUUSD".into(),
        side: Some(side),
        entry_is_range: entries.len() == 2,
        entries,
        stop: Some(stop),
        targets: vec![target],
        size_multiple: 1.0,
        ..Default::default()
    };
    let cases = [
        (
            call(Side::Sell, vec![2741.0], 2748.0, 2733.0),
            2639.84,
            "entry",
        ),
        (
            call(Side::Buy, vec![2756.0], 2749.0, 2763.0),
            2659.66,
            "entry",
        ),
        (
            call(Side::Sell, vec![3570.5, 3574.5], 3579.0, 3563.0),
            2572.14,
            "entry",
        ),
        (
            call(Side::Sell, vec![2628.0, 2633.0], 2738.0, 2618.0),
            2629.56,
            "stop",
        ),
    ];
    for (draft, market, why) in cases {
        let got = plan(&draft, &cfg, &spec, 10_000.0, market, false);
        match (why, &got) {
            ("entry", Err(Refusal::EntryTooFar(_))) | ("stop", Err(Refusal::StopTooFar(_))) => {}
            _ => panic!("{:?} at {market}: {got:?}", draft.entries),
        }
    }
}
