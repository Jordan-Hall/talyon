//! Every study the apps offer: its name, what it shows, its usual settings and
//! how each line is drawn. Apps list and draw from this rather than keep their own.
use crate::{Bar, StudyOutput, StudySpec, compute_bundle, validate_bars};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StudyInfo {
    /// The name saved in a member's chart settings. Never changes.
    pub key: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub group: &'static str,
    pub pane: &'static str,
    pub spec: Value,
    /// How each line is drawn, in order: main, signal, upper, lower, middle,
    /// cloud_a, cloud_b, trend (coloured by `flags`), dots (likewise), histogram, mark_up, mark_down.
    pub roles: &'static [&'static str],
    /// Dashed reference levels, for studies in a pane of their own.
    pub levels: &'static [f64],
    /// The pane's fixed scale. None fits what is on screen.
    pub range: Option<[f64; 2]>,
    /// Needs volume, which on a CFD is the number of price changes.
    pub volume: bool,
    /// Offered as a new choice. One that is not is still drawn where it was saved.
    pub listed: bool,
}

pub fn catalogue() -> Vec<StudyInfo> {
    let s = |key, name, about, group, pane, spec, roles| StudyInfo {
        key,
        name,
        about,
        group,
        pane,
        spec,
        roles,
        levels: &[],
        range: None,
        volume: false,
        listed: true,
    };
    let band: &'static [&'static str] = &["middle", "upper", "lower"];
    let marks: &'static [&'static str] = &["mark_up", "mark_down"];
    vec![
        s(
            "supertrend",
            "Supertrend",
            "Follows the trend and changes side when price crosses it",
            "Trend",
            "price",
            json!({"kind":"super_trend","period":10,"multiplier":3.0}),
            &["trend"],
        ),
        s(
            "chandelier",
            "Chandelier exit",
            "A trailing stop three ATRs from the best price of 22 candles",
            "Trend",
            "price",
            json!({"kind":"chandelier","period":22,"multiplier":3.0}),
            &["trend"],
        ),
        s(
            "psar",
            "Parabolic SAR",
            "Dots that trail price and change side when it turns",
            "Trend",
            "price",
            json!({"kind":"parabolic_sar","step":0.02,"max_step":0.2}),
            &["dots"],
        ),
        s(
            "ichimoku",
            "Ichimoku cloud",
            "Trend, momentum and support in one",
            "Trend",
            "price",
            json!({"kind":"ichimoku","tenkan":9,"kijun":26,"senkou_b":52}),
            &["main", "signal", "cloud_a", "cloud_b", "middle"],
        ),
        s(
            "linreg",
            "Regression channel",
            "The straight line through the last 100 closes, two deviations either side",
            "Trend",
            "price",
            json!({"kind":"regression","period":100,"deviations":2.0}),
            band,
        ),
        s(
            "hma",
            "Hull average 21",
            "A moving average with less delay",
            "Trend",
            "price",
            json!({"kind":"hma","period":21}),
            &["main"],
        ),
        StudyInfo {
            levels: &[25.0],
            range: Some([0.0, 100.0]),
            ..s(
                "adx",
                "ADX 14",
                "How strong the trend is, whichever way it goes",
                "Trend",
                "sub",
                json!({"kind":"adx","period":14}),
                &["main", "upper", "lower"],
            )
        },
        s(
            "keltner",
            "Keltner channel",
            "An average with bands one and a half ATRs away",
            "Bands",
            "price",
            json!({"kind":"keltner","period":20,"multiplier":1.5}),
            band,
        ),
        s(
            "donchian",
            "Donchian channel",
            "The highest high and lowest low of 20 candles",
            "Bands",
            "price",
            json!({"kind":"donchian","period":20}),
            band,
        ),
        s(
            "atr",
            "ATR 14",
            "How far price moves in a candle",
            "Bands",
            "sub",
            json!({"kind":"atr","period":14}),
            &["main"],
        ),
        StudyInfo {
            levels: &[0.0],
            ..s(
                "squeeze",
                "Squeeze momentum",
                "Momentum as price comes out of a quiet spell",
                "Bands",
                "sub",
                json!({"kind":"squeeze","bb_period":20,"bb_mult":2.0,"kc_period":20,"kc_mult":1.5}),
                &["histogram"],
            )
        },
        StudyInfo {
            levels: &[20.0, 80.0],
            range: Some([0.0, 100.0]),
            ..s(
                "stoch",
                "Stochastic 14",
                "Where price closed in its recent range",
                "Momentum",
                "sub",
                json!({"kind":"stochastic","k_period":14,"d_period":3,"smooth":3}),
                &["main", "signal"],
            )
        },
        StudyInfo {
            levels: &[20.0, 80.0],
            range: Some([0.0, 100.0]),
            ..s(
                "stochrsi",
                "Stochastic RSI",
                "Where RSI is in its own recent range",
                "Momentum",
                "sub",
                json!({"kind":"stoch_rsi","rsi_period":14,"stoch_period":14,"k_smooth":3,"d_smooth":3}),
                &["main", "signal"],
            )
        },
        StudyInfo {
            levels: &[0.0],
            ..s(
                "awesome",
                "Awesome oscillator",
                "A fast average of mid prices less a slow one",
                "Momentum",
                "sub",
                json!({"kind":"awesome"}),
                &["histogram"],
            )
        },
        StudyInfo {
            levels: &[0.0],
            ..s(
                "accelerator",
                "Accelerator oscillator",
                "Whether momentum is speeding up or slowing",
                "Momentum",
                "sub",
                json!({"kind":"accelerator"}),
                &["histogram"],
            )
        },
        StudyInfo {
            levels: &[-100.0, 100.0],
            ..s(
                "cci",
                "CCI 20",
                "How far price is from its usual level",
                "Momentum",
                "sub",
                json!({"kind":"cci","period":20}),
                &["main"],
            )
        },
        StudyInfo {
            levels: &[-80.0, -20.0],
            range: Some([-100.0, 0.0]),
            ..s(
                "willr",
                "Williams %R 14",
                "How near price is to the top of its range",
                "Momentum",
                "sub",
                json!({"kind":"williams_r","period":14}),
                &["main"],
            )
        },
        s(
            "divergence",
            "RSI divergence",
            "Price makes a new swing that RSI does not. Marked once the swing is confirmed",
            "Momentum",
            "price",
            json!({"kind":"rsi_divergence","period":14,"width":5}),
            marks,
        ),
        StudyInfo {
            volume: true,
            levels: &[20.0, 80.0],
            range: Some([0.0, 100.0]),
            ..s(
                "mfi",
                "Money flow index 14",
                "RSI weighted by volume",
                "Volume",
                "sub",
                json!({"kind":"mfi","period":14}),
                &["main"],
            )
        },
        StudyInfo {
            volume: true,
            levels: &[0.0],
            ..s(
                "cmf",
                "Chaikin money flow 20",
                "Whether volume came near the top or bottom of candles",
                "Volume",
                "sub",
                json!({"kind":"cmf","period":20}),
                &["main"],
            )
        },
        StudyInfo {
            volume: true,
            ..s(
                "obv",
                "On-balance volume",
                "Volume added on rising closes and taken off on falling ones",
                "Volume",
                "sub",
                json!({"kind":"obv"}),
                &["main"],
            )
        },
        StudyInfo {
            volume: true,
            listed: false,
            ..s(
                "cvd",
                "Candle delta",
                "Buying less selling, estimated from candles",
                "Volume",
                "sub",
                json!({"kind":"cvd"}),
                &["main"],
            )
        },
        s(
            "pivots",
            "Daily pivots",
            "Levels worked out from the previous day",
            "Levels",
            "price",
            json!({"kind":"pivots","mode":"classic","weekly":false}),
            &["middle", "upper", "upper", "lower", "lower"],
        ),
        s(
            "killzones",
            "Killzones",
            "The London and New York opening hours",
            "Levels",
            "price",
            json!({"kind":"killzones"}),
            &[],
        ),
        s(
            "swing_range",
            "Swing range",
            "The last swing high and low, and the halfway price between them",
            "Structure",
            "price",
            json!({"kind":"swing_range","width":10}),
            &["upper", "lower", "middle"],
        ),
        s(
            "sweeps",
            "Liquidity sweeps",
            "A candle that goes beyond the last swing and closes back inside",
            "Structure",
            "price",
            json!({"kind":"sweeps","width":5}),
            marks,
        ),
        s(
            "equal_levels",
            "Equal highs and lows",
            "Two swings in a row at the same price. Marked once the second is confirmed",
            "Structure",
            "price",
            json!({"kind":"equal_levels","width":5,"tolerance":0.1}),
            marks,
        ),
    ]
}

#[derive(Debug, Clone, Serialize)]
pub struct Drawn {
    #[serde(flatten)]
    pub output: StudyOutput,
    pub key: &'static str,
    pub name: &'static str,
    pub roles: &'static [&'static str],
    pub levels: &'static [f64],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<[f64; 2]>,
    pub volume: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Failed {
    pub index: usize,
    pub error: String,
}

/// Draws each spec on its own, so one this build does not know costs only itself.
/// A spec is a full one, or `{"key": "mfi"}` for the catalogue's usual settings.
pub fn draw(bars: &[Bar], specs: &[Value]) -> Result<(Vec<Drawn>, Vec<Failed>), &'static str> {
    validate_bars(bars)?;
    let all = catalogue();
    let (mut out, mut failed) = (Vec::new(), Vec::new());
    for (index, spec) in specs.iter().enumerate() {
        let full = match spec.get("key").and_then(Value::as_str) {
            Some(key) => match all.iter().find(|i| i.key == key) {
                Some(info) => info.spec.clone(),
                None => {
                    failed.push(Failed {
                        index,
                        error: "unknown study".into(),
                    });
                    continue;
                }
            },
            None => spec.clone(),
        };
        let kind = full
            .get("kind")
            .and_then(Value::as_str)
            .map(wire_kind)
            .unwrap_or_default()
            .to_string();
        let info = all.iter().find(|i| i.spec["kind"] == kind.as_str());
        let one = serde_json::from_value::<StudySpec>(full)
            .map_err(|e| e.to_string())
            .and_then(|s| compute_bundle(bars, &[s]).map_err(str::to_string));
        match one {
            Ok(outputs) => out.extend(outputs.into_iter().map(|output| Drawn {
                key: info.map_or("", |i| i.key),
                name: info.map_or("", |i| i.name),
                roles: info.map_or(&[], |i| i.roles),
                levels: info.map_or(&[], |i| i.levels),
                range: info.and_then(|i| i.range),
                volume: info.is_some_and(|i| i.volume),
                output,
            })),
            Err(error) => failed.push(Failed { index, error }),
        }
    }
    Ok((out, failed))
}

fn wire_kind(kind: &str) -> &str {
    match kind {
        "supertrend" => "super_trend",
        "stoch" => "stochastic",
        k => k,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(n: usize) -> Vec<Bar> {
        let mut seed = 7u64;
        let mut price = 3600.0;
        (0..n)
            .map(|i| {
                let mut next = || {
                    seed = seed
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    (seed >> 33) as f64 / (1u64 << 31) as f64
                };
                let open = price;
                price += (next() - 0.5) * 10.0;
                Bar {
                    time: 1_700_000_000 + i as i64 * 900,
                    open,
                    high: open.max(price) + next() * 4.0,
                    low: open.min(price) - next() * 4.0,
                    close: price,
                    volume: 50.0 + (next() * 100.0).floor(),
                }
            })
            .collect()
    }

    fn keys() -> Vec<Value> {
        catalogue().iter().map(|i| json!({"key": i.key})).collect()
    }

    #[test]
    fn every_study_draws_what_it_says() {
        let (out, failed) = draw(&bars(400), &keys()).unwrap();
        assert!(failed.is_empty(), "{failed:?}");
        assert_eq!(out.len(), catalogue().len());
        for (info, d) in catalogue().iter().zip(&out) {
            assert_eq!(info.key, d.key);
            assert_eq!(info.pane, d.output.pane, "{}", info.key);
            assert_eq!(
                info.roles.len(),
                d.output.lines.len(),
                "{} {:?}",
                info.key,
                d.output.lines.iter().map(|l| &l.name).collect::<Vec<_>>()
            );
            for l in &d.output.lines {
                assert_eq!(l.values.len(), 400, "{}", info.key);
                assert!(
                    l.values.iter().any(Option::is_some),
                    "{} {}",
                    info.key,
                    l.name
                );
                if let Some([lo, hi]) = info.range {
                    assert!(
                        l.values
                            .iter()
                            .flatten()
                            .all(|v| (lo - 1e-9..=hi + 1e-9).contains(v)),
                        "{}",
                        info.key
                    );
                }
            }
            if info.roles.iter().any(|r| *r == "trend" || *r == "dots") {
                assert_eq!(d.output.flags.len(), 400, "{}", info.key);
            }
        }
    }

    #[test]
    fn no_study_changes_a_closed_candle() {
        let all = bars(400);
        let (full, _) = draw(&all, &keys()).unwrap();
        for cut in [120, 211, 333] {
            let (part, _) = draw(&all[..cut], &keys()).unwrap();
            for (p, f) in part.iter().zip(&full) {
                for (a, b) in p.output.lines.iter().zip(&f.output.lines) {
                    // Ichimoku's lagging line is today's close drawn 26 candles back, by definition.
                    if a.name == "chikou" {
                        continue;
                    }
                    assert_eq!(
                        a.values[..cut - 1],
                        b.values[..cut - 1],
                        "{} {}",
                        p.key,
                        a.name
                    );
                }
            }
        }
    }

    #[test]
    fn one_unknown_study_costs_only_itself_and_older_names_still_work() {
        let (out, failed) = draw(
            &bars(100),
            &[
                json!({"kind":"nonsense"}),
                json!({"key":"nope"}),
                json!({"kind":"ema","period":0}),
                json!({"kind":"supertrend","period":10,"multiplier":3.0}),
                json!({"kind":"stoch","k":14,"d":3,"smooth":3}),
                json!({"kind":"pivots","style":"classic"}),
            ],
        )
        .unwrap();
        assert_eq!(
            failed.iter().map(|f| f.index).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert_eq!(
            out.iter().map(|d| d.key).collect::<Vec<_>>(),
            ["supertrend", "stoch", "pivots"]
        );
    }

    #[test]
    fn without_volume_nothing_is_made_up() {
        let mut b = bars(100);
        for x in &mut b {
            x.volume = 0.0;
        }
        let (out, _) = draw(
            &b,
            &[
                json!({"key":"mfi"}),
                json!({"key":"cmf"}),
                json!({"key":"obv"}),
                json!({"key":"cvd"}),
            ],
        )
        .unwrap();
        assert_eq!(out.len(), 4);
        assert!(
            out.iter()
                .all(|d| d.output.lines[0].values.iter().all(Option::is_none))
        );
    }

    #[test]
    fn known_values() {
        let b = |h: f64, l: f64, c: f64, v: f64| Bar {
            time: 0,
            open: c,
            high: h,
            low: l,
            close: c,
            volume: v,
        };
        let x = [b(3., 1., 2., 10.), b(5., 2., 5., 20.), b(5., 1., 1., 30.)];
        assert_eq!(crate::volume::obv(&x), [0.0, 20.0, -10.0]);
        // 0 of 10, all of 20 and minus all of 30, over 60.
        assert!((crate::volume::cmf(&x, 3)[2] + 10.0 / 60.0).abs() < 1e-12);
        // Typical 2, 4, 7/3: up 80, down 70.
        assert!((crate::volume::mfi(&x, 2)[2] - 100.0 * 80.0 / 150.0).abs() < 1e-9);
        let r = crate::trend::regression(&[1., 2., 3., 4.], 4, 2.0);
        assert!((r.mid[3] - 4.0).abs() < 1e-12 && (r.upper[3] - 4.0).abs() < 1e-6);
    }

    #[test]
    fn a_sweep_is_marked_on_its_candle_and_once() {
        let b = |h: f64, c: f64| Bar {
            time: 0,
            open: c,
            high: h,
            low: h - 10.0,
            close: c,
            volume: 1.0,
        };
        // Swing high 20 at 2, confirmed at 4; candle 5 pokes above and closes below; 6 does so again.
        let x = [
            b(15., 14.),
            b(16., 15.),
            b(20., 18.),
            b(17., 16.),
            b(16., 15.),
            b(21., 19.),
            b(22., 19.),
            b(18., 17.),
        ];
        let m = crate::swings::sweeps(&x, 2);
        let at: Vec<usize> = (0..x.len()).filter(|i| m.down[*i].is_finite()).collect();
        assert_eq!(at, [5]);
        // Still forming: not marked yet.
        assert!(
            crate::swings::sweeps(&x[..6], 2)
                .down
                .iter()
                .all(|v| v.is_nan())
        );
    }

    #[test]
    fn keys_are_unique() {
        let mut k: Vec<_> = catalogue().iter().map(|i| i.key).collect();
        k.sort();
        let n = k.len();
        k.dedup();
        assert_eq!(n, k.len());
    }
}
