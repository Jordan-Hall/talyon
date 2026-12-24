package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * Bars as parallel primitive arrays. The chart iterates only the visible
 * slice, so scrolling 5k bars never allocates per frame.
 */
class BarSeries(val tfSeconds: Long) {
    var size: Int = 0; private set
    var times = LongArray(0); private set
    var opens = DoubleArray(0); private set
    var highs = DoubleArray(0); private set
    var lows = DoubleArray(0); private set
    var closes = DoubleArray(0); private set
    var volumes = DoubleArray(0); private set

    /** Bumped on every mutation so Compose can key redraws off it. */
    var version: Int = 0; private set

    private fun ensure(capacity: Int) {
        if (times.size >= capacity) return
        val n = max(capacity, times.size * 2 + 64)
        times = times.copyOf(n); opens = opens.copyOf(n); highs = highs.copyOf(n)
        lows = lows.copyOf(n); closes = closes.copyOf(n); volumes = volumes.copyOf(n)
    }

    fun replaceAll(bars: List<CoreBar>) {
        size = 0
        ensure(bars.size)
        for (b in bars) set(size++, b)
        version++
    }

    private fun set(i: Int, b: CoreBar) {
        times[i] = b.time; opens[i] = b.open; highs[i] = b.high; lows[i] = b.low; closes[i] = b.close; volumes[i] = b.volume
    }

    /**
     * Append or merge in place: a live update for the last bar's timestamp widens
     * its high/low and updates its close without letting a partial local tick bar
     * overwrite the real opening price from history.
     */
    fun upsert(b: CoreBar) {
        if (size > 0 && times[size - 1] == b.time) {
            val i = size - 1
            if (opens[i] <= 0.0) opens[i] = b.open
            highs[i] = max(highs[i], b.high)
            lows[i] = min(lows[i], b.low)
            closes[i] = b.close
            volumes[i] = max(volumes[i], b.volume)
            version++
            return
        }
        if (size > 0 && times[size - 1] > b.time) return // older than what we have; ignore
        ensure(size + 1)
        set(size++, b)
        version++
    }

    /** Older history arriving from a backfill; must all be older than index 0. */
    fun prepend(bars: List<CoreBar>): Int {
        if (bars.isEmpty()) return 0
        val older = if (size > 0) bars.filter { it.time < times[0] } else bars
        if (older.isEmpty()) return 0
        ensure(size + older.size)
        System.arraycopy(times, 0, times, older.size, size)
        System.arraycopy(opens, 0, opens, older.size, size)
        System.arraycopy(highs, 0, highs, older.size, size)
        System.arraycopy(lows, 0, lows, older.size, size)
        System.arraycopy(closes, 0, closes, older.size, size)
        System.arraycopy(volumes, 0, volumes, older.size, size)
        older.forEachIndexed { i, b -> set(i, b) }
        size += older.size
        version++
        return older.size
    }

    fun bar(i: Int) = CoreBar(times[i], opens[i], highs[i], lows[i], closes[i], volumes[i])

    /** Fractional index of a time, extrapolating past either end by the timeframe. */
    fun indexOfTime(t: Long): Double {
        if (size == 0) return 0.0
        if (t <= times[0]) return (t - times[0]).toDouble() / tfSeconds
        if (t >= times[size - 1]) return size - 1 + (t - times[size - 1]).toDouble() / tfSeconds
        var lo = 0; var hi = size - 1
        while (hi - lo > 1) { val mid = (lo + hi) / 2; if (times[mid] <= t) lo = mid else hi = mid }
        val span = (times[hi] - times[lo]).toDouble().coerceAtLeast(1.0)
        return lo + (t - times[lo]) / span
    }

    /**
     * When the market is open at or after [t]: [t] itself when a bar covers it
     * (or it is past either end), else the time of the next bar, for a [t]
     * that falls in a gap such as a weekend or the daily break.
     */
    fun openAt(t: Long): Long {
        if (size == 0 || t < times[0] || t >= times[size - 1]) return t
        var lo = 0; var hi = size - 1
        while (hi - lo > 1) { val mid = (lo + hi) / 2; if (times[mid] <= t) lo = mid else hi = mid }
        return if (t < times[lo] + tfSeconds) t else times[hi]
    }

    fun timeOfIndex(i: Double): Long {
        if (size == 0) return 0
        val k = i.toInt()
        if (k < 0) return times[0] + (i * tfSeconds).toLong()
        if (k >= size - 1) return times[size - 1] + ((i - (size - 1)) * tfSeconds).toLong()
        val frac = i - k
        return times[k] + ((times[k + 1] - times[k]) * frac).toLong()
    }
}

/**
 * The viewport: which bars are on screen and how price maps to pixels.
 * Pure, so pan/zoom/scale behaviour is unit-tested without Compose.
 */
class ChartState(val series: BarSeries) {
    var widthPx = 1f; private set
    var heightPx = 1f; private set

    /**
     * The axes get their own strips rather than being painted over the candles:
     * prices down the right, times along the bottom. Plot geometry uses
     * [plotWidth] and [plotHeight], so a candle never runs under an axis label
     * and the right-hand strip is a comfortable drag target for the price scale.
     */
    var priceAxisPx = 64f
    var timeAxisPx = 22f
    /** Height given to sub-chart panes, taken off the bottom of the price pane. */
    var subChartPx = 0f
    /** The panes' share of the chart, dragged by the divider above them. */
    var subChartFraction = 0.20f
    /** What [count] panes take of a chart [height] tall: what the divider was dragged to, never more than half. */
    fun panesPx(height: Float, count: Int): Float {
        val most = (height * 0.55f).coerceAtLeast(0f)
        return if (count <= 0 || most <= 0f) 0f else (height * subChartFraction * count).coerceIn(60f.coerceAtMost(most), most)
    }
    val plotWidth: Float get() = max(1f, widthPx - priceAxisPx)
    val plotHeight: Float get() = max(1f, heightPx - timeAxisPx - subChartPx)
    /** Where the first sub-pane starts. */
    val subChartTop: Float get() = plotHeight

    /** Index (fractional) of the bar at the left edge. */
    var firstVisible = 0.0; private set
    /**
     * How many bars fill the screen to begin with. 120 bars of M15 is thirty
     * hours, which squeezes the candles into a strip and drags an old spike
     * into the price range -- so bitcoin opened showing four thousand dollars
     * of empty air below the action. Fifty is about twelve hours on M15: the
     * session you are actually trading, at a size where a candle has a body.
     */
    var barsVisible = 50.0; private set
    var rightMarginBars = 6.0

    var priceMin = 0.0; private set
    var priceMax = 1.0; private set
    /** When set, autoscale is off and the user's manual range is kept. */
    var priceLocked = false
    /** Price scale mode: Linear, Logarithmic, or Percent change from first visible bar. */
    var scaleMode = ScaleMode.LINEAR

    var minBarsVisible = 12.0
    var maxBarsVisible = 3000.0
    private var followLatest = true

    val barWidthPx: Double get() = plotWidth / barsVisible

    fun setSize(w: Float, h: Float) {
        widthPx = max(1f, w); heightPx = max(1f, h)
        if (followLatest) snapToLatest()
        autoscale()
    }

    fun xOf(index: Double): Float = ((index - firstVisible) * barWidthPx).toFloat()
    fun indexOf(x: Float): Double = firstVisible + x / barWidthPx
    fun yOf(price: Double): Float {
        if (scaleMode == ScaleMode.LOG && price > 0.0 && priceMin > 0.0 && priceMax > priceMin) {
            val lMin = kotlin.math.ln(priceMin)
            val lMax = kotlin.math.ln(priceMax)
            val lSpan = (lMax - lMin).takeIf { it > 0.0 } ?: 1.0
            return (plotHeight - (kotlin.math.ln(price) - lMin) / lSpan * plotHeight).toFloat()
        }
        val span = (priceMax - priceMin).takeIf { it > 0 } ?: 1.0
        return (plotHeight - (price - priceMin) / span * plotHeight).toFloat()
    }
    fun priceOf(y: Float): Double {
        if (scaleMode == ScaleMode.LOG && priceMin > 0.0 && priceMax > priceMin) {
            val lMin = kotlin.math.ln(priceMin)
            val lMax = kotlin.math.ln(priceMax)
            return kotlin.math.exp(lMin + (plotHeight - y) / plotHeight * (lMax - lMin))
        }
        return priceMin + (plotHeight - y) / plotHeight * (priceMax - priceMin)
    }
    /** Anchor close price for Percent scale mode (first visible bar). */
    fun percentBasePrice(): Double {
        val idx = firstIndex.coerceIn(0, (series.size - 1).coerceAtLeast(0))
        return if (series.size > 0 && series.closes[idx] > 0.0) series.closes[idx] else 1.0
    }
    fun xOfTime(t: Long): Float = xOf(series.indexOfTime(t))

    val firstIndex: Int get() = max(0, firstVisible.toInt())
    val lastIndex: Int get() = min(series.size - 1, (firstVisible + barsVisible).toInt() + 1)
    val isFollowing: Boolean get() = followLatest

    fun pan(dxPx: Float) {
        firstVisible -= dxPx / barWidthPx
        clamp()
        followLatest = isAtLatest()
        autoscale()
    }

    /** Zoom around the bar under [anchorX]; factor > 1 zooms in. */
    fun zoom(factor: Float, anchorX: Float) {
        if (factor <= 0f || !factor.isFinite() || !anchorX.isFinite()) return
        val anchorIndex = indexOf(anchorX)
        barsVisible = (barsVisible / factor).coerceIn(minBarsVisible, maxBarsVisible)
        firstVisible = anchorIndex - anchorX / barWidthPx
        clamp()
        followLatest = isAtLatest()
        autoscale()
    }

    /** Vertical drag on the price axis: scale about the centre and lock. */
    fun scalePrice(factor: Double) {
        if (!factor.isFinite() || factor <= 0) return
        val mid = (priceMax + priceMin) / 2
        val half = (priceMax - priceMin) / 2 * factor
        if (half <= 0) return
        priceMin = mid - half; priceMax = mid + half
        priceLocked = true
    }

    fun snapToLatest() {
        firstVisible = series.size - barsVisible + rightMarginBars
        followLatest = true
        clamp()
        autoscale()
    }

    /** After a live bar arrives, keep the latest bar in view if we were following. */
    fun onSeriesChanged() {
        if (followLatest) firstVisible = series.size - barsVisible + rightMarginBars
        clamp()
        autoscale()
    }

    private fun isAtLatest(): Boolean = abs(firstVisible - (series.size - barsVisible + rightMarginBars)) < 0.5

    private fun clamp() {
        val minFirst = -barsVisible + 1
        val maxFirst = series.size - 1 + rightMarginBars
        firstVisible = firstVisible.coerceIn(minFirst, max(minFirst, maxFirst))
    }

    fun autoscale() {
        if (priceLocked || series.size == 0) return
        var lo = Double.MAX_VALUE; var hi = -Double.MAX_VALUE
        for (i in firstIndex..lastIndex) { lo = min(lo, series.lows[i]); hi = max(hi, series.highs[i]) }
        if (lo == Double.MAX_VALUE) return
        val pad = max((hi - lo) * 0.08, 1e-9)
        priceMin = lo - pad; priceMax = hi + pad
    }

    fun unlockPrice() { priceLocked = false; autoscale() }

    /** Widen the automatic price range to take in [lo]..[hi] too (a trade's stop and target). */
    fun include(lo: Double, hi: Double) {
        if (priceLocked || !lo.isFinite() || !hi.isFinite() || lo > hi) return
        val pad = (max(priceMax, hi) - min(priceMin, lo)) * 0.05
        if (lo < priceMin) priceMin = lo - pad
        if (hi > priceMax) priceMax = hi + pad
    }

    /** Show candles [first] to [first] + [count] and stop following the newest. */
    fun frame(first: Double, count: Double) {
        barsVisible = count.coerceIn(minBarsVisible, maxBarsVisible)
        firstVisible = first
        followLatest = false
        clamp()
        autoscale()
    }

    /**
     * True only once the newest bar is well off the right edge — not the instant
     * you nudge the chart. "Latest" is worth offering when you have scrolled back
     * to read history, not while you are still looking at the live candle, so the
     * badge stays out of the way until the latest is more than a fifth of a
     * screen past the right edge.
     */
    val farFromLatest: Boolean
        get() {
            if (followLatest || series.size == 0) return false
            val behind = (series.size - 1) - (firstVisible + barsVisible)
            return behind > barsVisible * 0.2
        }

    /**
     * True only when the price window has been moved or stretched *far* from
     * where it would size itself — a real change, not a small nudge. Compares the
     * current window to what [autoscale] would produce for the same bars: the
     * "Auto fit" way back appears when the view is notably taller or shorter, or
     * shifted well off centre, and stays hidden for the small adjustments that do
     * not need undoing.
     */
    val priceFarFromAuto: Boolean
        get() {
            if (!priceLocked || series.size == 0) return false
            var lo = Double.MAX_VALUE; var hi = -Double.MAX_VALUE
            for (i in firstIndex..lastIndex) { lo = min(lo, series.lows[i]); hi = max(hi, series.highs[i]) }
            if (lo == Double.MAX_VALUE) return false
            val pad = max((hi - lo) * 0.08, 1e-9)
            val autoMin = lo - pad; val autoMax = hi + pad
            val autoSpan = autoMax - autoMin
            if (autoSpan <= 0) return false
            val spanRatio = (priceMax - priceMin) / autoSpan
            val centreShift = abs((priceMax + priceMin) / 2 - (autoMax + autoMin) / 2)
            return spanRatio < 0.7 || spanRatio > 1.4 || centreShift > autoSpan * 0.4
        }

    /**
     * Slide the price window up or down by a drag, without changing its height.
     *
     * Dragging the chart itself used to move only sideways, which meant the one
     * thing you cannot do on a phone was look above or below price — the very
     * thing you want when a level is just off screen. Moving it by hand takes
     * the price window off autoscale; "auto" puts it back.
     */
    fun panPrice(dy: Float) {
        if (plotHeight <= 0f) return
        val span = priceMax - priceMin
        if (span <= 0.0) return
        // Down on the screen is up in price: the chart follows the finger.
        val by = dy / plotHeight * span
        priceMin += by
        priceMax += by
        priceLocked = true
    }

    /** True when the left edge is near the oldest bar: time to backfill. */
    fun needsOlder(): Boolean = firstVisible < 20
}

/** "Nice" grid steps for the price axis. */
/**
 * A round price step that divides `range` into roughly `targetLines` gaps.
 *
 * Callers pass the whole range, not a pre-divided one: dividing twice is what
 * turned the price axis into a wall of numbers.
 */
fun niceStep(range: Double, targetLines: Int = 6): Double {
    if (range <= 0) return 1.0
    val raw = range / targetLines.coerceAtLeast(1)
    val mag = Math.pow(10.0, Math.floor(Math.log10(raw)))
    val norm = raw / mag
    // Round the step *up*, so the axis never asks for more lines than fit.
    // A fine ladder rather than 1/2/5: MT5 divides the window into ~18 levels
    // and gets finer as you zoom, and a coarse ladder lands three times too
    // far away and shows a third as many.
    val nice = when {
        norm <= 1.0 -> 1.0
        norm <= 1.5 -> 1.5
        norm <= 2.0 -> 2.0
        norm <= 2.5 -> 2.5
        norm <= 3.0 -> 3.0
        norm <= 4.0 -> 4.0
        norm <= 5.0 -> 5.0
        norm <= 6.0 -> 6.0
        norm <= 8.0 -> 8.0
        else -> 10.0
    }
    return nice * mag
}

/** One tick on an axis: the value it sits at and the text to draw. */
data class AxisTick(val value: Double, val text: String)

/**
 * The price labels for a [min, max] window, at most [maxLabels] of them.
 *
 * Spacing is guaranteed by construction, not by a per-label gap check: the step
 * comes from [niceStep], which rounds *up*, so the window never yields more than
 * `maxLabels` ticks and never two closer than `range / maxLabels`. A gap check
 * that ran per label is what broke this before — it assumed the labels came out
 * top-to-bottom when the loop ran bottom-to-top, and rejected all but the first.
 *
 * `digits` is the instrument's own precision, a floor on the decimals so a
 * whole-number step never renders 4293.19 as "4293".
 */
fun priceAxisTicks(min: Double, max: Double, maxLabels: Int, digits: Int = 0): List<AxisTick> {
    if (max <= min || maxLabels < 1) return emptyList()
    val step = niceStep(max - min, maxLabels)
    val decimals = maxOf(digits, decimalsFor(step))
    val out = ArrayList<AxisTick>()
    var p = Math.ceil(min / step) * step
    var guard = 0
    val cap = maxLabels * 3
    // A hair of tolerance for a tick that lands on `max` but for float error,
    // not the half-step that used to add a whole extra label past the top.
    val top = max + step * 1e-6
    while (p <= top && guard < cap) {
        // Snap p to the step grid so 3 * 0.1 prints 0.3, not 0.30000000000000004.
        val v = Math.round(p / step) * step
        out.add(AxisTick(v, String.format(java.util.Locale.UK, "%.${decimals}f", v)))
        p += step
        guard++
    }
    return out
}

/**
 * Decimals a step needs: a 0.01 step wants 2, a 50 step wants 0 — and a 1.5
 * step wants 1, or every other label rounds onto its neighbour.
 */
fun decimalsFor(step: Double): Int {
    var decimals = 0
    var v = step
    while (decimals < 6 && Math.abs(v - Math.round(v)) > 1e-9) {
        v *= 10
        decimals++
    }
    return decimals
}

/**
 * Round clock steps for the time axis, so labels land on :00, :15, the hour or
 * the day rather than wherever a bar happens to fall. Never finer than one bar
 * — there is nothing to label between two bars.
 */
val TIME_STEPS = longArrayOf(
    60, 5 * 60, 15 * 60, 30 * 60,
    3600, 2 * 3600, 4 * 3600, 6 * 3600, 12 * 3600,
    86_400, 2 * 86_400, 7 * 86_400, 14 * 86_400,
    30 * 86_400, 90 * 86_400, 180 * 86_400, 365 * 86_400,
)

/** A label on the time axis: when it is, and whether it opens a new day. */
data class TimeTick(val time: Long, val startsDay: Boolean)

/**
 * The times to label between two times, on the clock rather than on the bars.
 *
 * Walking the bars and labelling every nth one gives labels at arbitrary times
 * and none at all across a weekend gap, because the gap has no bars in it. The
 * axis reads as a clock, so the labels are clock times: every whole step from
 * the first one inside the window. Which of them a bar happens to sit under is
 * the chart's business, not the axis's.
 */
fun timeAxisTicks(
    fromTime: Long,
    toTime: Long,
    step: Long,
    maxLabels: Int = 24,
    openAt: ((Long) -> Long)? = null,
): List<TimeTick> {
    if (step <= 0 || toTime <= fromTime) return emptyList()
    val out = ArrayList<TimeTick>()
    // The first whole step at or after the left edge.
    var t = Math.floorDiv(fromTime, step) * step
    if (t < fromTime) t += step
    var prev = t - step
    var guard = 0
    while (t <= toTime && out.size < maxLabels && guard++ < 10_000) {
        // A closed market (weekend, daily break) has no bars, so the chart
        // draws it one bar wide. Ticks in it would all pile onto that one bar
        // and use up the label allowance, leaving the rest of the axis blank:
        // skip to the first whole step once trading resumes.
        val open = openAt?.invoke(t) ?: t
        if (open > t) {
            t = Math.floorDiv(open + step - 1, step) * step
            continue
        }
        // A new day against the last label, so the first label after a
        // weekend is dated too.
        val startsDay = Math.floorDiv(t, 86_400L) != Math.floorDiv(prev, 86_400L)
        out.add(TimeTick(t, startsDay))
        prev = t
        t += step
    }
    return out
}

fun niceTimeStep(wantedSeconds: Double, barSeconds: Long): Long {
    val floor = barSeconds.coerceAtLeast(1)
    for (s in TIME_STEPS) if (s >= wantedSeconds && s >= floor) return s
    return TIME_STEPS.last().coerceAtLeast(floor)
}
