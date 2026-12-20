package com.golddesk.mobile.widget

import android.content.Context
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.updateAll
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.CoreTick
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.util.Locale

/**
 * When each widget may be drawn again. A widget is drawn only when what it shows has changed
 * (its fingerprint), and then at most once per [gapMs]: a change inside the gap is drawn when
 * the gap ends, with the newest values. Free of Android types so it can be tested.
 */
class WidgetThrottle(private val gapMs: Long = WidgetLive.GAP_MS) {
    private val drawn = HashMap<String, String>()
    private val lastDraw = HashMap<String, Long>()

    /**
     * What to do now that widget [key] would show [fingerprint]: null when that is what it
     * already shows, 0 to draw now, or how many milliseconds to wait before drawing.
     */
    @Synchronized
    fun offer(key: String, fingerprint: String, nowMs: Long): Long? {
        if (drawn[key] == fingerprint) return null
        val last = lastDraw[key] ?: return 0L
        if (nowMs < last) return 0L
        return (last + gapMs - nowMs).coerceAtLeast(0L)
    }

    /** Widget [key] was drawn showing [fingerprint] at [nowMs]. */
    @Synchronized
    fun drew(key: String, fingerprint: String, nowMs: Long) {
        drawn[key] = fingerprint
        lastDraw[key] = nowMs
    }

    /** Forget what every widget shows, so the next offer draws (the look or a setting changed). */
    @Synchronized
    fun reset() {
        drawn.clear()
    }
}

/**
 * Real-time widgets. While the phone engine's service or the app is running, every state
 * snapshot and every quote tick is pushed here; each widget is redrawn within about
 * [GAP_MS] of a change to a value it shows, and not at all when nothing it shows changed.
 * The 15-minute worker stays as the fallback when nothing is running, and then the widgets
 * say how old their numbers are.
 */
object WidgetLive {
    /** The least time between two draws of one widget. */
    const val GAP_MS = 2_500L
    /** The snapshot is saved at least this often while live, so its age stays honest. */
    const val SAVE_EVERY_MS = 20_000L
    /** The placed widgets' markets are looked up again after this long. */
    private const val WANTED_EVERY_MS = 30_000L

    const val ACCOUNT = "account"
    const val GUARD = "guard"
    const val TRADES = "trades"
    const val WATCHLIST = "watchlist"
    const val MARKETS = "markets"
    const val CHART = "chart"
    const val STRATEGY = "strategy"

    private val throttle = WidgetThrottle(GAP_MS)
    private val pending = HashMap<String, Job>()
    private val lock = Any()
    @Volatile private var latest: WidgetSnapshot? = null
    @Volatile private var dirty = false
    @Volatile private var savedMs = 0L
    @Volatile private var lastPushMs = 0L
    @Volatile private var wanted: Set<String> = emptySet()
    @Volatile private var wantedMs = 0L
    @Volatile private var candles = 0L

    /** True while a live source pushed in the last 15 seconds: the worker then leaves the widgets alone. */
    fun active(nowMs: Long = System.currentTimeMillis()): Boolean = lastPushMs > 0 && nowMs - lastPushMs in 0 until 15_000L

    /**
     * What each widget shows, as text: two snapshots with the same fingerprint for a widget
     * draw it the same, so it is not drawn again. Money is at cents and prices at their digits,
     * so a tick that does not move a shown digit costs nothing. [candles] counts the saved candle
     * sets, so new candles redraw only the widgets that draw them.
     */
    fun fingerprints(s: WidgetSnapshot, candles: Long = 0L): Map<String, String> {
        fun m(v: Double?) = if (v == null) "-" else String.format(Locale.UK, "%.2f", v)
        fun q(sym: String) = s.quotes[sym]?.let { WidgetWords.price(it.bid, it.digits) + "/" + WidgetWords.price(it.ask, it.digits) } ?: "-"
        val state = "${s.connected}|${s.armed}|${s.live}|${s.currency}"
        val guard = "${m(s.lossUsed)}|${m(s.lossLimit)}|${s.losses}|${s.lossStreak}|${s.lossLimitAll}"
        val rows = s.rows.joinToString(";") { "${it.symbol},${it.buy},${it.lots},${m(it.net)},${it.noStop}" } + "+" + s.moreRows
        val watch = s.watch.joinToString(";") { "${it.symbol},${it.label},${it.price},${it.changePct},${q(it.symbol)}" }
        val quotes = s.quotes.keys.sorted().joinToString(";") { "$it=${q(it)}" }
        val lines = s.lines.joinToString(";") { "${it.symbol},${it.buy},${it.price},${it.lots},${m(it.net)}" }
        return mapOf(
            ACCOUNT to "$state|${m(s.equity)}|${m(s.today)}|$guard|${s.rows.size + s.moreRows}",
            GUARD to "$state|$guard|${m(s.today)}",
            TRADES to "$state|$rows|${m(s.openNet)}|${m(s.today)}|$guard",
            WATCHLIST to "$state|$watch|$candles",
            MARKETS to "$state|$watch|$quotes|$candles",
            CHART to "$state|$quotes|$lines|${m(s.openNet)}|$candles",
            STRATEGY to "$state|${s.strategies}",
        )
    }

    /** [state] with every tick in [ticks] newer than its own quote laid over it. */
    fun withTicks(state: CoreState, ticks: Collection<CoreTick>): CoreState {
        if (ticks.isEmpty()) return state
        val quotes = state.quotes.toMutableMap()
        for (t in ticks) if ((quotes[t.symbol]?.timeMs ?: Long.MIN_VALUE) <= t.timeMs) quotes[t.symbol] = t
        return state.copy(quotes = quotes)
    }

    /**
     * Push the live [state] (with the newest [ticks]) to the widgets. Cheap enough for every
     * tick: nothing is saved or drawn unless a value a widget shows has changed.
     */
    fun push(context: Context, state: CoreState, connected: Boolean, ticks: Collection<CoreTick> = emptyList(), nowMs: Long = System.currentTimeMillis()) {
        val app = context.applicationContext
        // Screen off: nobody can see a widget, so draw nothing (every Glance draw is a
        // WorkManager job, and hours of them with the screen off cost battery and once
        // tipped the system into "no response to onStopJob"). Still count as live, so the
        // fallback worker stays idle; the first push after the screen comes on draws.
        if (!screenOn(app, nowMs)) {
            lastPushMs = nowMs
            return
        }
        if (wantedMs == 0L || nowMs - wantedMs !in 0 until WANTED_EVERY_MS) {
            wantedMs = nowMs
            wanted = runCatching { WidgetConfig.wantedSymbols(app) }.getOrDefault(emptySet()) +
                (latest ?: WidgetData.load(app))?.watch.orEmpty().map { it.symbol }
        }
        synchronized(lock) {
            // The watchlist rows and the strategy watch come from elsewhere: keep the last ones.
            val last = latest ?: WidgetData.load(app)
            val s = WidgetData.fromState(withTicks(state, ticks), connected, nowMs, wanted)
                .copy(watch = last?.watch.orEmpty(), strategies = last?.strategies.orEmpty(), live = true)
            latest = s
            dirty = true
            lastPushMs = nowMs
            if (nowMs - savedMs !in 0 until SAVE_EVERY_MS) save(app, nowMs)
            schedule(app, s, nowMs)
        }
    }

    /** The watchlist rows or the strategy watch were saved by someone else: keep them in the live snapshot too. */
    fun extras(context: Context, watch: List<WatchRow>? = null, strategies: List<com.golddesk.mobile.data.StrategyWatchRow>? = null) {
        synchronized(lock) {
            val s = latest ?: return
            val next = s.copy(watch = watch?.take(8) ?: s.watch, strategies = strategies ?: s.strategies)
            latest = next
            dirty = true
            schedule(context.applicationContext, next, System.currentTimeMillis())
        }
    }

    /** New candles were saved: redraw the widgets that draw candles, and no others. */
    fun candlesChanged(context: Context) {
        synchronized(lock) {
            candles++
            val s = latest ?: return
            schedule(context.applicationContext, s, System.currentTimeMillis())
        }
    }

    /**
     * A live source stopped (the engine service, or the app left the screen). The widgets were
     * drawn as live and show no age, so draw them once more as not live: they then say
     * "Updated HH:mm" at once instead of looking fresh until the fallback worker runs.
     */
    fun stopped(context: Context) {
        val app = context.applicationContext
        synchronized(lock) {
            val s = latest ?: return
            latest = s.copy(live = false)
            dirty = true
            lastPushMs = 0L
            pending.values.forEach { it.cancel() }
            pending.clear()
            save(app, System.currentTimeMillis())
        }
        WidgetData.refreshWidgets(app)
    }

    @Volatile private var screenCheckedMs = 0L
    @Volatile private var screenWasOn = true

    /** Whether the screen is on, asked of the system at most once a second (pushes come per tick). */
    fun screenOn(context: Context, nowMs: Long = System.currentTimeMillis()): Boolean {
        if (nowMs - screenCheckedMs in 0 until 1_000L) return screenWasOn
        screenCheckedMs = nowMs
        screenWasOn = runCatching {
            (context.getSystemService(Context.POWER_SERVICE) as android.os.PowerManager).isInteractive
        }.getOrDefault(true)
        return screenWasOn
    }

    /** Draw every widget again on the next push (a setting or the look changed). */
    fun redrawAll() = throttle.reset()

    private fun schedule(app: Context, s: WidgetSnapshot, nowMs: Long) {
        for ((key, fp) in fingerprints(s, candles)) {
            val wait = throttle.offer(key, fp, nowMs) ?: continue
            if (pending[key]?.isActive == true) continue
            pending[key] = launchDraw(app, key, wait)
        }
    }

    private fun launchDraw(app: Context, key: String, waitMs: Long): Job = WidgetScope.launch {
        if (waitMs > 0) delay(waitMs)
        val now = System.currentTimeMillis()
        synchronized(lock) {
            val cur = latest ?: return@launch
            save(app, now)
            throttle.drew(key, fingerprints(cur, candles)[key] ?: return@launch, now)
        }
        runCatching { widget(key).updateAll(app) }
    }

    private fun save(app: Context, nowMs: Long) {
        if (!dirty) return
        latest?.let { WidgetData.save(app, it) }
        dirty = false
        savedMs = nowMs
    }

    private fun widget(key: String): GlanceAppWidget = when (key) {
        ACCOUNT -> AccountWidget()
        GUARD -> GuardWidget()
        TRADES -> TradesWidget()
        WATCHLIST -> WatchlistWidget()
        MARKETS -> MarketsWidget()
        CHART -> ChartWidget()
        else -> StrategyWatchWidget()
    }

    /**
     * Follow the engine's live stream for the widgets: every snapshot and tick is pushed
     * through the throttle. Runs while the caller's scope lives (the engine service) and
     * reconnects after a drop. Idle while no widget is on the home screen.
     */
    suspend fun follow(context: Context, client: CoreClient) {
        val app = context.applicationContext
        while (kotlinx.coroutines.currentCoroutineContext().isActive) {
            if (!WidgetData.anyPlaced(app)) {
                delay(30_000)
                continue
            }
            try {
                var state: CoreState = client.state()
                push(app, state, connected = true)
                client.events().collect { ev ->
                    // Screen off: skip decoding every tick (snapshots are still kept, so the
                    // account is current the moment the screen comes on; push() draws nothing).
                    if (ev.type == "tick" && !screenOn(app)) return@collect
                    when (ev.type) {
                        "snapshot" -> {
                            state = client.json.decodeFromJsonElement(CoreState.serializer(), ev.data)
                            // As the app's session does: never paint another account's numbers.
                            client.verifyAccount(state)
                            push(app, state, connected = true)
                        }
                        "tick" -> {
                            val t = client.json.decodeFromJsonElement(CoreTick.serializer(), ev.data)
                            state = withTicks(state, listOf(t))
                            push(app, state, connected = true)
                        }
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // The engine dropped the stream or is restarting: try again shortly.
            }
            delay(5_000)
        }
    }
}
