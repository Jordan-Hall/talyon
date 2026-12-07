package com.golddesk.mobile.data

import com.golddesk.mobile.hub.HubRuntime
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Chart bars without waiting on the broker. The phone's own session asks the
 * broker for history a month at a time, and on 28 Sep an H4 chart timed out
 * doing it. The brand's desk already holds that history, and it is market
 * data, the same for every account: the chart takes it from the hub and the
 * newest bars, with the forming one, from this phone's engine. With no hub,
 * or a symbol the desk does not hold, it asks the engine as before.
 */
object ChartBars {
    private const val HUB_WAIT_MS = 6_000L

    suspend fun load(engine: CoreClient, symbol: String, tf: String, count: Int, before: Long? = null): List<CoreBar> = coroutineScope {
        val hub = HubRuntime.active()
        val history = async { hub?.let { h -> withTimeoutOrNull(HUB_WAIT_MS) { runCatching { h.client.marketBars(symbol, tf, count, before) }.getOrNull() } } }
        val local = async { runCatching { engine.bars(symbol, tf, count, before, stored = true) }.getOrNull().orEmpty() }
        val fromHub = history.await()
        if (fromHub.isNullOrEmpty()) {
            val engineBars = runCatching { engine.bars(symbol, tf, count, before) }.getOrNull().orEmpty()
            if (engineBars.isNotEmpty()) return@coroutineScope engineBars
            // Guest / Paper Chart mode fallback: load public reference bars before MT5 login.
            val publicBars = hub?.let { h ->
                withTimeoutOrNull(HUB_WAIT_MS) { runCatching { h.client.publicMarketBars(symbol, tf, count, before) }.getOrNull() }
            }.orEmpty()
            return@coroutineScope publicBars
        }
        merge(fromHub, local.await()).takeLast(count)
    }

    /**
     * One series by time. Where both the hub and this phone have the same candle
     * (usually the forming bar after opening the app mid-candle), keep the hub's
     * open and widen the high/low across both while taking the phone's live close,
     * so a partial local tick stream never erases the top/bottom of a forming candle.
     */
    fun merge(history: List<CoreBar>, local: List<CoreBar>): List<CoreBar> {
        val byTime = sortedMapOf<Long, CoreBar>()
        for (b in history) byTime[b.time] = b
        for (b in local) {
            val prev = byTime[b.time]
            byTime[b.time] = if (prev == null) b else CoreBar(
                time = b.time,
                open = prev.open,
                high = maxOf(prev.high, b.high),
                low = minOf(prev.low, b.low),
                close = b.close,
                volume = maxOf(prev.volume, b.volume),
            )
        }
        return byTime.values.toList()
    }
}
