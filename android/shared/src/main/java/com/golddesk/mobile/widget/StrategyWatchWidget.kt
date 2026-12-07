package com.golddesk.mobile.widget

import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.LocalContext
import androidx.glance.LocalSize
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.LinearProgressIndicator
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.actionStartActivity
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.provideContent
import androidx.glance.layout.Alignment
import androidx.glance.layout.Column
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.width
import com.golddesk.mobile.data.StrategyWatchRow
import com.golddesk.mobile.engine.EngineAlerts
import com.golddesk.mobile.engine.appLaunchIntent

/**
 * The watched strategies, setups first and then nearest first, each with how near price is to
 * its trigger. A found setup is amber and opens the strategy. Never sends anything to the broker.
 */
class StrategyWatchWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Responsive(setOf(DpSize(250.dp, 110.dp), DpSize(250.dp, 180.dp), DpSize(250.dp, 250.dp)))

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val snapshot = WidgetData.load(context)
        val rows = snapshot?.strategies.orEmpty()
        val colours = widgetColours(context)
        provideContent {
            val size = LocalSize.current
            val home = actionStartActivity(appLaunchIntent(LocalContext.current).putExtra(EngineAlerts.EXTRA_SCREEN, "strategies"))
            WidgetCard(colours) {
                Row(modifier = GlanceModifier.fillMaxWidth().clickable(home), verticalAlignment = Alignment.CenterVertically) {
                    OneLine("Strategy watch", colours.text, size = 13.sp, bold = true, modifier = GlanceModifier.defaultWeight())
                    val now = System.currentTimeMillis()
                    val fresh = snapshot?.let { WidgetWords.freshLine(it.atMs, now, it.live) }.orEmpty()
                    if (fresh.isNotEmpty()) OneLine(fresh, if (WidgetWords.stale(snapshot!!.atMs, now)) colours.amber else colours.muted, size = 11.sp, bold = true)
                    else OneLine(StrategyWatchModel.summary(rows), colours.muted, size = 11.sp)
                }
                if (rows.isEmpty()) {
                    WidgetMessage(StrategyWatchModel.EMPTY, colours)
                    return@WidgetCard
                }
                val fit = StrategyWatchModel.fit(size.height.value)
                rows.take(fit).forEach { r -> WatchLine(r, colours) }
                val more = rows.size - fit
                if (more > 0) OneLine("and $more more", colours.muted, size = 11.sp)
            }
        }
    }

    @Composable
    private fun WatchLine(r: StrategyWatchRow, colours: WidgetColours) {
        val context = LocalContext.current
        val open = actionStartActivity(appLaunchIntent(context).putExtra(EngineAlerts.EXTRA_STRATEGY, r.id))
        val tone = StrategyWatchModel.tone(r, colours)
        Column(modifier = GlanceModifier.fillMaxWidth().height(StrategyWatchModel.ROW_DP.dp).padding(top = 6.dp).clickable(open)) {
            Row(modifier = GlanceModifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                OneLine(StrategyWatchModel.title(r), colours.text, size = 12.sp, bold = true, modifier = GlanceModifier.defaultWeight())
                Spacer(GlanceModifier.width(6.dp))
                OneLine(StrategyWatchModel.badge(r), tone, size = 11.sp, bold = true)
            }
            OneLine(r.line, colours.muted, size = 11.sp)
            LinearProgressIndicator(
                progress = r.nearness.toFloat().coerceIn(0f, 1f),
                modifier = GlanceModifier.fillMaxWidth().height(4.dp).cornerRadius(2.dp),
                color = tone.glance(),
                backgroundColor = colours.raised.glance(),
            )
        }
    }

    companion object {
        /** True when at least one strategy watch widget is on a home screen (the watch is only read then). */
        fun placed(context: Context): Boolean = runCatching {
            AppWidgetManager.getInstance(context).getAppWidgetIds(ComponentName(context, StrategyWatchWidgetReceiver::class.java)).isNotEmpty()
        }.getOrDefault(false)
    }
}

/** What the strategy watch widget says. Free of Android types so it can be tested. */
object StrategyWatchModel {
    const val EMPTY = "No strategy is watching. Turn one on in Strategies."
    const val ROW_DP = 46f

    fun title(r: StrategyWatchRow): String = if (r.symbol.isBlank()) r.name else "${r.name} · ${r.symbol}"

    fun badge(r: StrategyWatchRow): String = when (r.state) {
        "setup" -> "Setup found"
        "near" -> "Near · ${percent(r.nearness)}"
        "off" -> "Off"
        else -> percent(r.nearness)
    }

    fun percent(n: Double): String = "${(n.coerceIn(0.0, 1.0) * 100).toInt()}%"

    fun tone(r: StrategyWatchRow, c: WidgetColours): Long = when (r.state) {
        "setup" -> c.amber
        "near" -> c.accent
        "off" -> c.muted
        else -> c.muted
    }

    /** "1 setup · 2 near", or the count watched. */
    fun summary(rows: List<StrategyWatchRow>): String {
        val setups = rows.count { it.state == "setup" }
        val near = rows.count { it.state == "near" }
        return when {
            setups > 0 && near > 0 -> "$setups setup${if (setups > 1) "s" else ""} · $near near"
            setups > 0 -> "$setups setup${if (setups > 1) "s" else ""}"
            near > 0 -> "$near near"
            rows.isEmpty() -> ""
            else -> "${rows.size} watching"
        }
    }

    fun fit(heightDp: Float, headerDp: Float = 24f + 20f): Int = ((heightDp - headerDp) / ROW_DP).toInt().coerceAtLeast(1)

    /**
     * The rows that became near (or found a setup) since [before]: what the optional "near"
     * notice tells. A row already near or set up before is not told again.
     */
    fun newlyNear(before: List<StrategyWatchRow>, after: List<StrategyWatchRow>): List<StrategyWatchRow> {
        fun key(r: StrategyWatchRow) = r.id + "|" + r.symbol
        val was = before.filter { it.state == "near" || it.state == "setup" }.map(::key).toSet()
        return after.filter { (it.state == "near" || it.state == "setup") && key(it) !in was }
    }
}

class StrategyWatchWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = StrategyWatchWidget()
}
