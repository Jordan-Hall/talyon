use serde::{Deserialize, Serialize};

fn d_line_distance_atr() -> f64 {
    2.5
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MarkupConfig {
    pub swing_left: usize,
    pub swing_right: usize,
    pub max_trend_lines: usize,
    pub max_levels: usize,
    pub level_tolerance_atr: f64,
    pub atr_period: usize,
    /// Drop levels and trend lines further than this many ATR from the last
    /// close. A level twenty ATR away is not a level you will trade against
    /// today; it is clutter that makes the ones near price harder to see.
    /// Zero keeps everything.
    pub max_distance_atr: f64,
    /// The same test for trend lines, which need a tighter one.
    ///
    /// A horizontal level six ATR away is still a level: price may come back
    /// to it and it will be where it was. A sloped line six ATR away is
    /// diving further away every bar, and projecting it across the chart
    /// draws a long ray through empty space at a price that was never
    /// traded. Measured on live BTCUSD M15, the three lines that filled the
    /// shortlist sat 3.1, 5.6 and 2.5 ATR below price while the one line at
    /// the money -- 0.1 ATR -- was ranked fourth and cut.
    ///
    /// Zero falls back to `max_distance_atr`.
    #[serde(default = "d_line_distance_atr")]
    pub max_line_distance_atr: f64,
    /// Discard a fair value gap price never came back for, after this many
    /// bars. Many intraday traders treat an imbalance as dead if it is not
    /// retested within five to seven candles. It applies only to gaps with no
    /// fill at all. Zero, the default, leaves every gap to the 200-bar expiry.
    #[serde(default)]
    pub fvg_stale_bars: usize,
}

impl Default for MarkupConfig {
    fn default() -> Self {
        Self {
            swing_left: 3,
            swing_right: 3,
            max_trend_lines: 6,
            max_levels: 8,
            level_tolerance_atr: 0.5,
            atr_period: 14,
            max_distance_atr: 6.0,
            max_line_distance_atr: d_line_distance_atr(),
            fvg_stale_bars: 0,
        }
    }
}
