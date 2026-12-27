package com.golddesk.mobile.chart

import android.graphics.Paint
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import com.golddesk.mobile.data.PeriodLevel

/**
 * Which day, week and month levels the chart draws, in what colour and with
 * what label: Chart settings › Day / week / month levels.
 *
 * Always the PREVIOUS broker day, Monday-to-Friday week and calendar month,
 * never a rolling window and never the period still running (owner rule,
 * 11 Nov 2026). All three are on from the start.
 */
data class LevelChoice(
    val day: Boolean = true,
    val week: Boolean = true,
    val month: Boolean = true,
    /** Draw the middle (50%) lines too. */
    val mids: Boolean = true,
    /** Own colours as ARGB; null is the default for that period. */
    val dayColour: Long? = null,
    val weekColour: Long? = null,
    val monthColour: Long? = null,
    /** How lines are named: [LabelStyle]. */
    val labels: LabelStyle = LabelStyle.SHORT,
    /** Own names, e.g. "Yesterday"; blank uses the style's name. */
    val dayName: String = "",
    val weekName: String = "",
    val monthName: String = "",
    /** Which of high, low and middle show, and in what line style, for each period. */
    val dayLook: PeriodLook = PeriodLook(),
    val weekLook: PeriodLook = PeriodLook(),
    val monthLook: PeriodLook = PeriodLook(),
) {
    val any: Boolean get() = day || week || month

    fun lookOf(period: String): PeriodLook = when (period) { "week" -> weekLook; "month" -> monthLook; else -> dayLook }
    fun withLook(period: String, look: PeriodLook): LevelChoice = when (period) {
        "week" -> copy(weekLook = look); "month" -> copy(monthLook = look); else -> copy(dayLook = look)
    }
    fun withOn(period: String, on: Boolean): LevelChoice = when (period) { "week" -> copy(week = on); "month" -> copy(month = on); else -> copy(day = on) }
    fun withColour(period: String, argb: Long?): LevelChoice = when (period) { "week" -> copy(weekColour = argb); "month" -> copy(monthColour = argb); else -> copy(dayColour = argb) }
    fun withName(period: String, name: String): LevelChoice = when (period) { "week" -> copy(weekName = name); "month" -> copy(monthName = name); else -> copy(dayName = name) }

    /** One period back to the standard colour, name, lines and line style; on or off stays. */
    fun resetPeriod(period: String): LevelChoice = withColour(period, null).withName(period, "").withLook(period, PeriodLook())

    fun shows(period: String): Boolean = when (period) {
        "day" -> day
        "week" -> week
        "month" -> month
        else -> false
    }

    fun colourOf(period: String): Long? = when (period) { "week" -> weekColour; "month" -> monthColour; else -> dayColour }
    fun nameOf(period: String): String = when (period) { "week" -> weekName; "month" -> monthName; else -> dayName }.trim()
}

/**
 * What one period shows. [mid] null follows the chart's general "middle lines"
 * choice. [style] is the line style of the high and low; the middle line is
 * dashed, or dotted when the high and low are already dashed.
 */
data class PeriodLook(val high: Boolean = true, val low: Boolean = true, val mid: Boolean? = null, val style: LineStyle = LineStyle.SOLID) {
    fun encode(): String = Kv.encode(mapOf("h" to Kv.b(high), "l" to Kv.b(low), "m" to (mid?.let { Kv.b(it) } ?: ""), "s" to style.name))

    companion object {
        fun decode(s: String): PeriodLook = with(Kv) {
            val m = Kv.decode(s)
            PeriodLook(m.bool("h", true), m.bool("l", true), m["m"]?.takeIf { it.isNotEmpty() }?.let { it == "1" }, m.enum("s", LineStyle.SOLID))
        }
    }
}

/** PDH / "Prev day high" / no text beside the line. */
enum class LabelStyle(val title: String) { SHORT("Short: PDH"), WORDS("Words: Prev day high"), NONE("None") }

/**
 * The previous day, week and month high, low and middle, as horizontal lines
 * labelled at the right edge (gd-core markup/periods.rs). Mids are dashed; an
 * extreme price has traded through since is drawn dimmer and says "taken".
 */
object PeriodLevels {
    data class Line(
        val label: String,
        val price: Double,
        val period: String,
        val mid: Boolean,
        val taken: Boolean,
        val style: LineStyle = if (mid) LineStyle.DASHED else LineStyle.SOLID,
    )

    /** Colours easy to tell apart on both themes: blue, orange, purple. */
    const val DAY_DEFAULT = 0xFF3B82F6
    const val WEEK_DEFAULT = 0xFFF59E0B
    const val MONTH_DEFAULT = 0xFFA855F7

    /** The swatches the owner may pick from. */
    val SWATCHES: List<Pair<Long, String>> = listOf(
        0xFF3B82F6 to "Blue", 0xFFF59E0B to "Orange", 0xFFA855F7 to "Purple", 0xFF22C55E to "Green",
        0xFFEF4444 to "Red", 0xFF14B8A6 to "Teal", 0xFFEC4899 to "Pink", 0xFF94A3B8 to "Grey",
    )

    private fun letter(period: String): Char = when (period) { "week" -> 'W'; "month" -> 'M'; else -> 'D' }
    private fun word(period: String): String = when (period) { "week" -> "Prev week"; "month" -> "Prev month"; else -> "Prev day" }

    /** The line's name: "PDH", "Prev week low", or the owner's own "Yesterday 50%". */
    fun label(period: String, which: Char, choice: LevelChoice = LevelChoice()): String {
        val own = choice.nameOf(period)
        val part = when (which) { 'H' -> "high"; 'L' -> "low"; else -> "50%" }
        return when {
            choice.labels == LabelStyle.NONE -> ""
            own.isNotEmpty() -> "$own $part"
            choice.labels == LabelStyle.WORDS -> "${word(period)} $part"
            else -> "P${letter(period)}$which"
        }
    }

    /** The lines [choice] asks for, high, low then mid of each previous period. A running period is never drawn. */
    fun lines(periods: List<PeriodLevel>, choice: LevelChoice): List<Line> {
        if (!choice.any) return emptyList()
        val out = ArrayList<Line>()
        for (p in periods) {
            if (p.current || !choice.shows(p.period)) continue
            if (!(p.high.isFinite() && p.low.isFinite() && p.high > 0 && p.low > 0)) continue
            val look = choice.lookOf(p.period)
            val midStyle = if (look.style == LineStyle.DASHED) LineStyle.DOTTED else LineStyle.DASHED
            if (look.high) out += Line(label(p.period, 'H', choice), p.high, p.period, mid = false, taken = p.highTaken, style = look.style)
            if (look.low) out += Line(label(p.period, 'L', choice), p.low, p.period, mid = false, taken = p.lowTaken, style = look.style)
            if (look.mid ?: choice.mids) out += Line(label(p.period, 'M', choice), p.mid, p.period, mid = true, taken = false, style = midStyle)
        }
        return out
    }

    /** The colour for [period]: the owner's own, else the default. */
    fun colorOf(period: String, choice: LevelChoice = LevelChoice()): Color = Color(choice.colourOf(period) ?: when (period) {
        "week" -> WEEK_DEFAULT
        "month" -> MONTH_DEFAULT
        else -> DAY_DEFAULT
    })
}

/** One horizontal level ready to draw: its text, price, colour, line style and thickness. */
data class DrawnLevel(val label: String, val price: Double, val colour: Color, val style: LineStyle, val width: Float, val taken: Boolean, val alpha: Float = 0.9f)

fun LineStyle.effect(): PathEffect? = when (this) {
    LineStyle.SOLID -> null
    LineStyle.DASHED -> PathEffect.dashPathEffect(floatArrayOf(6f, 6f))
    LineStyle.DOTTED -> PathEffect.dashPathEffect(floatArrayOf(2f, 5f))
}

/** Draws [ChartModel.levels] across the whole plot, each labelled at the right edge in a pill with its price. */
fun DrawScope.drawPeriodLevels(model: ChartModel, paint: Paint) {
    val choice = model.levels
    if (!choice.any) return
    val m = model.markup ?: return
    if (m.symbol != model.symbol || m.timeframe != model.timeframe) return
    drawLevels(model, PeriodLevels.lines(m.periods, choice).map {
        DrawnLevel(it.label, it.price, PeriodLevels.colorOf(it.period, choice), it.style, if (it.mid) 1f else 1.6f, it.taken)
    }, paint, 1f)
}

/** The shared line-and-pill drawing for every set of levels; [textScale] sizes the pill text. */
fun DrawScope.drawLevels(model: ChartModel, levels: List<DrawnLevel>, paint: Paint, textScale: Float) {
    val st = model.state
    var lastLabelY = Float.NaN
    val digits = model.spec.digits.coerceIn(0, 8)
    val savedSize = paint.textSize
    paint.textSize = savedSize * textScale
    for (line in levels.sortedBy { it.price }) {
        val y = st.yOf(line.price)
        if (y < 0f || y > st.plotHeight) continue
        val color = line.colour.copy(alpha = if (line.taken) 0.4f else line.alpha)
        drawLine(color, Offset(0f, y), Offset(st.plotWidth, y), line.width, pathEffect = line.style.effect())
        if (line.label.isEmpty()) continue
        // Labels that would sit on top of each other: the first one wins.
        if (!lastLabelY.isNaN() && kotlin.math.abs(lastLabelY - y) < maxOf(paint.textSize * 1.4f, paint.textSize + 11f)) continue
        val text = "${line.label} ${"%.${digits}f".format(java.util.Locale.UK, line.price)}" + if (line.taken) " · taken" else ""
        val w = paint.measureText(text)
        val padH = 7f
        val padV = 5f
        val h = paint.textSize + padV * 2f
        val accentW = 3f
        val pillW = accentW + padH + w + padH
        val wanted = (st.plotWidth - pillW - 6f).coerceAtLeast(4f)
        val top = y - h / 2f
        // A trade's stop, target and entry labels win: this one moves left of them, or is not drawn.
        val left = (model.labels.fit("level", LabelBox(wanted, top, wanted + pillW, top + h)) ?: continue).left
        lastLabelY = y
        // Sleek dark translucent tag with a coloured left accent bar + hairline border
        // instead of a harsh solid yellow/orange slab.
        val pillBg = Color(0xD910141C)
        drawRoundRect(pillBg, Offset(left, top), Size(pillW, h), CornerRadius(6f, 6f))
        drawRoundRect(color, Offset(left, top), Size(accentW + 1f, h), CornerRadius(6f, 6f))
        drawRoundRect(
            color = color.copy(alpha = 0.55f),
            topLeft = Offset(left, top),
            size = Size(pillW, h),
            cornerRadius = CornerRadius(6f, 6f),
            style = androidx.compose.ui.graphics.drawscope.Stroke(1f),
        )
        paint.color = if (line.taken) android.graphics.Color.argb(180, 210, 218, 230) else android.graphics.Color.argb(245, 240, 244, 250)
        drawContext.canvas.nativeCanvas.drawText(text, left + accentW + padH, y + paint.textSize * 0.34f, paint)
    }
    paint.textSize = savedSize
}
