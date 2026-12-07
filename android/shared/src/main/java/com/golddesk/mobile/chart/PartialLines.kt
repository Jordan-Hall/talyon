package com.golddesk.mobile.chart

import com.golddesk.mobile.data.PartialPoint
import com.golddesk.mobile.data.PartialWords
import kotlin.math.abs
import kotlin.math.roundToLong

/** One take-partial point of a position or pending order, drawn on the chart as a line that can be dragged. */
data class PartialLine(
    val ticket: Long, val isOrder: Boolean, val buy: Boolean, val entry: Double,
    /** Position in the trade's open points, nearest the entry first. */
    val index: Int, val price: Double, val closePct: Double,
) {
    val label: String get() = PartialLines.label(index, closePct)
}

/** A row of the ticket's Partials section, as typed. */
data class PartialRow(val price: String, val pct: String)

/** What a drag or an add comes to: the points to save, or the reason they cannot be. */
sealed interface PartialEdit {
    data class Ok(val points: List<PartialPoint>) : PartialEdit
    data class Refused(val reason: String) : PartialEdit
}

/** The pure parts of setting partials on the chart and in the ticket: dragging maths, ordering rules and the ticket's rows. */
object PartialLines {
    const val MAX_POINTS = 4

    /** The one line said wherever partials are set. */
    const val NOTE = "Taken by the app while it is connected. Unlike your stop and target, partials are not held at the broker."

    /** "TP1 50%". */
    fun label(index: Int, closePct: Double): String {
        val pct = if (closePct == Math.rint(closePct)) closePct.toLong().toString() else String.format(java.util.Locale.UK, "%.1f", closePct)
        return "TP${index + 1} $pct%"
    }

    /** The price at a height on a linear plot: [high] at the top (y = 0), [low] at [plotHeight]. */
    fun priceFromY(y: Float, plotHeight: Float, high: Double, low: Double): Double =
        if (plotHeight <= 0f) low else low + (plotHeight - y) / plotHeight * (high - low)

    /** The nearest multiple of the tick size, free of float noise. */
    fun snap(price: Double, tick: Double): Double {
        if (tick <= 0.0 || !price.isFinite()) return price
        val snapped = (price / tick).roundToLong() * tick
        return Math.round(snapped * 1e8) / 1e8
    }

    /** Nearest the entry first, which is the order the engine takes them in. */
    fun ordered(points: List<PartialPoint>, entry: Double): List<PartialPoint> = points.sortedBy { abs(it.price - entry) }

    /** Point [index] of [points] dropped at [dropped]: snapped, kept on the profit side, never on another point, and still nearest-first. */
    fun move(points: List<PartialPoint>, index: Int, dropped: Double, buy: Boolean, entry: Double, tick: Double): PartialEdit {
        if (index !in points.indices) return PartialEdit.Refused("That point is no longer there")
        val price = snap(dropped, tick)
        val sign = if (buy) 1 else -1
        if ((price - entry) * sign <= 0) return PartialEdit.Refused("A partial sits on the profit side of the entry")
        val gap = if (tick > 0) tick / 2 else 1e-9
        if (points.withIndex().any { (i, p) -> i != index && abs(p.price - price) < gap }) return PartialEdit.Refused("Another partial is already at that price")
        val next = ordered(points.mapIndexed { i, p -> if (i == index) p.copy(price = price) else p }, entry)
        return PartialEdit.Ok(next)
    }

    /** A new point of [pct] at [dropped] among the open [points]. */
    fun add(points: List<PartialPoint>, dropped: Double, pct: Double, buy: Boolean, entry: Double, tick: Double): PartialEdit {
        if (points.size >= MAX_POINTS) return PartialEdit.Refused("A trade holds up to $MAX_POINTS partials")
        val price = snap(dropped, tick)
        val gap = if (tick > 0) tick / 2 else 1e-9
        if (points.any { abs(it.price - price) < gap }) return PartialEdit.Refused("Another partial is already at that price")
        val next = ordered(points + PartialPoint(price, pct), entry)
        PartialWords.problem(buy, entry, next)?.let { return PartialEdit.Refused(it) }
        return PartialEdit.Ok(next)
    }

    /** The open points without [index]. */
    fun remove(points: List<PartialPoint>, index: Int): List<PartialPoint> = points.filterIndexed { i, _ -> i != index }

    // ---- the ticket's rows -------------------------------------------------

    private fun text(v: Double, digits: Int) = String.format(java.util.Locale.UK, "%.${digits}f", v)

    /** The rows to start from: a third and two thirds of the way to the target, closing half then a quarter. */
    fun suggestRows(buy: Boolean, entry: Double, stop: Double, target: Double, pip: Double, digits: Int): List<PartialRow> =
        PartialWords.suggest(buy, entry, stop, target, pip).map { PartialRow(text(it.price, digits), String.format(java.util.Locale.UK, "%.0f", it.closePct)) }

    /** The rows as points, or null while any price or percent is not a number. */
    fun points(rows: List<PartialRow>): List<PartialPoint>? {
        val out = rows.map { r ->
            val price = r.price.trim().replace(',', '.').toDoubleOrNull()?.takeIf { it.isFinite() } ?: return null
            val pct = r.pct.trim().replace(',', '.').toDoubleOrNull()?.takeIf { it.isFinite() } ?: return null
            PartialPoint(price, pct)
        }
        return out
    }

    /** Why the ticket's rows cannot be sent with the trade, or null. */
    fun problem(buy: Boolean, entry: Double, rows: List<PartialRow>): String? {
        val pts = points(rows) ?: return "Type a price and a percent for each partial"
        return PartialWords.problem(buy, entry, ordered(pts, entry))
    }

    /** What the ticket attaches: the rows as points, nearest the entry first. */
    fun toSend(entry: Double, rows: List<PartialRow>): List<PartialPoint> = ordered(points(rows).orEmpty(), entry)

    /** Said when the trade went through but its partials did not save. */
    fun attachFailure(reason: String): String = "The trade is open, but its partials could not be saved: $reason. Add them from the trade."
}
