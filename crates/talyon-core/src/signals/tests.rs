//! Message shapes signal channels use, and what we do about each.
//!
//! The messages here are made up in the shapes signal channels use: all caps,
//! emoji, prices with and without labels, zones, management replies, and the
//! commentary that must not be read as a trade. Every one of them is a case
//! where getting it wrong places or moves a real order.

use super::parse::{Action, Dialect, Intent, parse};
use super::*;
use crate::model::Side;

#[test]
fn recaps_are_not_stop_updates_or_cancellation_instructions() {
    for text in [
        "Monday Summary\nCalls posted 5\nWinners 3\nSL 2",
        "Weekly Results:\nTP1 hit\nSL hit\nall closed",
        "\nFriday Results\nclose half\nSL 93",
    ] {
        assert_eq!(
            parse(text, &Dialect::default(), "XAUUSD", 3013.0),
            Intent::None,
            "{text}"
        );
    }
    assert!(matches!(
        parse("TP1 hit", &Dialect::default(), "XAUUSD", 3013.0),
        Intent::Manage(_)
    ));
}

#[test]
fn percentages_do_not_imply_a_partial_close() {
    for text in [
        "Use 50% of your normal risk",
        "50% retracement",
        "50% win rate today",
    ] {
        assert_eq!(
            parse(text, &Dialect::default(), "XAUUSD", 3013.0),
            Intent::None,
            "{text}"
        );
    }
    assert_eq!(
        parse("Close 50% now", &Dialect::default(), "XAUUSD", 3013.0),
        Intent::Manage(vec![Action::PartialClose { fraction: 0.5 }])
    );
}

#[test]
fn a_target_report_does_not_swallow_its_breakeven_instruction() {
    let actions = match parse(
        "TP2 hit, +35 pips. Bring SL to entry, risk free now",
        &Dialect::default(),
        "XAUUSD",
        3013.0,
    ) {
        Intent::Manage(actions) => actions,
        other => panic!("{other:?}"),
    };
    assert!(actions.contains(&Action::TargetHit(2)));
    assert!(actions.contains(&Action::CancelPending));
    assert!(actions.contains(&Action::Breakeven));
}

#[test]
fn provisional_headings_are_not_orders_but_signal_explanations_can_be() {
    for text in [
        "Monitoring 2974-2977, potential buy once it confirms",
        "Leaving it for today, there is a potential buy 49-53 but it is late",
        "I typed 22 sell too late and it flew without us",
    ] {
        assert_eq!(
            parse(text, &Dialect::default(), "XAUUSD", 3013.0),
            Intent::None,
            "{text}"
        );
    }
    assert!(matches!(
        parse(
            "BUY GOLD\n3101-3107\nSL 3098\nTP1 3110\nPotential double bottom forming here",
            &Dialect::default(),
            "XAUUSD",
            3103.0
        ),
        Intent::Open(_)
    ));
}

#[test]
fn bias_percentages_and_education_are_not_trade_instructions() {
    for text in [
        "Pattern notes: bullish cup and handle, the 50% depth target is near 3003-3013",
        "110 hit, go risk free; the bearish order block is being tested at 50%",
        "Trade Management rules:\nAfter a 25 pip gain, always adjust SL to entry",
        "Once it is green again, bring SL to entry and sit risk free",
        "15M view: under the line feel free to sell, over it feel free to buy. 50% retracement",
    ] {
        assert_eq!(
            parse(text, &Dialect::default(), "XAUUSD", 3013.0),
            Intent::None,
            "{text}"
        );
    }
    assert!(
        matches!(parse("Bearish block at 50%\nBUY GOLD 3046-3052\nSL 3044\nTP1 3058",
        &Dialect::default(), "XAUUSD", 3048.0), Intent::Open(d) if d.side == Some(Side::Buy))
    );
}

fn gold() -> SymbolSpec {
    SymbolSpec {
        reference_price: 3013.0,
        symbol: "XAUUSD".to_string(),
        digits: 2,
        point: 0.01,
        tick_size: 0.01,
        // One pip (0.1) on one lot of gold is about £10.
        tick_value: 1.0,
        volume_min: 0.01,
        volume_step: 0.01,
        volume_max: 100.0,
        contract_size: 100.0,
        ..Default::default()
    }
}

fn open(text: &str) -> super::parse::Draft {
    match parse(text, &Dialect::default(), "", 0.0) {
        Intent::Open(d) => d,
        other => panic!("expected a trade, got {other:?}"),
    }
}

#[test]
fn a_plain_signal_reads_as_written() {
    let d = open("XAUUSD BUY @ 3003.50\nSL 2993.00\nTP1 3013 TP2 3023");
    assert_eq!(d.symbol, "XAUUSD");
    assert_eq!(d.side, Some(Side::Buy));
    assert_eq!(d.entries, vec![3003.50]);
    assert_eq!(d.stop, Some(2993.00));
    assert_eq!(d.targets, vec![3013.0, 3023.0]);
}

#[test]
fn shouting_and_emoji_change_nothing() {
    let d = open("🔥 GOLD SELL NOW 🔥\nSL: 3025\nTP: 3003, 2988");
    assert_eq!(d.symbol, "XAUUSD");
    assert_eq!(d.side, Some(Side::Sell));
    assert!(d.market);
    assert_eq!(d.stop, Some(3025.0));
    assert_eq!(d.targets, vec![3003.0, 2988.0]);
}

#[test]
fn a_zone_is_layers_of_one_trade() {
    let d = open("BTCUSD BUY ZONE 75800 - 76200\nSL 75000\nTP 78000");
    assert_eq!(d.symbol, "BTCUSD");
    assert_eq!(d.entries, vec![75800.0, 76200.0]);
    assert!(d.entry_is_range);
}

#[test]
fn several_entries_are_several_layers() {
    let d = open("Gold buy limit 2998, 2993, 2988\nSL 2978\nTP 3013");
    assert_eq!(d.entries, vec![2998.0, 2993.0, 2988.0]);
    assert!(!d.entry_is_range);
    assert_eq!(d.stop, Some(2978.0));
}

#[test]
fn a_stated_size_is_read_but_never_obeyed_blindly() {
    let d = open("GOLD BUY 3003 DOUBLE LOTS\nSL 2993\nTP 3023");
    assert_eq!(d.size_multiple, 2.0);
}

#[test]
fn a_hedged_heading_still_trades_when_the_plan_is_there() {
    // A hedge word above a full setup. The hedge is
    // phrasing, not a veto -- entry, stop and targets make it a real order.
    let cfg = ChannelConfig::risk_sized(-1, "test");
    let sell = parse(
        "Potential sell, at your own risk
area 2716-2719
SL 2726
TP1 2714
TP2 2712",
        &cfg.dialect,
        "XAUUSD",
        2723.0,
    );
    match sell {
        Intent::Open(d) => {
            assert_eq!(d.side, Some(Side::Sell));
            assert!(d.stop.is_some());
            assert!(!d.targets.is_empty());
        }
        other => panic!("hedged-but-complete sell was dropped: {other:?}"),
    }
    let buy = parse(
        "GOLD BUY, wait for a pull back first
2753
TP1 2759
TP2 2762",
        &cfg.dialect,
        "XAUUSD",
        2743.0,
    );
    assert!(
        matches!(buy, Intent::Open(_)),
        "hedged-but-complete buy was dropped: {buy:?}"
    );
}

#[test]
fn a_hedged_watchlist_with_no_plan_is_still_ignored() {
    // The same hedge, but only an entry idea and no stop or target: a zone to
    // watch, not an order. This must stay out, or every "monitoring 2763" post
    // becomes a trade.
    let cfg = ChannelConfig::risk_sized(-1, "test");
    assert_eq!(
        parse(
            "Monitoring the 2764-2767 buy zone for confirmation",
            &cfg.dialect,
            "XAUUSD",
            2763.0
        ),
        Intent::None
    );
    assert_eq!(
        parse("Potential sell near 2763", &cfg.dialect, "XAUUSD", 2763.0),
        Intent::None
    );
}

#[test]
fn commentary_is_not_a_signal() {
    for text in [
        "Morning all, gold is leaning bullish, we will post when ready",
        "+220 pips for the week",
        "The sell off is over",
    ] {
        assert_eq!(
            parse(text, &Dialect::default(), "XAUUSD", 0.0),
            Intent::None,
            "{text}"
        );
    }
}

#[test]
fn a_pip_count_is_not_a_price() {
    // "100 pips" must not become an entry, a stop or a target.
    let d = open("XAUUSD BUY 3003\nSL 2993\nTP 3023 (200 pips)");
    assert_eq!(d.entries, vec![3003.0]);
    assert_eq!(d.targets, vec![3023.0]);
}

#[test]
fn management_replies_are_read_as_changes_not_trades() {
    let cases = [
        ("Move SL to BE now", Action::Breakeven),
        (
            "Close half at market",
            Action::PartialClose { fraction: 0.5 },
        ),
        ("Close all trades now", Action::CloseAll),
        ("TP1 hit ✅", Action::TargetHit(1)),
    ];
    for (text, want) in cases {
        match parse(text, &Dialect::default(), "XAUUSD", 0.0) {
            Intent::Manage(actions) => assert!(actions.contains(&want), "{text}: {actions:?}"),
            other => panic!("{text}: expected management, got {other:?}"),
        }
    }
}

#[test]
fn a_target_or_stop_hit_pulls_the_resting_layers() {
    // These read as chatter for opening a trade -- several are in the default
    // reject list -- but each one means our un-filled layers are now chasing a
    // move that is over, so they cancel the pending legs. A filled leg is never
    // touched by this action.
    for text in [
        "TP1 hit 250 pips",
        "tp hit",
        "all targets hit today",
        "SL hit unfortunately",
        "we got stopped out",
        "closed the trade now",
    ] {
        match parse(text, &Dialect::default(), "XAUUSD", 0.0) {
            Intent::Manage(actions) => assert!(
                actions.contains(&Action::CancelPending),
                "{text}: expected a pending cancel, got {actions:?}"
            ),
            other => panic!("{text}: expected management, got {other:?}"),
        }
    }
}

#[test]
fn ordinary_chatter_does_not_cancel_anything() {
    // Nothing here reports a hit, so nothing is cancelled -- otherwise every
    // "well done everyone" would pull live layers.
    for text in ["well done everyone", "anyone holding this", "morning all"] {
        match parse(text, &Dialect::default(), "XAUUSD", 0.0) {
            Intent::Manage(actions) => {
                assert!(
                    !actions.contains(&Action::CancelPending),
                    "{text}: {actions:?}"
                )
            }
            Intent::None => {}
            other => panic!("{text}: unexpected {other:?}"),
        }
    }
}

#[test]
fn a_new_stop_for_an_open_trade_moves_it_rather_than_opening_one() {
    match parse("GOLD: move SL to 3008", &Dialect::default(), "XAUUSD", 0.0) {
        Intent::Manage(a) => assert_eq!(a, vec![Action::SetStop(3008.0)]),
        other => panic!("expected management, got {other:?}"),
    }
}

#[test]
fn a_channel_that_names_no_symbol_uses_its_own() {
    let d = match parse(
        "BUY 3003\nSL 2993\nTP 3013",
        &Dialect::default(),
        "XAUUSD",
        0.0,
    ) {
        Intent::Open(d) => d,
        other => panic!("{other:?}"),
    };
    assert_eq!(d.symbol, "XAUUSD");
}

#[test]
fn a_dialect_teaches_it_one_channels_words() {
    let dialect = Dialect {
        symbols: vec![("yellow metal".into(), "XAUUSD".into())],
        buy_words: vec!["accumulate".into()],
        ..Default::default()
    };
    match parse("Accumulate yellow metal 3003, sl 2993", &dialect, "", 0.0) {
        Intent::Open(d) => {
            assert_eq!(d.symbol, "XAUUSD");
            assert_eq!(d.side, Some(Side::Buy));
        }
        other => panic!("{other:?}"),
    }
}

// ---- how these channels actually write ------------------------------------

#[test]
fn shorthand_prices_are_read_against_the_price_on_the_screen() {
    // A common style: the last two digits of gold, because the person reading
    // it has the chart open. "12" with gold at 2509 is 2512, and "00" is 2500,
    // not zero.
    let d = match parse(
        "Fresh setup\n04 BUY\nrelayer 01,98\nSL 96\nHard stop 94\nTP1 07\nTP2 10\nTP3 13",
        &Dialect::default(),
        "XAUUSD",
        2801.0,
    ) {
        Intent::Open(d) => d,
        other => panic!("{other:?}"),
    };
    assert_eq!(d.side, Some(Side::Buy));
    assert_eq!(d.entries, vec![2804.0, 2801.0, 2798.0]);
    assert_eq!(d.stop, Some(2796.0));
    assert_eq!(d.hard_stop, Some(2794.0));
    assert_eq!(d.targets, vec![2807.0, 2810.0, 2813.0]);
}

#[test]
fn the_hard_stop_never_becomes_the_soft_one() {
    // "stop" is a word inside "hard stop". Reading the hard stop as the stop
    // would leave the basket protected further out than the provider meant.
    let d = match parse(
        "Fresh setup\n12 SELL\nrelayer 15,18\nSL 20\nHard stop 22",
        &Dialect::default(),
        "XAUUSD",
        2813.0,
    ) {
        Intent::Open(d) => d,
        other => panic!("{other:?}"),
    };
    assert_eq!(d.stop, Some(2820.0));
    assert_eq!(d.hard_stop, Some(2822.0));
}

#[test]
fn collect_is_a_target_and_relayer_is_a_layer() {
    let d = match parse(
        "41 buy\n38 relayer\nCollect 45\nthen we wait",
        &Dialect::default(),
        "XAUUSD",
        2843.0,
    ) {
        Intent::Open(d) => d,
        other => panic!("{other:?}"),
    };
    assert_eq!(d.entries, vec![2841.0, 2838.0]);
    assert_eq!(d.targets, vec![2845.0]);
}

#[test]
fn a_full_price_is_never_completed() {
    // Only shorthand gets read against the screen. A four-digit price is a
    // price, even when the reference is miles away.
    let d = open("GOLD BUY 3003\nSL 2983\nTP 3023");
    assert_eq!(d.entries, vec![3003.0]);
    let d = match parse(
        "SELL\n\n2741 - 2746\n\nSL 2756\n\nTP1 2728\nTP2 2715",
        &Dialect::default(),
        "XAUUSD",
        2743.0,
    ) {
        Intent::Open(d) => d,
        other => panic!("{other:?}"),
    };
    assert_eq!(d.entries, vec![2741.0, 2746.0]);
    assert_eq!(d.stop, Some(2756.0));
}

#[test]
fn with_no_reference_price_shorthand_is_left_alone() {
    // Completing "91" without knowing where price is would be inventing a
    // number. Left as written it fails the stop-side check and is refused,
    // which is the safe direction to be wrong in.
    let d = match parse("91 BUY\nSL 83", &Dialect::default(), "XAUUSD", 0.0) {
        Intent::Open(d) => d,
        other => panic!("{other:?}"),
    };
    assert_eq!(d.entries, vec![91.0]);
}

// ---- sizing ---------------------------------------------------------------

#[test]
fn the_basket_risks_the_budget_not_the_leg() {
    // Three layers, 0.5% of £20,000 = £100 for the basket as a whole. Were
    // each leg sized on its own it would risk three times that.
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.risk_pct = 0.5;
    let d = open("GOLD BUY LIMIT 3003, 2998, 2993\nSL 2983\nTP 3023");
    let p = plan(&d, &cfg, &gold(), 20_000.0, 3003.0, false).unwrap();
    assert_eq!(p.legs.len(), 3);
    assert!(p.risk_cash <= 100.0 + 0.01, "risked {}", p.risk_cash);
    // And not so cautious that it barely trades: within one lot step of the
    // budget.
    assert!(p.risk_cash > 50.0, "risked only {}", p.risk_cash);
}

#[test]
fn layers_that_do_not_fit_the_budget_come_off_the_far_end() {
    // The same three-layer signal on £5,000. The minimum lot on gold risks
    // about £20 a leg over this stop, so three of them would be several times
    // the 0.5% budget. Averaging into a zone is not worth that, so the far
    // layers go — and the count is reported rather than hidden.
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.risk_pct = 0.5;
    let d = open("GOLD BUY LIMIT 3003, 2998, 2993\nSL 2983\nTP 3023");
    let p = plan(&d, &cfg, &gold(), 5_000.0, 3003.0, false).unwrap();
    assert_eq!(p.legs.len(), 1);
    assert_eq!(p.dropped_legs, 2);
    assert!(p.risk_cash <= 25.0 + 0.01, "risked {}", p.risk_cash);
}

#[test]
fn double_lots_doubles_the_budget_and_stops_at_the_cap() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.risk_pct = 0.5;
    cfg.risk_cap_pct = 0.75;
    let single = open("GOLD BUY 3003\nSL 2983\nTP 3023");
    let double = open("GOLD BUY 3003 double lots\nSL 2983\nTP 3023");
    // An account big enough that a lot step is finer than the difference:
    // below that both sizes round to the same minimum lot, and "double" can
    // only mean "the same".
    let a = plan(&single, &cfg, &gold(), 50_000.0, 3003.0, false).unwrap();
    let b = plan(&double, &cfg, &gold(), 50_000.0, 3003.0, false).unwrap();
    // 0.5% doubled is 1%, but the cap is 0.75%, so it lands there.
    assert!(
        b.risk_cash > a.risk_cash,
        "{} vs {}",
        b.risk_cash,
        a.risk_cash
    );
    assert!(
        b.risk_cash <= 50_000.0 * 0.0075 + 0.01,
        "risked {}",
        b.risk_cash
    );
}

#[test]
fn a_small_account_trades_the_minimum_and_says_so() {
    // £150 at 0.5% is 75p of risk, and the smallest lot gold offers risks far
    // more than that. Trading it at the minimum is the honest answer; refusing
    // every signal until the balance grows is not.
    let cfg = ChannelConfig::risk_sized(-1, "test");
    let d = open("GOLD BUY 3003\nSL 2983\nTP 3023");
    let p = plan(&d, &cfg, &gold(), 150.0, 3003.0, false).unwrap();
    assert_eq!(p.legs.len(), 1);
    assert_eq!(p.legs[0].volume, 0.01);
    assert!(p.over_budget);
}

#[test]
fn a_missing_stop_becomes_the_channels_default_and_is_flagged() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.default_stop_pips = 100.0;
    let d = open("GOLD BUY 3003\nTP 3023");
    let p = plan(&d, &cfg, &gold(), 5_000.0, 3003.0, false).unwrap();
    // 100 pips on gold is 10.00.
    assert!((p.stop - 2993.0).abs() < 1e-9, "{}", p.stop);
    assert!(p.stop_assumed);
}

#[test]
fn an_offset_never_squeezes_a_stop_the_channel_stated() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.entry_offset_pips = 30.0; // gold pip is 0.10, so $3.00
    // With a stated stop and the stop set to stay put, the call is taken as
    // posted: the channel's full 100 pips of room, not 70.
    let buy = open(
        "GOLD BUY 3013
SL 3003
TP 3033",
    );
    let p = plan(&buy, &cfg, &gold(), 5_000.0, 3013.0, false).unwrap();
    assert_eq!((p.legs[0].entry, p.stop), (3013.0, 3003.0));
    let sell = open(
        "GOLD SELL 3013
SL 3023
TP 2993",
    );
    let q = plan(&sell, &cfg, &gold(), 5_000.0, 3013.0, false).unwrap();
    assert_eq!((q.legs[0].entry, q.stop), (3013.0, 3023.0));
    // The room is never smaller than the channel gave, whichever way it is set.
    cfg.offset_moves_stop = true;
    let moved = plan(&buy, &cfg, &gold(), 5_000.0, 3013.0, false).unwrap();
    assert!((moved.legs[0].entry - moved.stop) >= 10.0 - 1e-9);
}

#[test]
fn an_offset_still_improves_a_call_with_no_stop() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.entry_offset_pips = 30.0;
    cfg.default_stop_pips = 100.0;
    let p = plan(
        &open(
            "GOLD BUY 3013
TP 3033",
        ),
        &cfg,
        &gold(),
        5_000.0,
        3013.0,
        false,
    )
    .unwrap();
    assert_eq!(p.legs[0].entry, 3010.0, "a buy fills lower or not at all");
    assert!(
        (p.stop - 3000.0).abs() < 1e-9,
        "the invented stop is measured from the better entry: {}",
        p.stop
    );
}

#[test]
fn the_stop_can_travel_with_the_entry_instead() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.entry_offset_pips = 30.0;
    cfg.offset_moves_stop = true;
    let p = plan(
        &open(
            "GOLD BUY 3013
SL 3003
TP 3033",
        ),
        &cfg,
        &gold(),
        5_000.0,
        3013.0,
        false,
    )
    .unwrap();
    assert_eq!(p.legs[0].entry, 3010.0);
    assert_eq!(p.stop, 3000.0, "same shape of trade, moved");
    assert_eq!(
        p.targets,
        vec![3033.0],
        "their target is a level and does not move"
    );
}

#[test]
fn layers_keep_the_channels_spacing_unless_given_our_own() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.max_layers = 3;
    cfg.entry_offset_pips = 10.0; // $1.00
    cfg.offset_moves_stop = true;
    let posted = open(
        "GOLD BUY 3013, 3008, 2998
SL 2983
TP 3043",
    );

    // Their shape, moved a dollar better: the 5 and 10 gaps are theirs.
    let p = plan(&posted, &cfg, &gold(), 50_000.0, 3013.0, true).unwrap();
    assert_eq!(
        p.legs.iter().map(|l| l.entry).collect::<Vec<_>>(),
        vec![3012.0, 3007.0, 2997.0]
    );

    // Our ladder: same number of rungs, an even gap of our choosing.
    cfg.layer_gap_pips = 20.0; // $2.00
    let q = plan(&posted, &cfg, &gold(), 50_000.0, 3013.0, true).unwrap();
    assert_eq!(
        q.legs.iter().map(|l| l.entry).collect::<Vec<_>>(),
        vec![3012.0, 3010.0, 3008.0]
    );
}

#[test]
fn taking_the_signal_as_posted_is_the_default() {
    let cfg = ChannelConfig::risk_sized(-1, "test");
    assert_eq!(
        (
            cfg.entry_offset_pips,
            cfg.layer_gap_pips,
            cfg.offset_moves_stop
        ),
        (0.0, 0.0, false)
    );
    let p = plan(
        &open(
            "GOLD BUY 3013
SL 3003
TP 3033",
        ),
        &cfg,
        &gold(),
        5_000.0,
        3013.0,
        false,
    )
    .unwrap();
    assert_eq!(p.legs[0].entry, 3013.0);
    assert_eq!(p.stop, 3003.0);
}

#[test]
fn a_market_order_with_no_offset_stays_a_market_order() {
    // With an offset set, "30 pips in" on a market call is a limit that far
    // better (see an_offset_on_a_market_call_is_a_limit_that_far_better);
    // without one it is taken at market, as posted.
    let p = plan(
        &open(
            "GOLD BUY NOW
SL 3003
TP 3033",
        ),
        &ChannelConfig::risk_sized(-1, "test"),
        &gold(),
        5_000.0,
        3013.0,
        false,
    )
    .unwrap();
    assert_eq!(p.legs[0].entry, 0.0, "still a market order");
}

#[test]
fn an_offset_deeper_than_the_stop_does_not_cross_it() {
    // Moving a buy $20 down toward a stop $10 below would cross it. The
    // stated stop keeps the call as posted; moved with it, it keeps its room.
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.entry_offset_pips = 200.0;
    let call = open(
        "GOLD BUY 3013
SL 3003
TP 3033",
    );
    let p = plan(&call, &cfg, &gold(), 5_000.0, 3013.0, false).unwrap();
    assert_eq!((p.legs[0].entry, p.stop), (3013.0, 3003.0));
    cfg.offset_moves_stop = true;
    let q = plan(&call, &cfg, &gold(), 5_000.0, 3013.0, false).unwrap();
    assert_eq!((q.legs[0].entry, q.stop), (2993.0, 2983.0));
}

#[test]
fn a_nonsense_offset_blames_the_setting_not_the_message() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.entry_offset_pips = -5.0;
    assert_eq!(
        plan(
            &open(
                "GOLD BUY 3013
SL 3003
TP 3033"
            ),
            &cfg,
            &gold(),
            5_000.0,
            3013.0,
            false
        ),
        Err(Refusal::ChannelMisconfigured("entry_offset_pips")),
    );
}

#[test]
fn a_channel_can_insist_on_being_told_where_it_is_wrong() {
    // The same post that silently became a $10 stop above is now refused,
    // because a stop we invented is our idea of where the trade fails
    // wearing the channel's entry.
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.default_stop_pips = 100.0;
    cfg.require_stated_stop = true;
    let d = open(
        "GOLD BUY 3003
TP 3023",
    );
    assert_eq!(
        plan(&d, &cfg, &gold(), 5_000.0, 3003.0, false),
        Err(Refusal::StopNotStated)
    );

    // A channel that states its stop is untouched by the setting.
    let stated = open(
        "GOLD BUY 3003
SL 2993
TP 3023",
    );
    let p = plan(&stated, &cfg, &gold(), 5_000.0, 3003.0, false).unwrap();
    assert!(!p.stop_assumed);
    assert!((p.stop - 2993.0).abs() < 1e-9);

    // So is a stop given as a distance rather than a level: still theirs.
    let pips = open(
        "GOLD BUY 3003
50 pip sl
TP 3023",
    );
    assert!(
        !plan(&pips, &cfg, &gold(), 5_000.0, 3003.0, false)
            .unwrap()
            .stop_assumed
    );
}

#[test]
fn requiring_a_stated_stop_is_off_unless_asked_for() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.default_stop_pips = 100.0;
    assert!(!cfg.require_stated_stop);
    let d = open(
        "GOLD BUY 3003
TP 3023",
    );
    assert!(
        plan(&d, &cfg, &gold(), 5_000.0, 3003.0, false)
            .unwrap()
            .stop_assumed
    );
}

#[test]
fn a_zone_is_cut_into_the_channels_own_number_of_layers() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.range_layers = 3;
    let d = open("GOLD BUY ZONE 2993 - 3003\nSL 2983\nTP 3023");
    let p = plan(&d, &cfg, &gold(), 20_000.0, 3003.0, false).unwrap();
    assert_eq!(p.legs.len(), 3);
    // Best price first for a buy: the lowest entry is the one most likely to
    // go unfilled, so it is the one we want on the books first.
    assert!(p.legs[0].entry > p.legs[2].entry);
    assert!((p.legs[2].entry - 2993.0).abs() < 1e-9);
}

#[test]
fn a_stop_on_the_wrong_side_is_refused_rather_than_guessed() {
    // A buy with its stop above the entry is a typo or a misread, and either
    // way the trade it describes does not exist.
    let d = open("GOLD BUY 3003\nSL 3013\nTP 3023");
    assert_eq!(
        plan(
            &d,
            &ChannelConfig::risk_sized(-1, "t"),
            &gold(),
            5_000.0,
            3003.0,
            false
        ),
        Err(Refusal::StopWrongSide)
    );
}

#[test]
fn a_channel_only_trades_the_symbols_it_is_allowed() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.symbols = vec!["XAUUSD".to_string()];
    let d = open("BTCUSD BUY 76000\nSL 75000\nTP 78000");
    assert_eq!(
        plan(&d, &cfg, &gold(), 5_000.0, 3003.0, false),
        Err(Refusal::SymbolNotAllowed("BTCUSD".into()))
    );
}

#[test]
fn more_layers_than_the_channel_allows_are_dropped_and_counted() {
    let mut cfg = ChannelConfig::risk_sized(-1, "test");
    cfg.max_layers = 2;
    let d = open("GOLD BUY LIMIT 3003, 2998, 2993, 2988\nSL 2973\nTP 3023");
    let p = plan(&d, &cfg, &gold(), 50_000.0, 3003.0, false).unwrap();
    assert_eq!(p.legs.len(), 2);
    assert_eq!(p.dropped_legs, 2);
}

/// Ways of writing a stop that are easy to miss.
///
/// Missing one places a trade on a stop we invented rather than the one
/// written in front of us.
mod their_stop_not_ours {
    use super::*;

    fn read(text: &str) -> Intent {
        parse(text, &Dialect::default(), "XAUUSD", 3013.0)
    }

    #[test]
    fn a_stop_written_with_full_stops() {
        // A channel that writes "S.L.": a whole-word search for "sl"
        // cannot see it, so the trade went on with a stop of ours.
        let Intent::Open(d) = read("3062 - 3069\nSell\nS.L. - 3070\nTP1 - 3060") else {
            panic!("not read as a trade")
        };
        assert_eq!(d.stop, Some(3070.0));
    }

    #[test]
    fn a_stop_stuck_to_its_number() {
        // The space between the label and the price missed out.
        let Intent::Open(d) = read("BUY GOLD\n3051-3046\nSL3043\nTP1 3055") else {
            panic!("not read as a trade")
        };
        assert_eq!(d.stop, Some(3043.0));
    }

    #[test]
    fn a_stop_given_as_a_distance() {
        // No level anywhere, just how far away it is.
        let Intent::Open(d) = read("57 sell limit 90 pip sl") else {
            panic!("not read as a trade")
        };
        assert_eq!(d.stop, None);
        assert_eq!(d.stop_distance_pips, Some(90.0));
    }

    #[test]
    fn a_pip_count_that_is_not_a_stop_stays_out_of_it() {
        // Channels report results in pips. Reading such a result as a
        // stop would put the trade in the wrong place entirely.
        let Intent::Open(d) = read("buy 3003\nsl 2993\ntp 3013 +250pips") else {
            panic!("not read as a trade")
        };
        assert_eq!(d.stop, Some(2993.0));
        assert_eq!(d.stop_distance_pips, None);
    }

    #[test]
    fn a_stop_that_arrives_after_the_trade() {
        // The entry is posted, then the stop a minute later. Unread, the trade
        // runs on a stop of ours for its whole life.
        assert_eq!(
            read("My SL is at 3011 on this one"),
            Intent::Manage(vec![Action::SetStop(3011.0)])
        );
    }

    #[test]
    fn an_opening_signal_is_never_a_stop_move() {
        // The guard that matters: a new signal states its stop too, and reading
        // that as an instruction would drag the previous trade's stop onto it.
        let Intent::Open(_) = read("BUY GOLD\n3051-3046\nSL 3043\nTP1 3055") else {
            panic!("a new signal was read as a stop move")
        };
    }

    #[test]
    fn a_stop_that_is_a_candle_closure() {
        // Price may trade through the level and come straight back, and the
        // trade is still on when it does.
        assert_eq!(
            read("Note SL is candle closure above 3046.5 on the 15 min candle"),
            Intent::Manage(vec![Action::StopOnClose {
                level: 3046.5,
                minutes: 15
            }])
        );
        assert_eq!(
            read("Careful here, SL is 15 min candle closure above 3028.5"),
            Intent::Manage(vec![Action::StopOnClose {
                level: 3028.5,
                minutes: 15
            }])
        );
    }

    #[test]
    fn talk_about_candles_is_not_a_stop() {
        // Channels talk about candles constantly. None of this is an
        // instruction, and acting on it would close trades at random.
        for chatter in [
            "A 15m close over the area keeps the buy idea alive",
            "Because of that candle closure",
            "should this candle closure be near 3046-3045 expect a fall",
        ] {
            assert!(
                !matches!(read(chatter), Intent::Manage(ref a) if a.iter().any(|x| matches!(x, Action::StopOnClose { .. }))),
                "read as a closure stop: {chatter}"
            );
        }
    }
}

#[test]
fn inline_fields_never_borrow_the_preceding_entry_stop_or_target() {
    let d = open("BUY XAUUSD NOW SL 1990 TP 2020");
    assert_eq!(d.stop, Some(1990.0));
    assert_eq!(d.targets, vec![2020.0]);
    let d = open("XAUUSD BUY 2000 TP 2020 SL 1990");
    assert_eq!(d.entries, vec![2000.0]);
    assert_eq!(d.stop, Some(1990.0));
    assert_eq!(d.targets, vec![2020.0]);
}

/// A zone called "now" is in at market and layered down the rest of the zone:
/// the channel counts its best entry from the far edge, which a single market
/// order never has.
#[test]
fn a_zone_called_now_fills_at_market_and_layers_the_rest() {
    let spec = gold();
    let draft = super::parse::Draft {
        symbol: "XAUUSD".into(),
        side: Some(crate::model::Side::Buy),
        entries: vec![2773.0, 2768.0],
        entry_is_range: true,
        market: true,
        stop: Some(2764.0),
        targets: vec![2775.5, 2778.0],
        size_multiple: 1.0,
        ..Default::default()
    };
    let mut cfg = super::ChannelConfig::risk_sized(-1, "provider");
    cfg.default_symbol = "XAUUSD".into();
    // With no rule of its own, a channel's zone is one entry (owner, 23 and 29 Nov).
    assert_eq!(cfg.range_layers, 1);
    assert_eq!(
        super::plan(&draft, &cfg, &spec, 10_000.0, 2773.2, true)
            .unwrap()
            .legs
            .len(),
        1
    );
    // This channel's rules say three across the zone.
    cfg.range_layers = 3;
    let entries = |market: f64| -> Vec<f64> {
        super::plan(&draft, &cfg, &spec, 10_000.0, market, true)
            .unwrap()
            .legs
            .iter()
            .map(|l| l.entry)
            .collect()
    };
    // Market at the top of the zone: in now, then 57.5 and 55 as limits.
    assert_eq!(entries(2773.2), vec![0.0, 2770.5, 2768.0]);
    // Market already halfway down: only the part of the zone still below it.
    assert_eq!(entries(2769.0), vec![0.0, 2768.0]);
}

/// A valid signal must never be thrown away with "the message was misread" when
/// the fault is one of our own settings. A good zone signal refused as "the
/// entry is inf% from the market" reads as the channel posting nonsense when
/// in fact a local ceiling was not a usable number.
#[test]
fn an_unusable_local_setting_blames_the_setting_not_the_channel() {
    let spec = gold();
    let draft = super::parse::Draft {
        symbol: "XAUUSD".into(),
        side: Some(crate::model::Side::Buy),
        entries: vec![3068.0, 3062.0],
        entry_is_range: true,
        stop: Some(3058.0),
        targets: vec![3070.5, 3072.5],
        size_multiple: 1.0,
        ..Default::default()
    };

    let mut cfg = super::ChannelConfig::risk_sized(-1, "provider");
    cfg.default_symbol = "XAUUSD".into();

    // Sanity: with sane settings this signal is accepted.
    assert!(super::plan(&draft, &cfg, &spec, 1_000.0, 3063.0, false).is_ok());

    // An unusable entry ceiling must name itself, not accuse the message.
    let mut broken = cfg.clone();
    broken.max_entry_distance_pct = f64::NAN;
    match super::plan(&draft, &broken, &spec, 1_000.0, 3063.0, false) {
        Err(super::Refusal::ChannelMisconfigured(field)) => {
            assert_eq!(field, "max_entry_distance_pct")
        }
        other => panic!("expected a misconfiguration, got {other:?}"),
    }

    // And the same for the stop ceiling, which had the identical fault.
    let mut broken_stop = cfg.clone();
    broken_stop.max_stop_pips = f64::INFINITY;
    match super::plan(&draft, &broken_stop, &spec, 1_000.0, 3063.0, false) {
        Err(super::Refusal::ChannelMisconfigured(field)) => assert_eq!(field, "max_stop_pips"),
        other => panic!("expected a misconfiguration, got {other:?}"),
    }

    // The reason shown to the owner must point at the setting.
    let text = super::inbox::describe(&super::Refusal::ChannelMisconfigured(
        "max_entry_distance_pct",
    ));
    assert!(text.contains("max_entry_distance_pct"), "{text}");
    assert!(
        !text.contains("misread"),
        "a local fault must not blame the channel: {text}"
    );
}

/// One layer in a zone goes where the channel is set to take it: the edge
/// price reaches first, halfway, or the far edge. For a buy the first edge is
/// the top; for a sell, the bottom.
#[test]
fn a_one_layer_zone_goes_where_the_channel_says() {
    let spec = gold();
    let zone = |side, entries: Vec<f64>, stop| super::parse::Draft {
        symbol: "XAUUSD".into(),
        side: Some(side),
        entries,
        entry_is_range: true,
        stop: Some(stop),
        size_multiple: 1.0,
        ..Default::default()
    };
    let mut cfg = super::ChannelConfig::risk_sized(-1, "provider");
    cfg.default_symbol = "XAUUSD".into();
    cfg.range_layers = 1;
    let entry = |cfg: &super::ChannelConfig, d: &super::parse::Draft| {
        super::plan(d, cfg, &spec, 10_000.0, 3063.0, false)
            .unwrap()
            .legs[0]
            .entry
    };
    let buy = zone(crate::model::Side::Buy, vec![3058.0, 3048.0], 3043.0);
    let sell = zone(crate::model::Side::Sell, vec![3068.0, 3078.0], 3083.0);
    assert_eq!(
        (entry(&cfg, &buy), entry(&cfg, &sell)),
        (3053.0, 3073.0),
        "the middle, as it always was"
    );
    cfg.zone_entry = super::ZoneEntry::NearEdge;
    assert_eq!((entry(&cfg, &buy), entry(&cfg, &sell)), (3058.0, 3068.0));
    cfg.zone_entry = super::ZoneEntry::FarEdge;
    assert_eq!((entry(&cfg, &buy), entry(&cfg, &sell)), (3048.0, 3078.0));
    // With three layers the zone is spanned edge to edge whatever this says.
    cfg.range_layers = 3;
    let legs: Vec<f64> = super::plan(&buy, &cfg, &spec, 10_000.0, 3063.0, true)
        .unwrap()
        .legs
        .iter()
        .map(|l| l.entry)
        .collect();
    assert_eq!(legs, vec![3058.0, 3053.0, 3048.0]);
}
