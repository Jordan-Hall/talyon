//! Pure deterministic alert evaluation for price levels, sloped trendlines,
//! supply/demand/FVG zones, and technical indicator crosses.

use serde::{Deserialize, Serialize};
use talyon_studies::{Bar, StudySpec};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossDirection {
    Up,
    Down,
    Either,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SmartTrigger {
    Above {
        level: f64,
    },
    Below {
        level: f64,
    },
    PriceCross {
        level: f64,
        direction: CrossDirection,
    },
    /// Alert when price crosses a sloped trendline or ray defined by `(t1, p1) -> (t2, p2)`.
    TrendlineCross {
        t1: i64,
        p1: f64,
        t2: i64,
        p2: f64,
        #[serde(default = "d_true")]
        extend_right: bool,
        direction: CrossDirection,
    },
    /// Alert when price enters a zone (FVG, Order Block, or Support/Resistance).
    ZoneTouch {
        lo: f64,
        hi: f64,
        label: String,
    },
    /// Alert when a study value crosses a threshold or a second study (e.g. EMA9 x EMA21, RSI < 30).
    IndicatorCross {
        study_a: StudySpec,
        line_a: String,
        target: IndicatorTarget,
        direction: CrossDirection,
    },
}

fn d_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum IndicatorTarget {
    Level { value: f64 },
    Price,
    Study { study_b: StudySpec, line_b: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartAlert {
    pub id: String,
    pub symbol: String,
    pub timeframe: String,
    pub trigger: SmartTrigger,
    #[serde(default = "d_true")]
    pub one_shot: bool,
    #[serde(default)]
    pub cooldown_ms: i64,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub paused: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EvalState {
    pub last_price: Option<f64>,
    pub last_fired_ms: Option<i64>,
    pub fired_count: u64,
    pub finished: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerEvent {
    pub alert_id: String,
    pub symbol: String,
    pub price: f64,
    pub at_ms: i64,
    pub summary: String,
}

/// Evaluate sloped line price at `now_sec`. Returns `None` if outside non-extended segment.
pub fn trendline_price_at(
    t1: i64,
    p1: f64,
    t2: i64,
    p2: f64,
    extend_right: bool,
    now_sec: i64,
) -> Option<f64> {
    if t2 == t1 || !p1.is_finite() || !p2.is_finite() {
        return None;
    }
    let (lo_t, hi_t) = if t1 < t2 { (t1, t2) } else { (t2, t1) };
    if now_sec < lo_t || (!extend_right && now_sec > hi_t) {
        return None;
    }
    let slope = (p2 - p1) / (t2 - t1) as f64;
    Some(p1 + slope * (now_sec - t1) as f64)
}

fn crossed(prev: f64, cur: f64, target_prev: f64, target_cur: f64, dir: CrossDirection) -> bool {
    let up = prev <= target_prev && cur > target_cur;
    let dn = prev >= target_prev && cur < target_cur;
    match dir {
        CrossDirection::Up => up,
        CrossDirection::Down => dn,
        CrossDirection::Either => up || dn,
    }
}

/// Evaluate one alert against the latest live price/timestamp and optional recent bars.
/// Prices in the message have two decimals; [`evaluate_with_digits`] takes the market's own.
pub fn evaluate(
    alert: &SmartAlert,
    state: &mut EvalState,
    now_ms: i64,
    price: f64,
    bars: Option<&[Bar]>,
) -> Option<TriggerEvent> {
    evaluate_with_digits(alert, state, now_ms, price, bars, 2)
}

/// [`evaluate`], with prices in the message written to `digits` decimals.
pub fn evaluate_with_digits(
    alert: &SmartAlert,
    state: &mut EvalState,
    now_ms: i64,
    price: f64,
    bars: Option<&[Bar]>,
    digits: usize,
) -> Option<TriggerEvent> {
    if alert.paused || state.finished || !price.is_finite() || price <= 0.0 {
        return None;
    }
    if alert.cooldown_ms > 0 {
        if let Some(last) = state.last_fired_ms {
            if now_ms.saturating_sub(last) < alert.cooldown_ms {
                state.last_price = Some(price);
                return None;
            }
        }
    }
    let prev = state.last_price;
    let now_sec = now_ms.div_euclid(1000);
    let hit: Option<String> = match &alert.trigger {
        SmartTrigger::Above { level } => {
            (price >= *level).then(|| format!("{} reached {:.digits$}", alert.symbol, level))
        }
        SmartTrigger::Below { level } => {
            (price <= *level).then(|| format!("{} dropped to {:.digits$}", alert.symbol, level))
        }
        SmartTrigger::PriceCross { level, direction } => prev
            .filter(|&p| crossed(p, price, *level, *level, *direction))
            .map(|_| format!("{} crossed {:.digits$}", alert.symbol, level)),
        SmartTrigger::TrendlineCross {
            t1,
            p1,
            t2,
            p2,
            extend_right,
            direction,
        } => {
            let line_now = trendline_price_at(*t1, *p1, *t2, *p2, *extend_right, now_sec)?;
            prev.filter(|&p| crossed(p, price, line_now, line_now, *direction))
                .map(|_| {
                    format!(
                        "{} crossed trendline at {:.digits$}",
                        alert.symbol, line_now
                    )
                })
        }
        SmartTrigger::ZoneTouch { lo, hi, label } => {
            let (z_lo, z_hi) = if lo <= hi { (*lo, *hi) } else { (*hi, *lo) };
            let in_now = price >= z_lo && price <= z_hi;
            let was_in = prev.is_some_and(|p| p >= z_lo && p <= z_hi);
            (in_now && !was_in).then(|| {
                format!(
                    "{} entered {} ({:.digits$}-{:.digits$})",
                    alert.symbol, label, z_lo, z_hi
                )
            })
        }
        SmartTrigger::IndicatorCross {
            study_a,
            line_a,
            target,
            direction,
        } => {
            let b = bars?;
            if b.len() < 3 {
                return None;
            }
            let mut specs = vec![study_a.clone()];
            if let IndicatorTarget::Study { study_b, .. } = target {
                specs.push(study_b.clone());
            }
            let bundle = talyon_studies::compute_bundle(b, &specs).ok()?;
            let s_a = bundle.first()?.lines.iter().find(|l| l.name == *line_a)?;
            let n = s_a.values.len();
            let (a_prev, a_cur) = (
                s_a.values.get(n - 2).copied().flatten()?,
                s_a.values.get(n - 1).copied().flatten()?,
            );
            let (t_prev, t_cur) = match target {
                IndicatorTarget::Level { value } => (*value, *value),
                IndicatorTarget::Price => (b[b.len() - 2].close, b[b.len() - 1].close),
                IndicatorTarget::Study { line_b, .. } => {
                    let s_b = bundle.get(1)?.lines.iter().find(|l| l.name == *line_b)?;
                    (
                        s_b.values.get(n - 2).copied().flatten()?,
                        s_b.values.get(n - 1).copied().flatten()?,
                    )
                }
            };
            crossed(a_prev, a_cur, t_prev, t_cur, *direction).then(|| {
                format!(
                    "{} {} indicator cross triggered",
                    alert.symbol, alert.timeframe
                )
            })
        }
    };
    state.last_price = Some(price);
    hit.map(|summary| {
        state.fired_count += 1;
        state.last_fired_ms = Some(now_ms);
        if alert.one_shot {
            state.finished = true;
        }
        TriggerEvent {
            alert_id: alert.id.clone(),
            symbol: alert.symbol.clone(),
            price,
            at_ms: now_ms,
            summary,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trendline_cross_interpolates_slope_and_fires_once() {
        let alert = SmartAlert {
            id: "tl1".into(),
            symbol: "XAUUSD".into(),
            timeframe: "M15".into(),
            trigger: SmartTrigger::TrendlineCross {
                t1: 1000,
                p1: 3600.0,
                t2: 2000,
                p2: 3610.0,
                extend_right: true,
                direction: CrossDirection::Up,
            },
            one_shot: true,
            cooldown_ms: 0,
            note: "breakout".into(),
            paused: false,
        };
        let mut st = EvalState::default();
        // At t=3000, line is at 3620.0
        assert!(evaluate(&alert, &mut st, 3_000_000, 3618.0, None).is_none());
        let ev = evaluate(&alert, &mut st, 3_000_000, 3621.0, None).unwrap();
        assert!(ev.summary.contains("3620.00"));
        assert!(st.finished);
        assert!(evaluate(&alert, &mut st, 3_001_000, 3625.0, None).is_none());
    }

    #[test]
    fn a_currency_pair_keeps_its_decimals_in_the_message() {
        let alert = SmartAlert {
            id: "a".into(),
            symbol: "EURUSD".into(),
            timeframe: "M15".into(),
            trigger: SmartTrigger::Above { level: 1.06842 },
            one_shot: true,
            cooldown_ms: 0,
            note: String::new(),
            paused: false,
        };
        let ev = evaluate_with_digits(&alert, &mut EvalState::default(), 1, 1.0685, None, 5);
        assert_eq!(ev.unwrap().summary, "EURUSD reached 1.06842");
    }
}
