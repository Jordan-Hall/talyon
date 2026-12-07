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
import androidx.glance.layout.padding
import com.golddesk.mobile.engine.appLaunchIntent

/**
 * The open trades, newest first, from the last saved snapshot. Tap opens Trades. With nothing
 * open the card is never a blank block: it shows the day's closed result, big and coloured,
 * and the losing streak.
 */
class TradesWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Responsive(WidgetSizes.ALL)

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val snapshot = WidgetData.load(context)
        val now = System.currentTimeMillis()
        val model = TradesWidgetModel.of(snapshot, now)
        val prefs = com.golddesk.mobile.data.Prefs(context)
        val hide = prefs.widgetHideBalances
        val compact = prefs.widgetCompact
        val colours = widgetColours(context)
        val open = actionStartActivity(appLaunchIntent(context).putExtra(WidgetOpen.EXTRA_OPEN, "trades"))
        provideContent {
            val size = LocalSize.current
            val cents = size.width >= 220.dp
            val tall = size.height >= 100.dp
            val rowDp = if (compact) 16f else 20f
            // The header takes about 18 dp and each row 16–20 dp, inside the margins.
            val fit = ((size.height.value - 24f - 18f - 14f) / rowDp).toInt().coerceIn(1, TradesWidgetModel.MAX_LINES)
            WidgetCard(colours, open, padding = if (tall) WidgetTheme.SPACE_M else WidgetTheme.SPACE_S, vertical = if (tall) WidgetTheme.SPACE_M else SHORT_PAD) {
                if (snapshot == null) {
                    WidgetMessage(model.empty, colours)
                    return@WidgetCard
                }
                val stale = WidgetWords.stale(snapshot.atMs, now)
                if (model.empty.isNotEmpty()) {
                    // Nothing open: the day's closed result fills the card instead of white space.
                    val closed = WidgetWords.closedToday(snapshot)
                    val closedText = WidgetWords.masked(hide, closed?.let { WidgetWords.signedMoney(it, cents) } ?: "—")
                    val closedColour = if (hide) colours.muted else colours.direction(closed)
                    // Tall cards say Stale on their last line; one cell high, the header says it.
                    WidgetHeader("Open trades", colours, if (stale && !tall) "Stale" else "Nothing open", if (stale && !tall) colours.amber else colours.muted)
                    if (!tall) {
                        Spacer(GlanceModifier.defaultWeight())
                        Row(modifier = GlanceModifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            OneLine("Closed today", colours.muted, size = 12.sp, modifier = GlanceModifier.defaultWeight())
                            OneLine(closedText, closedColour, size = 16.sp, bold = true)
                        }
                        Spacer(GlanceModifier.defaultWeight())
                        return@WidgetCard
                    }
                    Spacer(GlanceModifier.defaultWeight())
                    OneLine("Closed today", colours.muted, size = 11.sp, modifier = GlanceModifier.fillMaxWidth())
                    OneLine(closedText, closedColour, size = 26.sp, bold = true, modifier = GlanceModifier.fillMaxWidth())
                    Spacer(GlanceModifier.defaultWeight())
                    OneLine(WidgetWords.streakLine(snapshot), colours.text, size = 12.sp, modifier = GlanceModifier.fillMaxWidth())
                    OneLine(WidgetWords.stateLine(snapshot), colours.muted, size = 11.sp, modifier = GlanceModifier.fillMaxWidth())
                    StaleLine(snapshot, now, colours)
                    return@WidgetCard
                }
                WidgetHeader(
                    TradesWidgetModel.count(snapshot) + if (stale && !tall) " · Stale" else "",
                    colours,
                    WidgetWords.masked(hide, WidgetWords.signedMoney(snapshot.openNet, cents)),
                    if (hide) colours.muted else colours.direction(snapshot.openNet),
                )
                val rows = snapshot.rows.take(fit)
                rows.forEach { r ->
                    // Rows keep their own height at the top; the day's closed result sits at the foot.
                    Row(modifier = GlanceModifier.fillMaxWidth().padding(vertical = if (compact) 1.dp else 3.dp), verticalAlignment = Alignment.CenterVertically) {
                        OneLine(
                            TradesWidgetModel.left(r),
                            if (r.noStop) colours.amber else colours.text,
                            size = if (compact) 12.sp else 13.sp,
                            modifier = GlanceModifier.defaultWeight(),
                        )
                        OneLine(
                            WidgetWords.masked(hide, TradesWidgetModel.right(r, cents)),
                            if (hide) colours.muted else colours.direction(r.net),
                            size = if (compact) 12.sp else 13.sp,
                            bold = true,
                        )
                    }
                }
                // One cell high: the header already counts every trade and says Stale.
                if (tall) {
                    val hidden = snapshot.rows.size - rows.size + snapshot.moreRows
                    if (hidden > 0) OneLine("and $hidden more", colours.muted, size = 11.sp)
                    Spacer(GlanceModifier.defaultWeight())
                    val closed = WidgetWords.closedToday(snapshot)
                    if (closed != null && rows.size < fit) {
                        Row(modifier = GlanceModifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            OneLine("Closed today", colours.muted, size = 11.sp, modifier = GlanceModifier.defaultWeight())
                            OneLine(WidgetWords.masked(hide, WidgetWords.signedMoney(closed, cents)), if (hide) colours.muted else colours.direction(closed), size = 12.sp, bold = true)
                        }
                    }
                    StaleLine(snapshot, now, colours)
                }
            }
        }
    }
}

class TradesWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = TradesWidget()
}
