package com.golddesk.mobile.orderflow.sources

import com.golddesk.mobile.hub.HubJson
import com.golddesk.mobile.orderflow.OfBacklogEnd
import com.golddesk.mobile.orderflow.OffsetAverager
import com.golddesk.mobile.orderflow.OrderFlowEngine
import com.golddesk.mobile.orderflow.OrderFlowFeed
import com.golddesk.mobile.orderflow.OrderFlowFrames
import com.golddesk.mobile.orderflow.OrderFlowSessionPort
import com.golddesk.mobile.orderflow.OrderFlowStore
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Gold order flow from the member's own provider, worked out on this phone.
 *
 * Owns one engine session with the `comex_gold` preset. Messages from the
 * source go straight in; [tickMs] (250 ms) the engine closes whatever is due.
 * Frames go into [store], the same store and drawing the hub's order flow
 * uses. When the connection drops the engine is told (`reset`: the book is
 * stale), the chart says so, and the runner connects again after a pause;
 * the new connection's snapshot brings the book back. When the engine asks
 * for a snapshot (it lost track of the book), the source is asked for one.
 *
 * Runs off the main thread on [scope]. Nothing leaves this phone.
 */
class GoldOrderFlowRunner(
    val source: GoldSource,
    val credentials: GoldCredentials,
    val contract: GoldContract,
    private val scope: CoroutineScope,
    private val openSession: suspend (String) -> OrderFlowSessionPort = { OrderFlowEngine.open(it) },
    private val clock: () -> Long = System::currentTimeMillis,
    private val tickMs: Long = 250,
    private val backoffMs: List<Long> = listOf(1_000, 2_000, 5_000, 10_000, 30_000),
    /** Detector thresholds as a percent of the engine's defaults (25-400), from the Quiet/Normal/Busy setting; null leaves them. */
    val sensitivityPct: Int? = null,
) : OrderFlowFeed {
    override val store = OrderFlowStore()
    override val align = OffsetAverager()

    val status: StateFlow<GoldStatus> get() = source.status

    private val _quote = MutableStateFlow<GoldMsg.Quote?>(null)
    /** The futures' best bid and ask, while connected. */
    val quote: StateFlow<GoldMsg.Quote?> = _quote

    private val _stopped = MutableStateFlow<String?>(null)
    /** Why the runner gave up (a refused key, an unsupported provider), or null while it keeps trying. */
    val stopped: StateFlow<String?> = _stopped

    @Volatile var reconnects: Int = 0; private set
    @Volatile var engineErrors: Int = 0; private set

    val configJson: String = buildJsonObject { put("preset", if (contract.market.gold) "comex_gold" else "cme"); put("symbol", contract.engineSymbol)
        sensitivityPct?.takeIf { it in 25..400 }?.let { put("sensitivity_pct", it) }
    }.toString()

    private var job: Job? = null

    fun start() {
        synchronized(this) {
            if (job?.isActive == true) return
            _stopped.value = null
            job = scope.launch { runLoop() }
        }
    }

    suspend fun stop() {
        val j = synchronized(this) { job.also { job = null } }
        j?.cancelAndJoin()
    }

    /**
     * Stop without waiting, for the UI thread. Each run closes its own
     * connection and engine session as it ends, so a [start] straight after
     * is safe.
     */
    fun halt() {
        synchronized(this) { job?.cancel(); job = null }
    }

    private suspend fun runLoop() = coroutineScope {
        val session = try {
            openSession(configJson)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            _stopped.value = "${contract.market.title} order flow needs this app's order-flow engine, which this build does not have."
            return@coroutineScope
        }
        try {
            OrderFlowFrames.parse(session.meta())?.let(store::accept)
            val ticker = launch {
                while (isActive) {
                    delay(tickMs)
                    handle(session.advance(clock()))
                }
            }
            var attempt = 0
            while (isActive) {
                var fatal: String? = null
                var live = false
                try {
                    source.connect(credentials, contract).collect { m ->
                        if (m is GoldMsg.Quote) {
                            _quote.value = m
                            return@collect
                        }
                        val json = GoldMsg.engineJson(m) ?: return@collect
                        handle(session.push(json))
                        if (m is GoldMsg.Snapshot && !live) {
                            // The book is whole again: the chart may say "live".
                            live = true
                            attempt = 0
                            store.accept(OfBacklogEnd(contract.engineSymbol))
                        }
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: GoldSourceException) {
                    if (e.fatal) fatal = e.message ?: "Your provider refused the connection."
                } catch (e: Exception) {
                    // Lost: handled below like any other drop.
                }
                // The connection is gone: the book the engine holds is stale
                // until the next snapshot.
                handle(session.push(GoldMsg.engineJson(GoldMsg.Reset(clock()))!!))
                store.disconnected()
                _quote.value = null
                if (fatal != null) {
                    _stopped.value = fatal
                    break
                }
                reconnects++
                delay(backoffMs[attempt.coerceAtMost(backoffMs.size - 1)])
                attempt++
            }
            ticker.cancel()
        } finally {
            withContext(NonCancellable) { session.close() }
        }
    }

    /** One engine answer: frames into the store; a resync request to the source. */
    internal fun handle(result: String) {
        val o = runCatching { HubJson.parseToJsonElement(result) }.getOrNull() as? JsonObject ?: run { engineErrors++; return }
        val frames = o["frames"] as? JsonArray
        if (frames == null) {
            engineErrors++
            return
        }
        for (f in frames) {
            val fo = f as? JsonObject ?: continue
            OrderFlowFrames.parse(fo)?.let(store::accept)
        }
        val resync = o["resync"] as? JsonArray
        if (resync != null && resync.isNotEmpty()) source.resnapshot()
    }
}
