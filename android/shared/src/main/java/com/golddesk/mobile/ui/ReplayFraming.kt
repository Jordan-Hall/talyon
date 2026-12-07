package com.golddesk.mobile.ui

import kotlin.math.max

/**
 * The replay's framing and label rules, kept free of Compose and Android
 * graphics so they can be tested: which candles are in view, which prices
 * set the scale, and where a label may sit.
 */
internal object ReplayFraming {
    /** Candles kept in view behind the cursor while a long replay plays. */
    const val FOLLOW_BARS = 60
    /** Room on the right of the cursor, for what comes next. */
    const val AHEAD_BARS = 14

    /** The first candle and the width of the view, in candles. */
    data class Frame(val first: Double, val width: Double)

    /**
     * While playing a long trade: about the last [FOLLOW_BARS] candles before
     * the cursor, at a readable size. Finished, or a trade short enough to
     * read whole: the whole trade, from just before [start] to [last].
     */
    fun frame(start: Int, cursor: Int, total: Int, last: Int): Frame {
        val whole = (last - start + 3).toDouble() + 2
        if (cursor >= total || whole <= FOLLOW_BARS + 20) return Frame((start - 2).toDouble(), whole)
        val first = max(start - 2, cursor - FOLLOW_BARS)
        return Frame(first.toDouble(), (FOLLOW_BARS + AHEAD_BARS).toDouble())
    }

    /**
     * Trade-centred framing when viewing the completed trade: keeps short trades
     * zoomed in and centred instead of squashing them into the right edge behind
     * 40+ pre-entry candles.
     */
    fun tradeFrame(start: Int, entryIndex: Int?, exitIndex: Int?, total: Int): Frame {
        if (entryIndex == null) return frame(start, total, total, max(0, total - 1))
        val endIdx = (exitIndex ?: max(entryIndex, total - 1)).coerceAtLeast(entryIndex)
        val span = endIdx - entryIndex + 1
        val lead = if (span <= 24) (span * 2).coerceIn(14, 22) else 16
        val tail = if (span <= 24) (span + 4).coerceIn(8, 14) else 12
        val first = max(0, entryIndex - lead)
        val last = endIdx + tail
        val width = (last - first + 1).coerceAtLeast(30)
        return Frame(first.toDouble(), width.toDouble())
    }

    /**
     * The trade's levels that join the price scale. A stop or target joins
     * only when it is within [reach] of the candles in view ([lo]..[hi]); one
     * far away would flatten every candle, so it stays off the scale and is
     * pinned to the edge instead (see [edge]). The entry always joins once the
     * whole trade is shown; while [following] it obeys the same reach, since
     * late in a long trade it can be far from the last candles.
     */
    fun scaled(entry: Double, others: List<Double>, lo: Double, hi: Double, reach: Double, following: Boolean = false): List<Double> {
        val near = { p: Double -> p in (lo - reach)..(hi + reach) }
        return (if (!following || near(entry)) listOf(entry) else emptyList()) + others.filter(near)
    }

    /** How far beyond the candles in view a mark may be and still join the scale: three quarters of their range. */
    fun reach(lo: Double, hi: Double): Double = (hi - lo) * 0.75

    /** 1 when [price] is above the view, -1 below it, 0 in it. */
    fun edge(price: Double, lo: Double, hi: Double): Int = when {
        price > hi -> 1
        price < lo -> -1
        else -> 0
    }

    /** A label's box in pixels. */
    data class Box(val left: Float, val top: Float, val right: Float, val bottom: Float) {
        fun hits(o: Box): Boolean = left < o.right && o.left < right && top < o.bottom && o.top < bottom
    }

    /**
     * Where a label of width [w] and text height [h] goes beside the line at
     * [lineY], starting at [x]. It tries, in order: its own side of the line,
     * the other side, then its own side and the other side moved one label
     * width left or right. Every place touches the line, so a label never
     * drifts rows away from its level. When none is clear of [placed] and
     * inside [minX]..[maxX], [top]..[bottom], it returns null and the label
     * is left out. The box's baseline is its bottom minus [pad].
     */
    fun place(
        x: Float, lineY: Float, w: Float, h: Float, above: Boolean, gap: Float, pad: Float,
        placed: List<Box>, minX: Float, maxX: Float, top: Float, bottom: Float,
    ): Box? {
        fun boxAt(left: Float, up: Boolean): Box {
            val l = left.coerceIn(minX, max(minX, maxX - w - 2 * pad))
            return if (up) Box(l, lineY - gap - h - pad, l + w + 2 * pad, lineY - gap + pad)
            else Box(l, lineY + gap - pad, l + w + 2 * pad, lineY + gap + h + pad)
        }
        val step = w + 2 * pad + gap
        val tries = listOf(
            boxAt(x, above), boxAt(x, !above),
            boxAt(x - step, above), boxAt(x + step, above),
            boxAt(x - step, !above), boxAt(x + step, !above),
        )
        return tries.firstOrNull { b -> b.top >= top && b.bottom <= bottom && placed.none { it.hits(b) } }
    }
}
