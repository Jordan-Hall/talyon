package com.golddesk.mobile.widget

import android.appwidget.AppWidgetManager
import android.content.Context
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.Image
import androidx.glance.ImageProvider
import androidx.glance.LocalContext
import androidx.glance.LocalSize
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetManager
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.actionStartActivity
import androidx.glance.appwidget.provideContent
import androidx.glance.layout.Alignment
import androidx.glance.layout.Column
import androidx.glance.layout.ContentScale
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.width
import com.golddesk.mobile.engine.EngineAlerts
import com.golddesk.mobile.engine.appLaunchIntent

/**
 * One to six markets, each with its price, today's change and a day's line of quarter-hour
 * closes. A single market on a small widget gets a larger line with the day's high and low.
 * Tap a market to open its chart. Never sends anything to the broker.
 */
class MarketsWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Responsive(
        setOf(
            DpSize(110.dp, 110.dp),
            DpSize(180.dp, 110.dp),
            DpSize(250.dp, 110.dp),
            DpSize(180.dp, 160.dp),
            DpSize(250.dp, 160.dp),
            DpSize(180.dp, 180.dp),
            DpSize(250.dp, 180.dp),
            DpSize(180.dp, 220.dp),
            DpSize(250.dp, 220.dp),
        ),
    )

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val widgetId = runCatching { GlanceAppWidgetManager(context).getAppWidgetId(id) }.getOrDefault(AppWidgetManager.INVALID_APPWIDGET_ID)
        val snapshot = WidgetData.load(context)
        val symbols = WidgetConfig.markets(context, widgetId) ?: WidgetConfig.defaultMarkets(snapshot)
        val now = System.currentTimeMillis()
        val rows = MarketsWidgetModel.rows(symbols, snapshot, { WidgetCandles.load(context, it, WidgetTimeframes.SPARK) }, now)
        val stale = snapshot != null && WidgetWords.stale(snapshot.atMs, now)
        val compact = com.golddesk.mobile.data.Prefs(context).widgetCompact
        val colours = widgetColours(context)
        val density = context.resources.displayMetrics.density
        provideContent {
            val size = LocalSize.current
            WidgetCard(colours) {
                if (rows.isEmpty()) {
                    WidgetMessage(MarketsWidgetModel.EMPTY, colours)
                    return@WidgetCard
                }
                if (rows.size == 1 || size.width < 180.dp) {
                    Single(rows, colours, size, density, stale)
                    Spacer(GlanceModifier.defaultWeight())
                } else {
                    val showHeader = size.height >= 140.dp
                    if (showHeader) WidgetHeader("Markets", colours, if (stale) "Stale" else "Today", if (stale) colours.amber else colours.muted)
                    // Each two-line row (price + % change) needs ~44 dp so % change never clips at larger font scales.
                    val headerDp = if (showHeader) 18f else 0f
                    val rowDp = if (compact) 38f else 44f
                    val baseFit = ((size.height.value - 24f - headerDp) / rowDp).toInt().coerceIn(1, WidgetConfig.MAX_MARKETS)
                    val fit = (baseFit - if (stale) 1 else 0).coerceAtLeast(1)
                    val spark = if (size.width >= 250.dp) 64f else 44f
                    val shown = rows.take(fit)
                    shown.forEach { r ->
                        MarketLine(
                            r, colours, spark, density, compact,
                            modifier = GlanceModifier.fillMaxWidth().defaultWeight(),
                        )
                    }
                }
                if (snapshot != null) StaleLine(snapshot, now, colours)
            }
        }
    }

    @androidx.compose.runtime.Composable
    private fun Single(rows: List<MarketRow>, colours: WidgetColours, size: DpSize, density: Float, stale: Boolean) {
        val r = rows.first()
        val context = LocalContext.current
        val open = actionStartActivity(appLaunchIntent(context).putExtra(EngineAlerts.EXTRA_ALERT_SYMBOL, r.symbol))
        Column(modifier = GlanceModifier.fillMaxWidth().clickable(open)) {
            Row(modifier = GlanceModifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                OneLine(r.name, colours.text, size = 13.sp, bold = true, modifier = GlanceModifier.defaultWeight())
                OneLine(r.change, colours.direction(r.changePct), size = 12.sp, bold = true)
            }
            OneLine(r.price, colours.text, size = 20.sp, bold = true)
            val chartH = (size.height.value - 24f - 44f - if (stale) 16f else 0f).coerceAtLeast(24f)
            val chartW = size.width.value - 24f
            if (r.closes.size >= 2) {
                val (w, h) = ChartGeometry.bitmapSize(chartW, chartH, density)
                val bmp = WidgetChartRenderer.line(r.closes, r.high, r.low, w, h, colours, colours.direction(r.changePct).takeIf { it != colours.text } ?: colours.accent, density) {
                    WidgetWords.price(it, r.digits)
                }
                Image(
                    provider = ImageProvider(bmp),
                    contentDescription = "${r.name} today",
                    modifier = GlanceModifier.fillMaxWidth().height(chartH.dp).padding(top = 4.dp),
                    contentScale = ContentScale.FillBounds,
                )
            } else if (rows.size > 1) {
                // No candles yet: the other markets fill the card rather than white space.
                val fit = ((size.height.value - 24f - 44f - if (stale) 16f else 0f) / 22f).toInt().coerceAtLeast(0)
                rows.drop(1).take(fit).forEach { o ->
                    Row(modifier = GlanceModifier.fillMaxWidth().padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                        OneLine(o.name, colours.muted, size = 12.sp, modifier = GlanceModifier.defaultWeight())
                        OneLine(o.change, colours.direction(o.changePct), size = 12.sp, bold = true)
                    }
                }
            } else {
                OneLine("Chart after the next update", colours.muted, size = 11.sp)
            }
        }
    }

    @androidx.compose.runtime.Composable
    private fun MarketLine(
        r: MarketRow,
        colours: WidgetColours,
        spark: Float,
        density: Float,
        compact: Boolean,
        modifier: GlanceModifier = GlanceModifier.fillMaxWidth(),
    ) {
        val context = LocalContext.current
        // The alert mechanism opens the chart at this market (DeskApp resolves the account's spelling).
        val open = actionStartActivity(appLaunchIntent(context).putExtra(EngineAlerts.EXTRA_ALERT_SYMBOL, r.symbol))
        Row(
            modifier = modifier.padding(vertical = 1.dp).clickable(open),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OneLine(r.name, colours.text, size = if (compact) 12.sp else 13.sp, bold = true, modifier = GlanceModifier.defaultWeight())
            if (r.closes.size >= 2) {
                Spacer(GlanceModifier.width(WidgetTheme.SPACE_S.dp))
                val sparkH = if (compact) 20f else 24f
                val (w, h) = ChartGeometry.bitmapSize(spark, sparkH, density)
                Image(
                    provider = ImageProvider(WidgetChartRenderer.sparkline(r.closes, w, h, colours.direction(r.changePct).takeIf { it != colours.text } ?: colours.muted, density)),
                    contentDescription = null,
                    modifier = GlanceModifier.width(spark.dp).height(sparkH.dp),
                    contentScale = ContentScale.FillBounds,
                )
                Spacer(GlanceModifier.width(WidgetTheme.SPACE_S.dp))
            }
            Column(horizontalAlignment = Alignment.End) {
                OneLine(r.price, colours.text, size = if (compact) 12.sp else 13.sp, bold = true, end = true)
                OneLine(r.change, colours.direction(r.changePct), size = if (compact) 10.sp else 11.sp, end = true)
            }
        }
    }
}

class MarketsWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = MarketsWidget()

    override fun onDeleted(context: Context, appWidgetIds: IntArray) {
        super.onDeleted(context, appWidgetIds)
        WidgetConfig.forget(context, appWidgetIds)
    }
}
