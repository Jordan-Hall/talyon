package com.golddesk.mobile.orderflow

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import com.golddesk.mobile.chart.ChartModel
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.max

/**
 * Imbalance stacks beside finished candles: a short vertical tick over each
 * stack's prices, buy stacks in the up colour with an up arrow, sell stacks
 * in the down colour with a down arrow.
 *
 * Each finished bar's footprint is worked out once, off the main thread, and
 * kept by the bar's start time; at most [MAX_NEW_PER_FRAME] new bars are
 * started per frame. The bar still forming is never marked. Drawing only
 * reads the cache.
 */
class ImbalancePainter(private val density: Float) {
    private val scope = com.golddesk.mobile.data.safeBackgroundScope("ImbalancePainter", Dispatchers.Default)

    /** Chart bar start (seconds) to its stacks, prices already including the cell height. */
    private val cache = ConcurrentHashMap<Long, List<StackRange>>()
    private val pending = ConcurrentHashMap.newKeySet<Long>()
    private val running = AtomicInteger(0)
    @Volatile private var keyMeta: OfMeta? = null
    @Volatile private var keyTf = -1L

    private val line = Path()
    private val lineBuy = Path()
    private val lineSell = Path()
    private val stroke = androidx.compose.ui.graphics.drawscope.Stroke(width = 2f * density)
    private val toCompute = LongArray(MAX_NEW_PER_FRAME)

    fun draw(drawScope: DrawScope, chart: ChartModel, store: OrderFlowStore, offset: Double, up: Color, down: Color) {
        val meta = store.latestMeta() ?: return
        val st = chart.state
        val s = chart.series
        if (s.size < 2) return
        val tf = s.tfSeconds.coerceAtLeast(1)
        if (keyMeta !== meta || keyTf != tf) {
            cache.clear(); pending.clear()
            keyMeta = meta; keyTf = tf
        }
        if (cache.size > MAX_CACHED) cache.clear()

        val bw = st.barWidthPx.toFloat()
        val plotW = st.plotWidth
        val last = s.size - 1
        val first = max(0, st.firstIndex)
        val hi = minOf(st.lastIndex, last - 1) // never the bar still forming
        lineBuy.reset(); lineSell.reset()
        var want = 0
        val r = max(2f * density, bw * 0.12f).coerceAtMost(4f * density)
        for (i in hi downTo first) {
            val start = s.times[i]
            val stacks = cache[start]
            if (stacks == null) {
                if (want < MAX_NEW_PER_FRAME && start !in pending) toCompute[want++] = start
                continue
            }
            val x = st.xOf(i.toDouble()) + bw * 0.5f + bw * 0.42f
            if (x < 0f || x > plotW) continue
            for (k in stacks) {
                val yHi = st.yOf(k.high + offset)
                val yLo = st.yOf(k.low + offset)
                if (yLo < 0f && yHi < 0f) continue
                val path = if (k.buy) lineBuy else lineSell
                path.moveTo(x, yHi); path.lineTo(x, yLo)
            }
        }
        drawScope.drawPath(lineBuy, up, style = stroke)
        drawScope.drawPath(lineSell, down, style = stroke)
        // Arrows are small triangles: up ones sit above a buy tick, down ones below a sell tick.
        drawArrows(drawScope, chart, offset, up, down, first, hi, bw, r)
        if (want > 0) start(store, meta, tf, want)
    }

    private fun drawArrows(drawScope: DrawScope, chart: ChartModel, offset: Double, up: Color, down: Color, first: Int, hi: Int, bw: Float, r: Float) {
        val st = chart.state
        val s = chart.series
        val plotW = st.plotWidth
        line.reset()
        for (i in hi downTo first) {
            val stacks = cache[s.times[i]] ?: continue
            val x = st.xOf(i.toDouble()) + bw * 0.5f + bw * 0.42f
            if (x < 0f || x > plotW) continue
            for (k in stacks) if (k.buy) {
                val y = st.yOf(k.high + offset)
                line.moveTo(x, y - r * 1.6f); line.lineTo(x - r, y - 0.2f * r); line.lineTo(x + r, y - 0.2f * r); line.close()
            }
        }
        drawScope.drawPath(line, up)
        line.reset()
        for (i in hi downTo first) {
            val stacks = cache[s.times[i]] ?: continue
            val x = st.xOf(i.toDouble()) + bw * 0.5f + bw * 0.42f
            if (x < 0f || x > plotW) continue
            for (k in stacks) if (!k.buy) {
                val y = st.yOf(k.low + offset)
                line.moveTo(x, y + r * 1.6f); line.lineTo(x - r, y + 0.2f * r); line.lineTo(x + r, y + 0.2f * r); line.close()
            }
        }
        drawScope.drawPath(line, down)
    }

    /** Starts the engine for each wanted bar, never more than a few at once. */
    private fun start(store: OrderFlowStore, meta: OfMeta, tf: Long, count: Int) {
        for (n in 0 until count) {
            if (running.get() >= MAX_NEW_PER_FRAME) return
            val startSec = toCompute[n]
            if (!pending.add(startSec)) continue
            val inside = store.read {
                val from = startSec * 1000
                val to = from + tf * 1000
                val out = ArrayList<OfBar>()
                for (j in 0 until barCount) {
                    val b = bar(j)
                    if (b.t >= from && b.t < to) out.add(b)
                }
                out
            }
            // Nothing held yet, or the last minute of it is still arriving: look again later.
            if (inside.isEmpty() || !inside.all { it.final }) { pending.remove(startSec); continue }
            running.incrementAndGet()
            scope.launch {
                try {
                    val tick = inside.maxOf { it.tick }
                    val request = if (inside.size == 1) {
                        FootprintRequests.footprint(inside[0])
                    } else {
                        val merged = FootprintRequests.mergedBars(
                            OrderFlowEngine.evaluate(FootprintRequests.merge(inside, tf * 1000, tick)),
                        )
                        if (merged == null) null else FootprintRequests.footprint(merged)
                    }
                    if (request != null && keyMeta === meta && keyTf == tf) {
                        val m = FootprintModel.parse(OrderFlowEngine.evaluate(request), meta, tick)
                        val cell = tick / OrderFlowAlign.scale(meta.pd)
                        cache[startSec] = stacks(m.cells).map { StackRange(it.low, it.high + cell, it.buy) }
                    } else if (request == null) {
                        cache[startSec] = emptyList()
                    }
                } catch (e: kotlin.coroutines.cancellation.CancellationException) {
                    throw e
                } catch (e: Exception) {
                    cache[startSec] = emptyList()
                } finally {
                    pending.remove(startSec)
                    running.decrementAndGet()
                }
            }
        }
    }

    companion object {
        /** New bars started per frame, and the most running at once. */
        const val MAX_NEW_PER_FRAME = 3
        private const val MAX_CACHED = 800
    }
}
