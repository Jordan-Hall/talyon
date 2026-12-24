use super::sx;
use super::*;
use crate::markup::structure::{StructureEvent, StructureKind};
use crate::markup::{Bias, TrendLine};
fn spec() -> SymbolSpec {
    SymbolSpec::xauusd()
}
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
fn markup_with(structure: Vec<StructureEvent>, direction: &str) -> Markup {
    Markup {
        symbol: "XAUUSD".into(),
        timeframe: "M15".into(),
        atr: 2.0,
        swings: vec![],
        trend_lines: vec![],
        levels: vec![],
        gaps: vec![],
        structure,
        fib: None,
        sessions: vec![],
        periods: vec![],
        bias: Bias {
            direction: direction.into(),
            strength: 0.8,
            summary: String::new(),
        },
    }
}
fn all_week() -> Session {
    Session {
        start_minute: 0,
        end_minute: 0,
        days: [true; 7],
        uk_hours: None,
    }
}
#[test]
fn session_windows_wrap_midnight_and_respect_days() {
    assert!(all_week().allows(30 * 60));
    let london = Session {
        start_minute: 480,
        end_minute: 1020,
        days: [true; 7],
        uk_hours: None,
    };
    assert!(!london.allows(30 * 60));
    assert!(london.allows(9 * 3600));
    let overnight = Session {
        start_minute: 1320,
        end_minute: 360,
        days: [true; 7],
        uk_hours: None,
    };
    assert!(overnight.allows(23 * 3600));
    assert!(overnight.allows(2 * 3600));
    assert!(!overnight.allows(12 * 3600));
    assert!(Session::default().allows(9 * 3600));
    assert!(!Session::default().allows(2 * 86_400 + 9 * 3600));
}

// Hours painted in UK time: Monday 12 Jan 2026 (winter, UK = UTC) and Monday
// 13 Jul 2026 (summer, UK = UTC+1).
const MON_WINTER_0730_UTC: i64 = 1_768_203_000;
const MON_WINTER_0630_UTC: i64 = 1_768_199_400;
const MON_SUMMER_0630_UTC: i64 = 1_783_924_200;
const SAT_WINTER_1000_UTC: i64 = 1_768_644_000;
const SUN_SUMMER_2330_UTC: i64 = 1_783_899_000;

#[test]
fn uk_blocks_follow_british_summer_time() {
    assert_eq!(
        uk_block(MON_WINTER_0730_UTC),
        (0, 1),
        "07:30 UK, the London block"
    );
    assert_eq!(
        uk_block(MON_WINTER_0630_UTC),
        (0, 0),
        "06:30 UK, before London"
    );
    assert_eq!(
        uk_block(MON_SUMMER_0630_UTC),
        (0, 1),
        "06:30 UTC is 07:30 BST"
    );
    assert_eq!(uk_block(SAT_WINTER_1000_UTC), (5, 1));
    // 23:30 UTC on a summer Sunday is 00:30 on Monday in the UK.
    assert_eq!(uk_block(SUN_SUMMER_2330_UTC), (0, 0));
}

#[test]
fn painted_uk_hours_replace_the_broker_clock_window() {
    // Monday to Friday 07-12 and 12-17 only.
    let day = 0b0_0110u8;
    let grid = Session {
        start_minute: 0,
        end_minute: 1,
        days: [true; 7],
        uk_hours: Some([day, day, day, day, day, 0, 0]),
    };
    // The broker-clock window (00:00-00:01) is ignored once the grid is set.
    assert!(grid.allows_at(0, Some(MON_WINTER_0730_UTC)));
    assert!(!grid.allows_at(0, Some(MON_WINTER_0630_UTC)));
    assert!(
        grid.allows_at(0, Some(MON_SUMMER_0630_UTC)),
        "an hour earlier in UTC in summer"
    );
    assert!(
        !grid.allows_at(0, Some(SAT_WINTER_1000_UTC)),
        "weekend rows are off"
    );
    // Without the UTC moment it refuses rather than guess.
    assert!(!grid.allows_at(9 * 3600, None));
    // No grid: the old window on the broker clock, as before.
    assert!(all_week().allows_at(30 * 60, None));
    let london = Session {
        start_minute: 480,
        end_minute: 1020,
        days: [true; 7],
        uk_hours: None,
    };
    assert!(!london.allows_at(30 * 60, Some(MON_WINTER_0730_UTC)));
}

#[test]
fn plan_checks_the_painted_hours() {
    let day = 0b0_0010u8; // 07-12 only
    let st = Strategy {
        enabled: true,
        risk_pct: 1.0,
        tp_r: 2.0,
        stop: StopMode::Atr { multiple: 2.0 },
        session: Session {
            uk_hours: Some([day; 7]),
            ..all_week()
        },
        ..Default::default()
    };
    let sig = Signal {
        side: Side::Buy,
        reason: "t".into(),
        stop_anchor: 1995.0,
        target: None,
    };
    let last = bar(0, 2000.0, 2001.0, 1999.0, 2000.0);
    let inside = Guards {
        equity: 10_000.0,
        utc_seconds: Some(MON_WINTER_0730_UTC),
        ..Default::default()
    };
    assert!(plan(&st, &sig, &last, &spec(), 2.0, &inside).is_ok());
    let outside = Guards {
        utc_seconds: Some(MON_WINTER_0630_UTC),
        ..inside
    };
    assert_eq!(
        plan(&st, &sig, &last, &spec(), 2.0, &outside),
        Err(Blocked::OutOfSession)
    );
    assert_eq!(
        plan(
            &st,
            &sig,
            &last,
            &spec(),
            2.0,
            &Guards {
                utc_seconds: None,
                ..inside
            }
        ),
        Err(Blocked::OutOfSession)
    );
}

#[test]
fn painted_hours_round_trip_and_old_settings_still_read() {
    let old: Session = serde_json::from_str(
        r#"{"start_minute":480,"end_minute":1020,"days":[true,true,true,true,true,false,false]}"#,
    )
    .unwrap();
    assert_eq!(old.uk_hours, None);
    assert!(
        !serde_json::to_string(&old).unwrap().contains("uk_hours"),
        "an unpainted session writes what it read"
    );
    let grid = Session {
        uk_hours: Some([3, 3, 3, 3, 3, 0, 0]),
        ..old
    };
    let back: Session = serde_json::from_str(&serde_json::to_string(&grid).unwrap()).unwrap();
    assert_eq!(back, grid);
}

#[test]
fn an_empty_or_unknown_hours_grid_is_refused() {
    let st = |mask: [u8; 7]| crate::settings::Settings {
        strategies: vec![Strategy {
            id: "s".into(),
            session: Session {
                uk_hours: Some(mask),
                ..all_week()
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(st([0; 7]).validate().unwrap_err().contains("no block"));
    assert!(st([0b10_0000, 0, 0, 0, 0, 0, 0]).validate().is_err());
    assert!(st([1, 0, 0, 0, 0, 0, 0]).validate().is_ok());
}
#[test]
fn structure_break_signals_only_on_the_closed_bar_and_with_bias() {
    let bars = vec![
        bar(0, 2000.0, 2002.0, 1999.0, 2001.0),
        bar(900, 2001.0, 2005.0, 2000.5, 2004.0),
    ];
    let st = Strategy {
        enabled: true,
        ..Default::default()
    };
    let fresh = StructureEvent {
        index: 1,
        time: 900,
        price: 2000.5,
        bullish: true,
        kind: StructureKind::Bos,
    };
    assert_eq!(
        signal(&st, &bars, &markup_with(vec![fresh.clone()], "bullish"))
            .unwrap()
            .side,
        Side::Buy
    );
    let stale = StructureEvent {
        index: 0,
        time: 0,
        ..fresh.clone()
    };
    assert!(signal(&st, &bars, &markup_with(vec![stale], "bullish")).is_none());
    let against = markup_with(vec![fresh], "bearish");
    assert!(signal(&st, &bars, &against).is_none());
    assert!(
        signal(
            &Strategy {
                with_bias_only: false,
                ..st
            },
            &bars,
            &against
        )
        .is_some()
    );
}
#[test]
fn only_the_requested_break_kinds_fire() {
    let bars = vec![
        bar(0, 2000.0, 2002.0, 1999.0, 2001.0),
        bar(900, 2001.0, 2005.0, 2000.5, 2004.0),
    ];
    let st = Strategy {
        enabled: true,
        entry: Entry::StructureBreak {
            kinds: vec!["choch".into()],
        },
        ..Default::default()
    };
    for (kind, expected) in [(StructureKind::Bos, false), (StructureKind::Choch, true)] {
        let m = markup_with(
            vec![StructureEvent {
                index: 1,
                time: 900,
                price: 2000.5,
                bullish: true,
                kind,
            }],
            "bullish",
        );
        assert_eq!(signal(&st, &bars, &m).is_some(), expected);
    }
}
#[test]
fn plan_sizes_to_risk_and_sets_the_target_at_the_r_multiple() {
    let st = Strategy {
        enabled: true,
        risk_pct: 1.0,
        tp_r: 2.0,
        stop: StopMode::Atr { multiple: 2.0 },
        session: all_week(),
        ..Default::default()
    };
    let last = bar(900, 2000.0, 2005.0, 1999.0, 2004.0);
    let sig = Signal {
        side: Side::Buy,
        reason: "x".into(),
        stop_anchor: 1999.0,
        target: None,
    };
    let cmd = plan(
        &st,
        &sig,
        &last,
        &spec(),
        2.0,
        &Guards {
            equity: 10_000.0,
            ..Default::default()
        },
    )
    .unwrap();
    if let BrokerCommand::Market {
        side,
        volume,
        sl,
        tp,
        comment,
        ..
    } = cmd
    {
        assert_eq!(side, Side::Buy);
        assert!((sl - 2000.0).abs() < 1e-6);
        assert!((tp - 2012.0).abs() < 1e-6);
        assert!(volume > 0.0);
        assert_eq!(comment, st.tag());
    } else {
        panic!("expected market command");
    }
}
#[test]
fn guards_block_before_anything_is_sent() {
    let base = Strategy {
        enabled: true,
        max_positions: 1,
        cooldown_bars: 3,
        daily_loss_stop: 50.0,
        session: Session {
            start_minute: 480,
            end_minute: 1020,
            days: [true; 7],
            uk_hours: None,
        },
        ..Default::default()
    };
    let last = bar(900, 2000.0, 2005.0, 1999.0, 2004.0);
    let sig = Signal {
        side: Side::Buy,
        reason: "x".into(),
        stop_anchor: 1999.0,
        target: None,
    };
    let ok = Guards {
        server_seconds: 9 * 3600,
        equity: 10_000.0,
        ..Default::default()
    };
    assert_eq!(
        plan(
            &Strategy {
                enabled: false,
                ..base.clone()
            },
            &sig,
            &last,
            &spec(),
            2.0,
            &ok
        ),
        Err(Blocked::Disabled)
    );
    assert_eq!(
        plan(
            &base,
            &sig,
            &last,
            &spec(),
            2.0,
            &Guards {
                server_seconds: 3 * 3600,
                ..ok
            }
        ),
        Err(Blocked::OutOfSession)
    );
    assert_eq!(
        plan(
            &base,
            &sig,
            &last,
            &spec(),
            2.0,
            &Guards {
                open_positions: 1,
                ..ok
            }
        ),
        Err(Blocked::MaxPositions)
    );
    assert_eq!(
        plan(
            &base,
            &sig,
            &last,
            &spec(),
            2.0,
            &Guards {
                bars_since_entry: Some(1),
                ..ok
            }
        ),
        Err(Blocked::Cooldown)
    );
    assert_eq!(
        plan(
            &base,
            &sig,
            &last,
            &spec(),
            2.0,
            &Guards {
                realised_today: -60.0,
                ..ok
            }
        ),
        Err(Blocked::DailyLossStop)
    );
    assert_eq!(
        plan(
            &Strategy {
                stop: StopMode::Pips { pips: -5.0 },
                ..base.clone()
            },
            &sig,
            &last,
            &spec(),
            2.0,
            &ok
        ),
        Err(Blocked::NoStop)
    );
    assert_eq!(
        plan(
            &base,
            &sig,
            &last,
            &spec(),
            2.0,
            &Guards { equity: 1.0, ..ok }
        ),
        Err(Blocked::Unaffordable)
    );
}
#[test]
fn hundred_dollars_and_a_hundred_pip_stop_make_a_minimum_lot_plan() {
    let st = Strategy {
        enabled: true,
        session: all_week(),
        stop: StopMode::Pips { pips: 100.0 },
        ..Default::default()
    };
    let last = bar(900, 2000.0, 2002.0, 1998.0, 2000.0);
    let sig = Signal {
        side: Side::Buy,
        reason: "x".into(),
        stop_anchor: 1998.0,
        target: None,
    };
    let guards = Guards {
        equity: 100.0,
        ..Default::default()
    };
    let cmd = plan(&st, &sig, &last, &spec(), 2.0, &guards).unwrap();
    assert!(
        matches!(cmd, BrokerCommand::Market { volume, sl, .. } if (volume - 0.01).abs() < 1e-9 && (sl - 1990.0).abs() < 1e-9)
    );
    let reduced = Guards {
        after_target: Some(crate::settings::AfterTarget::Reduce),
        reduced_risk_pct: 0.25,
        ..guards
    };
    assert_eq!(
        plan(&st, &sig, &last, &spec(), 2.0, &reduced),
        Err(Blocked::Unaffordable)
    );
}
#[test]
fn trend_line_break_requires_a_cross_not_merely_being_below_support() {
    let mut m = markup_with(vec![], "bearish");
    m.trend_lines.push(TrendLine {
        t1: 0,
        p1: 2000.0,
        t2: 900,
        p2: 2000.0,
        i1: 0,
        i2: 1,
        touches: 3,
        violations: 0,
        broken_at: None,
        kind: "support".into(),
        score: 0.9,
        features: vec![],
    });
    let st = Strategy {
        entry: Entry::TrendLineBreak { min_score: 0.5 },
        with_bias_only: false,
        ..Default::default()
    };
    let first = bar(900, 2001.0, 2002.0, 2000.0, 2001.0);
    let broken = bar(1800, 2001.0, 2002.0, 1998.0, 1999.0);
    assert_eq!(signal(&st, &[first, broken], &m).unwrap().side, Side::Sell);
    let stayed = bar(2700, 1999.0, 1999.5, 1997.0, 1998.0);
    assert!(signal(&st, &[broken, stayed], &m).is_none());
    assert!(signal(&st, &[broken], &m).is_none());
}
#[test]
fn stats_come_from_the_broker_not_a_tally() {
    let st = Strategy {
        id: "b".into(),
        ..Default::default()
    };
    let midnight = 1_800_000_000;
    fn deal(position: i64, entry: DealEntry, profit: f64, time: i64, comment: &str) -> Deal {
        // Each broker execution has a unique deal ID; the two partial exits
        // for position 2 must sum to its actual entry volume.
        Deal {
            ticket: time + position * 10,
            order: position,
            position_id: position,
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            entry,
            volume: if position == 2 && entry == DealEntry::In {
                0.2
            } else {
                0.1
            },
            price: 2000.0,
            profit,
            swap: 0.0,
            commission: 0.0,
            time,
            comment: comment.into(),
        }
    }
    let deals = vec![
        deal(1, DealEntry::In, 0.0, midnight - 7200, "st:b"),
        deal(1, DealEntry::Out, 12.0, midnight - 3600, "st:b"),
        deal(2, DealEntry::In, 0.0, midnight + 60, "st:b"),
        deal(2, DealEntry::Out, -4.0, midnight + 120, "st:b"),
        deal(2, DealEntry::Out, -1.0, midnight + 180, "st:b"),
        deal(3, DealEntry::Out, 99.0, midnight + 200, "st:other"),
    ];
    let positions = vec![
        Position {
            ticket: 9,
            comment: "st:b".into(),
            profit: 3.0,
            ..Default::default()
        },
        Position {
            ticket: 8,
            comment: "manual".into(),
            profit: 50.0,
            ..Default::default()
        },
    ];
    let s = stats(&st, &deals, &positions, midnight);
    assert_eq!((s.closed, s.wins, s.losses), (2, 1, 1));
    assert!((s.realised - 7.0).abs() < 1e-9);
    assert!((s.realised_today + 5.0).abs() < 1e-9);
    assert_eq!(s.open, 1);
    assert!((s.floating - 3.0).abs() < 1e-9);
}
#[test]
fn backtest_resolves_trades_and_prefers_the_stop_when_a_bar_covers_both() {
    let bars = vec![
        bar(0, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(900, 2000.0, 2005.0, 1998.0, 2004.0),
        bar(1800, 2004.0, 2100.0, 2003.0, 2090.0),
        bar(2700, 2090.0, 2091.0, 2089.0, 2090.0),
        bar(3600, 2090.0, 2200.0, 1900.0, 2000.0),
    ];
    let st = Strategy {
        enabled: true,
        with_bias_only: false,
        cooldown_bars: 0,
        tp_r: 1.0,
        stop: StopMode::Pips { pips: 100.0 },
        session: all_week(),
        ..Default::default()
    };
    let markup_at = |w: &[Bar]| {
        let i = w.len() - 1;
        markup_with(
            vec![StructureEvent {
                index: i,
                time: w[i].time,
                price: w[i].low,
                bullish: true,
                kind: StructureKind::Bos,
            }],
            "bullish",
        )
    };
    let r = backtest(&st, "XAUUSD", "M15", &bars, &spec(), markup_at, 0, 1);
    assert!(r.trades >= 1);
    assert_eq!(r.wins + r.losses + r.breakeven, r.trades);
    assert!(r.after_costs);
    // a +1R gross target is 0.9625R after the 0.30 spread and 0.075 entry slippage on a 10-dollar risk
    assert!(
        r.sample
            .iter()
            .any(|t| (t.r - 0.9625).abs() < 1e-6 && t.outcome == "target")
    );
    assert!(
        r.sample
            .iter()
            .filter(|t| t.outcome == "target")
            .all(|t| t.r < 1.0)
    );
    assert!(
        r.sample
            .iter()
            .filter(|t| t.outcome == "stop")
            .all(|t| t.r < 0.0)
    );
    assert!(r.max_drawdown_r >= 0.0);
    // profit factor and the halves cover every closed trade
    let closed: Vec<_> = r.sample.iter().filter(|t| t.outcome != "open").collect();
    let win: f64 = closed.iter().filter(|t| t.r >= 0.0).map(|t| t.r).sum();
    let loss: f64 = closed.iter().filter(|t| t.r < 0.0).map(|t| -t.r).sum();
    assert!((r.gross_win_r - win).abs() < 1e-9 && (r.gross_loss_r - loss).abs() < 1e-9);
    assert!((r.gross_win_r - r.gross_loss_r - r.total_r).abs() < 1e-9);
    assert_eq!(r.first_half_trades + r.second_half_trades, r.trades);
    assert!((r.first_half_r + r.second_half_r - r.total_r).abs() < 1e-9);
    // the session split covers every closed trade
    assert_eq!(
        r.by_session.blocks.iter().map(|b| b.trades).sum::<usize>(),
        r.trades
    );
    assert!((r.by_session.days.iter().map(|b| b.total_r).sum::<f64>() - r.total_r).abs() < 1e-9);
    // older JSON without them still reads
    let old: Backtest = serde_json::from_str(r#"{"id":"x","symbol":"XAUUSD","timeframe":"M15","bars":1,"from":0,"to":0,"trades":0,"wins":0,"losses":0,"total_r":0,"max_drawdown_r":0,"signals":0,"blocked":{},"sample":[]}"#).unwrap();
    assert_eq!(old.gross_win_r, 0.0);
}
#[test]
fn backtest_of_a_short_series_produces_nothing_rather_than_panicking() {
    let st = Strategy {
        enabled: true,
        ..Default::default()
    };
    let bars = vec![bar(0, 1.0, 1.0, 1.0, 1.0)];
    let r = backtest(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        |_| markup_with(vec![], "ranging"),
        0,
        1,
    );
    assert_eq!(r.trades, 0);
    assert!(r.sample.is_empty());
}
#[test]
fn positions_are_attributed_by_tag() {
    let st = Strategy {
        id: "breakout".into(),
        ..Default::default()
    };
    let all = vec![
        Position {
            ticket: 1,
            comment: "st:breakout".into(),
            ..Default::default()
        },
        Position {
            ticket: 2,
            comment: "st:other".into(),
            ..Default::default()
        },
        Position {
            ticket: 3,
            comment: "mobile".into(),
            ..Default::default()
        },
    ];
    let owned = own_positions(&st, &all);
    assert_eq!(owned.len(), 1);
    assert_eq!(owned[0].ticket, 1);
}

/// 3.11: the daily-loss guard counts a strategy's closes even though the
/// broker's closing deals carry "[sl ...]" or nothing, and even when the entry
/// was before the window, by position.
#[test]
fn realised_today_counts_closing_deals_by_position_not_by_their_comment() {
    let st = Strategy {
        id: "b".into(),
        ..Default::default()
    };
    fn deal(ticket: i64, position: i64, entry: DealEntry, net: f64, comment: &str) -> Deal {
        Deal {
            ticket,
            order: ticket,
            position_id: position,
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            entry,
            volume: 0.1,
            price: 2000.0,
            profit: net,
            swap: 0.0,
            commission: 0.0,
            time: 1_800_000_000 + ticket,
            comment: comment.into(),
        }
    }
    let deals = vec![
        deal(1, 5, DealEntry::In, -0.5, "st:b#abcdefgh"),
        deal(2, 5, DealEntry::Out, -20.0, "[sl 1990.00]"),
        deal(3, 6, DealEntry::Out, -50.0, "[sl 1980.00]"), // someone else's position
        deal(4, 7, DealEntry::Out, -10.0, ""),             // opened yesterday; the ledger owns it
        deal(5, 8, DealEntry::In, 0.0, "st:bb#abcdefgh"), // another strategy whose id starts the same
        deal(6, 8, DealEntry::Out, -99.0, ""),
    ];
    let owned: std::collections::HashSet<i64> = [7].into_iter().collect();
    assert!((realised(&st, &deals, &owned) - (-30.5)).abs() < 1e-9);
    assert!(
        (realised(&st, &deals, &Default::default()) - (-20.5)).abs() < 1e-9,
        "without the ledger only the tagged entry's position counts"
    );
}

fn prev_day(high: f64, low: f64) -> crate::markup::PeriodLevel {
    crate::markup::PeriodLevel {
        period: crate::markup::Period::Day,
        current: false,
        start: 0,
        end: 0,
        high,
        low,
        mid: (high + low) / 2.0,
        high_taken: false,
        low_taken: false,
    }
}

#[test]
fn without_exits_plan_is_unchanged_and_house_rules_keep_their_place() {
    let st = Strategy {
        enabled: true,
        risk_pct: 1.0,
        tp_r: 2.0,
        stop: StopMode::Atr { multiple: 2.0 },
        session: all_week(),
        ..Default::default()
    };
    assert!(
        st.exits.is_none() && !st.owns_management(),
        "a plain strategy stays under the house rules"
    );
    let last = bar(900, 2000.0, 2005.0, 1999.0, 2004.0);
    let sig = Signal {
        side: Side::Buy,
        reason: "x".into(),
        stop_anchor: 1999.0,
        target: None,
    };
    let g = Guards {
        equity: 10_000.0,
        ..Default::default()
    };
    let levels = vec![prev_day(2008.0, 1990.0)];
    // levels given but no plan: the same command as before
    assert_eq!(
        plan_at(&st, &sig, &last, &spec(), 2.0, &g, &levels),
        plan(&st, &sig, &last, &spec(), 2.0, &g)
    );
    // a plan owns its management, so the house breakeven/trailing/layering skip it
    let with = Strategy {
        exits: Some(crate::rules::exits::StrategyExits {
            breakeven_r: 0.8,
            ..Default::default()
        }),
        ..st.clone()
    };
    assert!(with.owns_management());
    assert!(with.validate_plan().is_ok());
    let bad = Strategy {
        exits: Some(crate::rules::exits::StrategyExits {
            breakeven_r: f64::INFINITY,
            ..Default::default()
        }),
        ..st
    };
    assert!(bad.validate_plan().is_err());
}

#[test]
fn target_at_level_caps_the_target_in_plan() {
    // long 2004, stop 2000 (2 ATR of 2), target 2012 (2R). PDH 2008 is 1R away.
    let exits = crate::rules::exits::StrategyExits {
        target_at_level: true,
        ..Default::default()
    };
    let st = Strategy {
        enabled: true,
        risk_pct: 1.0,
        tp_r: 2.0,
        stop: StopMode::Atr { multiple: 2.0 },
        session: all_week(),
        exits: Some(exits),
        ..Default::default()
    };
    let last = bar(900, 2000.0, 2005.0, 1999.0, 2004.0);
    let sig = Signal {
        side: Side::Buy,
        reason: "x".into(),
        stop_anchor: 1999.0,
        target: None,
    };
    let g = Guards {
        equity: 10_000.0,
        ..Default::default()
    };
    let tp = |levels: &[crate::markup::PeriodLevel]| match plan_at(
        &st,
        &sig,
        &last,
        &spec(),
        2.0,
        &g,
        levels,
    )
    .unwrap()
    {
        BrokerCommand::Market { tp, .. } => tp,
        _ => unreachable!(),
    };
    assert!(
        (tp(&[prev_day(2008.0, 1980.0)]) - 2007.8).abs() < 1e-6,
        "0.1 ATR short of PDH"
    );
    // PDH 2005 is 0.25R away (below level_min_r 0.5) and nothing else lies before the target
    assert!((tp(&[prev_day(2005.0, 1960.0)]) - 2012.0).abs() < 1e-6);
    // no levels at all: the R target
    assert!((tp(&[]) - 2012.0).abs() < 1e-6);
}

#[test]
fn backtest_moves_the_stop_to_breakeven_at_the_r_trigger() {
    // Entry 2000 on bar 1 with a 10-dollar stop (100 pips); bar 2 reaches
    // +0.9R; bar 3 comes back through the entry. With breakeven at 0.8R the
    // trade is scratched at +0.05R gross (+0.005R after costs: a breakeven),
    // without it the stop takes -1R gross (-1.045R: spread 0.03R, entry and
    // stop slippage 0.0075R each).
    let bars = vec![
        bar(0, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(900, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(1800, 2000.0, 2009.0, 1999.5, 2005.0),
        bar(2700, 2005.0, 2006.0, 1985.0, 1986.0),
    ];
    let base = Strategy {
        enabled: true,
        with_bias_only: false,
        cooldown_bars: 0,
        tp_r: 3.0,
        stop: StopMode::Pips { pips: 100.0 },
        session: all_week(),
        max_positions: 1,
        ..Default::default()
    };
    let markup_at = |w: &[Bar]| {
        let i = w.len() - 1;
        if i == 1 {
            markup_with(
                vec![StructureEvent {
                    index: i,
                    time: w[i].time,
                    price: w[i].low,
                    bullish: true,
                    kind: StructureKind::Bos,
                }],
                "bullish",
            )
        } else {
            markup_with(vec![], "bullish")
        }
    };
    let plain = backtest(&base, "XAUUSD", "M15", &bars, &spec(), markup_at, 0, 1);
    assert_eq!(plain.trades, 1);
    assert!((plain.total_r + 1.045).abs() < 1e-6, "{plain:?}");
    let be = Strategy {
        exits: Some(crate::rules::exits::StrategyExits {
            breakeven_r: 0.8,
            ..Default::default()
        }),
        ..base.clone()
    };
    let managed = backtest(&be, "XAUUSD", "M15", &bars, &spec(), markup_at, 0, 1);
    assert_eq!(managed.trades, 1);
    assert!((managed.total_r - 0.005).abs() < 1e-6, "{managed:?}");
    assert_eq!(managed.sample[0].outcome, "managed_stop");
    assert_eq!((managed.wins, managed.losses, managed.breakeven), (0, 0, 1));
    // breakeven at 1R is never reached (best +0.9R): full loss
    let late = Strategy {
        exits: Some(crate::rules::exits::StrategyExits {
            breakeven_r: 1.0,
            ..Default::default()
        }),
        ..base
    };
    assert!(
        (backtest(&late, "XAUUSD", "M15", &bars, &spec(), markup_at, 0, 1).total_r + 1.045).abs()
            < 1e-6
    );
}

#[test]
fn backtest_fills_a_gap_through_the_stop_at_the_open() {
    // Entry 2000, stop 1990 (10 dollars). Bar 3 opens at 1980, below the stop.
    let bars = vec![
        bar(0, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(900, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(1800, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(2700, 1980.0, 1985.0, 1975.0, 1978.0),
    ];
    let st = Strategy {
        enabled: true,
        with_bias_only: false,
        cooldown_bars: 0,
        tp_r: 3.0,
        stop: StopMode::Pips { pips: 100.0 },
        session: all_week(),
        max_positions: 1,
        ..Default::default()
    };
    let markup_at = |w: &[Bar]| {
        let i = w.len() - 1;
        if i == 1 {
            markup_with(
                vec![StructureEvent {
                    index: i,
                    time: w[i].time,
                    price: w[i].low,
                    bullish: true,
                    kind: StructureKind::Bos,
                }],
                "bullish",
            )
        } else {
            markup_with(vec![], "bullish")
        }
    };
    let r = backtest(&st, "XAUUSD", "M15", &bars, &spec(), markup_at, 0, 1);
    assert_eq!(r.trades, 1);
    let t = &r.sample[0];
    // the open less 0.075 stop slippage, not the stop at 1990
    assert!((t.exit - 1979.925).abs() < 1e-6, "{t:?}");
    assert!((t.r + 2.045).abs() < 1e-6, "{t:?}");
    assert_eq!(r.losses, 1);
}

/// A gold buy at 2000 with a 10-dollar stop, filled Tuesday 13 January 2026
/// at 21:00 UTC and closed at its 3R target on Thursday at 09:00: held over
/// Tuesday's rollover and Wednesday's, which counts three nights.
fn held_over_wednesday() -> (Strategy, Vec<Bar>, impl Fn(&[Bar]) -> Markup) {
    let tue = (20_454 + 12) * 86_400;
    let bars = vec![
        bar(tue + 19 * 3600, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(tue + 20 * 3600, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(tue + 21 * 3600, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(tue + 86_400 + 12 * 3600, 2000.0, 2002.0, 1998.0, 2000.0),
        bar(tue + 2 * 86_400 + 9 * 3600, 2000.0, 2031.0, 1999.0, 2030.0),
    ];
    let st = Strategy {
        enabled: true,
        with_bias_only: false,
        cooldown_bars: 0,
        tp_r: 3.0,
        stop: StopMode::Pips { pips: 100.0 },
        session: all_week(),
        max_positions: 1,
        ..Default::default()
    };
    let markup_at = |w: &[Bar]| {
        let i = w.len() - 1;
        if i == 1 {
            markup_with(
                vec![StructureEvent {
                    index: i,
                    time: w[i].time,
                    price: w[i].low,
                    bullish: true,
                    kind: StructureKind::Bos,
                }],
                "bullish",
            )
        } else {
            markup_with(vec![], "bullish")
        }
    };
    (st, bars, markup_at)
}

#[test]
fn backtest_charges_swap_for_each_night_held_and_three_on_wednesday() {
    let (st, bars, markup_at) = held_over_wednesday();
    let plain = backtest(&st, "XAUUSD", "M15", &bars, &spec(), &markup_at, 0, 1);
    assert_eq!(plain.trades, 1);
    // 3R gross is 2.9625R after the spread and slippage, and no swap
    assert!((plain.total_r - 2.9625).abs() < 1e-6, "{:?}", plain.sample);
    assert!(plain.costs.is_none() && plain.swap_r == 0.0);
    let costs = crate::rules::backtest_costs::default_costs(&spec());
    let opts = BacktestOptions {
        costs: Some(costs.clone()),
        ..Default::default()
    };
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &opts,
    );
    let t = &r.sample[0];
    assert_eq!((t.entry_time, t.exit_time), (bars[2].time, bars[4].time));
    assert!(t.lots > 0.0);
    // Tuesday 1 night + Wednesday 3 = 4 nights at -45 a lot, on 1,000 a lot at risk: -0.18R
    assert!((r.swap_r + 0.18).abs() < 1e-9, "{}", r.swap_r);
    assert!((t.r - (2.9625 - 0.18)).abs() < 1e-9, "{t:?}");
    assert!((r.total_r - t.r).abs() < 1e-12);
    // commission of 3.50 a lot a side is 7 a round trip: 0.007R
    let opts = BacktestOptions {
        costs: Some(crate::rules::backtest_costs::Costs {
            commission_per_lot_side: 3.5,
            ..costs
        }),
        ..Default::default()
    };
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &opts,
    );
    assert!((r.commission_r - 0.007).abs() < 1e-9);
    assert!((r.total_r - (2.9625 - 0.18 - 0.007)).abs() < 1e-9);
}

#[test]
fn assumed_spread_follows_the_market() {
    assert!((assumed_spread(&spec(), 2000.0) - 0.30).abs() < 1e-9);
    let btc = SymbolSpec {
        symbol: "BTCUSD".into(),
        ..SymbolSpec::xauusd()
    };
    assert!((assumed_spread(&btc, 80_000.0) - 40.0).abs() < 1e-9);
}

#[test]
fn a_strategy_saved_before_exits_reads_and_writes_the_same() {
    // A strategy as an older app saved it (every field it knew).
    let old = r#"{"id":"demo-bos","name":"BOS breakout","enabled":false,"symbols":["XAUUSD","BTCUSD"],"timeframe":"M15","entry":{"kind":"structure_break","kinds":["bos","choch"]},"with_bias_only":true,"risk_pct":0.5,"stop":{"mode":"last_swing","pad_atr":0.25},"tp_r":2.0,"session":{"start_minute":0,"end_minute":0,"days":[true,true,true,true,true,true,true]},"max_positions":5,"cooldown_bars":2,"daily_loss_stop":0.0,"evidence":null,"exit_h1_against":null,"alert":false}"#;
    let st: Strategy = serde_json::from_str(old).unwrap();
    assert!(st.exits.is_none());
    assert_eq!(
        serde_json::to_value(&st).unwrap(),
        serde_json::from_str::<serde_json::Value>(old).unwrap(),
        "nothing new is written for it"
    );
}

fn breaks(i: usize, w: &[Bar], events: &[(usize, StructureKind, bool)]) -> Markup {
    let ev = events
        .iter()
        .filter(|(at, _, _)| *at == i)
        .map(|(at, kind, bullish)| StructureEvent {
            index: *at,
            time: w[*at].time,
            price: w[*at].low,
            bullish: *bullish,
            kind: *kind,
        })
        .collect();
    markup_with(ev, "ranging")
}

fn decide_on(
    st: &Strategy,
    bars: &[Bar],
    events: &[(usize, StructureKind, bool)],
) -> Option<Signal> {
    let markup_at = |w: &[Bar]| breaks(w.len() - 1, w, events);
    let m = markup_at(bars);
    decide(
        st,
        &Inputs {
            bars,
            markup: &m,
            spec: &spec(),
            server_offset: 0,
            markup_at: &markup_at,
        },
    )
}

fn two_triggers(combine: Combine, within_bars: u32) -> Strategy {
    Strategy {
        enabled: true,
        with_bias_only: false,
        session: all_week(),
        entry: Entry::StructureBreak {
            kinds: vec!["bos".into()],
        },
        also: vec![Entry::StructureBreak {
            kinds: vec!["choch".into()],
        }],
        combine,
        within_bars,
        ..Default::default()
    }
}

#[test]
fn combine_any_takes_whichever_trigger_fires_on_this_bar() {
    let bars: Vec<Bar> = (0..10)
        .map(|i| bar(i * 900, 2000.0, 2001.0, 1999.0, 2000.5))
        .collect();
    let events = [
        (7, StructureKind::Bos, true),
        (9, StructureKind::Choch, true),
    ];
    let st = two_triggers(Combine::Any, 0);
    let s = decide_on(&st, &bars, &events).unwrap();
    assert_eq!((s.side, s.reason.as_str()), (Side::Buy, "CHOCH up"));
    assert!(
        decide_on(&st, &bars[..9], &events).is_none(),
        "nothing on bar 8"
    );
    assert_eq!(
        decide_on(&st, &bars[..8], &events).unwrap().reason,
        "BOS up"
    );
}

#[test]
fn combine_all_needs_every_trigger_within_the_window_one_of_them_now() {
    let bars: Vec<Bar> = (0..10)
        .map(|i| bar(i * 900, 2000.0, 2001.0, 1999.0, 2000.5))
        .collect();
    let events = [
        (7, StructureKind::Bos, true),
        (9, StructureKind::Choch, true),
    ];
    // BOS two bars back, CHoCH now
    assert!(
        decide_on(&two_triggers(Combine::All, 1), &bars, &events).is_none(),
        "this bar only"
    );
    assert!(
        decide_on(&two_triggers(Combine::All, 2), &bars, &events).is_none(),
        "BOS is 3 bars into the window"
    );
    let s = decide_on(&two_triggers(Combine::All, 3), &bars, &events).unwrap();
    assert_eq!(
        (s.side, s.reason.as_str()),
        (Side::Buy, "BOS up + CHOCH up")
    );
    assert_eq!(
        s.stop_anchor, bars[7].low,
        "the main entry's signal sets the stop"
    );
    // the bar after: nothing fires now, so no second entry from the same pair
    let mut more = bars.clone();
    more.push(bar(10 * 900, 2000.0, 2001.0, 1999.0, 2000.5));
    assert!(decide_on(&two_triggers(Combine::All, 5), &more, &events).is_none());
    // triggers the opposite way do not combine
    let mixed = [
        (7, StructureKind::Bos, true),
        (9, StructureKind::Choch, false),
    ];
    assert!(decide_on(&two_triggers(Combine::All, 3), &bars, &mixed).is_none());
}

#[test]
fn confirmations_must_all_pass_on_the_signal_bar() {
    use crate::rules::confirm::{CandlePattern, Confirmation};
    // bar 9 engulfs bar 8 upwards
    let mut bars: Vec<Bar> = (0..10)
        .map(|i| bar(i * 900, 2000.0, 2001.0, 1999.0, 2000.5))
        .collect();
    bars[8] = bar(8 * 900, 2001.0, 2001.5, 1999.5, 2000.0);
    bars[9] = bar(9 * 900, 1999.8, 2002.0, 1999.5, 2001.5);
    let events = [(9, StructureKind::Bos, true)];
    let base = Strategy {
        enabled: true,
        with_bias_only: false,
        session: all_week(),
        entry: Entry::StructureBreak {
            kinds: vec!["bos".into()],
        },
        ..Default::default()
    };
    assert!(decide_on(&base, &bars, &events).is_some());
    let engulf = Strategy {
        confirmations: vec![Confirmation::Candle {
            pattern: CandlePattern::Engulfing,
        }],
        ..base.clone()
    };
    assert!(decide_on(&engulf, &bars, &events).is_some());
    let pin = Strategy {
        confirmations: vec![
            Confirmation::Candle {
                pattern: CandlePattern::Engulfing,
            },
            Confirmation::Candle {
                pattern: CandlePattern::PinBar,
            },
        ],
        ..base
    };
    assert!(
        decide_on(&pin, &bars, &events).is_none(),
        "one failing check refuses the trade"
    );
}

#[test]
fn combining_and_confirmations_are_validated() {
    use crate::rules::confirm::Confirmation;
    let ok = two_triggers(Combine::All, 3);
    assert!(ok.validate_plan().is_ok());
    assert!(
        Strategy {
            within_bars: 51,
            ..ok.clone()
        }
        .validate_plan()
        .is_err()
    );
    assert!(
        Strategy {
            also: vec![Entry::default(); 5],
            ..ok.clone()
        }
        .validate_plan()
        .is_err()
    );
    assert!(
        Strategy {
            also: vec![Entry::Deterministic {
                model: Default::default(),
                small_account: Default::default()
            }],
            ..ok.clone()
        }
        .validate_plan()
        .is_err()
    );
    assert!(
        Strategy {
            confirmations: vec![Confirmation::HtfBias {
                timeframe: "M5".into()
            }],
            ..ok.clone()
        }
        .validate_plan()
        .is_err(),
        "a lower timeframe than the strategy's M15"
    );
    assert!(
        Strategy {
            confirmations: vec![Confirmation::HtfBias {
                timeframe: "H4".into()
            }],
            ..ok.clone()
        }
        .validate_plan()
        .is_ok()
    );
    // a higher-timeframe check asks for more history
    let h4 = Strategy {
        confirmations: vec![Confirmation::EmaTrend {
            fast: 20,
            slow: 50,
            timeframe: "H4".into(),
        }],
        ..ok
    };
    assert!(h4.bars_needed() >= 152 * 16);
}

/// The JSON the app builders build screens from: every new part at once.
#[test]
fn a_strategy_with_every_new_part_round_trips() {
    let json = r#"{
      "id": "gold-m15-combo", "name": "Gold M15 combo", "enabled": true, "symbols": ["XAUUSD"], "timeframe": "M15",
      "entry": {"kind": "structure_break", "kinds": ["bos"]},
      "also": [{"kind": "level_bounce", "min_touches": 2}],
      "combine": "all", "within_bars": 3,
      "confirmations": [
        {"kind": "ema_trend", "fast": 20, "slow": 50, "timeframe": "H1"},
        {"kind": "rsi", "period": 14, "min": 50, "max": 70, "mirror": true},
        {"kind": "atr_band", "period": 14, "min_pips": 15, "max_pips": 80},
        {"kind": "htf_bias", "timeframe": "H4"},
        {"kind": "near_level", "levels": "period_levels", "max_atr": 0.5},
        {"kind": "away_from_level", "max_atr": 1.0},
        {"kind": "candle", "pattern": "engulfing"}
      ],
      "exits": {"breakeven_r": 0.8, "lock_r": 0.05, "trail_after_r": 1.0, "trail_atr": 1.0,
                "target_at_level": true, "level_min_r": 0.5, "level_buffer_atr": 0.1},
      "with_bias_only": false, "risk_pct": 0.5, "stop": {"mode": "atr", "multiple": 1.0}, "tp_r": 1.9,
      "session": {"start_minute": 0, "end_minute": 0, "days": [true, true, true, true, true, false, false]},
      "max_positions": 1, "cooldown_bars": 3, "daily_loss_stop": 0.0
    }"#;
    let st: Strategy = serde_json::from_str(json).unwrap();
    assert!(st.validate_plan().is_ok());
    assert_eq!(
        (
            st.combine,
            st.within_bars,
            st.also.len(),
            st.confirmations.len()
        ),
        (Combine::All, 3, 1, 7)
    );
    assert!(st.owns_management());
    let back: Strategy = serde_json::from_value(serde_json::to_value(&st).unwrap()).unwrap();
    assert_eq!(back, st);
}

// ---- Stops and targets at structure (structure_exits.rs) ----

fn swing_at(index: usize, time: i64, price: f64, high: bool) -> crate::markup::Swing {
    crate::markup::Swing {
        index,
        time,
        price,
        high,
        label: String::new(),
    }
}
/// M15 bars; the signal bar opens at 100 * 900.
fn structured() -> Markup {
    Markup {
        atr: 2.0,
        swings: vec![
            swing_at(90, 90 * 900, 1996.0, false),
            swing_at(94, 94 * 900, 2010.0, true),
        ],
        periods: vec![prev_day(2016.0, 1980.0)],
        ..markup_with(vec![], "bullish")
    }
}
fn structural_stop() -> StopMode {
    StopMode::Swing {
        pad_atr: 0.1,
        pad_pips: 0.0,
        lookback: 48,
        min_stop_atr: 0.25,
        max_stop_atr: 6.0,
    }
}

#[test]
fn a_swing_stop_is_placed_beyond_the_swing_and_the_r_target_measured_from_it() {
    let st = Strategy {
        enabled: true,
        risk_pct: 1.0,
        tp_r: 2.0,
        stop: structural_stop(),
        session: all_week(),
        ..Default::default()
    };
    let last = bar(100 * 900, 2000.0, 2005.0, 1999.0, 2004.0);
    let sig = Signal {
        side: Side::Buy,
        reason: "x".into(),
        stop_anchor: 1999.0,
        target: None,
    };
    let g = Guards {
        equity: 10_000.0,
        ..Default::default()
    };
    let BrokerCommand::Market { sl, tp, .. } =
        plan_markup(&st, &sig, &last, &spec(), 2.0, &g, &structured()).unwrap()
    else {
        panic!()
    };
    // swing low 1996 less 0.1 ATR; risk 8.2, 2R target 2020.4
    assert!((sl - 1995.8).abs() < 1e-6, "{sl}");
    assert!((tp - 2020.4).abs() < 1e-6, "{tp}");
    // without the markup there is nothing to put it at: refused, never an ATR stop
    assert_eq!(
        plan(&st, &sig, &last, &spec(), 2.0, &g),
        Err(Blocked::NoStructure)
    );
    // a 5 ATR floor puts this 4.1 ATR stop outside the band: refused, not widened
    let tight = Strategy {
        stop: StopMode::Swing {
            pad_atr: 0.1,
            pad_pips: 0.0,
            lookback: 48,
            min_stop_atr: 5.0,
            max_stop_atr: 6.0,
        },
        ..st.clone()
    };
    assert_eq!(
        plan_markup(&tight, &sig, &last, &spec(), 2.0, &g, &structured()),
        Err(Blocked::StopOutsideBand)
    );
    // r_multiple names the R target and overrides tp_r
    let r3 = Strategy {
        target: Some(sx::TargetMode::RMultiple { r: 3.0 }),
        ..st
    };
    let BrokerCommand::Market { tp, .. } =
        plan_markup(&r3, &sig, &last, &spec(), 2.0, &g, &structured()).unwrap()
    else {
        panic!()
    };
    assert!((tp - 2028.6).abs() < 1e-6, "{tp}");
}

#[test]
fn a_next_level_target_stops_short_of_the_level_or_skips_the_trade() {
    let next = |min_r: f64, fallback_r: f64| sx::TargetMode::NextLevel {
        kinds: vec![LevelKind::Swing, LevelKind::Period],
        min_r,
        buffer_atr: 0.1,
        buffer_pips: 0.0,
        fallback_r,
    };
    let st = Strategy {
        enabled: true,
        risk_pct: 1.0,
        stop: structural_stop(),
        target: Some(next(0.5, 0.0)),
        session: all_week(),
        ..Default::default()
    };
    let last = bar(100 * 900, 2000.0, 2005.0, 1999.0, 2004.0);
    let sig = Signal {
        side: Side::Buy,
        reason: "x".into(),
        stop_anchor: 1999.0,
        target: None,
    };
    let g = Guards {
        equity: 10_000.0,
        ..Default::default()
    };
    let tp = |st: &Strategy| {
        plan_markup(st, &sig, &last, &spec(), 2.0, &g, &structured()).map(|c| match c {
            BrokerCommand::Market { tp, .. } => tp,
            _ => unreachable!(),
        })
    };
    // risk 8.2: the swing high 2010 less 0.2 (0.71R) passes a 0.5R minimum
    assert!((tp(&st).unwrap() - 2009.8).abs() < 1e-6);
    // a 1R minimum skips it for the previous day high 2016 (1.44R)
    assert!(
        (tp(&Strategy {
            target: Some(next(1.0, 0.0)),
            ..st.clone()
        })
        .unwrap()
            - 2015.8)
            .abs()
            < 1e-6
    );
    // nothing 2R away: skipped by default, or 2.5R when the owner set a fallback
    assert_eq!(
        tp(&Strategy {
            target: Some(next(2.0, 0.0)),
            ..st.clone()
        }),
        Err(Blocked::NoTarget)
    );
    assert!(
        (tp(&Strategy {
            target: Some(next(2.0, 2.5)),
            ..st.clone()
        })
        .unwrap()
            - 2024.5)
            .abs()
            < 1e-6
    );
    // a next-level target alone works with an ordinary stop too
    let atr_stop = Strategy {
        stop: StopMode::Atr { multiple: 2.0 },
        target: Some(next(1.0, 0.0)),
        ..st.clone()
    };
    assert!(
        (tp(&atr_stop).unwrap() - 2009.8).abs() < 1e-6,
        "risk 4: 2010 less 0.2 is 1.45R"
    );
    assert_eq!(
        plan(&atr_stop, &sig, &last, &spec(), 2.0, &g),
        Err(Blocked::NoTarget),
        "no markup, no level"
    );
}

#[test]
fn the_h1_breakout_takes_a_structural_stop_instead_of_its_atr_distance() {
    let mut st =
        crate::rules::h1_breakout::preset(crate::rules::h1_breakout::GOLD_ID, "XAUUSD").unwrap();
    st.enabled = true;
    let atr_cmd = |st: &Strategy| {
        let last = Bar {
            time: 100 * 3600,
            ..bar(0, 2000.0, 2005.0, 1999.0, 2004.0)
        };
        let sig = Signal {
            side: Side::Buy,
            reason: "x".into(),
            stop_anchor: 2001.0,
            target: None,
        };
        let g = Guards {
            equity: 10_000.0,
            quote: Some((2004.0, 2004.2)),
            ..Default::default()
        };
        let m = Markup {
            swings: vec![swing_at(95, 95 * 3600, 1995.0, false)],
            ..structured()
        };
        plan_markup(st, &sig, &last, &spec(), 2.0, &g, &m).map(|c| match c {
            BrokerCommand::Market { sl, tp, .. } => (sl, tp),
            _ => unreachable!(),
        })
    };
    // today: 3 below the ask (the breakout's ATR distance), 3R target
    let (sl, tp) = atr_cmd(&st).unwrap();
    assert!(
        (sl - 2001.2).abs() < 1e-6 && (tp - 2013.2).abs() < 1e-6,
        "{sl} {tp}"
    );
    // at structure: beyond the swing low 1995, the R target measured from it
    st.stop = structural_stop();
    let (sl, tp) = atr_cmd(&st).unwrap();
    assert!((sl - 1994.8).abs() < 1e-6, "{sl}");
    assert!(
        (tp - (2004.2 + 3.0 * (2004.2 - 1994.8))).abs() < 0.011,
        "{tp}"
    );
}

#[test]
fn a_structural_exit_is_trusted_no_house_management_or_hourly_exit() {
    let plain = Strategy {
        stop: StopMode::Atr { multiple: 1.0 },
        ..Default::default()
    };
    assert!(!plain.owns_management());
    assert!(
        Strategy {
            stop: structural_stop(),
            ..plain.clone()
        }
        .owns_management()
    );
    let next = sx::TargetMode::NextLevel {
        kinds: sx::default_target_kinds(),
        min_r: 1.0,
        buffer_atr: 0.1,
        buffer_pips: 0.0,
        fallback_r: 0.0,
    };
    assert!(
        Strategy {
            target: Some(next.clone()),
            ..plain.clone()
        }
        .owns_management()
    );
    // an explicit R target is today's behaviour: the house rules keep their place
    assert!(
        !Strategy {
            target: Some(sx::TargetMode::RMultiple { r: 2.0 }),
            ..plain
        }
        .owns_management()
    );
    // the BTC preset's hourly exit is on by default, off with a structural exit, on again only if asked
    let btc =
        crate::rules::h1_breakout::preset(crate::rules::h1_breakout::BTC_ID, "BTCUSD").unwrap();
    assert!(btc.h1_against_exit());
    let structural = Strategy {
        stop: structural_stop(),
        ..btc.clone()
    };
    assert!(!structural.h1_against_exit());
    assert!(
        Strategy {
            exit_h1_against: Some(true),
            ..structural
        }
        .h1_against_exit()
    );
    assert!(
        !Strategy {
            target: Some(next),
            ..btc
        }
        .h1_against_exit()
    );
}

#[test]
fn structural_settings_are_validated() {
    let ok = Strategy {
        id: "s".into(),
        stop: structural_stop(),
        ..Default::default()
    };
    assert!(ok.validate_plan().is_ok());
    let bad_band = StopMode::Swing {
        pad_atr: 0.1,
        pad_pips: 0.0,
        lookback: 48,
        min_stop_atr: 3.0,
        max_stop_atr: 2.0,
    };
    assert!(
        Strategy {
            stop: bad_band,
            ..ok.clone()
        }
        .validate_plan()
        .is_err()
    );
    assert!(
        Strategy {
            stop: StopMode::Swing {
                pad_atr: 0.1,
                pad_pips: 0.0,
                lookback: 0,
                min_stop_atr: 0.25,
                max_stop_atr: 6.0
            },
            ..ok.clone()
        }
        .validate_plan()
        .is_err()
    );
    assert!(
        Strategy {
            stop: StopMode::Level {
                kinds: vec![],
                pad_atr: 0.1,
                pad_pips: 0.0,
                min_stop_atr: 0.25,
                max_stop_atr: 6.0
            },
            ..ok.clone()
        }
        .validate_plan()
        .is_err()
    );
    assert!(
        Strategy {
            stop: StopMode::StructureBreak {
                pad_atr: f64::NAN,
                pad_pips: 0.0,
                lookback: 10,
                min_stop_atr: 0.25,
                max_stop_atr: 6.0
            },
            ..ok.clone()
        }
        .validate_plan()
        .is_err()
    );
    let det = Strategy {
        entry: Entry::Deterministic {
            model: Default::default(),
            small_account: Default::default(),
        },
        ..ok.clone()
    };
    assert!(
        det.validate_plan().is_err(),
        "the deterministic model owns its stop"
    );
    let next = sx::TargetMode::NextLevel {
        kinds: sx::default_target_kinds(),
        min_r: 1.0,
        buffer_atr: 0.1,
        buffer_pips: 0.0,
        fallback_r: 0.0,
    };
    let both = Strategy {
        target: Some(next),
        exits: Some(crate::rules::exits::StrategyExits {
            target_at_level: true,
            ..Default::default()
        }),
        ..ok
    };
    assert!(both.validate_plan().is_err(), "two level targets at once");
}

#[test]
fn the_new_stop_modes_read_their_defaults_from_json() {
    let s: StopMode = serde_json::from_str(r#"{"mode":"swing"}"#).unwrap();
    assert_eq!(
        s,
        StopMode::Swing {
            pad_atr: 0.1,
            pad_pips: 0.0,
            lookback: 48,
            min_stop_atr: 0.25,
            max_stop_atr: 6.0
        }
    );
    let s: StopMode =
        serde_json::from_str(r#"{"mode":"level","kinds":["sr","period"],"pad_pips":5}"#).unwrap();
    assert_eq!(
        s,
        StopMode::Level {
            kinds: vec![LevelKind::Sr, LevelKind::Period],
            pad_atr: 0.1,
            pad_pips: 5.0,
            min_stop_atr: 0.25,
            max_stop_atr: 6.0
        }
    );
    let s: StopMode =
        serde_json::from_str(r#"{"mode":"structure_break","max_stop_atr":4}"#).unwrap();
    assert_eq!(
        s,
        StopMode::StructureBreak {
            pad_atr: 0.1,
            pad_pips: 0.0,
            lookback: 120,
            min_stop_atr: 0.25,
            max_stop_atr: 4.0
        }
    );
    // an app that writes every field of its flat stop object (nulls included) still reads
    let s: StopMode =
        serde_json::from_str(r#"{"mode":"swing","pad_atr":0.2,"multiple":null,"pips":null}"#)
            .unwrap();
    assert!(matches!(s, StopMode::Swing { pad_atr, .. } if pad_atr == 0.2));
}

#[test]
fn old_strategy_json_round_trips_byte_for_byte() {
    let old = r#"{"id":"","name":"New strategy","enabled":false,"symbols":[],"timeframe":"M15","entry":{"kind":"structure_break","kinds":["bos","choch"]},"with_bias_only":true,"risk_pct":0.5,"stop":{"mode":"last_swing","pad_atr":0.25},"tp_r":2.0,"session":{"start_minute":0,"end_minute":0,"days":[true,true,true,true,true,false,false]},"max_positions":1,"cooldown_bars":3,"daily_loss_stop":0.0,"evidence":null,"exit_h1_against":null,"alert":false}"#;
    let st: Strategy = serde_json::from_str(old).unwrap();
    assert_eq!(st, Strategy::default());
    assert_eq!(serde_json::to_string(&st).unwrap(), old);
    // every stored strategy file and both presets: nothing new is written
    let file = include_str!("../../../../config/multi-asset-native.strategies.json");
    let list: Vec<Strategy> = serde_json::from_str(file).unwrap();
    let presets = [
        crate::rules::h1_breakout::BTC_ID,
        crate::rules::h1_breakout::GOLD_ID,
    ]
    .map(|id| crate::rules::h1_breakout::preset(id, "X").unwrap());
    for st in list.iter().chain(presets.iter()) {
        let json = serde_json::to_string(st).unwrap();
        assert!(!json.contains("\"target\""), "{json}");
        let back: Strategy = serde_json::from_str(&json).unwrap();
        assert_eq!(&back, st);
        assert_eq!(serde_json::to_string(&back).unwrap(), json);
    }
}

#[test]
fn a_failed_break_targets_the_far_end_of_last_weeks_range_unless_a_target_is_set() {
    use crate::markup::periods::{Period, PeriodLevel};
    use crate::rules::failed_break::RangeTarget;
    let week = PeriodLevel {
        period: Period::Week,
        current: false,
        start: 0,
        end: 1_000,
        high: 2100.0,
        low: 2000.0,
        mid: 2050.0,
        high_taken: true,
        low_taken: false,
    };
    let st = Strategy {
        enabled: true,
        with_bias_only: false,
        session: Session {
            start_minute: 0,
            end_minute: 0,
            days: [true; 7],
            uk_hours: None,
        },
        entry: Entry::FailedBreak {
            periods: vec![Period::Week],
            aim: RangeTarget::Opposite,
        },
        stop: StopMode::LastSwing { pad_atr: 0.1 },
        tp_r: 0.0,
        ..Default::default()
    };
    st.validate_plan().unwrap();
    let last = bar(8_200, 2098.0, 2104.0, 2090.0, 2095.0);
    let sig = Signal {
        side: Side::Sell,
        reason: "failed break of PWH".into(),
        stop_anchor: 2105.0,
        target: None,
    };
    let g = Guards {
        equity: 10_000.0,
        ..Default::default()
    };
    let BrokerCommand::Market { tp, sl, .. } =
        plan_at(&st, &sig, &last, &spec(), 2.0, &g, &[week.clone()]).unwrap()
    else {
        panic!()
    };
    assert_eq!(tp, 2000.0, "the other end of last week's range");
    assert!(sl > 2105.0);
    let mid = Strategy {
        entry: Entry::FailedBreak {
            periods: vec![Period::Week],
            aim: RangeTarget::Mid,
        },
        ..st.clone()
    };
    let BrokerCommand::Market { tp, .. } =
        plan_at(&mid, &sig, &last, &spec(), 2.0, &g, &[week.clone()]).unwrap()
    else {
        panic!()
    };
    assert_eq!(tp, 2050.0);
    // Without the level there is no target, so no trade.
    assert_eq!(
        plan_at(&st, &sig, &last, &spec(), 2.0, &g, &[]),
        Err(Blocked::NoTarget)
    );
    // A level cap on the exits never goes with it, and it is never an extra trigger.
    let capped = Strategy {
        exits: Some(crate::rules::exits::StrategyExits {
            target_at_level: true,
            ..Default::default()
        }),
        ..st.clone()
    };
    assert!(capped.validate_plan().is_err());
    let extra = Strategy {
        also: vec![st.entry.clone()],
        entry: Entry::default(),
        ..st.clone()
    };
    assert!(extra.validate_plan().is_err());
}

#[test]
fn trade_management_is_the_strategys_own_or_the_accounts_never_both() {
    use crate::rules::exits::{Partial, StrategyExits};
    let exits = StrategyExits {
        breakeven_r: 1.0,
        partials: vec![Partial {
            at_r: 1.0,
            close_pct: 50.0,
        }],
        ..Default::default()
    };
    let own = Strategy {
        exits: Some(exits.clone()),
        ..Default::default()
    };
    assert_eq!(
        own.management,
        Management::Own,
        "its own plan is the default"
    );
    assert!(
        own.owns_management() && own.owns_management_under(false) && own.own_exits(false).is_some()
    );
    // "Use for all strategies" takes it over, and gives it back when turned off.
    assert!(!own.account_managed(false) && own.account_managed(true));
    assert!(!own.owns_management_under(true) && own.own_exits(true).is_none());
    let account = Strategy {
        management: Management::Account,
        ..own.clone()
    };
    assert!(
        !account.owns_management()
            && !account.owns_management_under(false)
            && !account.owns_management_under(true)
    );
    assert!(account.own_exits(false).is_none() && account.own_exits(true).is_none());
    assert_eq!(
        account.exits.as_ref(),
        Some(&exits),
        "its own plan is kept, just not used"
    );
    // Even a preset whose broker SL/TP are the plan follows the choice.
    let btc =
        crate::rules::h1_breakout::preset(crate::rules::h1_breakout::BTC_ID, "BTCUSD").unwrap();
    assert!(btc.owns_management() && !btc.owns_management_under(true));
    assert!(
        !Strategy {
            management: Management::Account,
            ..btc
        }
        .owns_management()
    );
    // A structural exit is trusted under its own management, not the account's.
    let structural = Strategy {
        stop: structural_stop(),
        ..Default::default()
    };
    assert!(
        structural.owns_management()
            && !Strategy {
                management: Management::Account,
                ..structural
            }
            .owns_management()
    );
    // A plain strategy is under the account's rules whichever way.
    let plain = Strategy::default();
    assert!(!plain.owns_management_under(false) && !plain.owns_management_under(true));
    // Stored: Own is not written (older files read the same), Account round-trips.
    let json = serde_json::to_string(&own).unwrap();
    assert!(!json.contains("\"management\""), "{json}");
    assert_eq!(
        serde_json::from_str::<Strategy>(&json).unwrap().management,
        Management::Own
    );
    let json = serde_json::to_string(&account).unwrap();
    assert!(json.contains(r#""management":"account""#), "{json}");
    assert_eq!(serde_json::from_str::<Strategy>(&json).unwrap(), account);
    // The account-wide switch is off by default and in every older settings file.
    let old: crate::settings::Settings = serde_json::from_str("{}").unwrap();
    assert!(!old.strategies_use_account_management);
    let on: crate::settings::Settings =
        serde_json::from_str(r#"{"strategies_use_account_management":true}"#).unwrap();
    assert!(on.strategies_use_account_management);
}

// ---- moving averages cross ----------------------------------------------------

use crate::rules::ma_cross::Average;
fn ma_cross(
    fast: u32,
    fast_ma: Average,
    slow: u32,
    slow_ma: Average,
    buy: bool,
    sell: bool,
) -> Strategy {
    Strategy {
        enabled: true,
        with_bias_only: false,
        cooldown_bars: 0,
        tp_r: 1.0,
        stop: StopMode::Pips { pips: 100.0 },
        session: all_week(),
        entry: Entry::MaCross {
            fast,
            fast_ma,
            slow,
            slow_ma,
            buy,
            sell,
        },
        ..Default::default()
    }
}
/// Gold on 15 minute candles, a candle 2 wide around each close.
fn closes_to_bars(closes: &[f64]) -> Vec<Bar> {
    closes
        .iter()
        .enumerate()
        .map(|(i, c)| bar(i as i64 * 900, *c, c + 1.0, c - 1.0, *c))
        .collect()
}
// SMA 2 against SMA 4: below from the drop to 1990 (index 6), back above at
// 2010 (index 8), where the fast is 2000 and the slow 1997.5.
const CROSS_CLOSES: [f64; 11] = [
    2000.0, 2000.0, 2000.0, 2000.0, 2000.0, 2000.0, 1990.0, 1990.0, 2010.0, 2025.0, 2030.0,
];

#[test]
fn moving_averages_cross_signals_on_the_cross_candle_through_decide() {
    let st = ma_cross(2, Average::Sma, 4, Average::Sma, true, true);
    let bars = closes_to_bars(&CROSS_CLOSES);
    let m = markup_with(vec![], "ranging");
    let at = |n: usize| {
        decide(
            &st,
            &Inputs {
                bars: &bars[..n],
                markup: &m,
                spec: &spec(),
                server_offset: 0,
                markup_at: &|_: &[Bar]| markup_with(vec![], "ranging"),
            },
        )
    };
    let fired: Vec<(usize, Side)> = (1..=bars.len())
        .filter_map(|n| at(n).map(|s| (n - 1, s.side)))
        .collect();
    assert_eq!(
        fired,
        vec![(6, Side::Sell), (8, Side::Buy)],
        "once each way, never again while crossed"
    );
    assert_eq!(at(9).unwrap().reason, "SMA 2 crossed above SMA 4");
    // With the chart bias filter on, a buy needs a bullish bias.
    let biased = Strategy {
        with_bias_only: true,
        ..st.clone()
    };
    assert!(
        decide(
            &biased,
            &Inputs {
                bars: &bars[..9],
                markup: &m,
                spec: &spec(),
                server_offset: 0,
                markup_at: &|_: &[Bar]| markup_with(vec![], "ranging")
            }
        )
        .is_none()
    );
}

#[test]
fn a_replay_keeps_every_closed_trades_exit_time_past_the_listed_cap() {
    // A zig-zag of 40-candle legs: the 2/4 cross trades every turn.
    let closes: Vec<f64> = (0..800)
        .map(|i| {
            let p = (i % 80) as f64;
            let up = if p < 40.0 { p } else { 80.0 - p };
            2000.0 + 2.0 * up
        })
        .collect();
    let bars = closes_to_bars(&closes);
    let st = ma_cross(2, Average::Sma, 4, Average::Sma, true, true);
    let opts = BacktestOptions {
        max_trades: 3,
        ..Default::default()
    };
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &|_: &[Bar]| markup_with(vec![], "ranging"),
        0,
        1,
        &opts,
    );
    assert!(
        r.curve.len() > 3,
        "more trades than the cap: {}",
        r.curve.len()
    );
    assert!(!r.trades_listed_all && r.sample.len() <= 4);
    assert_eq!(r.exit_times.len(), r.curve.len());
    assert!(
        r.exit_times.windows(2).all(|w| w[0] <= w[1]),
        "in the order they closed"
    );
    assert_eq!(
        crate::rules::library_walkforward::closed_trades(&r).map(|t| t.len()),
        Some(r.curve.len())
    );
}

#[test]
fn moving_averages_cross_never_decides_on_the_forming_candle() {
    let st = ma_cross(2, Average::Sma, 4, Average::Sma, true, true);
    let bars = closes_to_bars(&CROSS_CLOSES);
    let m = markup_with(vec![], "ranging");
    let decide_on = |w: &[Bar]| {
        decide(
            &st,
            &Inputs {
                bars: w,
                markup: &m,
                spec: &spec(),
                server_offset: 0,
                markup_at: &|_: &[Bar]| markup_with(vec![], "ranging"),
            },
        )
    };
    // The broker's history already holds the forming 2010 candle (index 8),
    // which would cross; the decision is on the closed candle 7 and is nothing.
    let history: Vec<Bar> = bars[..9].to_vec();
    let window = crate::execution::closed_window(history.clone(), &bars[7]);
    assert_eq!(window.last(), Some(&bars[7]));
    assert!(decide_on(&window).is_none());
    // Once it closes, the cross is taken on it.
    let window = crate::execution::closed_window(history, &bars[8]);
    assert_eq!(decide_on(&window).map(|s| s.side), Some(Side::Buy));
}

#[test]
fn backtest_takes_the_moving_averages_cross_on_its_candle() {
    let st = ma_cross(2, Average::Sma, 4, Average::Sma, true, false);
    let bars = closes_to_bars(&CROSS_CLOSES);
    let r = backtest(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        |_| markup_with(vec![], "ranging"),
        0,
        1,
    );
    assert_eq!(r.signals, 1, "buys only: the sell cross is not taken");
    assert_eq!(r.trades, 1);
    let t = &r.sample[0];
    assert_eq!(
        (t.time, t.side, t.outcome.as_str()),
        (8 * 900, Side::Buy, "target")
    );
    assert_eq!(t.reason, "SMA 2 crossed above SMA 4");
    assert!(
        (t.target - 2020.0).abs() < 1e-9 && (t.stop - 2000.0).abs() < 1e-9,
        "{t:?}"
    );
    // Both sides: the sell at the drop is taken too, and stopped out by the rally.
    let both = backtest(
        &ma_cross(2, Average::Sma, 4, Average::Sma, true, true),
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        |_| markup_with(vec![], "ranging"),
        0,
        1,
    );
    assert_eq!(
        both.sample
            .iter()
            .map(|t| (t.time / 900, t.side))
            .collect::<Vec<_>>(),
        vec![(6, Side::Sell), (8, Side::Buy)]
    );
}

#[test]
fn moving_averages_cross_reads_enough_candles_and_is_validated_in_plain_words() {
    let st = ma_cross(50, Average::Ema, 200, Average::Ema, true, true);
    assert!(st.validate_plan().is_ok());
    assert_eq!(
        st.bars_needed(),
        802,
        "an EMA 200 needs four times its length and the candle before"
    );
    assert_eq!(
        ma_cross(9, Average::Sma, 21, Average::Sma, true, true).bars_needed(),
        crate::engine::STRATEGY_BARS
    );
    let plain =
        |st: Strategy| crate::rules::library::plain_problem(&st.validate_plan().unwrap_err());
    assert_eq!(
        plain(ma_cross(21, Average::Sma, 21, Average::Ema, true, true)),
        "The slow average needs more candles than the fast one."
    );
    assert_eq!(
        plain(ma_cross(30, Average::Sma, 21, Average::Ema, true, true)),
        "The slow average needs more candles than the fast one."
    );
    assert_eq!(
        plain(ma_cross(0, Average::Sma, 21, Average::Ema, true, true)),
        "Each moving average is 1 to 500 candles."
    );
    assert_eq!(
        plain(ma_cross(9, Average::Sma, 501, Average::Ema, true, true)),
        "Each moving average is 1 to 500 candles."
    );
    assert_eq!(
        plain(ma_cross(9, Average::Sma, 21, Average::Ema, false, false)),
        "Take buys, sells or both on the moving averages cross."
    );
    // As an extra trigger it is checked the same way.
    let also = Strategy {
        also: vec![Entry::MaCross {
            fast: 21,
            fast_ma: Average::Sma,
            slow: 9,
            slow_ma: Average::Sma,
            buy: true,
            sell: true,
        }],
        ..ma_cross(9, Average::Sma, 21, Average::Sma, true, true)
    };
    assert!(
        also.validate_plan()
            .unwrap_err()
            .contains("slow average needs more candles")
    );
}

#[test]
fn moving_averages_cross_json_reads_with_defaults_and_old_strategies_are_unchanged() {
    let e: Entry = serde_json::from_str(r#"{"kind":"ma_cross"}"#).unwrap();
    assert_eq!(
        e,
        Entry::MaCross {
            fast: 9,
            fast_ma: Average::Ema,
            slow: 21,
            slow_ma: Average::Ema,
            buy: true,
            sell: true
        }
    );
    let e = Entry::MaCross {
        fast: 12,
        fast_ma: Average::Sma,
        slow: 26,
        slow_ma: Average::Ema,
        buy: false,
        sell: true,
    };
    let json = serde_json::to_string(&e).unwrap();
    assert_eq!(
        json,
        r#"{"kind":"ma_cross","fast":12,"fast_ma":"sma","slow":26,"slow_ma":"ema","buy":false,"sell":true}"#
    );
    assert_eq!(serde_json::from_str::<Entry>(&json).unwrap(), e);
    // The phone writes one flat entry with every field it knows.
    let phone = r#"{"kind":"ma_cross","kinds":["bos","choch"],"min_touches":2,"min_score":0.5,"model":{},"small_account":{},"fast":5,"fast_ma":"sma","slow":20,"slow_ma":"sma","buy":true,"sell":false}"#;
    assert_eq!(
        serde_json::from_str::<Entry>(phone).unwrap(),
        Entry::MaCross {
            fast: 5,
            fast_ma: Average::Sma,
            slow: 20,
            slow_ma: Average::Sma,
            buy: true,
            sell: false
        }
    );
    // A strategy saved before this entry existed reads and writes exactly as before.
    let old = r#"{"id":"","name":"New strategy","enabled":false,"symbols":[],"timeframe":"M15","entry":{"kind":"structure_break","kinds":["bos","choch"]},"with_bias_only":true,"risk_pct":0.5,"stop":{"mode":"last_swing","pad_atr":0.25},"tp_r":2.0,"session":{"start_minute":0,"end_minute":0,"days":[true,true,true,true,true,false,false]},"max_positions":1,"cooldown_bars":3,"daily_loss_stop":0.0,"evidence":null,"exit_h1_against":null,"alert":false}"#;
    let st: Strategy = serde_json::from_str(old).unwrap();
    assert_eq!(st, Strategy::default());
    assert_eq!(serde_json::to_string(&st).unwrap(), old);
    assert!(!old.contains("fast"));
    // A whole strategy with the cross round-trips.
    let st = ma_cross(12, Average::Sma, 26, Average::Ema, true, false);
    let json = serde_json::to_string(&st).unwrap();
    assert_eq!(serde_json::from_str::<Strategy>(&json).unwrap(), st);
}

/// M15 candles with a buy signal on the second (close 2000, stop 1990, 3R
/// target 2030) and a third candle that reaches both the stop and the
/// target, so whole candles cannot tell which came first.
fn both_in_one_candle() -> (Strategy, Vec<Bar>, impl Fn(&[Bar]) -> Markup) {
    let bars = vec![
        bar(0, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(900, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(1800, 2001.0, 2035.0, 1984.0, 2000.0),
        bar(2700, 2000.0, 2001.0, 1999.0, 2000.0),
    ];
    let st = Strategy {
        enabled: true,
        with_bias_only: false,
        cooldown_bars: 0,
        tp_r: 3.0,
        stop: StopMode::Pips { pips: 100.0 },
        session: all_week(),
        max_positions: 1,
        ..Default::default()
    };
    let markup_at = |w: &[Bar]| {
        let i = w.len() - 1;
        if i == 1 {
            markup_with(
                vec![StructureEvent {
                    index: i,
                    time: w[i].time,
                    price: w[i].low,
                    bullish: true,
                    kind: StructureKind::Bos,
                }],
                "bullish",
            )
        } else {
            markup_with(vec![], "bullish")
        }
    };
    (st, bars, markup_at)
}

fn with_minutes<'a>(m1: &'a [Bar]) -> BacktestOptions<'a> {
    BacktestOptions {
        m1: Some(m1),
        ..Default::default()
    }
}

#[test]
fn whole_candles_read_a_candle_that_covers_both_as_the_stop() {
    let (st, bars, markup_at) = both_in_one_candle();
    let r = backtest(&st, "XAUUSD", "M15", &bars, &spec(), &markup_at, 0, 1);
    assert_eq!(r.data_quality, "bars");
    assert_eq!(r.sample[0].outcome, "stop");
}

#[test]
fn the_m1_path_decides_a_target_reached_first() {
    let (st, bars, markup_at) = both_in_one_candle();
    let m1 = [
        bar(1800, 2001.0, 2002.0, 2000.0, 2001.0),
        bar(1860, 2001.0, 2031.0, 2000.0, 2030.0),
        bar(1920, 2030.0, 2030.0, 1984.0, 1990.0),
    ];
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &with_minutes(&m1),
    );
    assert_eq!(r.data_quality, "m1");
    let t = &r.sample[0];
    assert_eq!(t.outcome, "target");
    // filled at the first minute's open after the signal candle, 2001, plus 0.30 spread and 0.075 slippage
    assert!((t.entry - 2001.375).abs() < 1e-9, "{t:?}");
    assert_eq!((t.entry_time, t.exit_time), (1800, 1860));
    // R stays on the planned 10-dollar risk
    assert!((t.r - (2030.0 - 2001.375) / 10.0).abs() < 1e-9, "{t:?}");
}

#[test]
fn the_m1_path_decides_a_stop_reached_first() {
    let (st, bars, markup_at) = both_in_one_candle();
    let m1 = [
        bar(1800, 2001.0, 2002.0, 2000.0, 2001.0),
        bar(1860, 2001.0, 2001.0, 1989.0, 1990.0),
        bar(1920, 1990.0, 2035.0, 1990.0, 2030.0),
    ];
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &with_minutes(&m1),
    );
    let t = &r.sample[0];
    assert_eq!(t.outcome, "stop");
    assert!((t.exit - 1989.925).abs() < 1e-9, "{t:?}");
    assert!((t.r + 1.145).abs() < 1e-9, "{t:?}");
}

#[test]
fn the_m1_path_fills_a_gap_through_the_stop_at_the_first_minute_beyond_it() {
    let (st, bars, markup_at) = both_in_one_candle();
    let m1 = [
        bar(1800, 2001.0, 2002.0, 2000.0, 2001.0),
        bar(1860, 1985.0, 1986.0, 1984.0, 1985.0),
    ];
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &with_minutes(&m1),
    );
    let t = &r.sample[0];
    assert_eq!(t.outcome, "stop");
    // that minute's open less slippage, not the stop at 1990
    assert!((t.exit - 1984.925).abs() < 1e-9, "{t:?}");
    assert!((t.r + 1.645).abs() < 1e-9, "{t:?}");
}

#[test]
fn an_entry_whose_next_open_is_past_the_stop_is_skipped() {
    let (st, bars, markup_at) = both_in_one_candle();
    let m1 = [
        bar(1800, 1989.0, 1990.0, 1985.0, 1986.0),
        bar(1860, 1986.0, 2031.0, 1986.0, 2030.0),
    ];
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &with_minutes(&m1),
    );
    assert_eq!(r.trades, 0);
    assert!(r.sample.is_empty());
    assert_eq!(r.blocked.get("GapPastStop"), Some(&1));
}

#[test]
fn candles_without_minutes_are_read_whole_and_the_quality_says_so() {
    let (st, bars, markup_at) = both_in_one_candle();
    // minutes only after the trade: the held candle is read whole, as the stop
    let m1 = [bar(2700, 2000.0, 2001.0, 1999.0, 2000.0)];
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &with_minutes(&m1),
    );
    assert_eq!(r.sample[0].outcome, "stop");
    assert_eq!(r.data_quality, "bars");
    assert!(r.data_note.contains("0 of the 1"), "{}", r.data_note);
    // an older result reads as bars
    let old: Backtest = serde_json::from_str(r#"{"id":"x","symbol":"XAUUSD","timeframe":"M15","bars":1,"from":0,"to":0,"trades":0,"wins":0,"losses":0,"total_r":0,"max_drawdown_r":0,"signals":0,"blocked":{},"sample":[]}"#).unwrap();
    assert_eq!(old.data_quality, "bars");
}

#[test]
fn each_trade_carries_its_worst_and_best_and_its_money() {
    let (st, bars, markup_at) = both_in_one_candle();
    let m1 = [
        bar(1800, 2001.0, 2002.0, 2000.0, 2001.0),
        bar(1860, 2001.0, 2001.0, 1989.0, 1990.0),
        bar(1920, 1990.0, 2035.0, 1990.0, 2030.0),
    ];
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &with_minutes(&m1),
    );
    let t = &r.sample[0];
    // up to 2002 in the first minute, then out at the stop fill
    assert!((t.mfe_r - (2002.0 - 2001.375) / 10.0).abs() < 1e-9, "{t:?}");
    assert!(
        (t.mae_r - (1989.925 - 2001.375) / 10.0).abs() < 1e-9,
        "{t:?}"
    );
    // 0.5% of 10,000 on a 10-dollar planned risk: 0.05 lots, -1.145R is -57.25
    assert!((t.lots - 0.05).abs() < 1e-9, "{t:?}");
    assert!((t.profit + 57.25).abs() < 1e-6, "{t:?}");
    assert!(
        (r.money.end_balance - 9_942.75).abs() < 1e-6,
        "{:?}",
        r.money
    );
    assert_eq!(r.money.equity.len(), 1);
    assert_eq!(r.money.monthly.len(), 1);
    // a 1,000 balance at 0.5% (5) cannot buy the 0.01 minimum on that stop
    let small = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &BacktestOptions {
            m1: Some(&m1),
            account: 1_000.0,
            ..Default::default()
        },
    );
    assert_eq!(
        (small.money.trades_sized, small.money.trades_too_small),
        (0, 1)
    );
}

// Real ticks. The candles of `both_in_one_candle`: a buy signalled on the
// candle at 900 (close 2000), stop 1990 (100 pips), target 3 R at 2030, held
// over the candle at 1800-2700. Ticks are (seconds, bid, ask).
fn tick_feed(ticks: &[(f64, f64, f64)], from: i64, to: i64) -> super::super::ticks::MemoryTicks {
    super::super::ticks::MemoryTicks {
        ticks: ticks
            .iter()
            .map(|&(s, bid, ask)| super::super::ticks::Tick {
                time_ms: (s * 1000.0) as i64,
                bid,
                ask,
            })
            .collect(),
        from,
        to,
    }
}
fn with_ticks(feed: &super::super::ticks::MemoryTicks) -> BacktestOptions<'_> {
    BacktestOptions {
        ticks: Some(feed),
        ..Default::default()
    }
}

// "Close after a number of candles": live closes once the candle has closed, at
// the first price after it, and has paid for every night held until then.
#[test]
fn a_closing_rule_exits_at_the_first_tick_after_its_candle_and_pays_that_night() {
    let (mut st, mut bars, markup_at) = both_in_one_candle();
    st.exits = Some(crate::rules::exits::StrategyExits {
        exit_after_bars: 1,
        ..Default::default()
    });
    bars[2] = bar(1800, 2001.0, 2006.0, 1999.0, 2005.0);
    let feed = tick_feed(
        &[
            (1800.5, 2000.80, 2001.20),
            (2699.0, 2005.00, 2005.40),
            (2705.0, 2003.00, 2003.60),
        ],
        0,
        3600,
    );
    // The broker's day ends at 2700, with this candle.
    let offset = 86_400 - 2700;
    let run = |opts: &BacktestOptions| {
        backtest_with(
            &st,
            "XAUUSD",
            "M15",
            &bars,
            &spec(),
            &markup_at,
            offset,
            1,
            opts,
        )
        .sample[0]
            .clone()
    };
    let free = run(&with_ticks(&feed));
    assert_eq!(free.outcome, "closed_by_rule");
    assert_eq!((free.exit, free.exit_time), (2003.00, 2705));
    let paid = run(&BacktestOptions {
        costs: Some(crate::rules::backtest_costs::Costs {
            swap_long: -10.0,
            weekend_swap: true,
            ..Default::default()
        }),
        ..with_ticks(&feed)
    });
    assert!(paid.r < free.r, "one night of swap: {paid:?}");
    // Without ticks: the candle's own close, at the time it closes.
    assert_eq!(run(&BacktestOptions::default()).exit_time, 2700);
}

#[test]
fn ticks_fill_the_entry_at_the_real_ask_and_a_target_reached_first_wins() {
    let (st, bars, markup_at) = both_in_one_candle();
    let feed = tick_feed(
        &[
            (1800.5, 2000.80, 2001.20),
            (1801.0, 2010.00, 2010.40),
            (1830.0, 2030.00, 2030.35),
            (1900.0, 1984.00, 1984.40),
        ],
        0,
        3600,
    );
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &with_ticks(&feed),
    );
    assert_eq!(r.data_quality, "ticks");
    assert!(r.data_note.is_empty(), "{}", r.data_note);
    let t = &r.sample[0];
    assert_eq!(t.outcome, "target");
    // the ask of the first tick after the signal candle: its real 0.40 spread, nothing assumed
    assert!((t.entry - 2001.20).abs() < 1e-9, "{t:?}");
    assert_eq!((t.entry_time, t.exit_time), (1800, 1830));
    assert!((t.r - (2030.0 - 2001.20) / 10.0).abs() < 1e-9, "{t:?}");
}

#[test]
fn a_buy_closes_on_the_bid_so_an_ask_at_the_target_is_not_a_fill() {
    let (st, bars, markup_at) = both_in_one_candle();
    // the ask touches 2030 at 1820 but the bid does not; then the bid trades through the stop
    let feed = tick_feed(
        &[
            (1800.5, 2000.80, 2001.20),
            (1820.0, 2029.70, 2030.10),
            (1850.0, 1990.40, 1990.80),
            (1851.0, 1989.90, 1990.30),
        ],
        0,
        3600,
    );
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &with_ticks(&feed),
    );
    let t = &r.sample[0];
    assert_eq!(t.outcome, "stop");
    // at the bid of the tick that reached the stop, no slippage added
    assert!((t.exit - 1989.90).abs() < 1e-9, "{t:?}");
    assert_eq!(t.exit_time, 1851);
    assert!((t.r - (1989.90 - 2001.20) / 10.0).abs() < 1e-9, "{t:?}");
}

#[test]
fn a_tick_gap_through_the_stop_fills_where_price_was() {
    let (st, bars, markup_at) = both_in_one_candle();
    let feed = tick_feed(
        &[
            (1800.5, 2000.80, 2001.20),
            (1801.0, 2001.00, 2001.40),
            (1860.0, 1985.00, 1985.50),
            (1861.0, 2031.00, 2031.40),
        ],
        0,
        3600,
    );
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &with_ticks(&feed),
    );
    let t = &r.sample[0];
    assert_eq!(t.outcome, "stop");
    assert!((t.exit - 1985.0).abs() < 1e-9, "{t:?}");
    assert!((t.r + 1.62).abs() < 1e-9, "{t:?}");
}

#[test]
fn a_first_tick_already_past_the_stop_skips_the_entry() {
    let (st, bars, markup_at) = both_in_one_candle();
    let feed = tick_feed(
        &[(1800.5, 1989.00, 1989.40), (1860.0, 2031.00, 2031.40)],
        0,
        3600,
    );
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &with_ticks(&feed),
    );
    assert_eq!(r.trades, 0);
    assert_eq!(r.blocked.get("GapPastStop"), Some(&1));
}

#[test]
fn where_ticks_run_out_the_replay_walks_m1_and_says_so() {
    let (st, bars, markup_at) = both_in_one_candle();
    // ticks only before the trade
    let feed = tick_feed(&[(100.0, 2000.0, 2000.3)], 0, 1800);
    let m1 = [
        bar(1800, 2001.0, 2002.0, 2000.0, 2001.0),
        bar(1860, 2001.0, 2031.0, 2000.0, 2030.0),
        bar(1920, 2030.0, 2030.0, 1984.0, 1990.0),
    ];
    let opts = BacktestOptions {
        m1: Some(&m1),
        ticks: Some(&feed),
        ..Default::default()
    };
    let r = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &opts,
    );
    assert_eq!(r.data_quality, "m1");
    assert!(
        r.data_note.starts_with("Ticks covered 0 of the 1 candles"),
        "{}",
        r.data_note
    );
    let t = &r.sample[0];
    assert_eq!(t.outcome, "target");
    // the M1 fill: the minute's open plus the assumed spread and slippage
    assert!((t.entry - 2001.375).abs() < 1e-9, "{t:?}");
}

#[test]
fn every_trade_has_a_target_even_when_the_strategy_names_none() {
    use crate::rules::flow::{VwapAnchor, VwapMode};
    let last = bar(8_200, 2098.0, 2104.0, 2090.0, 2095.0);
    let g = Guards {
        equity: 10_000.0,
        ..Default::default()
    };
    let base = Strategy {
        enabled: true,
        with_bias_only: false,
        session: all_week(),
        stop: StopMode::Pips { pips: 50.0 },
        tp_r: 0.0,
        ..Default::default()
    };
    for entry in [
        Entry::default(),
        Entry::Vwap {
            anchor: VwapAnchor::Day,
            band: 0.0,
            mode: VwapMode::Pullback,
        },
    ] {
        for side in [Side::Buy, Side::Sell] {
            let sig = Signal {
                side,
                reason: "x".into(),
                stop_anchor: if side == Side::Buy { 2085.0 } else { 2105.0 },
                target: None,
            };
            let st = Strategy {
                entry: entry.clone(),
                ..base.clone()
            };
            let BrokerCommand::Market { tp, sl, .. } =
                plan_at(&st, &sig, &last, &spec(), 2.0, &g, &[]).unwrap()
            else {
                panic!()
            };
            let r = (tp - last.close) / (last.close - sl);
            assert!(
                (r - FALLBACK_TARGET_R).abs() < 0.02,
                "{entry:?} {side:?}: {r}R"
            );
            let own = Strategy { tp_r: 2.0, ..st };
            let BrokerCommand::Market { tp, .. } =
                plan_at(&own, &sig, &last, &spec(), 2.0, &g, &[]).unwrap()
            else {
                panic!()
            };
            assert!(
                ((tp - last.close) / (last.close - sl) - 2.0).abs() < 0.02,
                "a target set is kept"
            );
        }
    }
}

#[test]
fn a_quote_currency_rate_converts_the_money_once_and_never_moves_the_trades() {
    let (st, bars, markup_at) = both_in_one_candle();
    let m1 = [
        bar(1800, 2001.0, 2002.0, 2000.0, 2001.0),
        bar(1860, 2001.0, 2001.0, 1989.0, 1990.0),
        bar(1920, 1990.0, 2035.0, 1990.0, 2030.0),
    ];
    let plain = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &with_minutes(&m1),
    );
    // As if the spec's money were a quote currency worth half an account unit.
    let half = |_: i64| Some(0.5);
    let opts = BacktestOptions {
        m1: Some(&m1),
        to_account: Some(crate::rules::fx_convert::ToAccount(&half)),
        ..Default::default()
    };
    let conv = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &opts,
    );
    assert_eq!(
        (conv.trades, conv.total_r, conv.sample[0].r),
        (plain.trades, plain.total_r, plain.sample[0].r)
    );
    // 50 of account money is 100 of quote money: twice the lots, the same account result.
    assert!(
        (conv.sample[0].lots - 0.1).abs() < 1e-9,
        "{:?}",
        conv.sample[0]
    );
    assert!(
        (conv.sample[0].profit + 57.25).abs() < 1e-6,
        "{:?}",
        conv.sample[0]
    );
    // No rate held: the money pass leaves the trade out; R still counts it.
    let none = |_: i64| None;
    let opts = BacktestOptions {
        m1: Some(&m1),
        to_account: Some(crate::rules::fx_convert::ToAccount(&none)),
        ..Default::default()
    };
    let gap = backtest_with(
        &st,
        "XAUUSD",
        "M15",
        &bars,
        &spec(),
        &markup_at,
        0,
        1,
        &opts,
    );
    assert_eq!(
        (
            gap.money.trades_sized,
            gap.money.trades_no_rate,
            gap.total_r
        ),
        (0, 1, plain.total_r)
    );
}

#[test]
fn entry_guards_are_off_by_default_and_refuse_when_turned_on() {
    let base = Strategy {
        enabled: true,
        session: all_week(),
        timeframe: "M15".into(),
        ..Default::default()
    };
    let last = bar(900, 2000.0, 2005.0, 1999.0, 2004.0);
    let sig = Signal {
        side: Side::Buy,
        reason: "x".into(),
        stop_anchor: 1999.0,
        target: None,
    };
    // 2026-01-15 21:45 UTC: the M15 candle closes at 22:00 UTC = 17:00 New York (EST).
    let at = 1_768_435_200 + 21 * 3_600 + 45 * 60;
    let wide = Guards {
        equity: 10_000.0,
        utc_seconds: Some(at),
        spread_now: Some(3.0),
        spread_median: Some(1.0),
        reopen: Some(crate::rules::entry_guards::Reopen {
            at: at - 600,
            shut_seconds: 2 * 86_400,
            gap: 50.0,
        }),
        realised_vol: Some(0.2),
        ..Default::default()
    };
    let off =
        plan(&base, &sig, &last, &spec(), 2.0, &wide).expect("every guard off: plans as before");
    let plain = plan(
        &base,
        &sig,
        &last,
        &spec(),
        2.0,
        &Guards {
            equity: 10_000.0,
            utc_seconds: Some(at),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(off, plain, "the new guard inputs change nothing while off");
    assert_eq!(
        plan(
            &Strategy {
                rollover_guard: true,
                ..base.clone()
            },
            &sig,
            &last,
            &spec(),
            2.0,
            &wide
        ),
        Err(Blocked::Rollover)
    );
    assert_eq!(
        plan(
            &Strategy {
                open_guard_minutes: 30,
                ..base.clone()
            },
            &sig,
            &last,
            &spec(),
            2.0,
            &wide
        ),
        Err(Blocked::MarketReopen)
    );
    assert_eq!(
        plan(
            &Strategy {
                gap_guard_atr: 3.0,
                ..base.clone()
            },
            &sig,
            &last,
            &spec(),
            2.0,
            &wide
        ),
        Err(Blocked::MarketReopen)
    );
    assert_eq!(
        plan(
            &Strategy {
                spread_guard_k: 2.0,
                ..base.clone()
            },
            &sig,
            &last,
            &spec(),
            2.0,
            &wide
        ),
        Err(Blocked::SpreadTooWide)
    );
    assert!(
        plan(
            &Strategy {
                spread_guard_k: 4.0,
                ..base.clone()
            },
            &sig,
            &last,
            &spec(),
            2.0,
            &wide
        )
        .is_ok()
    );
    // Volatility targeting and the leverage cap change the lots only.
    let lots = |c: &BrokerCommand| match c {
        BrokerCommand::Market { volume, .. } => *volume,
        _ => 0.0,
    };
    let capped = plan(
        &Strategy {
            vol_max_leverage: 1.0,
            ..base.clone()
        },
        &sig,
        &last,
        &spec(),
        2.0,
        &wide,
    )
    .unwrap();
    assert!(
        lots(&capped) < lots(&plain) && lots(&capped) > 0.0,
        "{} vs {}",
        lots(&capped),
        lots(&plain)
    );
    let vt = plan(
        &Strategy {
            vol_target_pct: 10.0,
            ..base.clone()
        },
        &sig,
        &last,
        &spec(),
        2.0,
        &wide,
    )
    .unwrap();
    assert!(lots(&vt) > 0.0 && lots(&vt) != lots(&plain));
    // Ticks moving more than the candles' volatility: sizing reads the
    // ticks (smaller lots), and a calm tick reading never makes lots bigger.
    let with_ticks = |t: f64| Guards {
        tick_vol: Some(t),
        ..wide
    };
    let vt_of = |g: &Guards| {
        plan(
            &Strategy {
                vol_target_pct: 10.0,
                ..base.clone()
            },
            &sig,
            &last,
            &spec(),
            2.0,
            g,
        )
        .unwrap()
    };
    assert!(lots(&vt_of(&with_ticks(0.3))) < lots(&vt));
    assert_eq!(lots(&vt_of(&with_ticks(0.05))), lots(&vt));
    let guarded = |k: f64, t: f64| {
        plan(
            &Strategy {
                tick_vol_guard_k: k,
                ..base.clone()
            },
            &sig,
            &last,
            &spec(),
            2.0,
            &with_ticks(t),
        )
    };
    assert_eq!(guarded(2.0, 0.6), Err(Blocked::TickSpike));
    assert!(guarded(4.0, 0.6).is_ok(), "under the multiple");
    assert!(
        plan(&base, &sig, &last, &spec(), 2.0, &with_ticks(0.6)).is_ok(),
        "off"
    );
}

#[test]
fn new_guard_settings_round_trip_and_old_files_load_with_them_off() {
    let st = Strategy {
        spread_guard_k: 2.5,
        rollover_guard: true,
        open_guard_minutes: 30,
        gap_guard_atr: 2.0,
        vol_target_pct: 10.0,
        vol_max_leverage: 5.0,
        tick_vol_guard_k: 3.0,
        ..Default::default()
    };
    let back: Strategy = serde_json::from_str(&serde_json::to_string(&st).unwrap()).unwrap();
    assert_eq!(back, st);
    let old: Strategy = serde_json::from_str(r#"{"id":"x"}"#).unwrap();
    assert_eq!(
        (
            old.spread_guard_k,
            old.rollover_guard,
            old.open_guard_minutes,
            old.gap_guard_atr,
            old.vol_target_pct,
            old.vol_max_leverage
        ),
        (0.0, false, 0, 0.0, 0.0, 0.0)
    );
    let plain = serde_json::to_value(&Strategy::default()).unwrap();
    assert!(
        plain.get("spread_guard_k").is_none() && plain.get("rollover_guard").is_none(),
        "off fields are not written"
    );
    let mut s = crate::settings::Settings::default();
    s.currency_exposure_cap_pct = 3.0;
    s.account_max_leverage = 10.0;
    let back: crate::settings::Settings =
        serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(
        (back.currency_exposure_cap_pct, back.account_max_leverage),
        (3.0, 10.0)
    );
    let old: crate::settings::Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(
        (old.currency_exposure_cap_pct, old.account_max_leverage),
        (0.0, 0.0)
    );
}

#[test]
fn turn_of_month_and_ibs_need_daily_index_candles_buying_only() {
    use crate::research::setups::{Model as RModel, Setup};
    let with = |setup: Setup, tf: &str, symbols: &[&str], long_only: bool| Strategy {
        id: "s".into(),
        timeframe: tf.into(),
        symbols: symbols.iter().map(|s| s.to_string()).collect(),
        entry: Entry::Research {
            model: RModel {
                setup,
                slow: 200,
                long_only,
                ..Default::default()
            },
        },
        ..Default::default()
    };
    for setup in [Setup::TurnOfMonth, Setup::IbsReversion] {
        assert!(
            with(setup, "D1", &["SP500", "NAS100", "GER40.r"], true)
                .validate_plan()
                .is_ok()
        );
        assert!(
            with(setup, "H4", &["SP500"], true)
                .validate_plan()
                .unwrap_err()
                .contains("D1")
        );
        assert!(
            with(setup, "D1", &["SP500"], false)
                .validate_plan()
                .unwrap_err()
                .contains("buys only")
        );
        assert!(
            with(setup, "D1", &["SP500", "EURUSD"], true)
                .validate_plan()
                .unwrap_err()
                .contains("index")
        );
    }
    assert!(
        with(Setup::TrendPullback, "H4", &["EURUSD"], false)
            .validate_plan()
            .is_ok(),
        "other setups are untouched"
    );
}

#[test]
fn entry_guards_take_a_range_and_zero_is_off() {
    let ok = Strategy {
        id: "g".into(),
        spread_guard_k: 3.0,
        open_guard_minutes: 30,
        gap_guard_atr: 1.5,
        vol_target_pct: 10.0,
        vol_max_leverage: 5.0,
        ..Default::default()
    };
    assert!(ok.validate_plan().is_ok());
    assert!(
        Strategy {
            id: "g".into(),
            ..Default::default()
        }
        .validate_plan()
        .is_ok()
    );
    assert!(
        Strategy {
            spread_guard_k: 0.5,
            ..ok.clone()
        }
        .validate_plan()
        .is_err()
    );
    assert!(
        Strategy {
            open_guard_minutes: 2000,
            ..ok.clone()
        }
        .validate_plan()
        .is_err()
    );
    assert!(
        Strategy {
            gap_guard_atr: f64::NAN,
            ..ok.clone()
        }
        .validate_plan()
        .is_err()
    );
    assert!(
        Strategy {
            vol_target_pct: 150.0,
            ..ok.clone()
        }
        .validate_plan()
        .is_err()
    );
    assert!(
        Strategy {
            vol_max_leverage: 1000.0,
            ..ok
        }
        .validate_plan()
        .is_err()
    );
}

#[test]
fn carry_is_validated_and_trades_only_the_side_the_live_swap_pays() {
    use crate::model::SwapTerms;
    use crate::research::setups::{Model as RModel, Setup};
    let with = |tf: &str, symbols: &[&str], slow: usize, long_only: bool| Strategy {
        id: "c".into(),
        enabled: true,
        risk_pct: 1.0,
        tp_r: 2.0,
        stop: StopMode::Atr { multiple: 2.0 },
        session: all_week(),
        timeframe: tf.into(),
        symbols: symbols.iter().map(|s| s.to_string()).collect(),
        entry: Entry::Research {
            model: RModel {
                setup: Setup::Carry,
                fast: 10,
                slow,
                long_only,
                ..Default::default()
            },
        },
        ..Default::default()
    };
    assert!(with("D1", &["XAUUSD"], 50, false).validate_plan().is_ok());
    assert!(
        with("H1", &["XAUUSD"], 50, false)
            .validate_plan()
            .unwrap_err()
            .contains("D1")
    );
    assert!(
        with("D1", &[], 50, false)
            .validate_plan()
            .unwrap_err()
            .contains("markets")
    );
    assert!(
        with("D1", &["XAUUSD"], 12, false)
            .validate_plan()
            .unwrap_err()
            .contains("slow")
    );
    assert!(
        with("D1", &["XAUUSD"], 50, true)
            .validate_plan()
            .unwrap_err()
            .contains("long_only")
    );
    assert!(
        !Strategy::default().enabled || !is_carry(&Strategy::default()),
        "nothing runs carry unless chosen"
    );

    let st = with("D1", &["XAUUSD"], 50, false);
    let last = bar(900, 2000.0, 2005.0, 1999.0, 2004.0);
    let buy = Signal {
        side: Side::Buy,
        reason: "x".into(),
        stop_anchor: 1999.0,
        target: None,
    };
    let sell = Signal {
        side: Side::Sell,
        ..buy.clone()
    };
    let g = Guards {
        equity: 10_000.0,
        ..Default::default()
    };
    assert_eq!(
        plan(&st, &buy, &last, &spec(), 2.0, &g),
        Err(Blocked::NoCarry),
        "an unknown swap refuses"
    );
    let paid = SymbolSpec {
        swap: Some(SwapTerms {
            long_points: 12.0,
            short_points: -30.0,
            triple_day: Some(3),
        }),
        ..spec()
    };
    let cmd = plan(&st, &buy, &last, &paid, 2.0, &g).unwrap();
    let plain = plan(
        &Strategy {
            entry: Entry::Research {
                model: RModel::default(),
            },
            ..st.clone()
        },
        &buy,
        &last,
        &paid,
        2.0,
        &g,
    )
    .unwrap();
    match (cmd, plain) {
        (BrokerCommand::Market { volume: a, .. }, BrokerCommand::Market { volume: b, .. }) => {
            assert_eq!(a, b, "sized like any other setup")
        }
        _ => panic!("expected market commands"),
    }
    assert_eq!(
        plan(&st, &sell, &last, &paid, 2.0, &g),
        Err(Blocked::NoCarry),
        "the short side pays swap here"
    );
}

#[test]
fn volatility_regime_and_rolling_drawdown_r_match_live_and_backtest() {
    let mut bars = Vec::new();
    // 40 calm bars (range = 2), followed by 20 high-volatility bars (range = 10)
    for i in 0..40 {
        bars.push(bar(i * 3600, 2000.0, 2001.0, 1999.0, 2000.0));
    }
    for i in 40..60 {
        bars.push(bar(i * 3600, 2000.0, 2005.0, 1995.0, 2000.0));
    }
    let quiet_only = Strategy {
        max_atr_percentile: 50.0,
        ..Default::default()
    };
    let active_only = Strategy {
        min_atr_percentile: 70.0,
        ..Default::default()
    };
    assert!(
        !volatility_regime_ok(&quiet_only, &bars),
        "high-vol spike exceeds max_atr_percentile"
    );
    assert!(
        volatility_regime_ok(&active_only, &bars),
        "high-vol spike passes min_atr_percentile"
    );

    // Peak +200 (+2R), then two -150 losses (-3R) -> rolling drawdown is 3.0R
    let dd = rolling_drawdown_r_from_pnls(&[100.0, 100.0, -150.0, -150.0], 100.0);
    assert!((dd - 3.0).abs() < 1e-9, "got {dd}");
    assert_eq!(rolling_drawdown_r_from_pnls(&[100.0, 50.0], 100.0), 0.0);
    assert_eq!(rolling_drawdown_r_from_pnls(&[-100.0], 0.0), 0.0);
}
