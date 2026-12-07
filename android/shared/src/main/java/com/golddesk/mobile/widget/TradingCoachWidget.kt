package com.golddesk.mobile.widget

import android.appwidget.AppWidgetManager
import android.content.Context
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.LocalContext
import androidx.glance.LocalSize
import androidx.glance.action.ActionParameters
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetManager
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.ActionCallback
import androidx.glance.appwidget.action.actionRunCallback
import androidx.glance.appwidget.action.actionStartActivity
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.provideContent
import androidx.glance.appwidget.state.updateAppWidgetState
import androidx.glance.background
import androidx.glance.currentState
import androidx.glance.layout.Alignment
import androidx.glance.layout.Box
import androidx.glance.layout.Column
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.width
import androidx.glance.state.GlanceStateDefinition
import androidx.glance.state.PreferencesGlanceStateDefinition
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextStyle
import com.golddesk.mobile.engine.EngineAlerts
import com.golddesk.mobile.engine.appLaunchIntent

/**
 * Sessions & Trading Coach widget: live UK session & overlap countdown, contextual discipline
 * check from your Risk Guard & open trades, and rotating educational playbook/knowledge cards.
 * Tap "Next ↻" to cycle tips right on the home screen; tap the card to jump to Strategies/Chart.
 * Read-only and educational — never places trades.
 */
class TradingCoachWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Responsive(WidgetSizes.ALL)
    override val stateDefinition: GlanceStateDefinition<*> = PreferencesGlanceStateDefinition

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val widgetId = runCatching { GlanceAppWidgetManager(context).getAppWidgetId(id) }
            .getOrDefault(AppWidgetManager.INVALID_APPWIDGET_ID)
        val snapshot = WidgetData.load(context)
        val config = WidgetConfig.coach(context, widgetId)
        val now = System.currentTimeMillis()
        val session = TradingCoachModel.sessionAt(now)
        val check = TradingCoachModel.check(snapshot, session)
        val colours = widgetColours(context)
        val daySeed = (now / 86_400_000L).toInt()

        provideContent {
            val state = currentState<Preferences>()
            val tapOffset = state[CoachKeys.TIP_INDEX] ?: 0
            val tip = TradingCoachModel.tipAt(config.topic, daySeed + tapOffset)
            val size = LocalSize.current
            val tall = size.height >= 100.dp
            val extraTall = size.height >= 200.dp
            val wide = size.width >= 180.dp
            val openTipTarget = actionStartActivity(
                appLaunchIntent(LocalContext.current).putExtra(EngineAlerts.EXTRA_SCREEN, tip.actionScreen),
            )

            WidgetCard(
                colours,
                onClick = if (!tall) openTipTarget else null,
                padding = if (tall) WidgetTheme.SPACE_M else WidgetTheme.SPACE_S,
                vertical = if (tall) WidgetTheme.SPACE_M else SHORT_PAD,
            ) {
                val sessionTone = when {
                    session.isWeekend -> colours.muted
                    session.isRollover -> colours.amber
                    session.isHighLiquidity -> colours.up
                    else -> colours.accent
                }

                // Header: live session + countdown or clock
                WidgetHeader(
                    label = if (config.showSession) "${session.name} · ${session.ukClock}" else "Trading coach",
                    colours = colours,
                    right = if (config.showSession) session.nextEvent else config.topic.label,
                    rightColour = sessionTone,
                )

                if (!tall) {
                    Spacer(GlanceModifier.defaultWeight())
                    OneLine(check.headline, colours.tone(check.tone), size = 13.sp, bold = true, modifier = GlanceModifier.fillMaxWidth())
                    if (wide) {
                        OneLine(tip.title, colours.muted, size = 11.sp, modifier = GlanceModifier.fillMaxWidth())
                    }
                    return@WidgetCard
                }

                if (config.showChecklist) {
                    Spacer(GlanceModifier.height(6.dp))
                    Column(
                        modifier = GlanceModifier.fillMaxWidth()
                            .cornerRadius(WidgetTheme.RADIUS_SMALL_DP.dp)
                            .background(colours.raised.compose())
                            .padding(horizontal = 8.dp, vertical = 6.dp)
                            .clickable(actionStartActivity(appLaunchIntent(LocalContext.current).putExtra(WidgetOpen.EXTRA_OPEN, "rules"))),
                    ) {
                        OneLine(check.headline, colours.tone(check.tone), size = 12.sp, bold = true, modifier = GlanceModifier.fillMaxWidth())
                        Text(
                            check.detail,
                            maxLines = if (extraTall) 2 else 1,
                            style = TextStyle(color = colours.muted.glance(), fontSize = 11.sp),
                        )
                    }
                }

                if (config.showTip) {
                    Spacer(GlanceModifier.height(8.dp))
                    Row(modifier = GlanceModifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        OneLine(
                            "${tip.topic.label} · ${tip.title}",
                            colours.accent,
                            size = 12.sp,
                            bold = true,
                            modifier = GlanceModifier.defaultWeight().clickable(openTipTarget),
                        )
                        Spacer(GlanceModifier.width(6.dp))
                        Box(
                            modifier = GlanceModifier.cornerRadius(8.dp)
                                .background(colours.raised.compose())
                                .padding(horizontal = 8.dp, vertical = 3.dp)
                                .clickable(actionRunCallback<CoachNextTipAction>()),
                            contentAlignment = Alignment.Center,
                        ) {
                            OneLine("Next ↻", colours.text, size = 10.sp, bold = true)
                        }
                    }
                    Spacer(GlanceModifier.height(4.dp))
                    Text(
                        tip.body,
                        maxLines = if (extraTall) 4 else 2,
                        modifier = GlanceModifier.fillMaxWidth().clickable(openTipTarget),
                        style = TextStyle(color = colours.text.glance(), fontSize = 12.sp, fontWeight = FontWeight.Normal),
                    )
                }

                Spacer(GlanceModifier.defaultWeight())
                Row(modifier = GlanceModifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    OneLine(TradingCoachModel.DISCLAIMER, colours.muted, size = 10.sp, modifier = GlanceModifier.defaultWeight())
                    if (wide) {
                        OneLine(tip.actionLabel + " ›", colours.accent, size = 10.sp, bold = true, modifier = GlanceModifier.clickable(openTipTarget))
                    }
                }
            }
        }
    }
}

private object CoachKeys {
    val TIP_INDEX = intPreferencesKey("coach_tip_index")
}

/** Advances the educational tip card directly on the home screen (never touches broker). */
class CoachNextTipAction : ActionCallback {
    override suspend fun onAction(context: Context, glanceId: GlanceId, parameters: ActionParameters) {
        updateAppWidgetState(context, glanceId) { st ->
            st[CoachKeys.TIP_INDEX] = (st[CoachKeys.TIP_INDEX] ?: 0) + 1
        }
        TradingCoachWidget().update(context, glanceId)
    }
}

class TradingCoachWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = TradingCoachWidget()

    override fun onDeleted(context: Context, appWidgetIds: IntArray) {
        super.onDeleted(context, appWidgetIds)
        WidgetConfig.forget(context, appWidgetIds)
    }
}
