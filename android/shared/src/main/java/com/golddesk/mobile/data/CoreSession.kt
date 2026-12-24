package com.golddesk.mobile.data

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.json.jsonPrimitive

/**
 * One live connection to gd-core for the whole app: the latest account state,
 * quotes, and a fan-out of bar/markup/mutation events. Reconnects forever with
 * backoff; a drop leaves the last good state on screen and flags [connected].
 */
class CoreSession(val client: CoreClient, private val scope: CoroutineScope, private val notify: (String) -> Unit) {
    var state by mutableStateOf<CoreState?>(null); private set
    /** Set when this is a paper account: pretend money, and no broker behind it. */
    val paper: LocalDesk? get() = client.desk
    /** Which account this is right now, for an order to be held against; null until it has answered. */
    val accountKey: String? get() = paper?.key ?: state?.takeIf { it.login > 0 }?.let { "mt5:${it.login}@${it.server}" }
    /**
     * Latest price per symbol. Each symbol is its own state, so a tick
     * redraws only what shows that symbol: one map for all of them redrew
     * every card and chart on every bitcoin tick.
     */
    val quotes: Map<String, CoreTick> get() = _quotes
    private val _quotes = mutableStateMapOf<String, CoreTick>()
    var connected by mutableStateOf(false); private set
    var lastError by mutableStateOf<String?>(null); private set
    /** Incremented whenever partial points are saved or removed anywhere in the app so the chart reloads immediately. */
    var partialsVersion by mutableStateOf(0); private set
    fun notifyPartialsChanged() { partialsVersion++ }
    /** Why the broker link last went down, as the engine said it; null while it is up. */
    var brokerMessage by mutableStateOf<String?>(null); private set
    /** The engine answers and its broker link is logged in: it can fetch history it does not hold. */
    val brokerReady: Boolean get() = connected && state?.engine?.transportUp == true

    private val _bars = MutableSharedFlow<Triple<String, String, CoreBar>>(extraBufferCapacity = 256)
    /** (symbol, timeframe, bar) for every live bar update. */
    val bars: SharedFlow<Triple<String, String, CoreBar>> = _bars
    private val _markupInvalidated = MutableSharedFlow<Pair<String, String>>(extraBufferCapacity = 64)
    val markupInvalidated: SharedFlow<Pair<String, String>> = _markupInvalidated
    private val _signals = MutableSharedFlow<CoreEvent>(extraBufferCapacity = 32)
    /** signal_queued / signal_placed / signal_managed, for the notifier. */
    val signals: SharedFlow<CoreEvent> = _signals

    private var job: Job? = null
    private var heal: Job? = null

    fun start() {
        if (job?.isActive == true) return
        // The stream is the fast path; this read is the backstop, so a
        // missed or late update is never on screen for more than a few seconds.
        heal = scope.launch {
            while (isActive) {
                // Off screen nobody sees a late update: no backstop reads until the app is back.
                com.golddesk.mobile.engine.visibleDelay(5_000)
                if (connected) refresh()
            }
        }
        job = scope.launch {
            var backoff = 1000L
            while (isActive) {
                runCatching {
                    state = client.state()
                    brokerMessage = if (state?.engine?.transportUp == true) null else state?.engine?.brokerError ?: brokerMessage
                    newest(state?.quotes?.values.orEmpty())
                    client.events().collect { ev -> handle(ev); connected = true; lastError = null; backoff = 1000L }
                }.onFailure { t ->
                    // Keep showing the last account while reconnecting: a
                    // dropped stream blanked the screen and closed any trade
                    // panel open on it. Writes wait on `connected`.
                    connected = false
                    lastError = t.message ?: t::class.simpleName
                }
                delay(backoff)
                backoff = (backoff * 2).coerceAtMost(15_000)
            }
        }
    }

    private val stopLog = com.golddesk.mobile.engine.StopMilestones.Log()

    fun stop() { job?.cancel(); job = null; heal?.cancel(); heal = null; connected = false }

    suspend fun refresh() {
        runCatching { client.state() }.onSuccess { fresh ->
            // A read sent before a change can come back after the stream has
            // delivered it (seen 30 Sep: the new stop, then the old one 6 ms
            // later). Only the read is checked; the stream arrives in order.
            val held = state
            val older = held != null && held.login == fresh.login && held.server == fresh.server &&
                fresh.timestampMs in 1 until held.timestampMs
            state = if (older) held?.copy(engine = fresh.engine) else fresh
            brokerMessage = if (fresh.engine.transportUp) null else fresh.engine.brokerError ?: brokerMessage
            newest(fresh.quotes.values)
        }
    }

    /** A snapshot's quotes can be older than ticks already shown; the newest wins. */
    private fun newest(incoming: Collection<CoreTick>) {
        for (q in incoming) if ((_quotes[q.symbol]?.timeMs ?: Long.MIN_VALUE) <= q.timeMs) _quotes[q.symbol] = q
    }

    private fun handle(ev: CoreEvent) {
        val j = client.json
        when (ev.type) {
            "snapshot" -> {
                val s = j.decodeFromJsonElement(CoreState.serializer(), ev.data)
                client.verifyAccount(s)
                state = withHeld(s, state)
                newest(s.quotes.values)
            }
            "tick" -> {
                val t = j.decodeFromJsonElement(CoreTick.serializer(), ev.data)
                newest(listOf(t))
            }
            "bar" -> {
                val symbol = ev.data["symbol"]?.jsonPrimitive?.content ?: return
                val tf = ev.data["tf"]?.jsonPrimitive?.content ?: return
                val bar = ev.data["bar"]?.let { j.decodeFromJsonElement(CoreBar.serializer(), it) } ?: return
                _bars.tryEmit(Triple(symbol, tf, bar))
            }
            "markup" -> {
                val symbol = ev.data["symbol"]?.jsonPrimitive?.content ?: return
                val tf = ev.data["tf"]?.jsonPrimitive?.content ?: return
                _markupInvalidated.tryEmit(symbol to tf)
            }
            "mutation" -> {
                val auto = ev.data["auto"]?.jsonPrimitive?.content == "true"
                val result = ev.data["result"]?.let { j.decodeFromJsonElement(BrokerResult.serializer(), it) }
                val cmd = ev.data["command"]?.let { it as? kotlinx.serialization.json.JsonObject }
                val type = cmd?.get("type")?.jsonPrimitive?.content ?: "mutation"
                // Auto stop moves: only the first to break-even and the first into profit are told.
                if (auto && com.golddesk.mobile.engine.StopMilestones.isAutoStopChange(ev.data)) {
                    com.golddesk.mobile.engine.StopMilestones.decide(ev.data, stopLog) { t -> state?.positions?.firstOrNull { it.ticket == t } }
                        ?.let { (title, body) -> notify("$title: $body") }
                } else if (auto && !com.golddesk.mobile.engine.TradeWords.isQuietAutoRefusal(ev.data)) com.golddesk.mobile.engine.TradeWords.autoMutation(ev.data).let { (title, body) -> notify("$title: $body") }
                // The engine re-reads the account after the result, so the
                // first read can predate the change; the second carries it.
                scope.launch { refresh(); delay(1_000); refresh() }
            }
            "lease" -> {
                val armed = ev.data["armed"]?.jsonPrimitive?.content == "true"
                val reason = ev.data["reason"]?.jsonPrimitive?.content.orEmpty()
                if (!armed && reason != "user" && reason != "handoff") notify("Disarmed (${reason.replace('_', ' ')}): nothing trades on its own. Stops at the broker still hold.")
                scope.launch { refresh() }
            }
            // A waiting signal reaches the phone even when the app is the thing
            // watching, not just the background service: the app is often open,
            // and a signal you cannot see is a signal you miss. The notifier
            // (DeskApp) turns this into the real notification with its buttons.
            // Presentation (a popup, a discreet banner, or the phone
            // notification when the app is not open) is DeskApp's call, so this
            // only forwards the event.
            "signal_queued" -> _signals.tryEmit(ev)
            "signal_placed" -> {
                val (title, body) = com.golddesk.mobile.engine.TradeWords.placed(ev.data)
                notify("$title: $body")
                _signals.tryEmit(ev)
            }
            "signal_sent" -> {
                val (title, body) = com.golddesk.mobile.engine.TradeWords.sent(ev.data)
                notify("$title: $body")
                _signals.tryEmit(ev)
            }
            "signal_managed" -> {
                val (title, body) = com.golddesk.mobile.engine.TradeWords.managed(ev.data)
                notify("$title: $body")
                _signals.tryEmit(ev)
            }
            // The offer expired (its trade hit a target or the stop). No alert:
            // it just quietly disappears, notification and all.
            "signal_withdrawn" -> _signals.tryEmit(ev)
            "warning" -> notify(ev.data["message"]?.jsonPrimitive?.content ?: "warning")
            "transport" -> {
                val up = ev.data["up"]?.jsonPrimitive?.content == "true"
                brokerMessage = if (up) null else ev.data["message"]?.jsonPrimitive?.content
                if (!up) notify("Broker link down: ${ev.data["message"]?.jsonPrimitive?.content}. Orders cannot reach MT5 until it is back.")
                scope.launch { refresh() }
            }
        }
    }
}

/**
 * A `snapshot` event carries the account alone. The engine block, the daily
 * target and the day so far come only with `/state`, so they are kept from the
 * last read: replacing them with nothing made Home's equity line and Risk guard
 * card flicker in and out with every stream update (16 Nov). The day's line
 * ends with equity now, so its last point follows the snapshot.
 */
internal fun withHeld(fresh: CoreState, held: CoreState?): CoreState {
    if (held == null) return fresh
    // Another account's day is not this one's.
    if (held.login != fresh.login || held.server != fresh.server) return fresh.copy(engine = held.engine)
    val today = (fresh.today ?: held.today)?.let { t ->
        if (fresh.equity > 0 && t.equity.isNotEmpty()) t.copy(equity = t.equity.dropLast(1) + fresh.equity) else t
    }
    return fresh.copy(engine = held.engine, dailyTarget = fresh.dailyTarget ?: held.dailyTarget,
        today = today, tradeGroups = held.tradeGroups)
}
