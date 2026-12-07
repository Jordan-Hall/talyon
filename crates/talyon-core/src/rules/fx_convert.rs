//! Quote currency to account currency for research money. A backtest of
//! USDJPY values its trades in yen; to add it to a dollar account the yen
//! are turned into dollars at the real USDJPY rate of the trade's time, read
//! from candles the caller holds (the tick archive's own pairs). Nothing
//! here holds or assumes a rate: no candle, no conversion.
//!
//! Live money is never converted here: MT5's profit and its tick value are
//! already in the account currency.

use crate::model::Bar;

/// The currency a market's prices (and so its P&L) are in: the last three
/// letters of an FX pair, USD for the US indices, gold, silver, oil and
/// crypto, EUR for GER40. `None` when the name says nothing.
pub fn quote_currency(symbol: &str) -> Option<String> {
    if let Some(t) = super::broker_terms::terms_for(&super::broker_terms::base_name(symbol)) {
        if !t.profit_currency.is_empty() {
            return Some(t.profit_currency);
        }
    }
    let s = super::broker_terms::base_name(symbol);
    match crate::model::index_symbol(&s) {
        Some("GER40") => return Some("EUR".into()),
        Some(_) => return Some("USD".into()),
        None => {}
    }
    if [
        "XAU", "XAG", "GOLD", "SILVER", "USOIL", "WTI", "BTC", "XBT", "ETH",
    ]
    .iter()
    .any(|p| s.starts_with(p))
    {
        return Some("USD".into());
    }
    super::broker_terms::fx_pair(&s).map(|(_, quote)| quote.to_string())
}

/// The pairs whose rate turns `quote` into `account`, direct first, each
/// with whether the rate is inverted (JPY to USD reads USDJPY and divides).
/// The caller uses the first one it holds candles for.
pub fn conversion_pairs(quote: &str, account: &str) -> [(String, bool); 2] {
    [
        (format!("{quote}{account}"), false),
        (format!("{account}{quote}"), true),
    ]
}

/// One pair's closes, oldest first, read as "the rate at a time": the last
/// close at or before it, no older than `max_age` seconds.
#[derive(Debug, Clone)]
pub struct RateSeries {
    pub pair: String,
    pub inverted: bool,
    pub max_age: i64,
    /// (close time, close), oldest first.
    points: Vec<(i64, f64)>,
}

impl RateSeries {
    /// From candles of `seconds` each: a candle's close is known at its open
    /// time plus `seconds`, never before.
    pub fn from_bars(pair: &str, inverted: bool, bars: &[Bar], seconds: i64, max_age: i64) -> Self {
        let mut points: Vec<(i64, f64)> = bars
            .iter()
            .filter(|b| b.close.is_finite() && b.close > 0.0)
            .map(|b| (b.time + seconds, b.close))
            .collect();
        points.sort_by_key(|p| p.0);
        Self {
            pair: pair.into(),
            inverted,
            max_age,
            points,
        }
    }

    /// One unit of the quote currency in the account currency at `utc`.
    pub fn to_account(&self, utc: i64) -> Option<f64> {
        let i = self.points.partition_point(|p| p.0 <= utc);
        let (at, close) = *self.points.get(i.checked_sub(1)?)?;
        if utc - at > self.max_age {
            return None;
        }
        Some(if self.inverted { 1.0 / close } else { close })
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
}

/// A backtest's quote-to-account rate, as [`super::strategy::BacktestOptions`]
/// carries it: one unit of quote currency in the account currency at a UTC
/// second, `None` when no real rate is held then.
#[derive(Clone, Copy)]
pub struct ToAccount<'a>(pub &'a dyn Fn(i64) -> Option<f64>);

impl std::fmt::Debug for ToAccount<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ToAccount(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(time: i64, close: f64) -> Bar {
        Bar {
            time,
            open: close,
            high: close,
            low: close,
            close,
            volume: 0.0,
        }
    }

    #[test]
    fn quote_currencies_by_market() {
        assert_eq!(quote_currency("USDJPY").as_deref(), Some("JPY"));
        assert_eq!(quote_currency("USDCAD.r").as_deref(), Some("CAD"));
        assert_eq!(quote_currency("EURUSD").as_deref(), Some("USD"));
        assert_eq!(quote_currency("CHFJPY").as_deref(), Some("JPY"));
        assert_eq!(quote_currency("SPX500").as_deref(), Some("USD"));
        assert_eq!(quote_currency("GER40").as_deref(), Some("EUR"));
        assert_eq!(quote_currency("XAUUSD").as_deref(), Some("USD"));
        assert_eq!(quote_currency("ETHUSD").as_deref(), Some("USD"));
        assert_eq!(quote_currency("FOO"), None);
    }

    #[test]
    fn the_rate_is_the_last_known_close_inverted_for_usd_first_pairs() {
        let jpy = RateSeries::from_bars(
            "USDJPY",
            true,
            &[bar(0, 150.0), bar(3600, 160.0)],
            3600,
            4 * 86_400,
        );
        assert_eq!(
            jpy.to_account(3599),
            None,
            "the first close is not known before its candle ends"
        );
        assert!((jpy.to_account(3600).unwrap() - 1.0 / 150.0).abs() < 1e-15);
        assert!((jpy.to_account(7200).unwrap() - 1.0 / 160.0).abs() < 1e-15);
        assert_eq!(
            jpy.to_account(7200 + 4 * 86_400 + 1),
            None,
            "too stale to use"
        );
        let eur = RateSeries::from_bars("EURUSD", false, &[bar(0, 1.1)], 3600, 86_400);
        assert_eq!(eur.to_account(4000), Some(1.1));
        assert_eq!(
            conversion_pairs("JPY", "USD"),
            [("JPYUSD".into(), false), ("USDJPY".into(), true)]
        );
    }
}
