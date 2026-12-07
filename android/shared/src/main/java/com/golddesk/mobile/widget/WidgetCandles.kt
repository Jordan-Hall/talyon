package com.golddesk.mobile.widget

import android.content.Context
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreClient
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.util.concurrent.ConcurrentHashMap

/** The candles of one market and timeframe, and when they were fetched. */
@Serializable
data class CandleSet(val symbol: String = "", val tf: String = "", val atMs: Long = 0, val bars: List<WidgetBar> = emptyList())

/**
 * Candles for the markets and chart widgets. They come from the engine's stored bars
 * (never a wait on the broker), at most once a minute per market and timeframe, and only
 * for what a placed widget draws.
 */
object WidgetCandles {
    private const val PREFS = "widget_candles"
    /** A market and timeframe is fetched again after this long. */
    const val EVERY_MS = 60_000L
    private val json = Json { ignoreUnknownKeys = true }
    private val lastFetch = ConcurrentHashMap<String, Long>()
    private val lastLive = ConcurrentHashMap<String, Long>()
    /** The broker is asked directly (slow, 12-30 s) at most this often when the engine has none stored. */
    const val LIVE_EVERY_MS = 5 * 60_000L

    fun key(symbol: String, tf: String) = "$symbol|$tf"

    /** True when [symbol] at [tf] may be fetched at [nowMs]: never fetched, or a minute or more ago. */
    fun due(lastMs: Long?, nowMs: Long): Boolean = lastMs == null || lastMs == 0L || nowMs - lastMs >= EVERY_MS || nowMs < lastMs

    /** True when the broker may be asked for live bars at [nowMs]: at most every [LIVE_EVERY_MS]. */
    fun liveDue(lastMs: Long?, nowMs: Long): Boolean = lastMs == null || nowMs - lastMs >= LIVE_EVERY_MS || nowMs < lastMs

    fun toBars(bars: List<CoreBar>): List<WidgetBar> =
        bars.map { WidgetBar(it.time, it.open, it.high, it.low, it.close) }.filter { it.valid }.sortedBy { it.t }

    /** How many bars to ask for: a day of quarter hours for a sparkline, a little over the chart's count otherwise. */
    fun count(tf: String): Int = if (tf == WidgetTimeframes.SPARK) WidgetTimeframes.SPARK_COUNT else WidgetTimeframes.CHART_COUNT + 10

    fun load(context: Context, symbol: String, tf: String): CandleSet? {
        val text = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(key(symbol, tf), null) ?: return null
        return runCatching { json.decodeFromString(CandleSet.serializer(), text) }.getOrNull()
    }

    fun save(context: Context, set: CandleSet) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putString(key(set.symbol, set.tf), json.encodeToString(CandleSet.serializer(), set))
            .apply()
    }

    /** Drop the candles no placed widget draws any more. */
    fun prune(context: Context, wanted: Set<Pair<String, String>>) {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val keep = wanted.map { key(it.first, it.second) }.toSet()
        val stale = prefs.all.keys.filter { it !in keep }
        if (stale.isNotEmpty()) prefs.edit().apply { stale.forEach { remove(it) } }.apply()
    }

    /**
     * Fetch the candles that are due for [wanted]. Returns true when any were saved. A
     * failed market is skipped and tried again after the minute.
     */
    suspend fun refresh(context: Context, client: CoreClient, wanted: Set<Pair<String, String>>, nowMs: Long): Boolean {
        var any = false
        for ((symbol, tf) in wanted) {
            val k = key(symbol, tf)
            if (!due(lastFetch[k] ?: load(context, symbol, tf)?.atMs, nowMs)) continue
            lastFetch[k] = nowMs
            try {
                var bars = toBars(client.bars(symbol, tf, count(tf), stored = true))
                // Nothing stored for a market only a widget draws: ask the broker, rarely. This runs on
                // the widgets' own scope, never under a lock the app or the screen waits on.
                if (bars.isEmpty() && liveDue(lastLive[k], nowMs)) {
                    lastLive[k] = nowMs
                    bars = toBars(client.bars(symbol, tf, count(tf)))
                }
                if (bars.isNotEmpty()) {
                    save(context, CandleSet(symbol, tf, nowMs, bars))
                    any = true
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // Not stored yet or the engine is busy: keep the last candles.
            }
        }
        prune(context, wanted)
        return any
    }
}
