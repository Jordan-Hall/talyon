use super::*;
use crate::markup::gaps::FairValueGap;
use crate::markup::periods::{Period, PeriodLevel};
use crate::markup::structure::{StructureEvent, StructureKind};
use crate::markup::{Level, SessionRange, Swing};

const H1: i64 = 3600;
/// The signal bar opens at bar 100 of an H1 history.
const NOW: i64 = 100 * H1;

fn swing(index: usize, price: f64, high: bool) -> Swing {
    Swing {
        index,
        time: index as i64 * H1,
        price,
        high,
        label: String::new(),
    }
}
fn zone(lo: f64, hi: f64) -> Level {
    Level {
        price: (lo + hi) / 2.0,
        lo,
        hi,
        touches: 2,
        last_index: 0,
        first_time: 0,
        last_time: 0,
        kind: String::new(),
        score: 2.0,
    }
}
fn period(current: bool, high: f64, low: f64) -> PeriodLevel {
    PeriodLevel {
        period: Period::Day,
        current,
        start: 0,
        end: 0,
        high,
        low,
        mid: (high + low) / 2.0,
        high_taken: false,
        low_taken: false,
    }
}
fn session(high: f64, low: f64) -> SessionRange {
    SessionRange {
        name: "London".into(),
        start: 0,
        end: 0,
        high,
        low,
        high_time: 0,
        low_time: 0,
        open: false,
        high_taken: false,
        low_taken: false,
    }
}
fn gap(lo: f64, hi: f64) -> FairValueGap {
    FairValueGap {
        formed_at: 0,
        active_from: 0,
        lo,
        hi,
        bullish: true,
        inverted: false,
        fill_fraction: 0.0,
    }
}
fn ctx(m: &Markup, side: Side, entry: f64) -> Ctx<'_> {
    // ATR 2, gold pip 0.1
    Ctx {
        markup: m,
        side,
        entry,
        atr: 2.0,
        pip: 0.1,
        bar_time: NOW,
        tf_seconds: H1,
    }
}
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn swing_stop_takes_the_most_recent_opposing_swing_beyond_the_entry() {
    // Buy at 2010. Swing lows 1995 (bar 80) and 2004 (bar 95); a swing low at
    // 2012 (bar 97) is above the entry and cannot protect it; highs are ignored.
    let m = Markup {
        swings: vec![
            swing(80, 1995.0, false),
            swing(90, 2020.0, true),
            swing(95, 2004.0, false),
            swing(97, 2012.0, false),
        ],
        ..Default::default()
    };
    let c = ctx(&m, Side::Buy, 2010.0);
    // 2004 less 0.1 ATR (0.2) and 5 pips (0.5)
    assert!(close(
        swing_stop(&c, 0.1, 5.0, 48, 0.25, 6.0).unwrap(),
        2003.3
    ));
    // a sell takes the most recent swing high above: 2020 + 0.2
    let c = ctx(&m, Side::Sell, 2010.0);
    assert!(close(
        swing_stop(&c, 0.1, 0.0, 48, 0.25, 6.0).unwrap(),
        2020.2
    ));
    // lookback 3 bars: bar 95 is 5 bars back, nothing qualifies
    let c = ctx(&m, Side::Buy, 2010.0);
    assert_eq!(
        swing_stop(&c, 0.1, 0.0, 3, 0.25, 6.0),
        Err(Refusal::NoStructure)
    );
}

#[test]
fn a_structural_stop_outside_the_band_is_refused_not_resized() {
    let m = Markup {
        swings: vec![swing(95, 2009.5, false)],
        ..Default::default()
    };
    let c = ctx(&m, Side::Buy, 2010.0);
    // 2009.5 - 0.2 = 2009.3: 0.7 away, 0.35 ATR. A 0.5 ATR floor refuses it.
    assert_eq!(
        swing_stop(&c, 0.1, 0.0, 48, 0.5, 6.0),
        Err(Refusal::OutsideBand)
    );
    assert!(close(
        swing_stop(&c, 0.1, 0.0, 48, 0.25, 6.0).unwrap(),
        2009.3
    ));
    // a swing 20 below is 10 ATR: past a 6 ATR ceiling
    let far = Markup {
        swings: vec![swing(95, 1990.0, false)],
        ..Default::default()
    };
    assert_eq!(
        swing_stop(&ctx(&far, Side::Buy, 2010.0), 0.1, 0.0, 48, 0.25, 6.0),
        Err(Refusal::OutsideBand)
    );
    assert_eq!(
        structure_break_stop(
            &ctx(
                &Markup {
                    structure: vec![StructureEvent {
                        index: 99,
                        time: 99 * H1,
                        price: 2008.0,
                        bullish: true,
                        kind: StructureKind::Bos
                    }],
                    swings: vec![swing(95, 1990.0, false)],
                    ..Default::default()
                },
                Side::Buy,
                2010.0
            ),
            0.1,
            0.0,
            120,
            0.25,
            6.0
        ),
        Err(Refusal::OutsideBand)
    );
}

#[test]
fn level_stop_uses_the_nearest_protective_level_of_the_chosen_kinds() {
    // Buy at 2010: S/R zone 2005-2006 (stop beyond its low edge), previous day
    // low 2001, session low 2003, a gap 2007-2008, and a zone 2009.6-2009.9
    // too close to protect with a 0.5 ATR floor (its stop would be 0.6 away).
    let m = Markup {
        levels: vec![zone(2005.0, 2006.0), zone(2009.6, 2009.9)],
        periods: vec![period(false, 2030.0, 2001.0)],
        sessions: vec![session(2025.0, 2003.0)],
        gaps: vec![gap(2007.0, 2008.0)],
        ..Default::default()
    };
    let c = ctx(&m, Side::Buy, 2010.0);
    // sr only, floor 0.5 ATR (1.0): 2009.6-0.2=2009.4 is 0.6 away (skipped), 2005-0.2 = 2004.8
    assert!(close(
        level_stop(&c, &[LevelKind::Sr], 0.1, 0.0, 0.5, 6.0).unwrap(),
        2004.8
    ));
    // period + session: the session low 2003 is nearer than the day low 2001
    assert!(close(
        level_stop(
            &c,
            &[LevelKind::Period, LevelKind::Session],
            0.1,
            0.0,
            0.5,
            6.0
        )
        .unwrap(),
        2002.8
    ));
    // fvg: beyond the gap's low edge
    assert!(close(
        level_stop(&c, &[LevelKind::Fvg], 0.1, 0.0, 0.5, 6.0).unwrap(),
        2006.8
    ));
    // a sell takes levels above: the previous day's middle 2015.5
    assert!(close(
        level_stop(
            &ctx(&m, Side::Sell, 2010.0),
            &[LevelKind::Period],
            0.1,
            0.0,
            0.5,
            6.0
        )
        .unwrap(),
        2015.7
    ));
    // the session high 2025 is 7.6 ATR away, past a 6 ATR ceiling
    assert_eq!(
        level_stop(
            &ctx(&m, Side::Sell, 2010.0),
            &[LevelKind::Session],
            0.1,
            0.0,
            0.5,
            6.0
        ),
        Err(Refusal::OutsideBand)
    );
    // nothing of that kind at all
    assert_eq!(
        level_stop(&c, &[LevelKind::Swing], 0.1, 0.0, 0.5, 6.0),
        Err(Refusal::NoStructure)
    );
}

#[test]
fn structure_break_stop_goes_beyond_the_low_the_break_started_from() {
    // Swing lows 2000 (bar 60) and 2004 (bar 85), a bullish BOS on bar 92,
    // then a newer higher low 2008 (bar 96). The protected low is 2004: the
    // low before the break; the newer low does not move it until a new break.
    let m = Markup {
        swings: vec![
            swing(60, 2000.0, false),
            swing(85, 2004.0, false),
            swing(88, 2012.0, true),
            swing(96, 2008.0, false),
        ],
        structure: vec![StructureEvent {
            index: 92,
            time: 92 * H1,
            price: 2012.0,
            bullish: true,
            kind: StructureKind::Bos,
        }],
        ..Default::default()
    };
    let c = ctx(&m, Side::Buy, 2014.0);
    assert!(close(
        structure_break_stop(&c, 0.1, 0.0, 120, 0.25, 6.0).unwrap(),
        2003.8
    ));
    // no bearish break: a sell has no structure to stand behind
    assert_eq!(
        structure_break_stop(&ctx(&m, Side::Sell, 2014.0), 0.1, 0.0, 120, 0.25, 6.0),
        Err(Refusal::NoStructure)
    );
    // the break is older than the lookback
    assert_eq!(
        structure_break_stop(&c, 0.1, 0.0, 5, 0.25, 6.0),
        Err(Refusal::NoStructure)
    );
}

#[test]
fn next_level_target_respects_min_r_and_the_buffer() {
    // Buy at 2000 risking 4. Levels above: swing high 2003 (0.75R), S/R zone
    // 2006-2007 (near edge 2006), previous day high 2010, a gap 2012-2013.
    let m = Markup {
        swings: vec![swing(90, 2003.0, true)],
        levels: vec![zone(2006.0, 2007.0)],
        periods: vec![period(false, 2010.0, 1980.0)],
        gaps: vec![gap(2012.0, 2013.0)],
        ..Default::default()
    };
    let c = ctx(&m, Side::Buy, 2000.0);
    let all = [
        LevelKind::Sr,
        LevelKind::Period,
        LevelKind::Session,
        LevelKind::Swing,
        LevelKind::Fvg,
    ];
    // min 1R (4): 2003-0.2 is too near; the zone's near edge 2006 less 0.2 = 2005.8
    assert!(close(
        next_level_target(&c, 4.0, &all, 1.0, 0.1, 0.0, 0.0).unwrap(),
        2005.8
    ));
    // min 1.5R (6): 2005.8 is 5.8 away, not enough; PDH 2010 - 0.2 = 2009.8
    assert!(close(
        next_level_target(&c, 4.0, &all, 1.5, 0.1, 0.0, 0.0).unwrap(),
        2009.8
    ));
    // a buffer in pips: the gap's near edge 2012 less 5 pips
    assert!(close(
        next_level_target(&c, 4.0, &[LevelKind::Fvg], 1.0, 0.0, 5.0, 0.0).unwrap(),
        2011.5
    ));
    // a sell finds levels below: the previous day's middle 1995 (+0.2) is 1.2R
    assert!(close(
        next_level_target(&ctx(&m, Side::Sell, 2000.0), 4.0, &all, 1.0, 0.1, 0.0, 0.0).unwrap(),
        1995.2
    ));
    // a 2R minimum passes it for the low 1980
    assert!(close(
        next_level_target(&ctx(&m, Side::Sell, 2000.0), 4.0, &all, 2.0, 0.1, 0.0, 0.0).unwrap(),
        1980.2
    ));
    // the minimum is measured after the buffer: 1995 is exactly 1.25R, 1995.2 is not
    assert!(close(
        next_level_target(
            &ctx(&m, Side::Sell, 2000.0),
            4.0,
            &[LevelKind::Period],
            1.25,
            0.1,
            0.0,
            0.0
        )
        .unwrap(),
        1980.2
    ));
}

#[test]
fn no_level_skips_the_trade_unless_a_fallback_is_set() {
    let m = Markup {
        swings: vec![swing(90, 2003.0, true)],
        ..Default::default()
    };
    let c = ctx(&m, Side::Buy, 2000.0);
    assert_eq!(
        next_level_target(&c, 4.0, &[LevelKind::Swing], 1.0, 0.1, 0.0, 0.0),
        Err(Refusal::NoTarget)
    );
    assert!(close(
        next_level_target(&c, 4.0, &[LevelKind::Swing], 1.0, 0.1, 0.0, 2.0).unwrap(),
        2008.0
    ));
    assert_eq!(
        next_level_target(&c, 0.0, &[LevelKind::Swing], 1.0, 0.1, 0.0, 2.0),
        Err(Refusal::NoTarget)
    );
}

#[test]
fn a_current_period_level_is_never_a_stop_or_target() {
    // Owner rule: always the previous day, week and month. A running period
    // (as an older engine's JSON may still carry) gives no level at all.
    let today = period(true, 2010.0, 1990.0);
    let m = Markup {
        periods: vec![today.clone()],
        ..Default::default()
    };
    let c = ctx(&m, Side::Buy, 1996.0);
    assert_eq!(
        next_level_target(&c, 2.0, &[LevelKind::Period], 1.0, 0.0, 0.0, 0.0),
        Err(Refusal::NoTarget)
    );
    assert_eq!(
        level_stop(&c, &[LevelKind::Period], 0.1, 0.0, 0.25, 6.0),
        Err(Refusal::NoStructure)
    );
    // With yesterday's range beside it, only yesterday's levels are used:
    // PDH 2020 (not today's 2010), PDM 2005 is under 1R, PDL 1985 for the stop.
    let m = Markup {
        periods: vec![today, period(false, 2020.0, 1990.0)],
        ..Default::default()
    };
    let c = ctx(&m, Side::Buy, 1996.0);
    assert!(close(
        next_level_target(&c, 2.0, &[LevelKind::Period], 5.0, 0.0, 0.0, 0.0).unwrap(),
        2020.0
    ));
    assert!(close(
        next_level_target(&c, 2.0, &[LevelKind::Period], 1.0, 0.0, 0.0, 0.0).unwrap(),
        2005.0
    ));
    assert!(close(
        level_stop(&c, &[LevelKind::Period], 0.1, 0.0, 0.25, 6.0).unwrap(),
        1989.8
    ));
}

#[test]
fn target_mode_json_and_validation() {
    let t: TargetMode = serde_json::from_str(r#"{"mode":"next_level"}"#).unwrap();
    assert_eq!(
        t,
        TargetMode::NextLevel {
            kinds: default_target_kinds(),
            min_r: 1.0,
            buffer_atr: 0.1,
            buffer_pips: 0.0,
            fallback_r: 0.0
        }
    );
    assert!(t.validate().is_ok());
    let t: TargetMode = serde_json::from_str(
        r#"{"mode":"next_level","kinds":["fvg","sr"],"min_r":1.5,"fallback_r":2}"#,
    )
    .unwrap();
    assert!(
        matches!(&t, TargetMode::NextLevel { kinds, min_r, fallback_r, .. } if kinds == &vec![LevelKind::Fvg, LevelKind::Sr] && *min_r == 1.5 && *fallback_r == 2.0)
    );
    assert_eq!(
        serde_json::from_str::<TargetMode>(r#"{"mode":"r_multiple","r":3}"#).unwrap(),
        TargetMode::RMultiple { r: 3.0 }
    );
    assert!(TargetMode::RMultiple { r: 0.0 }.validate().is_err());
    assert!(
        TargetMode::NextLevel {
            kinds: vec![],
            min_r: 1.0,
            buffer_atr: 0.1,
            buffer_pips: 0.0,
            fallback_r: 0.0
        }
        .validate()
        .is_err()
    );
    assert!(
        TargetMode::NextLevel {
            kinds: default_target_kinds(),
            min_r: -1.0,
            buffer_atr: 0.1,
            buffer_pips: 0.0,
            fallback_r: 0.0
        }
        .validate()
        .is_err()
    );
    assert!(
        serde_json::from_str::<TargetMode>(r#"{"mode":"ladder","levels":2}"#).is_err(),
        "no ladder: one broker TP per trade"
    );
}
