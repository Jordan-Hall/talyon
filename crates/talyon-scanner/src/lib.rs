//! Multi-symbol × multi-timeframe confluence scanner (Trend, RSI, SuperTrend,
//! BB/KC Squeeze, and composite score `-100..+100`).

use serde::{Deserialize, Serialize};
use talyon_studies::{Bar, momentum, trend, volatility};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScanInput {
    pub symbol: String,
    pub timeframe: String,
    pub bars: Vec<Bar>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScanCell {
    pub symbol: String,
    pub timeframe: String,
    pub price: f64,
    /// "bullish" | "bearish" | "neutral"
    pub bias: String,
    pub rsi: Option<f64>,
    pub supertrend_bullish: bool,
    pub squeeze_on: bool,
    pub atr: Option<f64>,
    /// Composite confluence score `-100..+100`.
    pub score: i32,
    pub summary: String,
}

pub fn scan_one(input: &ScanInput) -> Option<ScanCell> {
    if input.bars.len() < 30 {
        return None;
    }
    let closes: Vec<f64> = input.bars.iter().map(|b| b.close).collect();
    let last = closes.len() - 1;
    let price = closes[last];
    let e21 = trend::ema(&closes, 21)[last];
    let e50 = trend::ema(&closes, 50)[last];
    let st = trend::supertrend(&input.bars, 10, 3.0);
    let st_bull = st.bullish[last];
    let rsi_val = momentum::rsi(&closes, 14)[last];
    let sq = volatility::squeeze(&input.bars, 20, 2.0, 20, 1.5);
    let squeeze_on = sq.on[last];
    let atr_val = volatility::atr(&input.bars, 14)[last];

    let mut score = 0i32;
    if st_bull {
        score += 35;
    } else {
        score -= 35;
    }
    if e21.is_finite() {
        score += if price >= e21 { 20 } else { -20 };
    }
    if e50.is_finite() && e21.is_finite() {
        score += if e21 >= e50 { 25 } else { -25 };
    }
    if rsi_val.is_finite() {
        if rsi_val > 55.0 && rsi_val < 72.0 {
            score += 20;
        } else if rsi_val < 45.0 && rsi_val > 28.0 {
            score -= 20;
        }
    }
    score = score.clamp(-100, 100);
    let bias = if score >= 25 {
        "bullish"
    } else if score <= -25 {
        "bearish"
    } else {
        "neutral"
    }
    .to_string();

    let mut tags = Vec::new();
    tags.push(if st_bull { "Trend ↑" } else { "Trend ↓" }.to_string());
    if rsi_val.is_finite() {
        if rsi_val >= 70.0 {
            tags.push(format!("RSI {:.0} OB", rsi_val));
        } else if rsi_val <= 30.0 {
            tags.push(format!("RSI {:.0} OS", rsi_val));
        } else {
            tags.push(format!("RSI {:.0}", rsi_val));
        }
    }
    if squeeze_on {
        tags.push("Squeeze".into());
    }

    Some(ScanCell {
        symbol: input.symbol.clone(),
        timeframe: input.timeframe.clone(),
        price,
        bias,
        rsi: rsi_val.is_finite().then_some(rsi_val),
        supertrend_bullish: st_bull,
        squeeze_on,
        atr: atr_val.is_finite().then_some(atr_val),
        score,
        summary: tags.join(" · "),
    })
}

pub fn scan_matrix(inputs: &[ScanInput]) -> Vec<ScanCell> {
    let mut cells: Vec<ScanCell> = inputs.iter().filter_map(scan_one).collect();
    cells.sort_by(|a, b| {
        b.score
            .abs()
            .cmp(&a.score.abs())
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uptrend_scores_strongly_bullish() {
        let bars: Vec<Bar> = (0..60)
            .map(|i| Bar {
                time: 1000 + i * 900,
                open: 3500.0 + i as f64 * 2.0,
                high: 3502.0 + i as f64 * 2.0,
                low: 3499.0 + i as f64 * 2.0,
                close: 3501.5 + i as f64 * 2.0,
                volume: 100.0,
            })
            .collect();
        let cell = scan_one(&ScanInput {
            symbol: "XAUUSD".into(),
            timeframe: "H1".into(),
            bars,
        })
        .unwrap();
        assert_eq!(cell.bias, "bullish");
        assert!(cell.score >= 50);
    }
}
