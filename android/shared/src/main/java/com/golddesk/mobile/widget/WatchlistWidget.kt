package com.golddesk.mobile.widget

import android.content.Context
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.LocalSize
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.actionStartActivity
import androidx.glance.appwidget.provideContent
import androidx.glance.layout.Alignment
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.width
import com.golddesk.mobile.engine.EngineAlerts
import com.golddesk.mobile.engine.appLaunchIntent

/**
 * The watchlist markets with price and today's change, one row each, spread down the whole
 * card: name on the left, price and the coloured change on the right. Tap a row opens its chart.
 */
class WatchlistWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Responsive(WidgetSizes.ALL)

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val snapshot = WidgetData.load(context)
        val now = System.currentTimeMillis()
        val model = WatchlistWidgetModel.of(snapshot, { WidgetCandles.load(context, it, WidgetTimeframes.SPARK) }, now)
        val compact = com.golddesk.mobile.data.Prefs(context).widgetCompact
        val colours = widgetColours(context)
        provideContent {
            val size = LocalSize.current
            // A narrow widget drops the change column before anything wraps.
            val showChange = size.width >= 160.dp
            val tall = size.height >= 100.dp
            val stale = snapshot != null && WidgetWords.stale(snapshot.atMs, now)
            val rowDp = if (compact) 18f else 22f
            val fit = ((size.height.value - 20f - (if (tall) 18f else 0f)) / rowDp).toInt().coerceIn(1, WatchlistWidgetModel.MAX_ROWS)
            WidgetCard(colours, padding = if (tall) WidgetTheme.SPACE_M else WidgetTheme.SPACE_S, vertical = if (tall) WidgetTheme.SPACE_M else SHORT_PAD) {
                if (model.empty.isNotEmpty()) {
                    WidgetMessage(model.empty, colours)
                    return@WidgetCard
                }
                if (tall) WidgetHeader("Watchlist", colours, if (stale) "Stale" else "Today", if (stale) colours.amber else colours.muted)
                model.rows.take(fit).forEach { r ->
                    // The alert mechanism opens the chart at this market (DeskApp resolves the account's spelling).
                    val open = actionStartActivity(appLaunchIntent(context).putExtra(EngineAlerts.EXTRA_ALERT_SYMBOL, r.symbol))
                    // Every row takes an equal share of the height, so the rows fill the card.
                    Row(
                        modifier = GlanceModifier.fillMaxWidth().defaultWeight().clickable(open),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        OneLine(WatchlistWidgetModel.name(r), colours.text, size = if (compact) 12.sp else 14.sp, bold = true, modifier = GlanceModifier.defaultWeight())
                        OneLine(WidgetWords.price(r.price, r.digits), colours.direction(r.changePct), size = if (compact) 12.sp else 14.sp, bold = true, end = true)
                        if (showChange) {
                            Spacer(GlanceModifier.width(WidgetTheme.SPACE_S.dp))
                            OneLine(
                                WidgetWords.change(r.changePct),
                                if (r.changePct == null) colours.muted else colours.direction(r.changePct),
                                size = if (compact) 11.sp else 12.sp,
                                end = true,
                            )
                        }
                    }
                }
                if (snapshot != null) StaleLine(snapshot, now, colours)
            }
        }
    }
}

class WatchlistWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = WatchlistWidget()
}
