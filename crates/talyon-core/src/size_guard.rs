//! Plain numbers that keep a suggested size small. No model is behind them.
//!
//! Until 1.3.8 two models trained on FRED data, whose terms do not allow that, were asked the same made-up question every
//! time and so always gave 0.922 and 0.958. A third, trained on invented traders, cut size after losses. The models are
//! gone. These are the answers they gave, kept so that no suggested size grew when they left. Nobody chose them for a
//! reason: change them only on purpose.

/// What the suggested size is multiplied by, always.
pub const CAUTION: f64 = 0.922 * 0.958;

/// By losses in a row: the day's loss in percent from which size is halved, and from which none is suggested.
const AFTER_LOSSES: [(f64, f64); 9] = [
    (7.2, f64::INFINITY),
    (4.8, 7.3),
    (3.6, 6.2),
    (2.5, 5.0),
    (1.4, 3.9),
    (0.4, 2.8),
    (0.0, 1.8),
    (0.0, 0.8),
    (0.0, 0.0),
];

/// 1, a half or nothing, from losses in a row and the day's loss in percent, as the person or their account gives them.
pub fn after_losses(in_a_row: u32, day_loss_pct: f64) -> f64 {
    let (half, none) = AFTER_LOSSES[(in_a_row as usize).min(AFTER_LOSSES.len() - 1)];
    let day = if day_loss_pct.is_finite() { day_loss_pct.max(0.0) } else { 0.0 };
    if day >= none {
        0.0
    } else if day >= half {
        0.5
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the old model cut size, at the stricter of its two times of day: (losses, day's loss, size).
    #[test]
    fn no_size_is_larger_than_the_models_that_were_taken_away_gave() {
        assert!((CAUTION - 0.883_276).abs() < 1e-9);
        for (losses, day, was) in [
            (0, 0.0, 1.0), (0, 8.0, 0.5), (1, 5.0, 0.5), (1, 8.0, 0.0), (2, 4.0, 0.5), (2, 8.0, 0.0), (3, 3.0, 0.5), (3, 6.0, 0.0),
            (4, 1.5, 0.5), (4, 4.0, 0.0), (5, 0.5, 0.5), (5, 3.0, 0.0), (6, 0.0, 0.5), (6, 2.0, 0.0), (7, 0.0, 0.5), (7, 1.0, 0.0), (8, 0.0, 0.0), (40, 0.0, 0.0),
        ] {
            assert!(after_losses(losses, day) <= was, "{losses} losses, {day}%");
        }
        assert_eq!((after_losses(0, 0.0), after_losses(3, 1.0), after_losses(2, f64::NAN)), (1.0, 1.0, 1.0));
    }
}
