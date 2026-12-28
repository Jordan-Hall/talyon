package com.golddesk.mobile.widget

import com.golddesk.mobile.data.Money

import android.content.Context
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.ui.Glyph
import com.golddesk.mobile.ui.HomeWords
import com.golddesk.mobile.ui.LossGuard
import com.golddesk.mobile.ui.moneyWords
import com.golddesk.mobile.ui.plainMoney
import androidx.glance.appwidget.updateAll
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.StrategyWatchRow
import com.golddesk.mobile.data.safeBackgroundScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone

/** The widgets' own background scope: work started from a widget or a publish outlives the caller. */
internal val WidgetScope = safeBackgroundScope("WidgetScope")

/** One open trade as a home-screen widget shows it. */
@Serializable
data class WidgetRow(
    val symbol: String = "",
    val buy: Boolean = true,
    val lots: Double = 0.0,
    val net: Double = 0.0,
    val noStop: Boolean = false,
)

/** One watchlist market as the watchlist widget shows it: the card's label, price and today's change. */
@Serializable
data class WatchRow(
    val symbol: String = "",
    val label: String = "",
    val price: Double = 0.0,
    val changePct: Double? = null,
    val digits: Int = 2,
)

/** The last quote of a market a widget draws. */
@Serializable
data class WidgetQuote(val bid: Double = 0.0, val ask: Double = 0.0, val timeMs: Long = 0, val digits: Int = 2)

/** An open trade's entry, for the chart widget's lines. */
@Serializable
data class WidgetLine(val symbol: String = "", val buy: Boolean = true, val price: Double = 0.0, val lots: Double = 0.0, val net: Double = 0.0)

/** What the home-screen widgets show, written by the app and read by the widgets. */
@Serializable
data class WidgetSnapshot(
    val equity: Double = 0.0,
    val currency: String = "",
    val today: Double? = null,
    val armed: Boolean = false,
    val connected: Boolean = false,
    val lossUsed: Double = 0.0,
    val lossLimit: Double = 0.0,
    val openNet: Double = 0.0,
    val rows: List<WidgetRow> = emptyList(),
    val moreRows: Int = 0,
    val watch: List<WatchRow> = emptyList(),
    val atMs: Long = 0,
    /** Quotes of the markets the placed widgets draw and of the open trades. */
    val quotes: Map<String, WidgetQuote> = emptyMap(),
    /** Every open trade's entry (up to [WidgetData.MAX_LINES]), for the chart widget. */
    val lines: List<WidgetLine> = emptyList(),
    /** The engine's strategy watch, nearest first, for the strategy watch widget. */
    val strategies: List<StrategyWatchRow> = emptyList(),
    /** Losing closes today and the run of them since the last win (the engine's TodayState). */
    val losses: Int = 0,
    val lossStreak: Int = 0,
    /** The daily loss limit stops every new trade; otherwise only copied and strategy trades. */
    val lossLimitAll: Boolean = false,
    /** Pushed from the live stream; false when the fallback refresh wrote it, and the widgets then say when. */
    val live: Boolean = false,
    /** The broker's offset from UTC in seconds: its trading day starts at 00:00 server time, as MT5's D1 bar does. */
    val serverOffsetS: Long = 0,
)

object WidgetData {
    /** Most trade rows a widget keeps; the rest are counted in [WidgetSnapshot.moreRows]. */
    private const val MAX_ROWS = 8
    /** Most watchlist rows the snapshot keeps (the markets widget shows up to six). */
    private const val MAX_WATCH = 8
    /** Most open-trade entries the snapshot keeps for the chart widget. */
    const val MAX_LINES = 40
    private const val PREFS = "widgets"
    private const val KEY = "snapshot"
    private val json = Json { ignoreUnknownKeys = true }

    /** The snapshot of [state]: the account, today, the loss guard and the newest open trades. */
    fun fromState(state: CoreState, connected: Boolean, nowMs: Long, wanted: Set<String> = emptySet()): WidgetSnapshot {
        val today = HomeWords.todayChange(state)
        val guard = LossGuard.guard(HomeWords.limitChange(state), state.equity, state.today?.lossLimitPct ?: 0.0)
        val newest = state.positions.sortedByDescending { it.timeOpen }
        return WidgetSnapshot(
            equity = state.equity,
            currency = state.currency,
            today = today,
            armed = state.engine.armed,
            connected = connected,
            lossUsed = guard?.used ?: 0.0,
            lossLimit = guard?.limit ?: 0.0,
            openNet = state.positions.sumOf { it.net },
            rows = newest.take(MAX_ROWS).map {
                WidgetRow(symbol = it.symbol, buy = it.isBuy, lots = it.volume, net = it.net, noStop = it.sl <= 0.0)
            },
            moreRows = (newest.size - MAX_ROWS).coerceAtLeast(0),
            atMs = nowMs,
            quotes = (wanted + state.positions.map { it.symbol }).mapNotNull { sym ->
                state.quotes[sym]?.let { q -> sym to WidgetQuote(q.bid, q.ask, q.timeMs, state.specs[sym]?.digits ?: 2) }
            }.toMap(),
            lines = newest.take(MAX_LINES).map { WidgetLine(it.symbol, it.isBuy, it.priceOpen, it.volume, it.net) },
            losses = state.today?.losses ?: 0,
            lossStreak = state.today?.lossStreak ?: 0,
            lossLimitAll = state.today?.lossLimitAll ?: false,
            serverOffsetS = state.serverUtcOffsetSeconds ?: 0L,
        )
    }

    fun save(context: Context, s: WidgetSnapshot) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY, json.encodeToString(WidgetSnapshot.serializer(), s))
            .apply()
    }

    @Volatile private var lastMs = 0L

    /** True when a publish at [nowMs] is allowed: none yet, or the last one was at least 30 seconds ago. */
    internal fun due(lastMs: Long, nowMs: Long): Boolean = lastMs == 0L || nowMs - lastMs >= 30_000L

    /** Save the snapshot of [state] for the widgets, at most once every 30 seconds. */
    fun publish(context: Context, state: CoreState, connected: Boolean, nowMs: Long = System.currentTimeMillis()) {
        // The live stream is pushing: it is fresher than this read, and draws only what changed.
        if (WidgetLive.active(nowMs)) return
        if (!due(lastMs, nowMs)) return
        lastMs = nowMs
        val wanted = runCatching { WidgetConfig.wantedSymbols(context) }.getOrDefault(emptySet())
        // Keep the watchlist rows the card last saved and the strategy watch: fromState does not know them.
        val last = load(context)
        save(context, fromState(state, connected, nowMs, wanted).copy(watch = last?.watch.orEmpty(), strategies = last?.strategies.orEmpty()))
        refreshWidgets(context)
    }

    private val extrasBusy = Mutex()

    /**
     * Fetch what the newer widgets draw beyond the account: candles (stored bars only, at most
     * once a minute each) and the engine's strategy watch. Runs on the widgets' own scope and
     * never twice at once, so no caller waits on it: stored bars can still be slow.
     */
    fun refreshExtras(context: Context, client: CoreClient, nowMs: Long = System.currentTimeMillis()) {
        val app = context.applicationContext
        WidgetScope.launch {
            if (!extrasBusy.tryLock()) return@launch
            try {
                fetchExtras(app, client, nowMs)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                android.util.Log.w("WidgetData", "refreshExtras failed: ${e.message}")
            } finally {
                extrasBusy.unlock()
            }
        }
    }

    /** The body of [refreshExtras], awaited: the refresh worker runs it in its own time. */
    suspend fun fetchExtras(context: Context, client: CoreClient, nowMs: Long = System.currentTimeMillis()) {
        val wanted = runCatching { WidgetConfig.wanted(context) }.getOrDefault(emptySet())
        val candles = WidgetCandles.refresh(context, client, wanted, nowMs)
        var watch: List<StrategyWatchRow>? = null
        if (StrategyWatchWidget.placed(context) && dueWatch(watchMs, nowMs)) {
            watchMs = nowMs
            watch = runCatching { client.strategyWatch() }.getOrNull()
        }
        if (watch != null) {
            val before = load(context) ?: WidgetSnapshot()
            save(context, before.copy(strategies = watch))
            WidgetLive.extras(context, strategies = watch)
            // Off by default: Settings > Widgets turns the "near" notice on. It opens the strategy and offers no trade.
            if (com.golddesk.mobile.data.Prefs(context).widgetNearAlerts) {
                StrategyWatchModel.newlyNear(before.strategies, watch).take(3).forEach { r ->
                    val what = if (r.state == "setup") "found a setup" else "is near its setup"
                    runCatching { com.golddesk.mobile.engine.EngineAlerts(context).strategyNear("${StrategyWatchModel.title(r)} $what", r.line, r.id) }
                }
            }
        }
        // While live, the stream draws: new candles redraw only the widgets that draw them, and the
        // strategy watch already went through WidgetLive.extras. Otherwise draw from the saved snapshot.
        if (WidgetLive.active()) {
            if (candles) WidgetLive.candlesChanged(context)
        } else if (candles || watch != null) {
            refreshWidgets(context)
        }
    }

    @Volatile private var watchMs = 0L

    /** True when the strategy watch may be read again at [nowMs]: every 30 seconds. */
    internal fun dueWatch(lastMs: Long, nowMs: Long): Boolean = lastMs == 0L || nowMs - lastMs >= 30_000L || nowMs < lastMs

    /** The snapshot with its watchlist rows replaced by the first eight of [rows]; the other fields are kept. */
    fun withWatch(s: WidgetSnapshot, rows: List<WatchRow>): WidgetSnapshot = s.copy(watch = rows.take(MAX_WATCH))

    /** Save the watchlist [rows] from the home card for the watchlist widget, keeping the rest of the snapshot. */
    fun publishWatch(context: Context, rows: List<WatchRow>) {
        save(context, withWatch(load(context) ?: WidgetSnapshot(), rows))
        if (WidgetLive.active()) WidgetLive.extras(context, watch = rows) else refreshWidgets(context)
    }

    /** Ask the home-screen widgets to redraw with the saved snapshot. */
    fun refreshWidgets(context: Context) {
        WidgetLive.redrawAll()
        WidgetScope.launch {
            runCatching { AccountWidget().updateAll(context) }
            runCatching { TradesWidget().updateAll(context) }
            runCatching { GuardWidget().updateAll(context) }
            runCatching { WatchlistWidget().updateAll(context) }
            runCatching { MarketsWidget().updateAll(context) }
            runCatching { ChartWidget().updateAll(context) }
            runCatching { StrategyWatchWidget().updateAll(context) }
            runCatching { TradingCoachWidget().updateAll(context) }
        }
    }

    private val receivers = listOf(
        AccountWidgetReceiver::class.java, TradesWidgetReceiver::class.java, GuardWidgetReceiver::class.java,
        WatchlistWidgetReceiver::class.java, MarketsWidgetReceiver::class.java, ChartWidgetReceiver::class.java,
        StrategyWatchWidgetReceiver::class.java, TradingCoachWidgetReceiver::class.java,
    )

    /** True when any of the app's widgets is on a home screen. */
    fun anyPlaced(context: Context): Boolean = runCatching {
        val manager = android.appwidget.AppWidgetManager.getInstance(context)
        receivers.any { manager.getAppWidgetIds(android.content.ComponentName(context, it)).isNotEmpty() }
    }.getOrDefault(false)

    /** The last saved snapshot, or null when there is none or it cannot be read. */
    fun load(context: Context): WidgetSnapshot? {
        val text = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY, null) ?: return null
        return try {
            json.decodeFromString(WidgetSnapshot.serializer(), text)
        } catch (e: Exception) {
            null
        }
    }
}

/** The words the widgets show, free of Android types so they can be tested. */
object WidgetWords {
    /** "£10,240.50"; without [cents] "£10,241", for a narrow widget where the cents would wrap. */
    fun equityLine(s: WidgetSnapshot, cents: Boolean = true): String =
        Money.format(s.equity, s.currency, decimals = if (cents) 2 else 0)

    /** Masks monetary text when Privacy mode (Hide balances) is on. */
    fun masked(hide: Boolean, actual: String): String = if (hide) "••••" else actual

    /** "▲ +182.30 today" / "▼ −3.10 today"; without [cents] the amount is whole. */
    fun todayLine(s: WidgetSnapshot, cents: Boolean = true): String =
        s.today?.let { signedMoney(it, cents) + " today" } ?: "Today: open the app"

    /** "10,240.50", or "10,241" without [cents]. */
    fun money(value: Double, cents: Boolean = true): String =
        if (cents) plainMoney(value) else String.format(Locale.UK, "%,.0f", value)

    /** An arrow and a sign as well as the amount: "▲ +12.40", "▼ −3.10", "0.00". */
    fun signedMoney(value: Double, cents: Boolean = true): String {
        if (cents) return moneyWords(value, "")
        val arrow = when { value > 0.5 -> Glyph.UP + " "; value < -0.5 -> Glyph.DOWN + " "; else -> "" }
        val body = String.format(Locale.UK, "%,.0f", kotlin.math.abs(value))
        return arrow + when { body == "0" -> body; value > 0 -> "+$body"; else -> Glyph.MINUS + body }
    }

    /** "+0.42%" / "−1.50%" / "0.00%", or "—" when unknown. */
    fun percent(pct: Double?): String = when {
        pct == null || !pct.isFinite() -> "—"
        pct > 0.0005 -> "+" + String.format(Locale.UK, "%.2f%%", pct)
        pct < -0.0005 -> Glyph.MINUS + String.format(Locale.UK, "%.2f%%", -pct)
        else -> String.format(Locale.UK, "%.2f%%", 0.0)
    }

    /** "▲ +0.42%" / "▼ −1.50%" / "0.00%" / "—". */
    fun change(pct: Double?): String = when {
        pct == null || !pct.isFinite() -> "—"
        pct > 0.0005 -> Glyph.UP + " " + percent(pct)
        pct < -0.0005 -> Glyph.DOWN + " " + percent(pct)
        else -> percent(pct)
    }

    /** "3,912.40" at the market's digits, or "—" when unknown. */
    fun price(value: Double, digits: Int): String =
        if (value > 0 && value.isFinite()) String.format(Locale.UK, "%,.${digits.coerceIn(0, 8)}f", value) else "—"

    /** "Armed · 3 trades open", or "Not connected" alone. */
    fun stateLine(s: WidgetSnapshot): String {
        if (!s.connected) return "Not connected"
        val count = s.rows.size + s.moreRows
        val state = if (s.armed) "Armed" else "Disarmed"
        val open = when (count) {
            0 -> "nothing open"
            1 -> "1 trade open"
            else -> "$count trades open"
        }
        return "$state · $open"
    }

    /** "Buy XAUUSD 0.02 · +12.50", with " · no stop" when the trade has no stop. */
    fun tradeRow(r: WidgetRow): String {
        val side = if (r.buy) "Buy" else "Sell"
        val lots = String.format(Locale.UK, "%.2f", r.lots)
        val noStop = if (r.noStop) " · no stop" else ""
        return "$side ${r.symbol} $lots · " + moneyWords(r.net, "") + noStop
    }

    fun guardLine(s: WidgetSnapshot): String = when {
        s.lossLimit <= 0 -> "No daily limit set"
        s.lossUsed >= s.lossLimit -> "Stopped for today"
        else -> "${plainMoney(s.lossUsed)} of ${plainMoney(s.lossLimit)} used today"
    }

    /** Numbers older than this are marked stale on every widget. */
    const val STALE_MS = 2 * 60_000L

    /** True when the snapshot is older than [STALE_MS]. */
    fun stale(atMs: Long, nowMs: Long): Boolean = atMs > 0 && nowMs - atMs >= STALE_MS

    /**
     * How old the numbers are: nothing when under two minutes old, then "Stale · updated 5 min
     * ago", "Stale · updated 3 h ago", and after a day "Stale · open the app".
     */
    fun ageLine(atMs: Long, nowMs: Long): String {
        if (atMs == 0L) return "Open the app to connect an account"
        if (!stale(atMs, nowMs)) return ""
        val min = (nowMs - atMs) / 60_000L
        return when {
            min < 60 -> "Stale · updated $min min ago"
            min < 24 * 60 -> "Stale · updated ${min / 60} h ago"
            else -> "Stale · open the app"
        }
    }

    /**
     * The honest age line under a widget: "Stale · updated 5 min ago" when over two minutes
     * old; "Updated 14:05" when fresh but written by the fallback refresh rather than the live
     * stream (the widget is not redrawn again until the next refresh); nothing when live.
     */
    fun freshLine(atMs: Long, nowMs: Long, live: Boolean, zone: TimeZone = TimeZone.getDefault()): String = when {
        atMs == 0L -> ""
        stale(atMs, nowMs) -> ageLine(atMs, nowMs)
        live -> ""
        else -> "Updated " + SimpleDateFormat("HH:mm", Locale.UK).apply { timeZone = zone }.format(Date(atMs))
    }

    /**
     * The small status word in a widget's top corner, most urgent first: "Stale", "Offline",
     * "Blocked" (the daily loss limit is reached), "Armed" or "Off".
     */
    fun status(s: WidgetSnapshot, nowMs: Long): Pair<String, StatusTone> = when {
        stale(s.atMs, nowMs) -> "Stale" to StatusTone.WARN
        !s.connected -> "Offline" to StatusTone.MUTED
        s.lossLimit > 0 && s.lossUsed >= s.lossLimit -> "Blocked" to StatusTone.ALARM
        s.armed -> "Armed" to StatusTone.GOOD
        else -> "Off" to StatusTone.MUTED
    }

    /** "−71 of 100 today": the day's loss against the limit, the loss with its minus sign. */
    fun guardAmount(s: WidgetSnapshot, cents: Boolean = true): String {
        if (s.lossLimit <= 0) return "No daily loss limit"
        val used = if (s.lossUsed > 0.004) Glyph.MINUS + money(s.lossUsed, cents) else money(0.0, cents)
        return "$used of ${money(s.lossLimit, cents)} today"
    }

    /** "−71", or "0" when nothing is used: the big number of the guard. Empty without a limit. */
    fun guardUsed(s: WidgetSnapshot, cents: Boolean = true): String = when {
        s.lossLimit <= 0 -> ""
        s.lossUsed > 0.004 -> Glyph.MINUS + money(s.lossUsed, cents)
        else -> money(0.0, cents)
    }

    /** " of 100 today": the rest of [guardAmount] after [guardUsed], drawn smaller beside it. */
    fun guardOf(s: WidgetSnapshot, cents: Boolean = true): String = if (s.lossLimit <= 0) "" else " of ${money(s.lossLimit, cents)} today"

    /**
     * "3 losses in a row · 4 today", "1 losing trade today", "No losing trades today".
     * [short] drops the day's count from a streak, for a narrow widget.
     */
    fun streakLine(s: WidgetSnapshot, short: Boolean = false): String = when {
        s.lossStreak >= 2 && short -> "${s.lossStreak} losses in a row"
        s.lossStreak >= 2 -> "${s.lossStreak} losses in a row · ${s.losses} today"
        s.losses == 1 -> "1 losing trade today"
        s.losses > 1 -> "${s.losses} losing trades today"
        else -> "No losing trades today"
    }

    /** Whether new trades may go: blocked by the loss limit, armed, or off. */
    fun tradingLine(s: WidgetSnapshot): String = when {
        !s.connected -> "Not connected"
        s.lossLimit > 0 && s.lossUsed >= s.lossLimit ->
            if (s.lossLimitAll) "Blocked: no new trades today" else "Blocked: copied and strategy trades stopped"
        s.armed -> "Trading armed"
        else -> "Trading off: arm it in the app"
    }

    /** The day's closed result: today's change less what is still open. Null without a day start. */
    fun closedToday(s: WidgetSnapshot): Double? = s.today?.let { it - s.openNet }
}

/** How a status word is coloured. */
enum class StatusTone { GOOD, WARN, ALARM, MUTED }
