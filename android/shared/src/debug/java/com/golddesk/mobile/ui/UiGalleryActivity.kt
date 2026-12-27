package com.golddesk.mobile.ui

import android.os.Bundle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.Modifier
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.dp
import androidx.fragment.app.FragmentActivity
import com.golddesk.mobile.data.ChannelExitView
import com.golddesk.mobile.data.ChannelRules
import com.golddesk.mobile.data.CoreOrder
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.CoreTick
import com.golddesk.mobile.data.EngineStatus
import com.golddesk.mobile.data.Markets
import com.golddesk.mobile.data.TakeProfitStep

/**
 * Debug-only: the trading screens on fixed sample data, for screenshots.
 * `adb shell am start -n com.golddesk.mobile/.ui.UiGalleryActivity --es screen trades [--ez cb true]`
 * Screens: chart, trades, trades-disarmed, health, signals, rules, channels, history, connections, confirm,
 * settings and settings-<page> (account, trading, chart, notifications, appearance, updates, about, protections).
 */
class UiGalleryActivity : FragmentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        Palette.colourBlind = intent.getBooleanExtra("cb", false)
        val screen = intent.getStringExtra("screen") ?: "trades"
        setContent {
            GoldDeskTheme {
                val now = System.currentTimeMillis()
                val f = GalleryFixtures(now, armed = screen != "trades-disarmed")
                androidx.compose.material3.Surface(color = MaterialTheme.colorScheme.background) { Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).systemBarsPadding()) {
                    when (screen) {
                        // `--es screen replay --ei cursor 167 --ef anim 0.5`: the trade review, pinned.
                        "replay" -> ReplayGallery(
                            intent.getIntExtra("cursor", 0).takeIf { it > 0 },
                            intent.getFloatExtra("anim", -1f).takeIf { it >= 0f },
                        )
                        // `--es screen chart [--ez script true] [--es handles @volume]`: the price chart with studies to place on it.
                        "chart" -> ChartGallery(script = intent.getBooleanExtra("script", false), handles = intent.getStringExtra("handles"))
                        // `--es screen talk --es state listening|heard|working|sheet [--es ask "hello"]`: talking to the chart.
                        "talk" -> TalkGallery(intent.getStringExtra("state") ?: "listening", intent.getStringExtra("ask"))
                        "trades", "trades-disarmed" -> {
                            DeskStatusStrip(deskIssues(true, true, f.state, f.quotes, now, ::marketName), onClick = {})
                            PositionsContent(
                                f.state, f.quotes, connected = true, now = now, plans = f.plans, writable = f.state.engine.armed,
                                contentPadding = PaddingValues(), markets = Markets.ALL, onAction = { _, _ -> }, onOpenEngine = {},
                            )
                        }
                        "health" -> {
                            for (issues in f.healthSamples()) DeskStatusStrip(issues, onClick = {})
                            androidx.compose.foundation.layout.Column(Modifier.padding(16.dp), verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(12.dp)) {
                                ArmedPanel(true, "The desk is trading this account: your orders, breakeven, trailing, take-profit steps and signals set to Auto all act on their own.")
                                ArmedPanel(false, "Nothing trades on its own. Stops and targets already at the broker still hold.")
                            }
                        }
                        "signals" -> androidx.compose.foundation.lazy.LazyColumn(
                            contentPadding = PaddingValues(16.dp),
                            verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(12.dp),
                        ) {
                            item { SectionTitle("Waiting for you") }
                            item { PendingSignalCard(f.pending, busy = "", onDecide = {}) }
                            item { SectionTitle("Message history") }
                            for (r in f.history) item { SignalHistoryCard(listOf(r)) }
                        }
                        "rules" -> {
                            var draft by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(f.deskalpha) }
                            ChannelRulesBody("SIGNAL FORUM", f.deskalpha, draft, saving = false, onEdit = { draft = it }, onUndo = { draft = f.deskalpha }, onSave = {})
                        }
                        "channels" -> androidx.compose.foundation.lazy.LazyColumn(contentPadding = PaddingValues(16.dp)) {
                            item { ChannelRow(com.golddesk.mobile.data.SignalChannel(1, "SIGNAL FORUM", mode = "auto"), rulesSummary = f.deskalpha.summary(), onRules = {}, onMode = {}) }
                            item { ChannelRow(com.golddesk.mobile.data.SignalChannel(2, "TT signals", mode = "auto"), held = "Lost 41.48 over the last 20 trades.", onRules = {}, onMode = {}) }
                            item { ChannelRow(com.golddesk.mobile.data.SignalChannel(3, "Pro Signals 2:0", mode = "notify"), onRules = {}, onMode = {}) }
                        }
                        "history" -> androidx.compose.foundation.lazy.LazyColumn(contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 4.dp, bottom = 16.dp)) {
                            item { HistoryResult("${Glyph.UP} +£18.16", 1, "+1.8%", "4 trades, 2 won, 2 lost", "Balance £1,012.40, equity £1,020.10") }
                            item { PeriodControl(listOf("today" to "Today", "week" to "Week", "month" to "Month", "year" to "Year"), "week", {}, null, false, {}, Modifier.padding(top = 8.dp)) }
                            item { Column { HistoryViewRow(false, {}, listOf("Signals" to {}, "Gold" to {}), {}) } }
                            item { androidx.compose.material3.Text("26 Sept", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(top = 14.dp, bottom = 2.dp)) }
                            var balance = f.state.balance
                            for ((i, t) in f.trades.withIndex()) {
                                val after = balance; balance -= t.net
                                item { HistoryTradeRow(t, after, expanded = i == 1, market = marketName(t.symbol), zone = f.serverZone, digits = 2, onToggle = {}) }
                            }
                        }
                        // Settings: settings (the home), settings-account, settings-trading, settings-chart,
                        // settings-notifications, settings-appearance, settings-updates, settings-about,
                        // and settings-protections (the Trading page's protections, open, on sample values).
                        "settings-protections" -> Column(Modifier.padding(horizontal = 16.dp).verticalScroll(rememberScrollState()),
                            verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(8.dp)) {
                            val p = com.golddesk.mobile.data.Protections(accountRiskCapPct = 5.0, signalDailyLossPct = 3.0)
                            androidx.compose.material3.Text("Trading", style = MaterialTheme.typography.headlineMedium)
                            Fold("Protections", protectionsSummary(p), open = true, onToggle = {}) {
                                ProtectionsEditor(p, save = { it }, onSaved = {}, onInfo = {}, onError = {})
                            }
                        }
                        in SettingsPage.entries.map { if (it == SettingsPage.HOME) "settings" else "settings-" + it.name.lowercase() } -> {
                            val page = SettingsPage.entries.firstOrNull { screen == "settings-" + it.name.lowercase() } ?: SettingsPage.HOME
                            SettingsScreen(null, com.golddesk.mobile.data.Prefs(this@UiGalleryActivity), PaddingValues(), {}, {}, {}, startPage = page)
                        }
                        "connections", "confirm" -> Column(Modifier.padding(horizontal = 16.dp)) {
                            SectionTitle("Connections")
                            for (a in f.accounts) ConnectionRow(a, inUse = a == f.accounts.first())
                            if (screen == "confirm") RemoveConnectionSheet(f.accounts[1], onDismiss = {}, onRemove = {})
                        }
                    }
                }
            }}
        }
    }
}

internal class GalleryFixtures(now: Long, armed: Boolean) {
    private val gold = CoreSpec("XAUUSD", digits = 2, point = 0.01, tickSize = 0.01, tickValue = 0.74, volumeMin = 0.01, volumeStep = 0.01, referencePrice = 2_350.0)
    private val btc = CoreSpec("BTCUSD", digits = 2, point = 0.01, tickSize = 0.01, tickValue = 0.0074, volumeMin = 0.01, volumeStep = 0.01, referencePrice = 84_000.0)
    val quotes = mapOf(
        "XAUUSD" to CoreTick("XAUUSD", now - 1_200, 2_362.40, 2_362.72),
        "BTCUSD" to CoreTick("BTCUSD", now - 800, 84_052.61, 84_069.64),
    )
    val state = CoreState(
        login = 10_000_001, server = "VantageMarkets-Demo", currency = "GBP", balance = 1_012.40, equity = 1_015.33, marginFree = 931.10,
        positions = listOf(
            CorePosition(4_411_203, "XAUUSD", "buy", 0.04, 2_354.10, 2_348.10, 2_366.00, profit = 24.57, comment = "SIGNAL FORUM 4203"),
            CorePosition(4_411_377, "BTCUSD", "sell", 0.02, 83_910.00, 84_310.00, 83_400.00, profit = -2.13, comment = "mobile"),
            CorePosition(4_411_402, "XAUUSD", "sell", 0.03, 2_371.20, 0.0, 0.0, profit = 19.51, comment = "TT signals 88"),
        ),
        orders = listOf(CoreOrder(4_411_550, "XAUUSD", "buy_limit", 0.02, 2_345.00, 2_339.00, 2_360.00, comment = "SIGNAL FORUM 4207")),
        specs = mapOf("XAUUSD" to gold, "BTCUSD" to btc),
        engine = EngineStatus(engineId = "phone-5763", armed = armed, transportUp = true, staleMs = 22),
    )
    val deskalpha = ChannelRules(
        takeProfitPlan = listOf(TakeProfitStep(1, 50.0, "breakeven"), TakeProfitStep(2, 30.0, "previous_target")),
        exit = ChannelExitView(brokerTarget = 3),
    )
    val plans = mapOf(
        4_411_203L to DeskPlan("SIGNAL FORUM", listOf(2_358.00, 2_366.00, 2_375.00), riskFree = false, rules = deskalpha),
        4_411_402L to DeskPlan("TT signals", listOf(2_365.00, 2_360.00)),
        4_411_550L to DeskPlan("SIGNAL FORUM", listOf(2_352.00, 2_360.00), rules = deskalpha),
    )

    val pending = com.golddesk.mobile.data.CorePending(
        id = "p1", channel = "TT signals", text = "GOLD SELL NOW 2371\n\nTP1 2365\nTP2 2360\n\nManage your risk ⚠️",
        plan = com.golddesk.mobile.data.CorePlan("XAUUSD", "sell", listOf(com.golddesk.mobile.data.CoreLeg(0.0, 0.03)), stop = 2381.0,
            targets = listOf(2365.0, 2360.0), stopAssumed = true, riskCash = 22.2),
    )

    private fun rec(id: Long, ch: String, text: String, vararg result: Pair<String, String>) = com.golddesk.mobile.data.SignalRecord(
        id, System.currentTimeMillis() - id * 3_600_000, com.golddesk.mobile.data.SourceMessage(channel = ch, messageId = 4200 + id, text = text),
        kotlinx.serialization.json.JsonObject(result.associate { (k, v) -> k to kotlinx.serialization.json.JsonPrimitive(v) }),
    )

    val history = listOf(
        rec(1, "SIGNAL FORUM", "Gold buy zone 2352-2348\nSL 2344\nTP 2358 / 2366 / 2375", "outcome" to "placed", "summary" to "BUY ×3 XAUUSD @ 2350.00  SL 2344.00  TP 2358.00"),
        rec(2, "TT signals", "Gold sell 2371 SL 2362", "outcome" to "ignored", "reason" to "Refused(\"the stop is on the wrong side of the entry\")"),
        rec(3, "Pro Signals 2:0", "Good morning traders! What a week 🔥 +340 pips", "outcome" to "ignored", "reason" to "NotASignal"),
        rec(4, "SIGNAL FORUM", "Move SL to entry now", "outcome" to "managed", "what" to "stop to breakeven on 3 trades"),
    )

    val serverZone: java.util.TimeZone = serverTimeZone(3 * 3600)
    private val day = serverDayStart(now / 1000, 3 * 3600)
    private fun closed(id: Long, sym: String, side: String, open: Long, close: Long, entry: Double, exit: Double, lots: Double, profit: Double, reason: String, level: Double?, by: String) =
        Trade(id, sym, side, day + open, day + close, entry, exit, lots, profit, 0.0, 0.0, emptyList(), reason, level, by)
    val trades = listOf(
        closed(4_411_120, "XAUUSD", "buy", 9 * 3600 + 312, 10 * 3600 + 1_104, 2_348.20, 2_358.00, 0.04, 29.10, "tp", 2_358.00, "SIGNAL FORUM"),
        closed(4_411_098, "XAUUSD", "sell", 8 * 3600 + 40, 8 * 3600 + 2_210, 2_361.50, 2_366.40, 0.03, -10.92, "sl", 2_366.40, "TT signals 88"),
        closed(4_410_977, "BTCUSD", "buy", 6 * 3600 + 900, 7 * 3600 + 15, 83_720.00, 83_904.50, 0.02, 2.73, "", null, "mobile"),
        closed(4_410_931, "BTCUSD", "sell", 3 * 3600, 5 * 3600 + 1_800, 84_210.00, 84_396.00, 0.02, -2.75, "sl", 84_396.00, "AUTO h1_breakout"),
    )
    val accounts = listOf(
        com.golddesk.mobile.data.TradingAccount("a1", "Demo 3", mtLogin = 10_000_001, mtServer = "VantageMarkets-Demo", connectionMode = com.golddesk.mobile.data.ConnectionMode.WEBTERM),
        com.golddesk.mobile.data.TradingAccount("a2", "Prop challenge", mtLogin = 7_700_421, mtServer = "FTMO-Server3", connectionMode = com.golddesk.mobile.data.ConnectionMode.WEBTERM),
        com.golddesk.mobile.data.TradingAccount("a3", "Laptop desk", engineUrl = "http://100.64.0.2:8791", connectionMode = com.golddesk.mobile.data.ConnectionMode.REMOTE),
    )

    fun healthSamples(): List<List<DeskIssue>> = listOf(
        emptyList(),
        listOf(DeskIssue(Tone.OK, "Disarmed · nothing trades on its own", "Tap to arm.")),
        deskIssues(true, true, state, quotes.mapValues { it.value.copy(timeMs = it.value.timeMs - 7_200_000) }, System.currentTimeMillis(), ::marketName),
        deskIssues(true, false, state.copy(engine = state.engine.copy(transportUp = false)), quotes, System.currentTimeMillis(), ::marketName),
        deskIssues(false, false, null, emptyMap(), System.currentTimeMillis()),
    )
}
