package com.golddesk.mobile.widget

import android.appwidget.AppWidgetManager
import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.longPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.Image
import androidx.glance.ImageProvider
import androidx.glance.LocalContext
import androidx.glance.LocalSize
import androidx.glance.action.ActionParameters
import androidx.glance.action.actionParametersOf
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
import androidx.glance.layout.ContentScale
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxHeight
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.width
import androidx.glance.state.GlanceStateDefinition
import androidx.glance.state.PreferencesGlanceStateDefinition
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreCommands
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.SendState
import com.golddesk.mobile.data.quickTradePlan
import com.golddesk.mobile.data.sessionEndpoint
import com.golddesk.mobile.engine.EngineAlerts
import com.golddesk.mobile.engine.EngineService
import com.golddesk.mobile.engine.appLaunchIntent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.util.UUID

/**
 * One market's candles, its last price and the entries of the open trades on it, with the open
 * P/L in the header. Trading from here is off by default; with it on (Settings > Widgets) a bar
 * of Sell | lots | Buy appears, where a first tap only turns the button into "Tap again to buy
 * 0.01" for three seconds and only a second tap inside them sends, through `/one-click`.
 */
class ChartWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Responsive(setOf(DpSize(250.dp, 110.dp), DpSize(250.dp, 180.dp), DpSize(250.dp, 250.dp)))
    override val stateDefinition: GlanceStateDefinition<*> = PreferencesGlanceStateDefinition

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val widgetId = runCatching { GlanceAppWidgetManager(context).getAppWidgetId(id) }.getOrDefault(AppWidgetManager.INVALID_APPWIDGET_ID)
        val snapshot = WidgetData.load(context)
        val config = WidgetConfig.chart(context, widgetId) ?: WidgetConfig.defaultChart(snapshot)
        val candles = config?.let { WidgetCandles.load(context, it.symbol, it.tf) }
        val prefs = Prefs(context)
        val trading = prefs.widgetTrading
        val hide = prefs.widgetHideBalances
        val showSession = prefs.widgetShowSession
        val lots = TapAgain.validLots(prefs.widgetLots)
        val colours = widgetColours(context)
        val density = context.resources.displayMetrics.density
        provideContent {
            val state = currentState<Preferences>()
            val size = LocalSize.current
            WidgetCard(colours, padding = WidgetTheme.SPACE_S + 2) {
                if (config == null) {
                    WidgetMessage("Open the app to load your markets, then choose one for this chart", colours)
                    return@WidgetCard
                }
                val model = ChartWidgetModel.of(config, snapshot, candles?.bars.orEmpty())
                val now = System.currentTimeMillis()
                Header(model, colours, snapshot != null && WidgetWords.stale(snapshot.atMs, now), hide, showSession, now)
                val result = state[ChartKeys.RESULT]?.takeIf { (state[ChartKeys.RESULT_UNTIL] ?: 0L) > now }
                val barH = if (trading) 40f else 0f
                val resultH = if (result != null) 18f else 0f
                val chartH = (size.height.value - 20f - 20f - barH - resultH).coerceAtLeast(30f)
                val chartW = size.width.value - 20f
                val bars = candles?.bars.orEmpty().filter { it.valid }.takeLast(WidgetTimeframes.CHART_COUNT)
                if (bars.size >= 2) {
                    val (w, h) = ChartGeometry.bitmapSize(chartW, chartH, density)
                    val bmp = WidgetChartRenderer.candles(bars, ChartWidgetModel.lines(model, colours), w, h, colours, density)
                    Image(
                        provider = ImageProvider(bmp),
                        contentDescription = "${model.name} ${config.tf} chart",
                        modifier = GlanceModifier.fillMaxWidth().height(chartH.dp).clickable(actionStartActivity(openChart(LocalContext.current, config.symbol))),
                        contentScale = ContentScale.FillBounds,
                    )
                } else {
                    Box(modifier = GlanceModifier.fillMaxWidth().height(chartH.dp), contentAlignment = Alignment.Center) {
                        OneLine("Chart after the next update", colours.muted, size = 11.sp)
                    }
                }
                if (result != null) {
                    OneLine(result, if ((state[ChartKeys.RESULT_KIND] ?: 0) == 1) colours.up else colours.amber, size = 11.sp,
                        modifier = GlanceModifier.fillMaxWidth().padding(top = 2.dp))
                }
                if (trading) TradeBar(config.symbol, model, state, lots, colours, now)
            }
        }
    }

    @Composable
    private fun Header(m: ChartWidgetModel, colours: WidgetColours, stale: Boolean, hide: Boolean, showSession: Boolean, now: Long) {
        Row(modifier = GlanceModifier.fillMaxWidth().height(20.dp), verticalAlignment = Alignment.CenterVertically) {
            OneLine(m.name, colours.text, size = 13.sp, bold = true)
            Spacer(GlanceModifier.width(6.dp))
            OneLine(m.tf, colours.muted, size = 11.sp)
            if (stale) {
                Spacer(GlanceModifier.width(6.dp))
                OneLine("Stale", colours.amber, size = 11.sp, bold = true)
            } else if (showSession) {
                Spacer(GlanceModifier.width(6.dp))
                OneLine(TradingCoachModel.sessionAt(now).shortBadge, colours.accent, size = 10.sp, bold = true)
            }
            Spacer(GlanceModifier.defaultWeight())
            if (m.openNet != null) {
                OneLine(WidgetWords.masked(hide, m.openNetWords), if (hide) colours.muted else colours.direction(m.openNet), size = 12.sp, bold = true)
                Spacer(GlanceModifier.width(8.dp))
            }
            OneLine(m.price, colours.text, size = 13.sp, bold = true)
        }
    }

    @Composable
    private fun TradeBar(symbol: String, m: ChartWidgetModel, state: Preferences, lots: Double, colours: WidgetColours, now: Long) {
        val disabled = TapAgain.barDisabled(m.snapshot, symbol)
        Row(modifier = GlanceModifier.fillMaxWidth().height(40.dp).padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            if (disabled != null) {
                Box(
                    modifier = GlanceModifier.fillMaxWidth().fillMaxHeight().cornerRadius(WidgetTheme.RADIUS_SMALL_DP.dp).background(colours.raised.compose()),
                    contentAlignment = Alignment.Center,
                ) { OneLine("$disabled · trading paused", colours.muted, size = 12.sp) }
                return@Row
            }
            val armedUntil = state[ChartKeys.ARM_UNTIL] ?: 0L
            val armedSide = state[ChartKeys.ARM_SIDE] ?: 0
            val live = TapAgain.armed(armedUntil, now)
            SideButton(false, live && armedSide == ChartKeys.SELL, m.bidWords, lots, colours, GlanceModifier.defaultWeight())
            Box(modifier = GlanceModifier.width(52.dp).fillMaxHeight(), contentAlignment = Alignment.Center) {
                OneLine(TapAgain.lots(lots), colours.muted, size = 12.sp, bold = true)
            }
            SideButton(true, live && armedSide == ChartKeys.BUY, m.askWords, lots, colours, GlanceModifier.defaultWeight())
        }
    }

    @Composable
    private fun SideButton(buy: Boolean, armed: Boolean, price: String, lots: Double, colours: WidgetColours, modifier: GlanceModifier) {
        val fill = when {
            armed -> colours.amber
            buy -> colours.up
            else -> colours.down
        }
        val words = if (armed) TapAgain.again(buy, lots) else "${if (buy) "Buy" else "Sell"} $price"
        Box(
            modifier = modifier.fillMaxHeight().cornerRadius(WidgetTheme.RADIUS_SMALL_DP.dp).background(fill.compose())
                .clickable(actionRunCallback<ChartTapAction>(actionParametersOf(ChartTapAction.BUY to buy))),
            contentAlignment = Alignment.Center,
        ) { OneLine(words, WidgetTheme.BACKGROUND, size = 12.sp, bold = true) }
    }

    private fun openChart(context: Context, symbol: String) =
        appLaunchIntent(context).putExtra(EngineAlerts.EXTRA_ALERT_SYMBOL, symbol)
}

/** The Glance state keys of one chart widget: the armed side and when it runs out, and the last result. */
object ChartKeys {
    const val BUY = 1
    const val SELL = 2
    val ARM_SIDE = intPreferencesKey("arm_side")
    val ARM_UNTIL = longPreferencesKey("arm_until")
    val RESULT = stringPreferencesKey("result")
    val RESULT_UNTIL = longPreferencesKey("result_until")
    /** 1 when the result was a broker confirmation, else 0 (drawn amber). */
    val RESULT_KIND = intPreferencesKey("result_kind")
}

/** What the chart widget's header and lines show. Free of Android types so it can be tested. */
data class ChartWidgetModel(
    val symbol: String,
    val name: String,
    val tf: String,
    val price: String,
    val last: Double?,
    val bidWords: String,
    val askWords: String,
    val openNet: Double?,
    val openNetWords: String,
    val entries: List<WidgetLine>,
    val digits: Int,
    val snapshot: WidgetSnapshot?,
) {
    companion object {
        fun of(config: ChartConfig, s: WidgetSnapshot?, bars: List<WidgetBar>): ChartWidgetModel {
            val sym = config.symbol
            val watch = s?.watch?.firstOrNull { it.symbol == sym }
            val quote = s?.quotes?.get(sym)
            val digits = quote?.digits ?: watch?.digits ?: 2
            val last = when {
                quote != null && quote.bid > 0 -> quote.bid
                watch != null && watch.price > 0 -> watch.price
                else -> bars.lastOrNull { it.valid }?.c
            }
            val entries = s?.lines.orEmpty().filter { it.symbol == sym && it.price > 0 }
            val net = if (entries.isEmpty()) null else entries.sumOf { it.net }
            return ChartWidgetModel(
                symbol = sym,
                name = watch?.label?.ifBlank { null } ?: sym,
                tf = config.tf,
                price = last?.let { WidgetWords.price(it, digits) } ?: "—",
                last = last,
                bidWords = quote?.bid?.takeIf { it > 0 }?.let { WidgetWords.price(it, digits) } ?: "",
                askWords = quote?.ask?.takeIf { it > 0 }?.let { WidgetWords.price(it, digits) } ?: "",
                openNet = net,
                openNetWords = net?.let { WidgetWords.signedMoney(it, cents = false) }.orEmpty(),
                entries = entries,
                digits = digits,
                snapshot = s,
            )
        }

        /** The last price (accent, dashed) and each open entry: green for a buy, red for a sell. */
        fun lines(m: ChartWidgetModel, colours: WidgetColours): List<PriceLine> =
            m.entries.map { PriceLine(it.price, if (it.buy) colours.up else colours.down, "${if (it.buy) "Buy" else "Sell"} ${TapAgain.lots(it.lots)}") } +
                listOfNotNull(m.last?.let { PriceLine(it, colours.accent, WidgetWords.price(it, m.digits), dashed = true) })
    }
}

/**
 * A tap on Buy or Sell. Decides under one lock for the whole process, so two quick taps can
 * never both see the arm: the arm is cleared in the same step that decides to send.
 */
class ChartTapAction : ActionCallback {
    override suspend fun onAction(context: Context, glanceId: GlanceId, parameters: ActionParameters) {
        val buy = parameters[BUY] ?: return
        val app = context.applicationContext
        val prefs = Prefs(app)
        val now = System.currentTimeMillis()
        val decision = ChartTrades.lock.withLock {
            var d: TapDecision = TapDecision.Ignore(TapAgain.OFF)
            updateAppWidgetState(app, glanceId) { st ->
                val side = st[ChartKeys.ARM_SIDE] ?: 0
                val armedBuy = when (side) { ChartKeys.BUY -> true; ChartKeys.SELL -> false; else -> null }
                d = TapAgain.onTap(prefs.widgetTrading, armedBuy, st[ChartKeys.ARM_UNTIL] ?: 0L, buy, now)
                when (val x = d) {
                    is TapDecision.Arm -> {
                        st[ChartKeys.ARM_SIDE] = if (x.buy) ChartKeys.BUY else ChartKeys.SELL
                        st[ChartKeys.ARM_UNTIL] = x.untilMs
                        st.remove(ChartKeys.RESULT)
                    }
                    is TapDecision.Send -> {
                        st.remove(ChartKeys.ARM_SIDE); st.remove(ChartKeys.ARM_UNTIL)
                        ChartTrades.show(st, "Sending to the broker…", ok = false, now)
                    }
                    is TapDecision.Ignore -> {
                        st.remove(ChartKeys.ARM_SIDE); st.remove(ChartKeys.ARM_UNTIL)
                        ChartTrades.show(st, x.reason, ok = false, now)
                    }
                }
            }
            d
        }
        ChartWidget().update(app, glanceId)
        when (decision) {
            is TapDecision.Arm -> WidgetScope.launch {
                // Only the look: the window is held by the timestamps in TapAgain.onTap.
                delay(TapAgain.WINDOW_MS + 100)
                runCatching { ChartWidget().update(app, glanceId) }
            }
            is TapDecision.Send -> WidgetScope.launch { ChartTrades.send(app, glanceId, buy) }
            is TapDecision.Ignore -> Unit
        }
    }

    companion object {
        val BUY = ActionParameters.Key<Boolean>("buy")
    }
}

/** The one path from a widget to the broker: a chart widget's confirmed second tap. */
object ChartTrades {
    val lock = Mutex()

    fun show(st: androidx.datastore.preferences.core.MutablePreferences, text: String, ok: Boolean, now: Long) {
        st[ChartKeys.RESULT] = text
        st[ChartKeys.RESULT_UNTIL] = now + TapAgain.RESULT_MS
        st[ChartKeys.RESULT_KIND] = if (ok) 1 else 0
    }

    private suspend fun result(app: Context, glanceId: GlanceId, text: String, ok: Boolean) {
        val now = System.currentTimeMillis()
        runCatching {
            updateAppWidgetState(app, glanceId) { show(it, text, ok, now) }
            ChartWidget().update(app, glanceId)
        }
        WidgetScope.launch {
            delay(TapAgain.RESULT_MS + 200)
            runCatching { ChartWidget().update(app, glanceId) }
        }
    }

    /**
     * Read the engine afresh, check it is connected, armed, priced in the last 10 seconds and
     * has the market's details, then send one market order of the widget's lot size, with the
     * preset stop and target when the trader has those on. Refusals send nothing; one of the
     * trader's own rules comes back from the engine in its own words.
     */
    suspend fun send(app: Context, glanceId: GlanceId, buy: Boolean) {
        val prefs = Prefs(app)
        // The switch is read again: turning it off between the taps stops the order.
        if (!prefs.widgetTrading) return result(app, glanceId, TapAgain.OFF, ok = false)
        // The widget trades the MT5 account only, and the trader has chosen a paper one.
        if (com.golddesk.mobile.ui.PaperInUse.read(app) != com.golddesk.mobile.data.AccountInUse.MT5) return result(app, glanceId, "Not sent. You are using a paper account, and this widget trades your MT5 account. Switch in the app first.", ok = false)
        // This widget used to add a stop and target by itself. The chart says so once; nothing goes out before that is read.
        if (prefs.quickTradeChangeUnread) return result(app, glanceId, "Not sent. Trades no longer add a stop or target for you: open the chart to choose.", ok = false)
        val widgetId = runCatching { GlanceAppWidgetManager(app).getAppWidgetId(glanceId) }.getOrDefault(AppWidgetManager.INVALID_APPWIDGET_ID)
        val symbol = (WidgetConfig.chart(app, widgetId) ?: WidgetConfig.defaultChart(WidgetData.load(app)))?.symbol
            ?: return result(app, glanceId, "Choose a market for this chart first.", ok = false)
        val phone = EngineService.phoneEngine.value
        val endpoint = sessionEndpoint(prefs.engineMode, prefs.coreUrl, prefs.coreToken, phone.running, phone.url, phone.token)
            ?: return result(app, glanceId, "Not connected to the engine. Open the app to reconnect.", ok = false)
        val lots = TapAgain.validLots(prefs.widgetLots)
        val side = if (buy) "Buy" else "Sell"
        val title = "$side ${TapAgain.lots(lots)} $symbol from the widget"
        val outcome: SendState = try {
            val client = CoreClient(endpoint.url, endpoint.token, prefs.connection, byHandFor = com.golddesk.mobile.data.AccountInUse.MT5)
            val st = client.state()
            TapAgain.refusal(st, symbol, System.currentTimeMillis())?.let { return result(app, glanceId, it, ok = false) }
            val q = st.quotes.getValue(symbol)
            val plan = quickTradePlan(
                TapAgain.sizedBy(prefs.quickTrade(symbol), lots), st.specs[symbol], st.equity,
                if (buy) q.ask else q.bid, buy, attachProtection = prefs.quickTradeProtection,
            )
            plan.error?.let { return result(app, glanceId, "Not sent: $it.", ok = false) }
            // A widget cannot ask, so a size worth asking about goes from the app.
            if (com.golddesk.mobile.chart.ChartShown.WARN_SIZE !in com.golddesk.mobile.chart.ChartShown.off(prefs.chartShow))
                client.sizeQuestion(symbol, plan.volume).question?.let { return result(app, glanceId, "Not sent. $it Send it from the app.", ok = false) }
            SendState.of(client.oneClick(CoreCommands.market(symbol, buy, plan.volume, plan.stop, plan.target, "oneclick"), UUID.randomUUID().toString()))
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            SendState.of(e)
        }
        val words = outcome.words()
        result(app, glanceId, words, ok = outcome is SendState.Confirmed)
        runCatching { EngineAlerts(app).signalResult(title, words) }
        WidgetRefreshWorker.now(app)
    }
}

class ChartWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = ChartWidget()

    override fun onDeleted(context: Context, appWidgetIds: IntArray) {
        super.onDeleted(context, appWidgetIds)
        WidgetConfig.forget(context, appWidgetIds)
    }
}
