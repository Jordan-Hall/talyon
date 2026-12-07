package com.golddesk.mobile.widget

import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Context

/** The timeframes the chart widget offers, M15 first as the default. */
object WidgetTimeframes {
    val ALL = listOf("M5", "M15", "H1", "H4", "D1")
    const val DEFAULT = "M15"
    /** The markets widget's sparkline: a day of quarter-hour closes. */
    const val SPARK = "M15"
    const val SPARK_COUNT = 96
    /** Candles the chart widget draws. */
    const val CHART_COUNT = 40

    fun valid(tf: String): String = if (tf in ALL) tf else DEFAULT
}

/** What one chart widget shows. */
data class ChartConfig(val symbol: String, val tf: String)

/**
 * Each widget's choices, kept by its app widget id. Plain shared preferences, not Glance
 * state, so the refresh worker and the engine service can read which markets to fetch
 * candles for without touching the widgets.
 */
object WidgetConfig {
    private const val PREFS = "widget_config"
    /** Most markets one markets widget lists. */
    const val MAX_MARKETS = 6

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    /** "XAUUSD,BTCUSD" back to a list, blanks and repeats dropped, at most [MAX_MARKETS]. */
    fun parseMarkets(text: String?): List<String> =
        text.orEmpty().split(',').map { it.trim() }.filter { it.isNotEmpty() }.distinct().take(MAX_MARKETS)

    fun formatMarkets(symbols: List<String>): String = parseMarkets(symbols.joinToString(",")).joinToString(",")

    /** "XAUUSD|H1" back to a chart choice; null when blank. */
    fun parseChart(text: String?): ChartConfig? {
        val parts = text.orEmpty().split('|')
        val symbol = parts.getOrNull(0)?.trim().orEmpty()
        if (symbol.isEmpty()) return null
        return ChartConfig(symbol, WidgetTimeframes.valid(parts.getOrNull(1)?.trim().orEmpty()))
    }

    fun formatChart(c: ChartConfig): String = c.symbol.trim() + "|" + WidgetTimeframes.valid(c.tf)

    /** The markets a markets widget was set to, or null when it was never set. */
    fun markets(context: Context, widgetId: Int): List<String>? =
        prefs(context).getString("markets_$widgetId", null)?.let(::parseMarkets)

    fun setMarkets(context: Context, widgetId: Int, symbols: List<String>) {
        prefs(context).edit().putString("markets_$widgetId", formatMarkets(symbols)).apply()
    }

    fun chart(context: Context, widgetId: Int): ChartConfig? = parseChart(prefs(context).getString("chart_$widgetId", null))

    fun setChart(context: Context, widgetId: Int, c: ChartConfig) {
        prefs(context).edit().putString("chart_$widgetId", formatChart(c)).apply()
    }

    /** Per-widget configuration for the Sessions & Trading Coach widget. */
    fun coach(context: Context, widgetId: Int): CoachWidgetConfig =
        CoachWidgetConfig.parse(prefs(context).getString("coach_$widgetId", null))

    fun setCoach(context: Context, widgetId: Int, c: CoachWidgetConfig) {
        prefs(context).edit().putString("coach_$widgetId", c.encode()).apply()
    }

    /** Forget a removed widget's choices. */
    fun forget(context: Context, widgetIds: IntArray) {
        val edit = prefs(context).edit()
        widgetIds.forEach { edit.remove("markets_$it").remove("chart_$it").remove("coach_$it") }
        edit.apply()
    }

    /** The markets a widget without a choice shows: the watchlist's first four. */
    fun defaultMarkets(s: WidgetSnapshot?): List<String> = s?.watch.orEmpty().map { it.symbol }.filter { it.isNotBlank() }.take(4)

    /** The market a chart widget without a choice shows: the watchlist's first, else the newest open trade's. */
    fun defaultChart(s: WidgetSnapshot?): ChartConfig? {
        val symbol = s?.watch?.firstOrNull { it.symbol.isNotBlank() }?.symbol
            ?: s?.rows?.firstOrNull()?.symbol
            ?: return null
        return ChartConfig(symbol, WidgetTimeframes.DEFAULT)
    }

    private fun ids(context: Context, receiver: Class<*>): IntArray = runCatching {
        AppWidgetManager.getInstance(context).getAppWidgetIds(ComponentName(context, receiver))
    }.getOrNull() ?: IntArray(0)

    /**
     * Every (market, timeframe) a widget on the home screen draws candles for. Only widgets
     * that are placed count, so a removed widget never keeps a fetch going.
     */
    fun wanted(context: Context): Set<Pair<String, String>> {
        val snapshot = WidgetData.load(context)
        val out = linkedSetOf<Pair<String, String>>()
        ids(context, MarketsWidgetReceiver::class.java).forEach { id ->
            (markets(context, id) ?: defaultMarkets(snapshot)).forEach { out += it to WidgetTimeframes.SPARK }
        }
        ids(context, ChartWidgetReceiver::class.java).forEach { id ->
            (chart(context, id) ?: defaultChart(snapshot))?.let { out += it.symbol to it.tf }
        }
        // The watchlist widget works out today's change from the day's quarter hours: the home
        // card's own change needs slow history calls and was missing for every market (16 Nov).
        if (ids(context, WatchlistWidgetReceiver::class.java).isNotEmpty()) {
            snapshot?.watch.orEmpty().take(WatchlistWidgetModel.MAX_ROWS).forEach { out += it.symbol to WidgetTimeframes.SPARK }
        }
        return out
    }

    /** The markets any placed widget needs a quote for. */
    fun wantedSymbols(context: Context): Set<String> = wanted(context).map { it.first }.toSet()
}
