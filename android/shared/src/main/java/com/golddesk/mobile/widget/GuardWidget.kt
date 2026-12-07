package com.golddesk.mobile.widget

import android.content.Context
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.LocalSize
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.LinearProgressIndicator
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.actionStartActivity
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.provideContent
import androidx.glance.layout.Alignment
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import com.golddesk.mobile.engine.appLaunchIntent

/**
 * Today's loss against the daily limit, the losing streak and whether trading is armed or
 * blocked, from the last saved snapshot. Tap opens Trade management. Never a bare title: one
 * cell high it still shows "−71 of 100 today", the status word and the meter.
 */
class GuardWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Responsive(WidgetSizes.ALL)

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val snapshot = WidgetData.load(context)
        val now = System.currentTimeMillis()
        val model = GuardWidgetModel.of(snapshot, now)
        val prefs = com.golddesk.mobile.data.Prefs(context)
        val hide = prefs.widgetHideBalances
        val showSession = prefs.widgetShowSession
        val colours = widgetColours(context)
        val open = actionStartActivity(appLaunchIntent(context).putExtra(WidgetOpen.EXTRA_OPEN, "rules"))
        provideContent {
            val size = LocalSize.current
            val cents = size.width >= 250.dp
            val tall = size.height >= 100.dp
            // Narrow (two cells): the percent and the day's loss count give way to "−71 of 100 today".
            val wide = size.width >= 180.dp
            WidgetCard(colours, open, padding = if (tall) WidgetTheme.SPACE_M else WidgetTheme.SPACE_S, vertical = if (tall) WidgetTheme.SPACE_M else SHORT_PAD) {
                if (snapshot == null) {
                    WidgetMessage(model.line, colours)
                    return@WidgetCard
                }
                val (status, tone) = WidgetWords.status(snapshot, now)
                val meter = meterColour(model, colours)
                val limited = snapshot.lossLimit > 0
                if (!tall) {
                    WidgetHeader("Risk guard", colours, status, colours.tone(tone))
                    Spacer(GlanceModifier.defaultWeight())
                    Amount(snapshot, cents, hide, meter, colours, big = 15, small = 11, percent = if (wide) GuardWidgetModel.percentUsed(model.used) else "")
                    Spacer(GlanceModifier.defaultWeight())
                    if (limited) Meter(model, meter, colours, 4)
                    else OneLine(WidgetWords.streakLine(snapshot, short = !wide), colours.muted, size = 11.sp, modifier = GlanceModifier.fillMaxWidth())
                    return@WidgetCard
                }
                WidgetHeader("Risk guard", colours, status, colours.tone(tone))
                Spacer(GlanceModifier.defaultWeight())
                Amount(snapshot, cents, hide, meter, colours, big = 24, small = 13, percent = if (wide) GuardWidgetModel.percentUsed(model.used) else "")
                if (limited) {
                    Spacer(GlanceModifier.height(6.dp))
                    Meter(model, meter, colours, 6)
                } else {
                    OneLine("Set one in Trade management", colours.muted, size = 12.sp, modifier = GlanceModifier.fillMaxWidth())
                }
                Spacer(GlanceModifier.defaultWeight())
                OneLine(WidgetWords.streakLine(snapshot, short = !wide), if (snapshot.lossStreak >= 2) colours.amber else colours.text, size = 12.sp, modifier = GlanceModifier.fillMaxWidth())
                OneLine(WidgetWords.tradingLine(snapshot), if (model.stopped) colours.down else colours.muted, size = 12.sp, bold = model.stopped, modifier = GlanceModifier.fillMaxWidth())
                if (showSession) SessionStrip(now, colours)
                StaleLine(snapshot, now, colours)
            }
        }
    }

    /**
     * "−71" big in the meter's colour with " of 100 today" smaller beside it, and the percent
     * on the right when there is room; "No daily loss limit" without a limit.
     */
    @androidx.compose.runtime.Composable
    private fun Amount(s: WidgetSnapshot, cents: Boolean, hide: Boolean, meter: Long, c: WidgetColours, big: Int, small: Int, percent: String) {
        Row(modifier = GlanceModifier.fillMaxWidth(), verticalAlignment = Alignment.Bottom) {
            if (s.lossLimit <= 0) {
                OneLine(WidgetWords.guardAmount(s, cents), c.text, size = small.sp, bold = true, modifier = GlanceModifier.defaultWeight())
                return@Row
            }
            if (hide) {
                OneLine(if (percent.isNotEmpty()) "$percent of daily limit" else "Daily limit active", meter, size = small.sp, bold = true, modifier = GlanceModifier.defaultWeight())
                return@Row
            }
            OneLine(WidgetWords.guardUsed(s, cents), meter, size = big.sp, bold = true)
            OneLine(WidgetWords.guardOf(s, cents), c.muted, size = small.sp, modifier = GlanceModifier.defaultWeight().padding(bottom = 2.dp))
            if (percent.isNotEmpty()) OneLine(percent, meter, size = small.sp, bold = true)
        }
    }

    @androidx.compose.runtime.Composable
    private fun Meter(m: GuardWidgetModel, colour: Long, c: WidgetColours, heightDp: Int) {
        LinearProgressIndicator(
            // A sliver even at nothing used, so the meter reads as a meter rather than a blank bar.
            progress = m.used.coerceAtLeast(0.02f),
            modifier = GlanceModifier.fillMaxWidth().height(heightDp.dp).cornerRadius((heightDp / 2).dp),
            color = colour.glance(),
            backgroundColor = c.outline.glance(),
        )
    }

    private fun meterColour(m: GuardWidgetModel, c: WidgetColours): Long = when {
        m.stopped -> c.alarm
        m.used >= 0.7f -> c.amber
        else -> c.up
    }
}

class GuardWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = GuardWidget()
}
