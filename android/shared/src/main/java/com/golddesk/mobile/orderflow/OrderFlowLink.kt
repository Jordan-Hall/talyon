package com.golddesk.mobile.orderflow

import com.golddesk.mobile.hub.HubJson
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * Frames held for the chart, wherever they come from: the hub's stream
 * ([OrderFlowLink]) or an engine on this phone (the gold runner). [align]
 * lines its prices up with the chart's.
 */
interface OrderFlowFeed {
    val store: OrderFlowStore
    val align: OffsetAverager
}

/** What the chart wants from the hub now. */
data class OrderFlowWant(
    val sym: String,
    val venues: List<Int>,
    val kinds: List<String> = OrderFlowFrames.CHART_KINDS,
    val backS: Int = 900,
    /** A subscribe frame built elsewhere (the React Native app's), sent as it is. */
    val raw: String? = null,
) {
    fun message(): String = raw ?: OrderFlowMessages.subscribe(sym, venues, kinds, backS)

    companion object {
        /**
         * A subscribe frame from the React Native app. Only an
         * `orderflow_subscribe` naming a symbol is sent on; anything else is refused here.
         */
        fun fromRequest(request: String): OrderFlowWant {
            val o = runCatching { HubJson.parseToJsonElement(request) }.getOrNull() as? JsonObject
                ?: throw IllegalArgumentException("The order flow request is not JSON")
            val type = (o["type"] as? JsonPrimitive)?.takeIf { it.isString }?.content
            require(type == "orderflow_subscribe") { "Only an order flow subscription can be sent" }
            val sym = (o["sym"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotBlank() }
                ?: throw IllegalArgumentException("The order flow request names no market")
            return OrderFlowWant(sym = sym, venues = emptyList(), kinds = emptyList(), backS = 0, raw = o.toString())
        }
    }
}

/**
 * Order flow riding on the hub's `/v1/stream` socket, for one signed-in
 * session. The screen says what it wants ([want]); the stream says when a
 * socket is ready ([attach]) and gone ([detach]). A subscribe goes out only
 * while both hold, and again after every greeting, since the hub keeps no
 * subscription across sockets. Order-flow frames never touch the signal
 * resume point: they carry no id and are lossy by design.
 */
class OrderFlowLink : OrderFlowFeed {
    override val store = OrderFlowStore()
    override val align = OffsetAverager()

    /** Every order-flow frame's text while something is wanted, for the React Native app. Must not block. */
    @Volatile var onRawFrame: ((String) -> Unit)? = null

    private val lock = Any()
    private var wanted: OrderFlowWant? = null
    private var sender: ((String) -> Boolean)? = null
    /** What the current socket has been asked for. */
    private var sent: OrderFlowWant? = null

    /** The screen's wish; null when it no longer shows order flow (another market, switched off, in the background). */
    fun want(w: OrderFlowWant?) {
        synchronized(lock) {
            if (w == wanted) return
            val old = wanted
            wanted = w
            if (old?.sym != w?.sym || old?.venues != w?.venues || old?.raw != w?.raw) {
                store.clear()
                align.clear()
            }
            sync()
        }
    }

    /** A socket is greeted and can carry [send]. */
    fun attach(send: (String) -> Boolean) {
        synchronized(lock) {
            sender = send
            sent = null
            sync()
        }
    }

    /** The socket is gone; the next one subscribes again. */
    fun detach() {
        synchronized(lock) {
            val had = sent != null
            sender = null
            sent = null
            if (had) store.disconnected()
        }
    }

    /** One frame from the stream, as text and as read ([f] null for a kind this app does not know). Must not block. */
    fun onFrame(text: String, f: OfFrame?) {
        val w = synchronized(lock) { wanted } ?: return
        onRawFrame?.let { runCatching { it(text) } }
        if (f == null) return
        // A frame for something no longer wanted (in flight across an unsubscribe) is dropped.
        if (f !is OfRefused && f.sym != w.sym) return
        store.accept(f)
    }

    /**
     * Past frames for [fromMs]..[toMs] from `GET /v1/orderflow/history`, over
     * the same signed-in client as everything else the hub is asked. [res] is
     * 1000, 5000 or 15000. Nothing here touches [store].
     */
    suspend fun history(client: com.golddesk.mobile.hub.HubClient, sym: String, venues: List<Int>, fromMs: Long, toMs: Long, res: Int): OrderFlowHistory =
        OrderFlowHistory.parse(client.orderflowHistory(sym, fromMs, toMs, venues.joinToString(","), OrderFlowHistory.KINDS, res))

    /** Signed out: forget everything and stop. */
    fun clear() {
        synchronized(lock) {
            wanted = null
            sync()
            store.clear()
            align.clear()
        }
    }

    private fun sync() {
        val send = sender ?: return
        val w = wanted
        if (w == sent) return
        if (sent != null) send(OrderFlowMessages.unsubscribe())
        sent = null
        if (w != null && send(w.message())) sent = w
    }
}
