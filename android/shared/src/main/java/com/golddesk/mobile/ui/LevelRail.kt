package com.golddesk.mobile.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * The level rail: a trade's or a signal's prices on one vertical bar, in price
 * order (highest at the top), so a sell reads as price falling toward its
 * target. Stop, entry, targets and an entry zone are marks on the bar; the
 * live price is a ring. The stretch from entry to price is solid in the
 * profit or loss colour; profit a stop has already locked is striped.
 *
 * The same drawing is used on signal cards, trade cards and closed trades, so
 * a signal looks like the trade it becomes.
 */
object Rail {
    enum class Kind { ENTRY, STOP, TARGET, NOW, ZONE }
    enum class Tone { PLAIN, UP, DOWN, MUTED, ACCENT }

    /** One price on the rail and its two words: what it is, and what it means. */
    data class Level(
        val price: Double,
        val kind: Kind,
        val name: String,
        val detail: String = "",
        val tone: Tone = Tone.MUTED,
        /** The other edge of an entry zone (ZONE only). */
        val to: Double = price,
    )

    /**
     * Where each label's centre sits, 0 (top) to [height], in the order of
     * [prices]: at its own price where it can be, pushed apart to at least
     * [gap] where prices sit close, and kept inside the rail.
     */
    fun labelPositions(prices: List<Double>, height: Float, gap: Float): List<Float> {
        if (prices.isEmpty()) return emptyList()
        val hi = prices.max(); val lo = prices.min()
        val span = (hi - lo).takeIf { it > 0 } ?: 1.0
        val raw = prices.map { ((hi - it) / span * height).toFloat() }
        val order = raw.indices.sortedBy { raw[it] }
        val placed = FloatArray(prices.size)
        // Down the rail: never closer than the gap to the one above.
        var last = Float.NEGATIVE_INFINITY
        for (i in order) { val y = maxOf(raw[i], last + gap); placed[i] = y; last = y }
        // Back up from the bottom edge if that pushed anything off it.
        var limit = height
        for (i in order.reversed()) { val y = minOf(placed[i], limit); placed[i] = y; limit = y - gap }
        // A crowd too tall to fit is spread evenly instead.
        if (placed.any { it < 0f }) {
            val step = if (order.size > 1) height / (order.size - 1) else 0f
            order.forEachIndexed { n, i -> placed[i] = n * step }
        }
        return placed.toList()
    }
}

@Composable
private fun toneColour(t: Rail.Tone): Color = when (t) {
    Rail.Tone.PLAIN -> MaterialTheme.colorScheme.onSurface
    Rail.Tone.UP -> ProfitGreen
    Rail.Tone.DOWN -> LossRed
    Rail.Tone.MUTED -> MaterialTheme.colorScheme.onSurfaceVariant
    Rail.Tone.ACCENT -> MaterialTheme.colorScheme.primary
}

/**
 * [levels] on the rail, with the live price [now] (0 for none). [entry] and
 * [buy] shade the move; [locked] is a stop past the entry, whose stretch is
 * striped as profit already kept.
 */
@Composable
fun LevelRail(
    levels: List<Rail.Level>,
    now: Double,
    entry: Double,
    buy: Boolean,
    digits: Int,
    modifier: Modifier = Modifier,
    locked: Double = 0.0,
    height: Dp = 168.dp,
    /** What the live price means, e.g. "+222.5 pips". */
    nowDetail: String = "",
) {
    val all = levels.filter { it.price > 0 } + if (now > 0) listOf(Rail.Level(now, Rail.Kind.NOW, "now", nowDetail, Rail.Tone.PLAIN)) else emptyList()
    if (all.size < 2) return
    val prices = all.flatMap { if (it.kind == Rail.Kind.ZONE) listOf(it.price, it.to) else listOf(it.price) }
    val hi = prices.max(); val lo = prices.min()
    val span = (hi - lo).takeIf { it > 0 } ?: return
    val up = ProfitGreen; val down = LossRed
    val track = MaterialTheme.colorScheme.outline
    val ink = MaterialTheme.colorScheme.onSurface
    val bg = MaterialTheme.colorScheme.surface
    val winning = now > 0 && entry > 0 && (now - entry) * (if (buy) 1 else -1) >= 0
    val described = all.joinToString(", ") { "${it.name} ${tradePrice(it.price, digits)}" + if (it.detail.isNotBlank()) " ${it.detail}" else "" }
    // Marks sit beside their labels: in price order, spaced so close prices stay readable.
    val pad = 8.dp
    val rowH = 30.dp
    val keys = all.map { if (it.kind == Rail.Kind.ZONE) (it.price + it.to) / 2 else it.price }
    val centres = Rail.labelPositions(keys, (height - pad * 2).value, rowH.value)
    // Any other price (an average entry, a zone's edge) between its neighbours on that spacing.
    val anchors = keys.zip(centres).sortedByDescending { it.first }
    fun at(p: Double): Float {
        if (p >= anchors.first().first) return anchors.first().second
        if (p <= anchors.last().first) return anchors.last().second
        val i = anchors.indexOfFirst { it.first <= p }
        val (p1, y1) = anchors[i - 1]; val (p2, y2) = anchors[i]
        return if (p1 == p2) y1 else y1 + ((p1 - p) / (p1 - p2)).toFloat() * (y2 - y1)
    }
    Row(modifier.fillMaxWidth().height(height).semantics { contentDescription = described }) {
        Canvas(Modifier.width(26.dp).height(height)) {
            val top = pad.toPx()
            fun y(p: Double) = top + at(p).dp.toPx()
            val cx = size.width / 2
            val bar = 4.dp.toPx()
            drawRoundRect(track, Offset(cx - bar / 2, top), Size(bar, size.height - 2 * top), CornerRadius(bar / 2))
            // Locked profit: striped from the entry to the stop.
            if (locked > 0 && entry > 0) {
                val a = minOf(y(entry), y(locked)); val b = maxOf(y(entry), y(locked))
                drawLine(up.copy(alpha = 0.9f), Offset(cx, a), Offset(cx, b), bar, pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 3.dp.toPx())))
            }
            // The move so far: solid from the entry (or the locked stop) to the price.
            if (now > 0 && entry > 0) {
                val from = if (locked > 0 && winning) locked else entry
                val a = minOf(y(from), y(now)); val b = maxOf(y(from), y(now))
                drawRoundRect((if (winning) up else down), Offset(cx - bar / 2, a), Size(bar, b - a), CornerRadius(bar / 2))
            }
            all.forEachIndexed { i, l ->
                val yy = top + centres[i].dp.toPx()
                when (l.kind) {
                    Rail.Kind.ZONE -> drawRoundRect(ink.copy(alpha = 0.4f), Offset(cx - 5.dp.toPx(), yy - 7.dp.toPx()), Size(10.dp.toPx(), 14.dp.toPx()), CornerRadius(3.dp.toPx()))
                    Rail.Kind.NOW -> Unit
                    else -> {
                        val c = when (l.kind) { Rail.Kind.STOP -> down; Rail.Kind.TARGET -> up; else -> ink }
                        drawRoundRect(c, Offset(cx - 7.dp.toPx(), yy - 1.5.dp.toPx()), Size(14.dp.toPx(), 3.dp.toPx()), CornerRadius(1.5.dp.toPx()))
                    }
                }
            }
            if (now > 0) {
                val yy = y(now)
                drawCircle(bg, 8.dp.toPx(), Offset(cx, yy))
                drawCircle(ink, 6.5.dp.toPx(), Offset(cx, yy), style = Stroke(3.dp.toPx()))
            }
        }
        Box(Modifier.weight(1f).height(height)) {
            all.forEachIndexed { i, l ->
                Row(Modifier.fillMaxWidth().offset(y = pad + centres[i].dp - rowH / 2).height(rowH),
                    verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        if (l.kind == Rail.Kind.ZONE) "${tradePrice(minOf(l.price, l.to), digits)}–${tradePrice(maxOf(l.price, l.to), digits)}" else tradePrice(l.price, digits),
                        style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, maxLines = 1,
                    )
                    Text("  " + l.name, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                    Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
                        if (l.detail.isNotBlank()) Text(l.detail, style = MaterialTheme.typography.labelMedium, color = toneColour(l.tone),
                            maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}


/**
 * The same levels on one bar going across, for lists: the target always on
 * the right (a sell is mirrored), the stop a square, the entry a line (or a
 * dot per layer, hollow while waiting), targets triangles, the price a ring;
 * solid for the move so far, striped for profit a stop has locked.
 */
@Composable
fun LevelBar(levels: List<Rail.Level>, now: Double, entry: Double, buy: Boolean, modifier: Modifier = Modifier, locked: Double = 0.0) {
    val all = levels.filter { it.price > 0 }
    val prices = all.map { it.price } + listOfNotNull(now.takeIf { it > 0 })
    if (prices.size < 2) return
    val hi = prices.max(); val lo = prices.min()
    val span = (hi - lo).takeIf { it > 0 } ?: return
    val up = ProfitGreen; val down = LossRed
    val ink = MaterialTheme.colorScheme.onSurface
    val muted = MaterialTheme.colorScheme.outline
    val bg = MaterialTheme.colorScheme.surface
    val winning = now > 0 && entry > 0 && (now - entry) * (if (buy) 1 else -1) >= 0
    val layers = all.count { it.kind == Rail.Kind.ENTRY } > 1
    Canvas(modifier.fillMaxWidth().height(26.dp).semantics { contentDescription = all.joinToString(", ") { "${it.name} ${it.price}" } }) {
        val pad = 10.dp.toPx()
        val w = size.width - 2 * pad
        fun x(p: Double): Float { val f = ((p - lo) / span).toFloat(); return pad + (if (buy) f else 1f - f) * w }
        val y = size.height / 2
        drawLine(muted, Offset(pad, y), Offset(size.width - pad, y), 3.dp.toPx())
        if (locked > 0 && entry > 0) drawLine(up, Offset(x(entry), y), Offset(x(locked), y), 3.dp.toPx(),
            pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 3.dp.toPx())))
        if (now > 0 && entry > 0) {
            val from = if (locked > 0 && winning) locked else entry
            drawLine(if (winning) up else down, Offset(x(from), y), Offset(x(now), y), 5.dp.toPx())
        }
        val r = 5.dp.toPx()
        for (l in all) when (l.kind) {
            Rail.Kind.STOP -> drawRect(down, Offset(x(l.price) - r, y - r), Size(2 * r, 2 * r))
            Rail.Kind.TARGET -> {
                val cx = x(l.price)
                drawPath(androidx.compose.ui.graphics.Path().apply { moveTo(cx, y - r * 1.2f); lineTo(cx + r * 1.1f, y + r); lineTo(cx - r * 1.1f, y + r); close() }, up)
            }
            Rail.Kind.ENTRY -> if (layers) {
                if (l.detail == "waiting") drawCircle(muted, r * 0.9f, Offset(x(l.price), y), style = Stroke(2.dp.toPx()))
                else drawCircle(ink, r * 0.9f, Offset(x(l.price), y))
            } else drawLine(ink, Offset(x(l.price), y - 2 * r), Offset(x(l.price), y + 2 * r), 2.5.dp.toPx())
            else -> Unit
        }
        if (now > 0) {
            drawCircle(bg, 8.dp.toPx(), Offset(x(now), y))
            drawCircle(ink, 6.5.dp.toPx(), Offset(x(now), y), style = Stroke(3.dp.toPx()))
        }
    }
}
