package com.golddesk.mobile.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.TodayState
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * Equity over time for Home: each earlier day's close, then today's samples.
 * Kept free of Compose so the layout can be tested.
 */
object EquityLine {
    private const val DAY_MS = 86_400_000L

    /** The share of the width today always gets, so the day stays readable beside a month. */
    const val TODAY_WIDTH = 0.18f

    /**
     * A point on the line: [x] from 0 (oldest) to 1 (now). [atMs] is when the
     * sample was taken, or the day for an earlier day's close ([close] true);
     * null when an older desk sent no times.
     */
    data class Point(val x: Float, val value: Double, val atMs: Long? = null, val close: Boolean = false)

    /** The line, and where today's part of it begins (0 when there is no earlier day). */
    data class Layout(val points: List<Point>, val todayFrom: Float, val firstDayMs: Long?)

    /**
     * Earlier days by their date across the first part of the width, today's
     * samples evenly across the last [TODAY_WIDTH]; with no earlier day, today
     * fills it all. Today's line ends with equity now.
     */
    fun layout(today: TodayState, nowMs: Long, todayOnly: Boolean = false): Layout {
        // Times only when the desk sent one per sample; keep them paired before dropping blanks.
        val times = today.equityMs.takeIf { it.size == today.equity.size }
        val paired = today.equity.mapIndexed { i, v -> v to times?.get(i) }.filter { it.first > 0 }
        val samples = paired.map { it.first }
        fun at(i: Int) = paired[i].second
        val todayStart = nowMs - Math.floorMod(nowMs, DAY_MS)
        val past = today.days.filter { it.equity > 0 && it.dayMs < todayStart }.sortedBy { it.dayMs }
        if (past.isEmpty() || todayOnly) {
            return Layout(samples.mapIndexed { i, v -> Point(if (samples.size < 2) 1f else i.toFloat() / (samples.size - 1), v, at(i)) }, 0f, null)
        }
        val from = 1f - TODAY_WIDTH
        // A day's close is at its end; the oldest close is the left edge, today's start is `from`.
        val origin = past.first().dayMs + DAY_MS
        val span = (todayStart - origin).coerceAtLeast(1)
        val earlier = past.map { d -> Point(((d.dayMs + DAY_MS - origin).toFloat() / span).coerceIn(0f, 1f) * from, d.equity, d.dayMs, close = true) }
        val day = samples.mapIndexed { i, v -> Point(if (samples.size < 2) 1f else from + TODAY_WIDTH * i / (samples.size - 1), v, at(i)) }
        return Layout(earlier + day, from, past.first().dayMs)
    }

    /** True when there is an earlier day, so the card can offer "Since <day>" beside "Today". */
    fun hasEarlierDays(today: TodayState, nowMs: Long): Boolean {
        val todayStart = nowMs - Math.floorMod(nowMs, DAY_MS)
        return today.days.any { it.equity > 0 && it.dayMs < todayStart }
    }

    /** The point nearest a finger at [fraction] of the width (0 left, 1 right); null for no line. */
    fun nearest(layout: Layout, fraction: Float): Point? =
        layout.points.minByOrNull { kotlin.math.abs(it.x - fraction.coerceIn(0f, 1f)) }

    /** What a finger on [p] reads: "14:35" today (local time), "Close 13 Nov" for an earlier day, "" with no time. */
    fun whenLabel(p: Point, zone: ZoneId = ZoneId.systemDefault()): String = when {
        p.atMs == null -> ""
        p.close -> "Close " + dayLabel(p.atMs)
        else -> DateTimeFormatter.ofPattern("HH:mm", Locale.UK).format(Instant.ofEpochMilli(p.atMs).atZone(zone))
    }

    /**
     * The change a finger on [p] shows: against the day's start for today's
     * samples, against the close before for an earlier day; null when there
     * is nothing to compare with.
     */
    fun changeAt(layout: Layout, p: Point, startEquity: Double): Double? {
        if (!p.close) return if (startEquity > 0) p.value - startEquity else null
        val before = layout.points.takeWhile { it !== p }.lastOrNull { it.close } ?: return null
        return p.value - before.value
    }

    /** "17 Oct": the day the line starts. */
    /** "3 Mar", with the year when it is not this year: the line reaches a year back. */
    fun dayLabel(dayMs: Long, nowMs: Long = System.currentTimeMillis()): String {
        val day = Instant.ofEpochMilli(dayMs).atOffset(ZoneOffset.UTC)
        val sameYear = day.year == Instant.ofEpochMilli(nowMs).atOffset(ZoneOffset.UTC).year
        return DateTimeFormatter.ofPattern(if (sameYear) "d MMM" else "d MMM yyyy", Locale.UK).format(day)
    }
}

/**
 * Equity as a line under the big number. [todayOnly] draws today's samples
 * across the whole width with a dashed line where the day began; otherwise
 * the earlier days' closes lead into today, shaded. No words are drawn on the
 * line: the change is written in the card's corner. Touch or drag along the
 * line to read any point (its time, equity and change) in the row above it;
 * letting go clears it. Nothing until there is a line to draw.
 */
@Composable
fun EquityOverTime(today: TodayState, change: Double?, todayOnly: Boolean, nowMs: Long = System.currentTimeMillis()) {
    val line = EquityLine.layout(today, nowMs, todayOnly)
    if (line.points.size < 3) return
    val scheme = MaterialTheme.colorScheme
    val colour = if ((change ?: 0.0) < -0.004) LossRed else ProfitGreen
    val rule = scheme.outline
    val month = scheme.onSurfaceVariant.copy(alpha = 0.7f)
    val band = scheme.onSurface.copy(alpha = 0.06f)
    val guide = scheme.onSurface.copy(alpha = 0.5f)
    var touched by remember(line) { mutableStateOf<EquityLine.Point?>(null) }
    // The readout sits above the line, where the finger does not cover it; same height touched or not.
    Row(Modifier.fillMaxWidth().height(22.dp).testTag("today-equity-readout"), verticalAlignment = Alignment.CenterVertically) {
        val p = touched
        if (p == null) {
            Text("Touch the line to see any point", style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant.copy(alpha = 0.8f))
        } else {
            val delta = EquityLine.changeAt(line, p, today.startEquity)
            Text(EquityLine.whenLabel(p), style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant)
            Text(plainMoney(p.value), style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold, color = scheme.onSurface,
                modifier = Modifier.padding(start = 10.dp).weight(1f))
            delta?.let { Text(moneyWords(it, "") + if (p.close) " that day" else " today", style = MaterialTheme.typography.labelMedium, color = moneyColour(it)) }
        }
    }
    Canvas(
        Modifier.fillMaxWidth().height(80.dp).testTag("today-equity-line").pointerInput(line) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                fun at(xPx: Float) { touched = EquityLine.nearest(line, xPx / (size.width - 6.dp.toPx()).coerceAtLeast(1f)) }
                at(down.position.x)
                while (true) {
                    val event = awaitPointerEvent()
                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                    // The page took it for a scroll, or the finger lifted: stop reading.
                    if (!change.pressed || change.isConsumed) break
                    val move = change.positionChange()
                    if (kotlin.math.abs(move.x) >= kotlin.math.abs(move.y)) change.consume()
                    at(change.position.x)
                }
                touched = null
            }
        },
    ) {
        val pad = 6.dp.toPx()
        val values = line.points.map { it.value } + listOf(today.startEquity).filter { it > 0 }
        val lo = values.min(); val hi = values.max(); val span = (hi - lo).takeIf { it > 0 } ?: 1.0
        val reach = size.width - pad
        fun x(f: Float) = f * reach
        fun y(v: Double) = size.height - pad - ((v - lo) / span).toFloat() * (size.height - 2 * pad)
        if (line.todayFrom > 0f) {
            drawRoundRect(band, Offset(x(line.todayFrom), 0f), Size(size.width - x(line.todayFrom), size.height), CornerRadius(6.dp.toPx()))
        }
        // Where the day began, across today's part.
        if (today.startEquity > 0) {
            val y0 = y(today.startEquity)
            drawLine(rule, Offset(x(line.todayFrom), y0), Offset(size.width, y0), 1.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 4.dp.toPx())))
        }
        val path = Path()
        line.points.forEachIndexed { i, p -> if (i == 0) path.moveTo(x(p.x), y(p.value)) else path.lineTo(x(p.x), y(p.value)) }
        drawPath(path, if (line.todayFrom > 0f) month else colour, style = Stroke(2.dp.toPx()))
        if (line.todayFrom > 0f) {
            // Today's stretch in the day's colour over the grey earlier days.
            val day = Path()
            val from = line.points.indexOfLast { it.x <= line.todayFrom }.coerceAtLeast(0)
            line.points.drop(from).forEachIndexed { i, p -> if (i == 0) day.moveTo(x(p.x), y(p.value)) else day.lineTo(x(p.x), y(p.value)) }
            drawPath(day, colour, style = Stroke(2.5.dp.toPx()))
        }
        val p = touched
        if (p == null) {
            drawCircle(colour, 4.dp.toPx(), Offset(x(line.points.last().x), y(line.points.last().value)))
        } else {
            drawLine(guide, Offset(x(p.x), 0f), Offset(x(p.x), size.height), 1.dp.toPx())
            drawCircle(scheme.surface, 6.dp.toPx(), Offset(x(p.x), y(p.value)))
            drawCircle(colour, 4.5.dp.toPx(), Offset(x(p.x), y(p.value)))
        }
    }
    Row(Modifier.fillMaxWidth()) {
        Text(line.firstDayMs?.let { EquityLine.dayLabel(it) } ?: "Start of day", style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant, modifier = Modifier.weight(1f))
        Text("Now", style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant)
    }
    if (today.startNote.isNotBlank()) Text("The day's start: ${today.startNote}.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
