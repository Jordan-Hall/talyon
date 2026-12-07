use crate::{
    markup::{self, Ranker, config::MarkupConfig},
    model::{Bar, SymbolSpec},
    timeframe::Timeframe,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    symbol: String,
    timeframe: String,
    bars: Vec<Bar>,
    spec: SymbolSpec,
    config: MarkupConfig,
    ranker: Ranker,
    /// Daily candles for the day/week/month levels (optional; none leaves
    /// them out).
    #[serde(default)]
    daily: Vec<Bar>,
}

pub(super) fn evaluate(input: &str) -> String {
    let failure = |error| serde_json::json!({"ok":false,"error":error}).to_string();
    if input.len() > 1024 * 1024 {
        return failure("input_too_large");
    }
    let Ok(request) = serde_json::from_str::<Request>(input) else {
        return failure("invalid_request");
    };
    let cfg = &request.config;
    if request.symbol.is_empty()
        || request.symbol.len() > 128
        || request.symbol != request.spec.symbol
        || Timeframe::parse(&request.timeframe).is_none()
        || request.bars.len() > 5000
        || request.spec.digits > 12
        || !request.spec.point.is_finite()
        || request.spec.point <= 0.0
        || !request.spec.tick_size.is_finite()
        || request.spec.tick_size <= 0.0
        || cfg.swing_left == 0
        || cfg.swing_left > 100
        || cfg.swing_right == 0
        || cfg.swing_right > 100
        || cfg.atr_period == 0
        || cfg.atr_period > 500
        || cfg.max_trend_lines > 100
        || cfg.max_levels > 100
        || cfg.fvg_stale_bars > 5000
        || [
            cfg.level_tolerance_atr,
            cfg.max_distance_atr,
            cfg.max_line_distance_atr,
        ]
        .iter()
        .any(|n| !n.is_finite() || *n < 0.0 || *n > 1000.0)
        || request.ranker.weights.len() != markup::ranker::FEATURES
        || request
            .ranker
            .weights
            .iter()
            .chain(std::iter::once(&request.ranker.bias))
            .any(|n| !n.is_finite() || n.abs() > 1e6)
        || request.bars.iter().any(|b| {
            b.time < 0
                || b.time > 253402300799
                || [b.open, b.high, b.low, b.close, b.volume]
                    .iter()
                    .any(|n| !n.is_finite() || n.abs() > 1e12)
                || b.volume < 0.0
                || b.low > b.high
                || b.open < b.low
                || b.open > b.high
                || b.close < b.low
                || b.close > b.high
        })
        || request
            .bars
            .windows(2)
            .any(|pair| pair[0].time >= pair[1].time)
        || request.daily.len() > 400
        || request.daily.iter().any(|b| {
            b.time < 0
                || b.time > 253402300799
                || [b.open, b.high, b.low, b.close, b.volume]
                    .iter()
                    .any(|n| !n.is_finite() || n.abs() > 1e12)
                || b.low > b.high
        })
        || request
            .daily
            .windows(2)
            .any(|pair| pair[0].time >= pair[1].time)
    {
        return failure("invalid_markup_input");
    }
    let result = markup::compute(
        &request.symbol,
        &request.timeframe,
        &request.bars,
        &request.spec,
        cfg,
        &request.ranker,
    )
    .with_periods(&request.daily);
    let value = serde_json::json!({"ok":true,"markup":result});
    fn finite(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::Null => false,
            serde_json::Value::Array(items) => items.iter().all(finite),
            serde_json::Value::Object(items) => items.iter().all(|(key, value)| {
                value.is_null() && (key == "fib" || key == "broken_at") || finite(value)
            }),
            _ => true,
        }
    }
    if !finite(&value) {
        return failure("non_finite_markup");
    }
    value.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> serde_json::Value {
        let bars = crate::markup::testbars::from_path(&[
            10.0, 11.0, 12.0, 11.0, 10.0, 9.0, 10.0, 11.0, 12.0, 13.0,
        ]);
        serde_json::json!({"symbol":"XAUUSD","timeframe":"M5","bars":bars,"spec":SymbolSpec::xauusd(),"config":MarkupConfig::default(),"ranker":Ranker::default()})
    }
    #[test]
    fn matches_native_annotated_chart() {
        let input = request();
        let parsed: Request = serde_json::from_value(input.clone()).unwrap();
        let expected = markup::compute(
            &parsed.symbol,
            &parsed.timeframe,
            &parsed.bars,
            &parsed.spec,
            &parsed.config,
            &parsed.ranker,
        );
        let output: serde_json::Value =
            serde_json::from_str(&evaluate(&input.to_string())).unwrap();
        assert_eq!(output["ok"], true);
        assert_eq!(output["markup"], serde_json::to_value(expected).unwrap());
    }
    #[test]
    fn invalid_bars_and_unbounded_configuration_refuse() {
        for field in ["swing_left", "atr_period"] {
            let mut input = request();
            input["config"][field] = 0.into();
            assert!(evaluate(&input.to_string()).contains("invalid_markup_input"));
        }
        let mut input = request();
        input["bars"][0]["high"] = (-1).into();
        assert!(evaluate(&input.to_string()).contains("invalid_markup_input"));
        let mut input = request();
        input["ranker"]["weights"] = serde_json::json!([1]);
        assert!(evaluate(&input.to_string()).contains("invalid_markup_input"));
        let mut input = request();
        input["bars"][1]["time"] = input["bars"][0]["time"].clone();
        assert!(evaluate(&input.to_string()).contains("invalid_markup_input"));
        assert!(evaluate(&" ".repeat(1024 * 1024 + 1)).contains("input_too_large"));
    }
}
