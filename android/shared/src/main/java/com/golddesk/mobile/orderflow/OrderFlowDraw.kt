package com.golddesk.mobile.orderflow

import android.graphics.Bitmap
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import com.golddesk.mobile.chart.BarSeries
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.ChartState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min

/**
 * Draws order flow into the chart's own plot, on the chart's time and price
 * axes, shifted by the alignment offset.
 *
 * Performance: the heatmap is rasterised into one small bitmap (about half
 * the plot's resolution, at most 720 × 720) with a 256-entry colour table,
 * rebuilt only when the data, the view or the offset has changed, and drawn
 * with one `drawBitmap`. Bubbles go into two paths, bid and ask into two
 * more; every buffer, path, paint and stroke is kept between frames, so a
 * frame allocates almost nothing (a few captured locals). The chart redraws at most about 30 times a second
 * for order flow (see `rememberOrderFlowTick`).
 */
class OrderFlowPainter(private val density: Float) {
    private var bitmap: Bitmap? = null
    private var argb = IntArray(0)
    private var levels = IntArray(0)
    private var rw = 0
    private var rh = 0

    // what the raster was built for
    private var kChanges = -1L
    private var kFirst = Double.NaN
    private var kBars = Double.NaN
    private var kMin = Double.NaN
    private var kMax = Double.NaN
    private var kOffset = Double.NaN
    private var kSeries = -1
    private var kW = -1f
    private var kH = -1f
    private var kLo = -1L
    private var kHi = -1L

    private val src = android.graphics.Rect()
    private val dst = android.graphics.RectF()
    private val bitmapPaint = android.graphics.Paint().apply { isFilterBitmap = false }
    private val markText = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 9.5f * density
        typeface = android.graphics.Typeface.DEFAULT_BOLD
        textAlign = android.graphics.Paint.Align.CENTER
    }

    private val sessionLevels = LevelPainter(density)

    private val buyPath = Path()
    private val sellPath = Path()
    private val bidPath = Path()
    private val askPath = Path()
    private val lineStroke = Stroke(width = 1.5f * density)
    private val dashStroke = Stroke(width = 1.5f * density, pathEffect = PathEffect.dashPathEffect(floatArrayOf(5f * density, 3f * density)))
    private val bubbleStroke = Stroke(width = 1.4f * density)
    private val markStroke = Stroke(width = 1.2f * density)

    // one time bucket of trades, merged by price, without allocating
    private val bPrice = LongArray(BUCKET_ROWS)
    private val bBuy = LongArray(BUCKET_ROWS)
    private val bSell = LongArray(BUCKET_ROWS)
    private var bN = 0

    /** Behind the candles: the heatmap and the best bid and ask over time. */
    fun drawUnder(scope: DrawScope, model: ChartModel, store: OrderFlowStore, prefs: OrderFlowPrefs, offset: Double, up: Color, down: Color) {
        val st = model.state
        val s = model.series
        if (s.size == 0) return
        val meta = store.latestMeta() ?: return
        val plotW = st.plotWidth
        val plotH = st.plotHeight
        val scale = OrderFlowAlign.scale(meta.pd)
        val fixedLo = if (prefs.autoScale) null else OrderFlowWords.lots(prefs.fixedLoCoins, meta.lot, meta.qd)
        val fixedHi = if (prefs.autoScale) null else OrderFlowWords.lots(prefs.fixedHiCoins, meta.lot, meta.qd)

        val w = (plotW / 2f).toInt().coerceIn(16, MAX_RASTER)
        val h = (plotH / 2f).toInt().coerceIn(16, MAX_RASTER)
        val stale = kChanges != store.changes || kFirst != st.firstVisible || kBars != st.barsVisible ||
            kMin != st.priceMin || kMax != st.priceMax || kOffset != offset || kSeries != s.version ||
            kW != plotW || kH != plotH || kLo != (fixedLo ?: 0L) || kHi != (fixedHi ?: 0L) || bitmap == null
        if (stale) {
            rebuild(st, s, store, scale, offset, w, h, fixedLo, fixedHi)
            kChanges = store.changes; kFirst = st.firstVisible; kBars = st.barsVisible
            kMin = st.priceMin; kMax = st.priceMax; kOffset = offset; kSeries = s.version
            kW = plotW; kH = plotH; kLo = fixedLo ?: 0L; kHi = fixedHi ?: 0L
        }
        bitmap?.let { bmp ->
            src.set(0, 0, rw, rh)
            dst.set(0f, 0f, plotW, plotH)
            scope.drawContext.canvas.nativeCanvas.drawBitmap(bmp, src, dst, bitmapPaint)
        }

        // Best bid (solid) and best ask (dashed): told apart by the line as well as the colour.
        bidPath.reset(); askPath.reset()
        var bidOpen = false; var askOpen = false
        var lastX = 0f
        var lastBid = 0f; var lastAsk = 0f
        store.read {
            for (k in 0 until heat.size) {
                val c = heat[k]
                val x0 = st.xOf(s.indexOfTime(c.t / 1000))
                val x1 = st.xOf(s.indexOfTime((c.t + c.d) / 1000))
                if (x1 < 0f || x0 > plotW) { bidOpen = false; askOpen = false; continue }
                if (c.bb > 0) {
                    val y = st.yOf(c.bb / scale + offset)
                    if (!bidOpen) { bidPath.moveTo(x0, y); bidOpen = true } else bidPath.lineTo(x0, y)
                    bidPath.lineTo(x1, y); lastBid = y
                } else bidOpen = false
                if (c.ba > 0) {
                    val y = st.yOf(c.ba / scale + offset)
                    if (!askOpen) { askPath.moveTo(x0, y); askOpen = true } else askPath.lineTo(x0, y)
                    askPath.lineTo(x1, y); lastAsk = y
                } else askOpen = false
                lastX = x1
            }
        }
        // The ladder is fresher than the last heat column: carry the lines to it.
        store.dom.value?.let { d ->
            if (d.bb > 0 && bidOpen) { val y = st.yOf(d.bb / scale + offset); bidPath.lineTo(lastX, y); lastBid = y }
            if (d.ba > 0 && askOpen) { val y = st.yOf(d.ba / scale + offset); askPath.lineTo(lastX, y); lastAsk = y }
        }
        scope.drawPath(bidPath, up, style = lineStroke)
        scope.drawPath(askPath, down, style = dashStroke)
        if (bidOpen && lastX in 0f..plotW) {
            markText.color = up.toArgb()
            scope.drawContext.canvas.nativeCanvas.drawText("bid", min(lastX + 12f * density, plotW - 12f * density), lastBid + 12f * density, markText)
        }
        if (askOpen && lastX in 0f..plotW) {
            markText.color = down.toArgb()
            scope.drawContext.canvas.nativeCanvas.drawText("ask", min(lastX + 12f * density, plotW - 12f * density), lastAsk - 4f * density, markText)
        }
    }

    /** Over the candles: traded volume as bubbles, and the detectors' marks. */
    fun drawOver(scope: DrawScope, model: ChartModel, store: OrderFlowStore, prefs: OrderFlowPrefs, offset: Double, up: Color, down: Color, neutral: Color) {
        val st = model.state
        val s = model.series
        if (s.size == 0) return
        val meta = store.latestMeta() ?: return
        val plotW = st.plotWidth
        val scale = OrderFlowAlign.scale(meta.pd)
        val minLots = OrderFlowWords.lots(prefs.bubbleMinCoins, meta.lot, meta.qd)
        val coinsPerLot = OrderFlowWords.coins(1, meta.lot, meta.qd)
        // One bubble per price per stretch of about 12 dp, so a zoomed-out
        // chart shows volume, not a smear of overlapping one-second dots.
        val secPerPx = s.tfSeconds * st.barsVisible / plotW.toDouble()
        val bucketSec = max(1L, (secPerPx * 12f * density).toLong())

        buyPath.reset(); sellPath.reset()
        store.read {
            var current = Long.MIN_VALUE
            bN = 0
            for (k in 0 until trades.size) {
                val c = trades[k]
                val b = Math.floorDiv(c.t / 1000, bucketSec)
                if (b != current) {
                    if (current != Long.MIN_VALUE) flushBubbles(st, s, current, bucketSec, scale, offset, minLots, coinsPerLot, plotW, prefs.bubbleMode)
                    current = b; bN = 0
                }
                val r = c.rows
                for (j in 0 until r.size) accumulate(r.price[j], r.buy[j], r.sell[j])
            }
            if (current != Long.MIN_VALUE) flushBubbles(st, s, current, bucketSec, scale, offset, minLots, coinsPerLot, plotW, prefs.bubbleMode)
        }
        scope.drawPath(buyPath, up.copy(alpha = 0.55f))
        scope.drawPath(buyPath, up, style = bubbleStroke)
        scope.drawPath(sellPath, down, style = bubbleStroke)

        if (prefs.showLevels) sessionLevels.draw(scope, model, store, offset, neutral)
        if (!prefs.marks) return
        val canvas = scope.drawContext.canvas.nativeCanvas
        val r = 7f * density
        store.read {
            // Quiet needs the size cut from the whole ring; Normal and Busy skip the list entirely.
            val cutoff = if (prefs.markLevel == MarkLevel.QUIET) MarkFilter.quietCutoff(List(marks.size) { marks[it] }, prefs.hiddenMarks) else MarkFilter.NO_CUTOFF
            for (k in 0 until marks.size) {
                val m = marks[k]
                if (!MarkFilter.shows(m, prefs.hiddenMarks, cutoff)) continue
                val x = st.xOf(s.indexOfTime(m.t / 1000))
                if (x < -r || x > plotW + r) continue
                val y = st.yOf(m.p / scale + offset)
                val colour = when (m.aggressor) { 1 -> up; -1 -> down; else -> neutral }
                scope.drawCircle(colour, r, Offset(x, y), style = markStroke)
                markText.color = colour.toArgb()
                // The letter names the mark, the arrow the side: never colour alone.
                val arrow = when (m.aggressor) { 1 -> "▲"; -1 -> "▼"; else -> "" }
                canvas.drawText(OrderFlowWords.markLetter(m.what), x, y + markText.textSize * 0.36f, markText)
                if (arrow.isNotEmpty()) canvas.drawText(arrow, x, y - r - 2f * density, markText)
            }
        }
    }

    private fun accumulate(price: Long, buy: Long, sell: Long) {
        for (i in 0 until bN) {
            if (bPrice[i] == price) { bBuy[i] += buy; bSell[i] += sell; return }
        }
        if (bN == BUCKET_ROWS) return
        bPrice[bN] = price; bBuy[bN] = buy; bSell[bN] = sell; bN++
    }

    private fun flushBubbles(
        st: ChartState, s: BarSeries, bucket: Long, bucketSec: Long, scale: Double, offset: Double,
        minLots: Long, coinsPerLot: Double, plotW: Float, mode: BubbleMode,
    ) {
        if (bN == 0) return
        val x = st.xOf(s.indexOfTime(bucket * bucketSec + bucketSec / 2))
        val reach = BubbleMath.MAX_RADIUS_DP.toFloat() * density
        if (x < -reach || x > plotW + reach) return
        for (dot in BubbleMath.dots(bPrice, bBuy, bSell, bN, mode, minLots, coinsPerLot)) {
            val y = st.yOf(dot.price / scale + offset)
            val r = BubbleMath.MAX_RADIUS_DP.toFloat() * dot.size.toFloat() * density
            if (dot.value > 0) triangle(buyPath, x, y, r, true) else triangle(sellPath, x, y, r, false)
        }
    }

    /** Buyers ▲ (filled), sellers ▼ (hollow). */
    private fun triangle(p: Path, x: Float, y: Float, r: Float, upward: Boolean) {
        val tip = if (upward) y - r else y + r
        val base = if (upward) y + r * 0.7f else y - r * 0.7f
        p.moveTo(x, tip)
        p.lineTo(x - r * 0.95f, base)
        p.lineTo(x + r * 0.95f, base)
        p.close()
    }

    private fun rebuild(st: ChartState, s: BarSeries, store: OrderFlowStore, scale: Double, offset: Double, w: Int, h: Int, fixedLo: Long?, fixedHi: Long?) {
        if (bitmap == null || rw != w || rh != h) {
            bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
            argb = IntArray(w * h)
            levels = IntArray(w * h)
            rw = w; rh = h
        }
        java.util.Arrays.fill(levels, 0)
        val plotW = st.plotWidth
        val plotH = st.plotHeight
        val unitsLow = (st.priceMin - offset) * scale
        val unitsHigh = (st.priceMax - offset) * scale
        store.read {
            for (k in 0 until heat.size) {
                val c = heat[k]
                val x0 = st.xOf(s.indexOfTime(c.t / 1000))
                val x1 = st.xOf(s.indexOfTime((c.t + c.d) / 1000))
                if (x1 < 0f || x0 > plotW) continue
                var px0 = floor(x0 / plotW * w).toInt()
                var px1 = ceil(x1 / plotW * w).toInt()
                if (px1 <= px0) px1 = px0 + 1
                px0 = max(0, px0); px1 = min(w, px1)
                if (px0 >= px1) continue
                val sc = HeatScale.effective(c.lo, c.hi, autoLo, autoHi, fixedLo, fixedHi)
                val i0 = max(0, floor((unitsLow - c.p0) / c.tick).toInt())
                val i1 = min(c.q.size - 1, ceil((unitsHigh - c.p0) / c.tick).toInt())
                if (i0 > i1) continue
                for (i in i0..i1) {
                    val lvl = HeatColours.level(c.q[i].toLong(), sc.lo, sc.hi)
                    if (lvl == 0) continue
                    val pLow = (c.p0 + i.toLong() * c.tick) / scale + offset
                    val pHigh = pLow + c.tick / scale
                    var r0 = floor(st.yOf(pHigh) / plotH * h).toInt()
                    var r1 = ceil(st.yOf(pLow) / plotH * h).toInt()
                    if (r1 <= r0) r1 = r0 + 1
                    r0 = max(0, r0); r1 = min(h, r1)
                    if (r0 >= r1) continue
                    for (row in r0 until r1) {
                        val base = row * w
                        for (x in px0 until px1) if (lvl > levels[base + x]) levels[base + x] = lvl
                    }
                }
            }
        }
        val lut = HeatColours.LUT
        for (j in 0 until w * h) argb[j] = lut[levels[j]]
        bitmap?.setPixels(argb, 0, w, 0, 0, w, h)
    }

    companion object {
        const val MAX_RASTER = 720
        private const val BUCKET_ROWS = 512
    }
}

/**
 * The delta pane under the chart: delta per chart bar as columns (above the
 * line for more buying, below for more selling) and the session's cumulative
 * delta as a line, on the chart's own time axis.
 */
class DeltaPainter(private val density: Float) {
    private val upBars = Path()
    private val downBars = Path()
    private val cvdLine = Path()
    private val cvdStroke = Stroke(width = 1.5f * density)
    private val bearMarks = Path()
    private val bullMarks = Path()
    private val launcher = com.golddesk.mobile.data.safeBackgroundScope("DeltaPainter", Dispatchers.Default)
    @Volatile private var divergences = emptyList<DivergenceAt>()
    @Volatile private var divRunning = false
    @Volatile private var divLastStartMs = 0L
    @Volatile private var divLastChanges = -1L
    // per chart bar, reused
    private var bucketStart = LongArray(0)
    private var bucketDelta = LongArray(0)
    private var bucketCvd = LongArray(0)

    fun draw(scope: DrawScope, model: ChartModel, store: OrderFlowStore, up: Color, down: Color, line: Color, zero: Color) {
        val st = model.state
        val s = model.series
        val width = st.plotWidth
        val height = scope.size.height
        scope.drawLine(zero, Offset(0f, height / 2), Offset(width, height / 2), 1f)
        if (s.size == 0) return
        refreshDivergences(store)
        val tf = s.tfSeconds.coerceAtLeast(1)
        var n = 0
        store.read {
            if (bucketStart.size < barCount) {
                bucketStart = LongArray(barCount); bucketDelta = LongArray(barCount); bucketCvd = LongArray(barCount)
            }
            for (i in 0 until barCount) {
                val b = bar(i)
                val start = Math.floorDiv(b.t / 1000, tf) * tf
                if (n > 0 && bucketStart[n - 1] == start) {
                    bucketDelta[n - 1] += b.delta
                    bucketCvd[n - 1] = b.cvd
                } else {
                    bucketStart[n] = start; bucketDelta[n] = b.delta; bucketCvd[n] = b.cvd; n++
                }
            }
        }
        if (n == 0) return
        var maxDelta = 1L
        var minCvd = Long.MAX_VALUE; var maxCvd = Long.MIN_VALUE
        val bw = st.barWidthPx.toFloat()
        for (i in 0 until n) {
            val x = st.xOfTime(bucketStart[i])
            if (x + bw < 0f || x > width) continue
            maxDelta = max(maxDelta, abs(bucketDelta[i]))
            minCvd = min(minCvd, bucketCvd[i]); maxCvd = max(maxCvd, bucketCvd[i])
        }
        if (minCvd > maxCvd) return
        val mid = height / 2
        val half = height / 2 - 2f * density
        val bodyW = max(1f, bw * 0.7f)
        upBars.reset(); downBars.reset(); cvdLine.reset()
        var lineOpen = false
        val cvdSpan = (maxCvd - minCvd).toDouble().coerceAtLeast(1.0)
        for (i in 0 until n) {
            val left = st.xOfTime(bucketStart[i])
            if (left + bw < 0f || left > width) continue
            val x = left + bw / 2
            val d = bucketDelta[i]
            val hgt = (abs(d).toDouble() / maxDelta * half).toFloat()
            if (d > 0) upBars.addRect(androidx.compose.ui.geometry.Rect(x - bodyW / 2, mid - hgt, x + bodyW / 2, mid))
            else if (d < 0) downBars.addRect(androidx.compose.ui.geometry.Rect(x - bodyW / 2, mid, x + bodyW / 2, mid + hgt))
            val y = (height - 2f * density - (bucketCvd[i] - minCvd) / cvdSpan * (height - 4f * density)).toFloat()
            if (!lineOpen) { cvdLine.moveTo(x, y); lineOpen = true } else cvdLine.lineTo(x, y)
        }
        scope.drawPath(upBars, up)
        scope.drawPath(downBars, down)
        scope.drawPath(cvdLine, line, style = cvdStroke)

        // A divergence: a bearish one points down just above its column, a bullish one up just below it.
        val s2 = 4f * density
        val gap = 3f * density
        bearMarks.reset(); bullMarks.reset()
        for (d in divergences) {
            val start = Math.floorDiv(d.t / 1000, tf) * tf
            var i = 0
            while (i < n && bucketStart[i] != start) i++
            if (i == n) continue
            val left = st.xOfTime(start)
            if (left + bw < 0f || left > width) continue
            val x = left + bw / 2
            val hgt = (abs(bucketDelta[i]).toDouble() / maxDelta * half).toFloat()
            if (d.bullish) {
                val tip = min(mid + hgt + gap, height - 2 * s2)
                triangle(bullMarks, x, tip, s2, tipAbove = true)
            } else {
                val tip = max(mid - hgt - gap, 2 * s2)
                triangle(bearMarks, x, tip, s2, tipAbove = false)
            }
        }
        scope.drawPath(bearMarks, down)
        scope.drawPath(bullMarks, up)
    }

    /** A small triangle with its tip at ([x], [tip]) and its base 2 × [size] away from the tip. */
    private fun triangle(p: Path, x: Float, tip: Float, size: Float, tipAbove: Boolean) {
        val base = if (tipAbove) tip + 2 * size else tip - 2 * size
        p.moveTo(x - size, base)
        p.lineTo(x + size, base)
        p.lineTo(x, tip)
        p.close()
    }

    /** Starts a divergence scan when the data has changed and the last one is old enough. */
    private fun refreshDivergences(store: OrderFlowStore) {
        val now = System.currentTimeMillis()
        if (divRunning || now - divLastStartMs < LevelPainter.REFRESH_MS) return
        val changes = store.changes
        if (changes == divLastChanges) return
        val bars = store.read { List(barCount) { bar(it) } }
        divLastStartMs = now
        divLastChanges = changes
        if (bars.size < 3) { divergences = emptyList(); return }
        divRunning = true
        launcher.launch {
            try {
                val reply = runCatching { OrderFlowEngine.evaluate(DivergenceMarks.request(bars)) }.getOrNull()
                divergences = DivergenceMarks.parse(reply).mapNotNull { m ->
                    bars.getOrNull(m.index)?.let { DivergenceAt(it.t, m.bullish) }
                }
            } finally {
                divRunning = false
            }
        }
    }
}

/** A divergence placed on its bar's start time (ms), for the delta pane. */
private class DivergenceAt(val t: Long, val bullish: Boolean)

/**
 * The session levels as lines across the chart: the latest completed session's POC, VAH and VAL and the
 * naked POCs of earlier sessions, each named at the right edge. The engine runs off the main thread and at
 * most once every [REFRESH_MS]; drawing reads the last result, moved by the alignment offset at draw time.
 */
class LevelPainter(private val density: Float) {
    private val launcher = com.golddesk.mobile.data.safeBackgroundScope("LevelPainter", Dispatchers.Default)

    // Parsed at offset 0; the chart's offset is added when drawing.
    @Volatile private var lines = emptyList<LevelLine>()
    @Volatile private var running = false
    @Volatile private var lastStartMs = 0L
    @Volatile private var lastChanges = -1L

    private val label = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 9.5f * density
        typeface = android.graphics.Typeface.DEFAULT_BOLD
        textAlign = android.graphics.Paint.Align.RIGHT
    }
    private val dash = PathEffect.dashPathEffect(floatArrayOf(5f * density, 3f * density))

    fun draw(scope: DrawScope, model: ChartModel, store: OrderFlowStore, offset: Double, colour: Color) {
        val meta = store.latestMeta() ?: return
        refresh(store, meta)
        if (lines.isEmpty()) return
        val st = model.state
        val plotW = st.plotWidth
        val plotH = st.plotHeight
        val shifted = if (offset == 0.0) lines else lines.map { it.copy(price = it.price + offset) }
        val canvas = scope.drawContext.canvas.nativeCanvas
        label.color = colour.toArgb()
        for (p in LevelLines.place(shifted, st.priceMin, st.priceMax, plotH)) {
            scope.drawLine(colour, Offset(0f, p.y), Offset(plotW, p.y), 1f * density, pathEffect = if (p.label == "POC") null else dash)
            canvas.drawText(p.label, plotW - 4f * density, p.y - 3f * density, label)
        }
    }

    /** Starts a recompute when the data has changed and the last one is old enough. */
    private fun refresh(store: OrderFlowStore, meta: OfMeta) {
        val now = System.currentTimeMillis()
        if (running || now - lastStartMs < REFRESH_MS) return
        val changes = store.changes
        if (changes == lastChanges) return
        val bars = store.read { List(barCount) { bar(it) } }
        lastStartMs = now
        lastChanges = changes
        if (bars.isEmpty()) { lines = emptyList(); return }
        running = true
        launcher.launch {
            try {
                lines = LevelLines.parse(runCatching { OrderFlowEngine.evaluate(LevelLines.request(bars)) }.getOrNull(), meta.pd)
            } finally {
                running = false
            }
        }
    }

    companion object {
        const val REFRESH_MS = 2_000L
    }
}
