package com.golddesk.mobile.widget

import android.content.Context
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.LocalSize
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.actionStartActivity
import androidx.glance.appwidget.provideContent
import androidx.glance.layout.Alignment
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxWidth
import com.golddesk.mobile.engine.appLaunchIntent

/** The extra a widget tap puts on the launch intent. It shares the key the app already reads for screens. */
object WidgetOpen {
    const val EXTRA_OPEN = "open_screen"
    const val TODAY = "today"
}

/**
 * Equity, today's change and the account state, from the last saved snapshot. Tap opens Today.
 * Every size reads label, value, change: a small muted "Equity · GBP" with the status word
 * (Armed, Off, Blocked, Stale), the equity on one line, and today's change coloured with its
 * sign and arrow.
 */
class AccountWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Responsive(WidgetSizes.ALL)

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val snapshot = WidgetData.load(context)
        val now = System.currentTimeMillis()
        val model = AccountWidgetModel.of(snapshot, now)
        val prefs = com.golddesk.mobile.data.Prefs(context)
        val hide = prefs.widgetHideBalances
        val showSession = prefs.widgetShowSession
        val colours = widgetColours(context)
        val open = actionStartActivity(appLaunchIntent(context).putExtra(WidgetOpen.EXTRA_OPEN, WidgetOpen.TODAY))
        provideContent {
            val size = LocalSize.current
            // Narrow: drop the cents rather than let "10,240" and ".50" fall onto two lines.
            val cents = size.width >= 180.dp
            val tall = size.height >= 100.dp
            WidgetCard(colours, open, padding = if (tall) WidgetTheme.SPACE_M else WidgetTheme.SPACE_S, vertical = if (tall) WidgetTheme.SPACE_M else SHORT_PAD) {
                if (snapshot == null) {
                    WidgetMessage(model.state, colours)
                    return@WidgetCard
                }
                val (status, tone) = WidgetWords.status(snapshot, now)
                WidgetHeader(AccountWidgetModel.label(snapshot), colours, status, colours.tone(tone))
                val equityText = WidgetWords.masked(hide, WidgetWords.money(snapshot.equity, cents))
                val changeShort = WidgetWords.masked(hide, AccountWidgetModel.change(snapshot, cents, words = false))
                val changeFull = WidgetWords.masked(hide, AccountWidgetModel.change(snapshot, cents, words = true))
                val changeColour = if (hide) colours.muted else colours.direction(snapshot.today)
                if (!tall) {
                    // One cell high: the value and the change share one line.
                    Row(modifier = GlanceModifier.fillMaxWidth().defaultWeight(), verticalAlignment = Alignment.CenterVertically) {
                        OneLine(equityText, colours.text, size = 16.sp, bold = true, modifier = GlanceModifier.defaultWeight())
                        OneLine(changeShort, changeColour, size = 12.sp, bold = true, end = true)
                    }
                    return@WidgetCard
                }
                Spacer(GlanceModifier.defaultWeight())
                OneLine(equityText, colours.text, size = if (size.width >= 250.dp) 28.sp else 24.sp, bold = true, modifier = GlanceModifier.fillMaxWidth())
                OneLine(changeFull, changeColour, size = 14.sp, bold = true, modifier = GlanceModifier.fillMaxWidth())
                Spacer(GlanceModifier.defaultWeight())
                OneLine(model.state, colours.muted, size = 11.sp, modifier = GlanceModifier.fillMaxWidth())
                if (showSession) SessionStrip(now, colours)
                StaleLine(snapshot, now, colours)
            }
        }
    }
}

class AccountWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = AccountWidget()
}
