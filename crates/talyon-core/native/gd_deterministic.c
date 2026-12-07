#include "gd_deterministic.h"
#include <math.h>
#include <string.h>

uint32_t gd_model_abi(void) { return GD_MODEL_ABI; }
static int positive(double x) { return isfinite(x) && x > 0.0; }
static size_t larger(size_t a, size_t b) { return a > b ? a : b; }
static int period(uint32_t n) { return n >= 2 && n <= GD_MAX_PERIOD; }

int gd_model_validate(const GdModel *c) {
    if (!c || c->abi != GD_MODEL_ABI || !period(c->fast) || !period(c->slow)
        || !period(c->atr) || !period(c->breakout) || !period(c->efficiency)
        || c->fast >= c->slow) return -1;
    if (!isfinite(c->trend_min_er) || c->trend_min_er <= 0 || c->trend_min_er > 1
        || !isfinite(c->range_max_er) || c->range_max_er < 0
        || c->range_max_er >= c->trend_min_er
        || !positive(c->trend_separation_atr) || !positive(c->range_z)
        || !positive(c->stop_atr) || !isfinite(c->stop_distance)
        || c->stop_distance < 0) return -2;
    return 0;
}

size_t gd_model_warmup(const GdModel *c) {
    if (gd_model_validate(c)) return 0;
    return larger(larger(c->slow, c->atr), larger(c->breakout, c->efficiency)) + 2;
}

static double mean(const GdBar *b, size_t end, size_t period_) {
    /* Fixed-length, fixed-order window: no wall clock, RNG or warm-start state. */
    double total = 0;
    for (size_t i = end - period_; i < end; ++i) total += b[i].close;
    return total / (double)period_;
}

int gd_model_evaluate(const GdBar *b, size_t n, const GdModel *c, GdDecision *out) {
    if (!out) return -1;
    memset(out, 0, sizeof(*out));
    if (gd_model_validate(c)) return -2;
    if ((!b && n) || n > 10000000) return -3;
    const size_t warmup = gd_model_warmup(c);
    /* Only the fixed trailing decision window is consumed. Old history cannot
       change an otherwise identical decision; validation belongs at ingestion. */
    const size_t begin = n > warmup ? n - warmup : 0;
    for (size_t i = begin; i < n; ++i) {
        if (!positive(b[i].open) || !positive(b[i].high) || !positive(b[i].low)
            || !positive(b[i].close) || b[i].high < b[i].low
            || b[i].high < b[i].open || b[i].high < b[i].close
            || b[i].low > b[i].open || b[i].low > b[i].close
            || b[i].time < 0 || (i > begin && b[i].time <= b[i-1].time)) return -4;
    }
    if (n < warmup) { out->reason = 4; return 0; }
    const GdBar last = b[n-1];
    double atr = 0;
    for (size_t i = n-c->atr; i < n; ++i) {
        double range = b[i].high - b[i].low;
        range = fmax(range, fabs(b[i].high - b[i-1].close));
        range = fmax(range, fabs(b[i].low - b[i-1].close));
        atr += range;
    }
    atr /= (double)c->atr;
    if (!positive(atr)) return 0;
    double path = 0;
    for (size_t i = n-c->efficiency; i < n; ++i) path += fabs(b[i].close - b[i-1].close);
    const double er = path > 0 ? fabs(last.close-b[n-1-c->efficiency].close)/path : 0;
    const double fast = mean(b, n, c->fast), slow = mean(b, n, c->slow);
    const double previous_fast = mean(b, n-1, c->fast);
    if (!isfinite(er) || !isfinite(fast) || !isfinite(slow)) return -5;
    out->atr = atr;
    out->efficiency = er;
    double upper = b[n-2].high, lower = b[n-2].low;
    for (size_t i = n-1-c->breakout; i < n-1; ++i) {
        upper = fmax(upper, b[i].high);
        lower = fmin(lower, b[i].low);
    }
    const int trend = er >= c->trend_min_er && fabs(fast-slow) >= c->trend_separation_atr*atr;
    if (trend && fast > slow) {
        if (last.close > upper) { out->side = 1; out->reason = 1; }
        else if (b[n-2].close >= previous_fast && last.low <= fast && last.close > fast && last.close > last.open) {
            out->side = 1; out->reason = 2;
        }
    } else if (trend && fast < slow) {
        if (last.close < lower) { out->side = -1; out->reason = 1; }
        else if (b[n-2].close <= previous_fast && last.high >= fast && last.close < fast && last.close < last.open) {
            out->side = -1; out->reason = 2;
        }
    } else if (er <= c->range_max_er) {
        /* Bands exclude the trigger candle. Require rejection back inside. */
        const double centre = mean(b, n-1, c->slow);
        double variance = 0;
        for (size_t i = n-1-c->slow; i < n-1; ++i) {
            const double d = b[i].close - centre;
            variance += d*d;
        }
        const double width = sqrt(variance / (double)c->slow) * c->range_z;
        if (!isfinite(width)) return -6;
        if (width > 0 && last.low < centre-width && last.close > centre-width
            && last.close < centre && last.close > last.open) { out->side = 1; out->reason = 3; }
        else if (width > 0 && last.high > centre+width && last.close < centre+width
            && last.close > centre && last.close < last.open) { out->side = -1; out->reason = 3; }
    }
    if (out->side) {
        const double distance = c->stop_distance > 0 ? c->stop_distance : c->stop_atr*atr;
        out->raw_stop = last.close - (double)out->side*distance;
        if (!positive(distance) || !positive(out->raw_stop)) return -7;
    }
    return 0;
}

int gd_size(double budget, double per_lot, double minimum, double step,
            double maximum, int allow_minimum, double *volume) {
    if (!volume) return -1;
    *volume = 0;
    if (!positive(budget) || !positive(per_lot) || !positive(minimum)
        || !positive(step) || !positive(maximum) || maximum < minimum) return -2;
    const double min_steps = minimum/step;
    if (!isfinite(min_steps) || fabs(min_steps-round(min_steps)) > 1e-7) return -3;
    double raw = budget/per_lot;
    if (!isfinite(raw)) return -4;
    raw = fmin(raw, maximum);
    const double steps = floor(raw/step + 1e-9);
    if (!isfinite(steps)) return -4;
    double result = steps*step;
    if (result+1e-9 < minimum) {
        if (!allow_minimum) return 1;
        result = minimum;
    }
    if (!positive(result) || result > maximum+1e-9) return -5;
    *volume = result;
    return 0;
}

int gd_minimum_exception(double equity, double threshold, int enabled,
                         int currency_matches, int native_strategy,
                         double volume, double minimum) {
    return enabled && currency_matches && native_strategy && positive(equity)
        && positive(threshold) && equity < threshold && positive(volume)
        && positive(minimum) && fabs(volume-minimum) <= 1e-9;
}
