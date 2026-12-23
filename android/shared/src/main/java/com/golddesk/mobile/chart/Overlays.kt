package com.golddesk.mobile.chart

import android.graphics.Paint
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.nativeCanvas
import kotlin.math.abs

private val SupportColor: Color get() = com.golddesk.mobile.ui.Palette.up
private val ResistanceColor: Color get() = com.golddesk.mobile.ui.Palette.down
private val SwingColor = Color(0xFF7FA8D9)

// The detectors return everything they find; a phone screen can show a
// fraction of it before the labels are the chart. These caps keep the newest,
// strongest few and drop labels that would land on top of each other.
private const val MAX_SWING_LABELS = 4
private const val MAX_STRUCTURE_LABELS = 3
private const val LABEL_MIN_GAP_PX = 64f

/**
 * Auto-markup layers from the core, each gated by [ChartModel.overlays].
 *
 * The ordering work is done once per markup rather than per frame: the
 * detectors return the same lists until the engine recomputes them, and
 * re-sorting four lists on every redraw was pure waste.
 */
fun DrawScope.drawOverlays(model: ChartModel, paint: Paint) {
    val m = model.markup ?: return
    if (m.symbol != model.symbol || m.timeframe != model.timeframe) return
    val ordered = model.orderedMarkup()
    val st = model.state
    val on = model.overlays.filterNot { model.isHidden(it) }.toSet()
    if (on.isEmpty()) return

    // Behind lines and labels; inversion begins at its confirming candle,
    // never back-painted as though it was known at the original formation.
    val gapLabels = mutableListOf<Float>()
    for (g in m.gaps.asReversed()) {
        val layer = if (g.inverted) Overlay.IFVG else Overlay.FVG
        if (layer !in on || g.hi <= g.lo) continue
        // Only what price has not traded into yet. A gap filled right through
        // is spent and not drawn; an iFVG too, even before a candle closes
        // beyond it (the desk's strategies still see it until then).
        if (g.fillFraction >= 0.999) continue
        val taken = (g.hi - g.lo) * g.fillFraction.coerceIn(0.0, 1.0)
        val hi = if (g.bullish) g.hi - taken else g.hi
        val lo = if (g.bullish) g.lo else g.lo + taken
        val x = maxOf(0f, st.xOfTime(g.activeFrom) + st.barWidthPx.toFloat() / 2f)
        val top = st.yOf(hi)
        val bottom = st.yOf(lo)
        if (x >= st.plotWidth || bottom < 0f || top > st.plotHeight) continue
        val zs = model.studies.zones
        val color = (if (g.inverted) zs.inverseGapColour else zs.gapColour)?.let { Color(it) } ?: Overlay.colorOf(layer)
        drawRect(color.copy(alpha = ((if (g.inverted) 0.13f else 0.09f) * zs.opacity.scale).coerceAtMost(0.6f)), Offset(x, top), Size(st.plotWidth - x, bottom - top))
        val dash = PathEffect.dashPathEffect(floatArrayOf(6f, 5f))
        drawLine(color.copy(alpha = 0.7f), Offset(x, top), Offset(st.plotWidth, top), 1.2f, pathEffect = if (g.inverted) dash else null)
        drawLine(color.copy(alpha = 0.7f), Offset(x, bottom), Offset(st.plotWidth, bottom), 1.2f, pathEffect = if (g.inverted) dash else null)
        val mid = (top + bottom) / 2f
        drawLine(color.copy(alpha = 0.4f), Offset(x, mid), Offset(st.plotWidth, mid), 1f, pathEffect = dash)
        val labelY = (top + 15f).coerceIn(15f, maxOf(15f, st.plotHeight - 4f))
        if (gapLabels.none { abs(it - labelY) < 18f }) {
            val age = ageLabel(model, g.activeFrom)
            val label = buildString {
                append(if (g.inverted) "iFVG" else "FVG").append(if (g.bullish) "↑" else "↓")
                if (age != null) append(" ").append(age)
                append(" · ").append((g.fillFraction * 100).toInt()).append("% filled")
            }
            paint.color = color.toArgb()
            // Right-aligned, but never past the plot: a gap that starts near
            // the right edge used to push its label off the end and lose the
            // last word of it. Adding the age made the labels long enough for
            // that to start happening on ordinary gaps.
            val labelX = (st.plotWidth - paint.measureText(label) - 6f).coerceAtLeast(4f)
            drawContext.canvas.nativeCanvas.drawText(label, labelX, labelY, paint)
            gapLabels += labelY
        }
    }

    if (Overlay.LEVELS in on) {
        val labelYs = mutableListOf<Float>()
        for (l in ordered.levels) {
            val zs = model.studies.zones
            val color = (if (l.kind == "support") zs.supportColour else zs.resistanceColour)?.let { Color(it) } ?: if (l.kind == "support") SupportColor else ResistanceColor
            val yTop = st.yOf(l.hi)
            val yBot = st.yOf(l.lo)
            if (yBot < 0 || yTop > st.plotHeight) continue
            val h = maxOf(1.5f, yBot - yTop)
            // The band is drawn from the pivot that last confirmed the level,
            // not across the whole screen, and not from the oldest pivot in
            // the cluster: measured against live XAUUSD markup, every zone's
            // first pivot sat outside the 50-bar view, so anchoring there
            // clamped to the left edge and changed nothing. The last touch is
            // where the level applies now. The right edge stays at now,
            // because the engine only returns zones that are still live.
            val x0 = leftEdge(st, l.lastTime)
            if (x0 >= st.plotWidth) continue
            // 0.07 was invisible against the dark ground. A zone has to read as
            // a band at a glance, and its edges have to be findable.
            drawRect(color.copy(alpha = (0.16f * zs.opacity.scale).coerceAtMost(0.6f)), Offset(x0, yTop), Size(st.plotWidth - x0, h))
            drawLine(color.copy(alpha = 0.55f), Offset(x0, yTop), Offset(st.plotWidth, yTop), 1f)
            drawLine(color.copy(alpha = 0.55f), Offset(x0, yTop + h), Offset(st.plotWidth, yTop + h), 1f)
            val y = st.yOf(l.price)
            drawLine(color.copy(alpha = 0.7f), Offset(x0, y), Offset(st.plotWidth, y), 1.2f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(3f, 7f)))
            // labels stack on top of each other when two zones are close, so
            // one of them wins and the other is just a band
            if (labelYs.none { abs(y - it) <= 18f }) {
                paint.color = color.toArgb()
                val testing = model.series.size > 0 && model.series.closes[model.series.size - 1] in l.lo..l.hi
                // Two different ages, and they answer different questions:
                // how long the level has existed at all, and how long since
                // anyone last tested it. A three-day-old level being hit right
                // now is not the same trade as one nobody has touched since.
                val born = ageLabel(model, l.firstTime)
                val tested = ageLabel(model, l.lastTime)
                val text = buildString {
                    append(if (l.kind == "support") "S" else "R").append(" ×").append(l.touches)
                    if (born != null) append(" · ").append(born)
                    when {
                        testing -> append(" · testing")
                        tested != null -> append(" · last ").append(tested)
                    }
                }
                drawContext.canvas.nativeCanvas.drawText(text, labelStart(st, paint.measureText(text), x0 + 4f), y - 4f, paint)
                labelYs += y
            }
        }
    }

    // Retracement of the leg the market is working on. Drawn only across that
    // leg and forward, never the whole screen, for the same reason the zones
    // are not: the levels did not exist before the leg that made them.
    val f = m.fib
    if (Overlay.FIB in on && f != null && f.levels.isNotEmpty()) {
        val color = Overlay.colorOf(Overlay.FIB)
        val x0 = leftEdge(st, f.fromTime)
        if (x0 < st.plotWidth) {
            // The 0.5-0.618 band is where a pullback most often ends, so it is
            // shaded rather than left as two more lines among five.
            val pocketTop = f.levels.firstOrNull { it.ratio == 0.5 }?.price
            val pocketBottom = f.levels.firstOrNull { it.ratio == 0.618 }?.price
            if (pocketTop != null && pocketBottom != null) {
                val a = st.yOf(pocketTop)
                val b = st.yOf(pocketBottom)
                drawRect(color.copy(alpha = 0.10f), Offset(x0, minOf(a, b)), Size(st.plotWidth - x0, abs(b - a)))
            }
            for (l in f.levels) {
                val y = st.yOf(l.price)
                if (y < 0f || y > st.plotHeight) continue
                // A level price has already tested is drawn solid; one it has
                // not reached is dashed, because it is still a forecast.
                drawLine(
                    color.copy(alpha = if (l.reached) 0.75f else 0.4f),
                    Offset(x0, y), Offset(st.plotWidth, y), if (l.reached) 1.4f else 1f,
                    pathEffect = if (l.reached) null else PathEffect.dashPathEffect(floatArrayOf(4f, 6f)),
                )
                paint.color = color.toArgb()
                val text = "${(l.ratio * 100).toInt()}%"
                drawContext.canvas.nativeCanvas.drawText(text, labelStart(st, paint.measureText(text), x0 + 4f), y - 3f, paint)
            }
            // The leg itself, so it is clear which swing these came from.
            val legStart = Offset(x0, st.yOf(f.fromPrice))
            val legEnd = Offset(leftEdge(st, f.toTime), st.yOf(f.toPrice))
            drawLine(color.copy(alpha = 0.5f), legStart, legEnd, 1.2f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(2f, 4f)))
        }
    }

    // Where the orders of everyone who traded a session are resting. Drawn
    // across the session that made them and forward, never the whole chart.
    if (Overlay.SESSIONS in on) {
        val color = Overlay.colorOf(Overlay.SESSIONS)
        for (ses in m.sessions) {
            val x0 = leftEdge(st, ses.start)
            if (x0 >= st.plotWidth) continue
            for ((price, taken, what) in listOf(
                Triple(ses.high, ses.highTaken, "H"),
                Triple(ses.low, ses.lowTaken, "L"),
            )) {
                val y = st.yOf(price)
                if (y < 0f || y > st.plotHeight) continue
                // A level already traded through has done its job; one price
                // has not been back for is still where it is being drawn to.
                // Solid for untaken, faint and dashed once swept.
                drawLine(
                    color.copy(alpha = if (taken) 0.3f else 0.8f),
                    Offset(x0, y), Offset(st.plotWidth, y), if (taken) 1f else 1.6f,
                    pathEffect = if (taken) PathEffect.dashPathEffect(floatArrayOf(5f, 6f)) else null,
                )
                paint.color = color.toArgb()
                val label = buildString {
                    append(ses.name).append(' ').append(what)
                    if (ses.open) append(" · open") else if (taken) append(" · swept")
                }
                drawContext.canvas.nativeCanvas.drawText(label, labelStart(st, paint.measureText(label), x0 + 4f), y - 3f, paint)
            }
        }
    }

    if (Overlay.TREND_LINES in on) {
        // Colour-blind mode leans on weight, not just hue: the lines are drawn
        // thicker and fully opaque so they read at a glance without depending on
        // telling green from red.
        val cb = com.golddesk.mobile.ui.Palette.colourBlind
        val solidW = if (cb) 4f else 2.6f
        val dashW = if (cb) 3f else 1.8f
        val dotR = if (cb) 4.5f else 3.2f
        for (t in ordered.trendLines) {
            val x1 = st.xOfTime(t.t1) + st.barWidthPx.toFloat() / 2f
            val y1 = st.yOf(t.p1)
            val x2 = st.xOfTime(t.t2) + st.barWidthPx.toFloat() / 2f
            val y2 = st.yOf(t.p2)
            if (x2 <= x1) continue
            val (xe, ye) = DrawingGeometry.rayEnd(st, x1, y1, x2, y2)
            val color = if (t.kind == "support") SupportColor else ResistanceColor
            // On a dark chart a thin translucent line disappears; the score
            // varies the weight instead, and the anchors say where it was drawn.
            // In colour-blind mode the weight floor is raised so even the
            // weakest line is unmistakable.
            val alpha = if (cb) 1f else (0.72f + 0.28f * t.score.toFloat()).coerceIn(0.72f, 1f)
            drawLine(color.copy(alpha = alpha), Offset(x1, y1), Offset(x2, y2), solidW)
            drawLine(color.copy(alpha = alpha * if (cb) 0.85f else 0.6f), Offset(x2, y2), Offset(xe, ye), dashW, pathEffect = PathEffect.dashPathEffect(floatArrayOf(7f, 7f)))
            drawCircle(color.copy(alpha = alpha), dotR, Offset(x1, y1))
            drawCircle(color.copy(alpha = alpha), dotR, Offset(x2, y2))
        }
    }

    if (Overlay.SWINGS in on) {
        var labelled = 0
        var lastX = Float.NEGATIVE_INFINITY
        // newest first, so the labels you get are the ones that still matter
        for (s in ordered.swings) {
            val x = st.xOfTime(s.time) + st.barWidthPx.toFloat() / 2f
            if (x < -10 || x > st.plotWidth) continue
            val py = st.yOf(s.price)
            drawCircle(SwingColor.copy(alpha = 0.8f), 2.5f, Offset(x, py + if (s.high) -4f else 4f))
            if (s.label.isNotEmpty() && labelled < MAX_SWING_LABELS && abs(x - lastX) > LABEL_MIN_GAP_PX) {
                paint.color = SwingColor.toArgb()
                drawContext.canvas.nativeCanvas.drawText(s.label, x - 7f, py + if (s.high) -11f else 19f, paint)
                labelled++
                lastX = x
            }
        }
    }

    if (Overlay.STRUCTURE in on) {
        var labelled = 0
        var lastX = Float.NEGATIVE_INFINITY
        for (e in ordered.structure) {
            if (labelled >= MAX_STRUCTURE_LABELS) break
            val x = st.xOfTime(e.time) + st.barWidthPx.toFloat() / 2f
            if (x < -10 || x > st.plotWidth) continue
            if (abs(x - lastX) <= LABEL_MIN_GAP_PX) continue
            val y = st.yOf(e.price)
            val color = if (e.bullish) SupportColor else ResistanceColor
            val text = when (e.kind) { "bos" -> "BOS"; "choch" -> "CHoCH"; else -> "MSS" } + if (e.bullish) "↑" else "↓"
            drawLine(color.copy(alpha = 0.5f), Offset(x - 26f, y), Offset(x + 4f, y), 1.2f)
            paint.color = color.toArgb()
            drawContext.canvas.nativeCanvas.drawText(text, x - 24f, y + if (e.bullish) 14f else -5f, paint)
            labelled++
            lastX = x
        }
    }
    paint.color = android.graphics.Color.WHITE
}

/**
 * Where a label starts so that it reads in full and stays inside the plot.
 *
 * It sits at the start of what it names where there is room, and slides left
 * when there is not. Running off the right edge loses the end of the text,
 * which is where these labels keep their most specific word.
 */
private fun labelStart(st: ChartState, width: Float, from: Float): Float {
    val rightmost = st.plotWidth - width - 6f
    return from.coerceIn(4f, maxOf(4f, rightmost))
}

/**
 * Where a zone's band begins on screen, clipped to the plot.
 *
 * A zone older than the loaded history has no bar to anchor to, so it starts
 * at the left edge: the honest answer is "from before what you can see", not
 * a band that stops in the middle of nowhere.
 */
internal fun leftEdge(st: ChartState, time: Long): Float {
    if (time <= 0L) return 0f
    return (st.xOfTime(time) + st.barWidthPx.toFloat() / 2f).coerceIn(0f, st.plotWidth)
}

/**
 * How long ago [timeSeconds] was, short enough to sit in a chart label.
 *
 * Null when there is no clock yet or the stamp is in the future: a wrong age
 * is worse than none, because a number on a chart is read as fact.
 */
internal fun ageLabel(model: ChartModel, timeSeconds: Long): String? {
    val now = model.nowMs / 1000
    if (now <= 0L || timeSeconds <= 0L || timeSeconds > now) return null
    val secs = now - timeSeconds
    return when {
        secs < 60 -> "now"
        secs < 3600 -> "${secs / 60}m"
        secs < 86400 -> "${secs / 3600}h"
        else -> "${secs / 86400}d"
    }
}

private fun Color.toArgb(): Int = android.graphics.Color.argb(
    (alpha * 255).toInt(), (red * 255).toInt(), (green * 255).toInt(), (blue * 255).toInt(),
)
