use super::*;
use crate::markup::Bias;
use crate::markup::levels::Level;
use crate::markup::periods::{Period, PeriodLevel};
use crate::markup::sessions::SessionRange;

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
fn markup(direction: &str) -> Markup {
    Markup {
        symbol: "XAUUSD".into(),
        timeframe: "M15".into(),
        atr: 2.0,
        swings: vec![],
        trend_lines: vec![],
        levels: vec![],
        gaps: vec![],
        structure: vec![],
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
/// M15 bars climbing (or falling) steadily from 2000.
fn trend(n: usize, step: f64) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let c = 2000.0 + step * i as f64;
            bar(
                i as i64 * 900,
                c - step,
                c.max(c - step) + 0.5,
                c.min(c - step) - 0.5,
                c,
            )
        })
        .collect()
}
fn check(c: &Confirmation, side: Side, bars: &[Bar], m: &Markup) -> bool {
    let spec = SymbolSpec::xauusd();
    let at = |_: &[Bar]| markup("bullish");
    passes(
        c,
        side,
        &Inputs {
            bars,
            markup: m,
            spec: &spec,
            timeframe: Timeframe::M15,
            server_offset: 0,
            markup_at: &at,
        },
    )
}

#[test]
fn ema_trend_trades_only_with_the_ema_order_on_its_own_timeframe() {
    let up = trend(400, 0.5);
    let c = Confirmation::EmaTrend {
        fast: 9,
        slow: 21,
        timeframe: String::new(),
    };
    assert!(check(&c, Side::Buy, &up, &markup("")));
    assert!(!check(&c, Side::Sell, &up, &markup("")));
    // H1 built from the M15 bars (100 H1 bars): still up
    let h1 = Confirmation::EmaTrend {
        fast: 9,
        slow: 21,
        timeframe: "H1".into(),
    };
    assert!(check(&h1, Side::Buy, &up, &markup("")));
    // too little history to measure: refuses
    assert!(!check(&c, Side::Buy, &up[..30], &markup("")));
    assert!(c.validate(Timeframe::M15).is_ok());
    assert!(
        Confirmation::EmaTrend {
            fast: 21,
            slow: 9,
            timeframe: String::new()
        }
        .validate(Timeframe::M15)
        .is_err()
    );
    assert!(
        Confirmation::EmaTrend {
            fast: 9,
            slow: 21,
            timeframe: "M5".into()
        }
        .validate(Timeframe::M15)
        .is_err(),
        "lower timeframe"
    );
}

#[test]
fn resample_cuts_on_the_broker_clock_and_drops_an_unfinished_bucket() {
    let bars = trend(10, 1.0); // 10 x M15 from 00:00
    let h1 = resample(&bars, Timeframe::M15, Timeframe::H1, 0);
    assert_eq!(h1.len(), 2, "the third hour has only two of its four bars");
    assert_eq!((h1[0].open, h1[0].close), (bars[0].open, bars[3].close));
    // a UTC+3 broker's H4 starts at 21:00 UTC; bars from 00:00 UTC sit in the 21:00 bucket
    let h4 = resample(&trend(32, 1.0), Timeframe::M15, Timeframe::H4, 3 * 3600);
    assert_eq!(h4[0].time, -3 * 3600);
}

#[test]
fn rsi_band_mirrors_for_sells() {
    let up = trend(100, 0.5);
    let c = Confirmation::Rsi {
        period: 14,
        min: 60.0,
        max: 100.0,
        mirror: true,
    };
    assert!(check(&c, Side::Buy, &up, &markup("")));
    assert!(
        !check(&c, Side::Sell, &up, &markup("")),
        "a sell needs RSI 0..40"
    );
    let down = trend(100, -0.5);
    assert!(check(&c, Side::Sell, &down, &markup("")));
    let plain = Confirmation::Rsi {
        period: 14,
        min: 60.0,
        max: 100.0,
        mirror: false,
    };
    assert!(check(&plain, Side::Sell, &up, &markup("")));
    assert!(
        Confirmation::Rsi {
            period: 14,
            min: 70.0,
            max: 30.0,
            mirror: true
        }
        .validate(Timeframe::M15)
        .is_err()
    );
}

#[test]
fn atr_band_in_pips() {
    let bars = trend(40, 0.5); // true range 1.5 = 15 pips on gold
    let inside = Confirmation::AtrBand {
        period: 14,
        min_pips: 10.0,
        max_pips: 20.0,
    };
    assert!(check(&inside, Side::Buy, &bars, &markup("")));
    assert!(!check(
        &Confirmation::AtrBand {
            period: 14,
            min_pips: 16.0,
            max_pips: 0.0
        },
        Side::Buy,
        &bars,
        &markup("")
    ));
    assert!(!check(
        &Confirmation::AtrBand {
            period: 14,
            min_pips: 0.0,
            max_pips: 14.0
        },
        Side::Buy,
        &bars,
        &markup("")
    ));
    assert!(
        Confirmation::AtrBand {
            period: 14,
            min_pips: 20.0,
            max_pips: 10.0
        }
        .validate(Timeframe::M15)
        .is_err()
    );
}

#[test]
fn htf_bias_reads_the_higher_timeframe_markup() {
    let bars = trend(400, 0.5);
    let c = Confirmation::HtfBias {
        timeframe: "H1".into(),
    };
    // the test's markup_at always says bullish
    assert!(check(&c, Side::Buy, &bars, &markup("bearish")));
    assert!(!check(&c, Side::Sell, &bars, &markup("bearish")));
    assert!(
        !check(&c, Side::Buy, &bars[..40], &markup("")),
        "10 H1 bars are too few"
    );
    assert!(
        Confirmation::HtfBias {
            timeframe: String::new()
        }
        .validate(Timeframe::M15)
        .is_err()
    );
}

fn pd(high: f64, low: f64, current: bool) -> PeriodLevel {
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

#[test]
fn near_level_of_each_kind() {
    let bars = vec![
        bar(0, 2000.0, 2001.0, 1999.0, 2000.5),
        bar(900, 2000.5, 2002.0, 2000.0, 2001.5),
    ];
    let mut m = markup("");
    m.periods = vec![pd(2005.0, 1950.0, false), pd(2002.5, 1990.0, true)];
    let near = |kind, max_atr| Confirmation::NearLevel {
        levels: kind,
        max_atr,
    };
    // PDH 2005 is 3.0 above the bar's 2002 high: 1.5 ATR (ATR 2); the current day's is ignored
    assert!(!check(
        &near(LevelKind::PeriodLevels, 1.0),
        Side::Buy,
        &bars,
        &m
    ));
    assert!(check(
        &near(LevelKind::PeriodLevels, 1.5),
        Side::Buy,
        &bars,
        &m
    ));
    m.levels = vec![Level {
        price: 1998.0,
        lo: 1997.5,
        hi: 1998.5,
        touches: 2,
        last_index: 0,
        first_time: 0,
        last_time: 0,
        kind: "support".into(),
        score: 1.0,
    }];
    assert!(
        check(&near(LevelKind::SrLevels, 1.0), Side::Buy, &bars, &m),
        "zone top 1998.5 is 1.5 under the low 2000"
    );
    assert!(!check(
        &near(LevelKind::SrLevels, 0.5),
        Side::Buy,
        &bars,
        &m
    ));
    m.sessions = vec![SessionRange {
        name: "Asia".into(),
        start: 0,
        end: 0,
        high: 2003.0,
        low: 1995.0,
        high_time: 0,
        low_time: 0,
        open: false,
        high_taken: false,
        low_taken: false,
    }];
    assert!(check(&near(LevelKind::Session, 0.5), Side::Buy, &bars, &m));
    assert!(!check(&near(LevelKind::Session, 0.4), Side::Buy, &bars, &m));
}

#[test]
fn away_from_level_wants_room_ahead() {
    let bars = vec![
        bar(0, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(900, 2000.0, 2001.0, 1999.0, 2000.0),
    ];
    let mut m = markup("");
    m.periods = vec![pd(2003.0, 1980.0, false)]; // PDH 3 above (1.5 ATR), PDM 1991.5 below
    let c = Confirmation::AwayFromLevel { max_atr: 1.0 };
    assert!(check(&c, Side::Buy, &bars, &m));
    assert!(
        !check(
            &Confirmation::AwayFromLevel { max_atr: 2.0 },
            Side::Buy,
            &bars,
            &m
        ),
        "PDH within 2 ATR ahead"
    );
    assert!(
        check(
            &Confirmation::AwayFromLevel { max_atr: 2.0 },
            Side::Sell,
            &bars,
            &m
        ),
        "nothing within 4.0 below"
    );
    assert!(
        Confirmation::AwayFromLevel { max_atr: 0.0 }
            .validate(Timeframe::M15)
            .is_err()
    );
    // A running day's high 1 above would block, if it counted; it never does.
    m.periods.push(pd(2001.0, 1999.5, true));
    assert!(
        check(&c, Side::Buy, &bars, &m),
        "the current day is not a level"
    );
}

#[test]
fn candle_patterns() {
    let m = markup("");
    let engulf = vec![
        bar(0, 2001.0, 2001.5, 1999.5, 2000.0),
        bar(900, 1999.8, 2002.0, 1999.5, 2001.5),
    ];
    let c = Confirmation::Candle {
        pattern: CandlePattern::Engulfing,
    };
    assert!(check(&c, Side::Buy, &engulf, &m));
    assert!(!check(&c, Side::Sell, &engulf, &m));
    let pin = vec![
        bar(0, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(900, 2000.0, 2000.3, 1997.0, 2000.2),
    ];
    let c = Confirmation::Candle {
        pattern: CandlePattern::PinBar,
    };
    assert!(check(&c, Side::Buy, &pin, &m));
    assert!(!check(&c, Side::Sell, &pin, &m));
    let inside = vec![
        bar(0, 2000.0, 2005.0, 1995.0, 2001.0),
        bar(900, 2001.0, 2003.0, 1998.0, 2002.0),
        bar(1800, 2002.0, 2004.0, 2001.0, 2003.5),
    ];
    let c = Confirmation::Candle {
        pattern: CandlePattern::InsideBarBreak,
    };
    assert!(check(&c, Side::Buy, &inside, &m));
    assert!(!check(&c, Side::Sell, &inside, &m));
    // Strong close: decisive displacement candle closing near its high/low
    let strong_buy = vec![
        bar(0, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(900, 2000.0, 2004.2, 1999.8, 2003.8),
    ];
    let strong_sell = vec![
        bar(0, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(900, 2004.0, 2004.2, 1999.8, 2000.2),
    ];
    let weak_wick = vec![
        bar(0, 2000.0, 2001.0, 1999.0, 2000.0),
        bar(900, 2000.0, 2006.0, 1999.5, 2002.0),
    ];
    let c = Confirmation::Candle {
        pattern: CandlePattern::StrongClose,
    };
    assert!(check(&c, Side::Buy, &strong_buy, &m));
    assert!(!check(&c, Side::Sell, &strong_buy, &m));
    assert!(check(&c, Side::Sell, &strong_sell, &m));
    assert!(!check(&c, Side::Buy, &strong_sell, &m));
    assert!(
        !check(&c, Side::Buy, &weak_wick, &m),
        "long upper wick against the buy fails strong_close"
    );
}

#[test]
fn confirmations_round_trip_as_tagged_json() {
    let all = vec![
        Confirmation::EmaTrend {
            fast: 20,
            slow: 50,
            timeframe: "H1".into(),
        },
        Confirmation::Rsi {
            period: 14,
            min: 50.0,
            max: 70.0,
            mirror: true,
        },
        Confirmation::AtrBand {
            period: 14,
            min_pips: 10.0,
            max_pips: 60.0,
        },
        Confirmation::HtfBias {
            timeframe: "H4".into(),
        },
        Confirmation::NearLevel {
            levels: LevelKind::PeriodLevels,
            max_atr: 0.5,
        },
        Confirmation::AwayFromLevel { max_atr: 1.0 },
        Confirmation::Candle {
            pattern: CandlePattern::PinBar,
        },
    ];
    let json = serde_json::to_string(&all).unwrap();
    assert!(
        json.contains(r#"{"kind":"near_level","levels":"period_levels","max_atr":0.5}"#),
        "{json}"
    );
    let back: Vec<Confirmation> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, all);
    let rsi: Confirmation = serde_json::from_str(r#"{"kind":"rsi","min":40,"max":60}"#).unwrap();
    assert_eq!(
        rsi,
        Confirmation::Rsi {
            period: 14,
            min: 40.0,
            max: 60.0,
            mirror: true
        }
    );
}

#[test]
fn rsi_series_matches_rsi_and_divergence_reads_a_fading_second_top() {
    use crate::model::{Bar as B, Side as S};
    let closes: Vec<f64> = (0..60)
        .map(|i| 100.0 + (i as f64 * 0.7).sin() * 3.0 + i as f64 * 0.1)
        .collect();
    let series = rsi_series(&closes, 14);
    for i in [20usize, 40, 59] {
        assert!((series[i].unwrap() - rsi(&closes[..=i], 14).unwrap()).abs() < 1e-9);
    }
    // A strong run to 110, a pullback, then a slow grind back to 110.2: price level, momentum weaker.
    let mut p: Vec<f64> = (0..30).map(|i| 88.0 + i as f64 * 0.2).collect();
    p.extend((0..10).map(|i| 94.0 + i as f64 * 1.6)); // fast leg to ~110
    p.extend((0..10).map(|i| 110.0 - i as f64 * 0.8)); // pullback
    p.extend((0..14).map(|i| 102.0 + i as f64 * 0.63)); // slow leg to ~110.2
    let bars: Vec<B> = p
        .iter()
        .enumerate()
        .map(|(i, &c)| B {
            time: i as i64 * 3600,
            open: c - 0.1,
            high: c + 0.2,
            low: c - 0.3,
            close: c,
            volume: 1.0,
        })
        .collect();
    assert!(
        divergence(&bars, S::Sell, 14, 40, 10, 0.6),
        "bearish divergence at the second top"
    );
    assert!(!divergence(&bars, S::Buy, 14, 40, 10, 0.6));
}

#[test]
fn when_near_gates_only_near_selected_zones_including_fvg_and_period_levels() {
    use crate::markup::gaps::FairValueGap;
    use crate::markup::periods::{Period, PeriodLevel};

    let c = Confirmation::WhenNear {
        zones: vec![LevelKind::PeriodLevels, LevelKind::Fvg],
        max_atr: 0.75,
        require: Box::new(Confirmation::Candle {
            pattern: CandlePattern::StrongClose,
        }),
    };
    assert!(c.validate(Timeframe::H1).is_ok());

    let prev = Bar {
        time: 0,
        open: 100.0,
        high: 102.0,
        low: 99.0,
        close: 101.0,
        volume: 10.0,
    };
    let weak = Bar {
        time: 3600,
        open: 100.0,
        high: 106.0,
        low: 100.0,
        close: 102.0,
        volume: 10.0,
    };
    let strong = Bar {
        time: 3600,
        open: 100.0,
        high: 108.0,
        low: 99.5,
        close: 107.5,
        volume: 10.0,
    };

    // 1. Far from any period level or FVG -> passes freely even with a weak candle.
    let mut m = markup("bullish");
    m.atr = 10.0;
    m.periods.push(PeriodLevel {
        period: Period::Day,
        current: false,
        start: 0,
        end: 86_400,
        high: 150.0,
        low: 50.0,
        mid: 130.0,
        high_taken: false,
        low_taken: false,
    });
    assert!(
        check(&c, Side::Buy, &[prev, weak], &m),
        "open space passes freely"
    );

    // 2. Near previous day's mid (105.0, within 0.75 * 10 = 7.5) -> weak candle blocked, strong close passes.
    m.periods[0].mid = 105.0;
    assert!(
        !check(&c, Side::Buy, &[prev, weak], &m),
        "near period mid: weak candle must wait for confirmation"
    );
    assert!(
        check(&c, Side::Buy, &[prev, strong], &m),
        "near period mid: strong close confirms"
    );

    // 3. Far from period levels, but near an active FVG -> weak candle blocked, strong close passes.
    m.periods.clear();
    m.gaps.push(FairValueGap {
        formed_at: 0,
        active_from: 0,
        lo: 108.0,
        hi: 112.0,
        bullish: false,
        inverted: false,
        fill_fraction: 0.0,
    });
    assert!(
        !check(&c, Side::Buy, &[prev, weak], &m),
        "near FVG: weak candle blocked"
    );
    assert!(
        check(&c, Side::Buy, &[prev, strong], &m),
        "near FVG: strong close confirms"
    );

    // 4. Standalone NearLevel with Fvg also works.
    let near_fvg = Confirmation::NearLevel {
        levels: LevelKind::Fvg,
        max_atr: 0.5,
    };
    assert!(near_fvg.validate(Timeframe::M15).is_ok());
    assert!(check(&near_fvg, Side::Buy, &[prev, weak], &m));
}

#[test]
fn any_of_flexible_or_group_validates_and_evaluates() {
    let group = Confirmation::AnyOf {
        min_pass: 1,
        checks: vec![
            Confirmation::Candle {
                pattern: CandlePattern::StrongClose,
            },
            Confirmation::Candle {
                pattern: CandlePattern::PinBar,
            },
        ],
    };
    assert!(group.validate(Timeframe::H1).is_ok());

    let m = markup("bullish");
    let prev = Bar {
        time: 0,
        open: 100.0,
        high: 102.0,
        low: 99.0,
        close: 101.0,
        volume: 10.0,
    };
    let pin = Bar {
        time: 3600,
        open: 109.0,
        high: 110.0,
        low: 100.0,
        close: 109.5,
        volume: 10.0,
    };
    assert!(
        check(&group, Side::Buy, &[prev, pin], &m),
        "PinBar satisfies AnyOf(1)"
    );
    let doji = Bar {
        time: 3600,
        open: 104.0,
        high: 110.0,
        low: 100.0,
        close: 104.2,
        volume: 10.0,
    };
    assert!(
        !check(&group, Side::Buy, &[prev, doji], &m),
        "neither StrongClose nor PinBar"
    );

    assert!(
        Confirmation::AnyOf {
            min_pass: 3,
            checks: vec![
                Confirmation::Candle {
                    pattern: CandlePattern::StrongClose
                },
                Confirmation::Candle {
                    pattern: CandlePattern::PinBar
                }
            ]
        }
        .validate(Timeframe::H1)
        .is_err()
    );
    assert!(
        Confirmation::AnyOf {
            min_pass: 1,
            checks: vec![Confirmation::Candle {
                pattern: CandlePattern::StrongClose
            }]
        }
        .validate(Timeframe::H1)
        .is_err()
    );
}

#[test]
fn away_from_opposing_fvg_blocks_unmitigated_roadblock_only() {
    let mut m = markup("bullish");
    m.atr = 2.0;
    // Unmitigated bearish FVG sitting 1.5 price units (0.75 ATR) above close=100.
    m.gaps.push(crate::markup::gaps::FairValueGap {
        formed_at: 0,
        active_from: 0,
        lo: 101.5,
        hi: 103.0,
        bullish: false,
        inverted: false,
        fill_fraction: 0.0,
    });
    let bar = Bar {
        time: 3600,
        open: 99.5,
        high: 100.5,
        low: 99.0,
        close: 100.0,
        volume: 10.0,
    };
    let c = Confirmation::AwayFromOpposingFvg {
        max_atr: 1.5,
        timeframe: String::new(),
    };
    assert!(c.validate(Timeframe::H1).is_ok());
    assert!(
        !check(&c, Side::Buy, &[bar], &m),
        "opposing bearish FVG ahead blocks Buy"
    );
    assert!(
        check(&c, Side::Sell, &[bar], &m),
        "same-side bearish FVG does not block Sell"
    );
    // Once mitigated (fill_fraction == 1.0), roadblock clears.
    m.gaps[0].fill_fraction = 1.0;
    assert!(check(&c, Side::Buy, &[bar], &m));
}

#[test]
fn full_engulfing_requires_close_beyond_prior_full_high_or_low() {
    let m = markup("bullish");
    let prev_bear = Bar {
        time: 0,
        open: 101.0,
        high: 103.0,
        low: 99.0,
        close: 100.0,
        volume: 10.0,
    };
    // Engulfs body (101.5 > 101.0) but fails to close above prior high (103.0).
    let body_only = Bar {
        time: 3600,
        open: 99.5,
        high: 103.5,
        low: 99.0,
        close: 101.5,
        volume: 10.0,
    };
    // Closes strictly above prior high (103.2 > 103.0).
    let full = Bar {
        time: 3600,
        open: 99.5,
        high: 103.5,
        low: 99.0,
        close: 103.2,
        volume: 10.0,
    };
    let c = Confirmation::Candle {
        pattern: CandlePattern::FullEngulfing,
    };
    assert!(!check(&c, Side::Buy, &[prev_bear, body_only], &m));
    assert!(check(&c, Side::Buy, &[prev_bear, full], &m));
}

#[test]
fn candle_science_bias_reads_sweeps_breaks_and_double_sweeps() {
    let prev = Bar {
        time: 0,
        open: 100.0,
        high: 105.0,
        low: 95.0,
        close: 102.0,
        volume: 10.0,
    };
    // Swept low (93 < 95) and closed back above (98 > 95) -> Buy.
    let bull_sweep = Bar {
        time: 86_400,
        open: 99.0,
        high: 101.0,
        low: 93.0,
        close: 98.0,
        volume: 10.0,
    };
    assert_eq!(candle_science_bias(&prev, &bull_sweep), Some(Side::Buy));
    // Closed below prior low (94 < 95) -> Sell.
    let bear_break = Bar {
        time: 86_400,
        open: 99.0,
        high: 100.0,
        low: 93.0,
        close: 94.0,
        volume: 10.0,
    };
    assert_eq!(candle_science_bias(&prev, &bear_break), Some(Side::Sell));
    // Double sweep with dominant lower wick (hammer) -> Buy.
    let hammer_dbl = Bar {
        time: 86_400,
        open: 104.0,
        high: 106.0,
        low: 90.0,
        close: 105.0,
        volume: 10.0,
    };
    assert_eq!(candle_science_bias(&prev, &hammer_dbl), Some(Side::Buy));
    // Balanced double sweep -> None (neutral).
    let doji_dbl = Bar {
        time: 86_400,
        open: 100.0,
        high: 106.0,
        low: 94.0,
        close: 100.0,
        volume: 10.0,
    };
    assert_eq!(candle_science_bias(&prev, &doji_dbl), None);
}
