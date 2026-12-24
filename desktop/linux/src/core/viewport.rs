//! Which candles and prices a chart shows. It follows the latest candle until
//! the user scrolls back; a price scale set by hand stays until it is fitted.

use super::markets::Bar;

pub const RIGHT_MARGIN: f64 = 6.0;
pub const MIN_BARS: f64 = 12.0;
pub const MAX_BARS: f64 = 3000.0;
const OPENING_WIDTH: f64 = 8.0;

#[derive(Debug, Clone)]
pub struct Viewport {
    pub visible: f64,
    /// The (fractional) index of the candle at the left edge.
    pub first: f64,
    pub follow: bool,
    /// The price window set by hand; None fits the candles.
    pub hand: Option<(f64, f64)>,
    /// Prices that stay in sight beside the candles, such as where a trade went in.
    pub seen: Vec<f64>,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            visible: 100.0,
            first: 0.0,
            follow: true,
            hand: None,
            seen: vec![],
        }
    }
}

impl Viewport {
    pub fn reset(&mut self, count: usize, width: f64) {
        self.visible = (width / OPENING_WIDTH).round().clamp(MIN_BARS, MAX_BARS);
        if count > 0 {
            self.visible = (count as f64 + RIGHT_MARGIN).clamp(MIN_BARS, self.visible);
        }
        self.hand = None;
        self.go_to_latest(count);
    }

    fn latest(&self, count: usize) -> f64 {
        count as f64 - self.visible + RIGHT_MARGIN
    }

    pub fn go_to_latest(&mut self, count: usize) {
        self.follow = true;
        self.first = self.latest(count);
    }

    pub fn bars_changed(&mut self, count: usize) {
        if self.follow {
            self.first = self.latest(count);
        }
    }

    pub fn bar_width(&self, width: f64) -> f64 {
        width.max(1.0) / self.visible
    }

    /// The left edge of a candle, in pixels.
    pub fn x_of(&self, index: f64, width: f64) -> f64 {
        (index - self.first) * self.bar_width(width)
    }

    pub fn index_at(&self, x: f64, width: f64) -> f64 {
        self.first + x / self.bar_width(width)
    }

    /// To the right goes back in time.
    pub fn pan(&mut self, dx: f64, width: f64, count: usize) {
        self.first -= dx / self.bar_width(width);
        self.settle(count);
    }

    /// Above 1 shows fewer, wider candles. What is under the pointer stays put,
    /// or the right side while the chart follows the latest.
    pub fn zoom(&mut self, factor: f64, anchor: f64, width: f64, count: usize) {
        if !(factor > 0.0) || !factor.is_finite() {
            return;
        }
        let under = self.index_at(anchor, width);
        self.visible = (self.visible / factor).clamp(MIN_BARS, MAX_BARS);
        if self.follow {
            self.first = self.latest(count);
            return;
        }
        self.first = under - anchor / self.bar_width(width);
        self.settle(count);
    }

    /// Dragging the time scale.
    pub fn scale_time(&mut self, dx: f64, width: f64, count: usize) {
        self.zoom(
            ((dx / width.max(1.0)).clamp(-1.0, 1.0) * 2.0).exp(),
            width,
            width,
            count,
        );
    }

    /// Dragging the price scale: down shows more prices. The middle stays put.
    pub fn scale_prices(&mut self, dy: f64, height: f64, shown: (f64, f64), log: bool) {
        if !(height > 0.0) || !(shown.1 > shown.0) {
            return;
        }
        let factor = ((dy / height).clamp(-1.0, 1.0) * 2.0).exp();
        self.set_prices(shown, log && shown.0 > 0.0, |lo, hi| {
            let (mid, half) = ((lo + hi) / 2.0, (hi - lo) / 2.0 * factor);
            (mid - half, mid + half)
        });
    }

    /// Moves a hand-set price window with the pointer.
    pub fn pan_prices(&mut self, dy: f64, height: f64, log: bool) {
        let Some(shown) = self.hand.filter(|_| height > 0.0) else {
            return;
        };
        self.set_prices(shown, log && shown.0 > 0.0, |lo, hi| {
            let by = dy / height * (hi - lo);
            (lo + by, hi + by)
        });
    }

    fn set_prices(&mut self, from: (f64, f64), log: bool, change: impl Fn(f64, f64) -> (f64, f64)) {
        let (lo, hi) = if log {
            let (a, b) = change(from.0.ln(), from.1.ln());
            (a.exp(), b.exp())
        } else {
            change(from.0, from.1)
        };
        // Never so tight or so wide that no price can be told from another.
        let most = (from.0.abs() + from.1.abs()).max(1e-9) * 50.0;
        if lo.is_finite() && hi.is_finite() && hi - lo >= hi.abs() * 1e-7 && hi - lo <= most {
            self.hand = Some((lo, hi));
        }
    }

    /// The candles at least partly on the plot.
    pub fn range(&self, count: usize) -> Option<(usize, usize)> {
        let first = self.first.floor().max(0.0);
        let last = (self.first + self.visible).floor().min(count as f64 - 1.0);
        (count > 0 && first <= last).then_some((first as usize, last as usize))
    }

    /// The price window: the visible candles, and the last price when the
    /// latest candle is showing, with 8% of margin.
    pub fn prices(&self, bars: &[Bar], last_price: f64) -> Option<(f64, f64)> {
        let (first, last) = self.range(bars.len())?;
        if self.hand.is_some() {
            return self.hand;
        }
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for b in &bars[first..=last] {
            lo = lo.min(b.low);
            hi = hi.max(b.high);
        }
        for p in self.seen.iter().filter(|p| **p > 0.0 && p.is_finite()) {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        if last + 1 == bars.len() && last_price > 0.0 && last_price.is_finite() {
            lo = lo.min(last_price);
            hi = hi.max(last_price);
        }
        if !lo.is_finite() || !hi.is_finite() {
            return None;
        }
        let pad = ((hi - lo) * 0.08).max((hi.abs() * 1e-6).max(1e-9));
        Some((lo - pad, hi + pad))
    }

    fn settle(&mut self, count: usize) {
        let min = -self.visible + 1.0;
        let max = min.max(count as f64 - 1.0);
        self.first = self.first.clamp(min, max);
        self.follow = (self.first - self.latest(count)).abs() < 0.5;
    }
}

/// Where a price is on a plot, and back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceScale {
    pub min: f64,
    pub max: f64,
    pub height: f64,
    pub log: bool,
}

impl PriceScale {
    pub fn new(range: (f64, f64), height: f64, log: bool) -> Self {
        Self {
            min: range.0,
            max: range.1,
            height,
            log: log && range.0 > 0.0,
        }
    }

    pub fn y(&self, price: f64) -> f64 {
        let part = if self.log {
            (price.max(1e-12).ln() - self.min.ln()) / (self.max.ln() - self.min.ln())
        } else {
            (price - self.min) / (self.max - self.min)
        };
        self.height * (1.0 - part)
    }

    pub fn price(&self, y: f64) -> f64 {
        let part = 1.0 - y / self.height;
        if self.log {
            (self.min.ln() + part * (self.max.ln() - self.min.ln())).exp()
        } else {
            self.min + part * (self.max - self.min)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| Bar {
                time: i as i64 * 60,
                open: 100.0,
                high: 110.0,
                low: 90.0,
                close: 105.0,
                volume: 1.0,
            })
            .collect()
    }

    #[test]
    fn follows_the_latest_until_scrolled_back() {
        let mut v = Viewport::default();
        v.reset(500, 800.0);
        assert_eq!(v.visible, 100.0);
        assert_eq!(v.first, 406.0);
        v.bars_changed(501);
        assert_eq!(v.first, 407.0);
        v.pan(80.0, 800.0, 501);
        assert!(!v.follow);
        let was = v.first;
        v.bars_changed(502);
        assert_eq!(v.first, was);
        v.go_to_latest(502);
        assert!(v.follow);
    }

    #[test]
    fn zoom_keeps_what_is_under_the_pointer() {
        let mut v = Viewport::default();
        v.reset(500, 800.0);
        v.pan(800.0, 800.0, 500);
        let under = v.index_at(200.0, 800.0);
        v.zoom(2.0, 200.0, 800.0, 500);
        assert!((v.index_at(200.0, 800.0) - under).abs() < 1e-9);
        v.zoom(f64::NAN, 0.0, 800.0, 500);
        v.zoom(1e9, 0.0, 800.0, 500);
        assert_eq!(v.visible, MIN_BARS);
    }

    #[test]
    fn the_price_scale_can_be_set_by_hand_and_fitted_again() {
        let mut v = Viewport::default();
        let b = bars(50);
        v.reset(50, 400.0);
        let fit = v.prices(&b, 105.0).unwrap();
        assert!((fit.0 - 88.4).abs() < 1e-9 && (fit.1 - 111.6).abs() < 1e-9);
        v.scale_prices(100.0, 400.0, fit, false);
        let wide = v.prices(&b, 105.0).unwrap();
        assert!(wide.1 - wide.0 > fit.1 - fit.0);
        assert!(((wide.1 + wide.0) - (fit.1 + fit.0)).abs() < 1e-9);
        v.pan_prices(40.0, 400.0, false);
        assert!(v.prices(&b, 0.0).unwrap().0 > wide.0);
        v.hand = None;
        assert_eq!(v.prices(&b, 105.0), Some(fit));
        assert_eq!(Viewport::default().prices(&[], 1.0), None);
    }

    #[test]
    fn a_price_outside_the_candles_is_kept_in_sight() {
        let mut v = Viewport::default();
        let b = bars(50);
        v.reset(50, 400.0);
        v.seen = vec![118.0, 0.0, f64::NAN];
        let r = v.prices(&b, 105.0).unwrap();
        assert!(r.1 > 118.0 && r.0 < 90.0 && r.0 > 80.0);
    }

    #[test]
    fn a_price_goes_to_its_place_and_back() {
        for log in [false, true] {
            let s = PriceScale::new((100.0, 200.0), 300.0, log);
            assert!((s.price(s.y(150.0)) - 150.0).abs() < 1e-9);
            assert!((s.y(200.0)).abs() < 1e-9 && (s.y(100.0) - 300.0).abs() < 1e-9);
        }
    }
}
