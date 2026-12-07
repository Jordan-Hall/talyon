package com.golddesk.mobile.hub

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import java.util.concurrent.TimeUnit
import kotlin.coroutines.coroutineContext

/** One text frame from `/v1/stream` (docs/HUB.md, How a phone connects). */
sealed interface HubFrame {
    data class Hello(val latestId: Long, val heartbeatSecs: Long) : HubFrame
    data class Signal(val event: HubSignal) : HubFrame
    /** The server's heartbeat. Its `last_id` is 0 on a socket that has sent nothing yet. */
    data class Ping(val lastId: Long) : HubFrame
    /** The access token expired: the socket closes; refresh and reconnect. */
    data object Reauth : HubFrame
    /** A chart markup frame: live only, it never moves the resume point. */
    data class Markup(val frame: MarkupFrame) : HubFrame
    /** A live-call reminder: live only, never a resume point (docs/HUB.md, Live calls). */
    data class LiveCall(val sessionId: Long, val title: String, val startsMs: Long, val leadMin: Int) : HubFrame
    /**
     * About an event I booked or wait for: [kind] is event_booking (a place
     * opened up and is mine), event_reminder, event_message or event_cancelled.
     * Live only, never a resume point.
     */
    data class EventNotice(val kind: String, val eventId: Long, val title: String, val text: String, val startsMs: Long, val leadMin: Int?) : HubFrame
    /** An order-flow frame or refusal: live only, lossy, never a resume point (docs/ORDERFLOW.md). */
    data class OrderFlow(val text: String, val frame: com.golddesk.mobile.orderflow.OfFrame?) : HubFrame
    /** Per-account 2-way config sync push: another device or targeted cloud setup bumped [version]. */
    data class AccountConfig(
        val accountId: Long,
        val login: Long,
        val server: String,
        val version: Long,
        val updatedBy: String,
        val note: String,
    ) : HubFrame
    /** Another of my apps saved the chart (settings or drawings). */
    data class ChartWorkspace(val version: Long) : HubFrame
    /** Another of my apps asked that the device trading an account disarm it. */
    data object AccountDisarm : HubFrame
    data class Other(val type: String) : HubFrame

    companion object {
        fun parse(text: String): HubFrame? {
            val obj = runCatching { HubJson.parseToJsonElement(text).jsonObject }.getOrNull() ?: return null
            fun long(k: String) = obj[k]?.jsonPrimitive?.longOrNull
            return when (val type = obj["type"]?.jsonPrimitive?.content.orEmpty()) {
                "hello" -> Hello(long("latest_id") ?: 0, long("heartbeat_secs") ?: 25)
                "signal" -> runCatching { Signal(HubJson.decodeFromJsonElement(HubSignal.serializer(), obj)) }.getOrNull()
                "ping" -> Ping(long("last_id") ?: 0)
                "reauth" -> Reauth
                "live_call" -> long("session_id")?.let { id ->
                    LiveCall(id, obj["title"]?.jsonPrimitive?.content.orEmpty(), long("starts_ms") ?: 0, (long("lead_min") ?: 0).toInt())
                } ?: Other(type)
                "event_booking", "event_reminder", "event_message", "event_cancelled" -> long("event_id")?.let { id ->
                    EventNotice(type, id, obj["title"]?.jsonPrimitive?.content.orEmpty(), obj["text"]?.jsonPrimitive?.content.orEmpty(),
                        long("starts_ms") ?: 0, long("lead_min")?.toInt())
                } ?: Other(type)
                in MarkupFrame.TYPES -> MarkupFrame.parse(type, obj)?.let(::Markup) ?: Other(type)
                // Kept as text too: the React Native app reads the frames itself. [frame] is null for a kind this app does not know.
                "orderflow", "orderflow_refused" -> OrderFlow(text, com.golddesk.mobile.orderflow.OrderFlowFrames.parse(obj))
                "account_config" -> long("account_id")?.let { id ->
                    AccountConfig(
                        accountId = id,
                        login = long("login") ?: 0L,
                        server = obj["server"]?.jsonPrimitive?.content.orEmpty(),
                        version = long("version") ?: 0L,
                        updatedBy = obj["updated_by"]?.jsonPrimitive?.content.orEmpty(),
                        note = obj["note"]?.jsonPrimitive?.content.orEmpty(),
                    )
                } ?: Other(type)
                "account_disarm" -> AccountDisarm
                "chart_workspace" -> ChartWorkspace(long("version") ?: 0L)
                else -> Other(type)
            }
        }
    }
}

/**
 * Where to resume from: the highest event id this phone has handled.
 *
 * A fresh install has none. It connects without `since` (a `since=0` would
 * replay the last 500 signals as 500 notifications) and starts from the
 * hello's `latest_id`. After that the id only ever moves forward: a ping's
 * `last_id` is the socket's own count and starts at 0, so it is never used to
 * lower it, and an event at or below it is a duplicate and dropped.
 */
class ResumePoint(initial: Long?) {
    @Volatile var lastId: Long? = initial
        private set

    /** The query for the next connect: `?since=N`, or nothing on a first connect. */
    fun query(): String = lastId?.let { "?since=$it" } ?: ""

    @Synchronized
    fun onHello(latestId: Long) {
        if (lastId == null) lastId = latestId
    }

    /** True when [id] is new; it becomes the resume point. */
    @Synchronized
    fun accept(id: Long): Boolean {
        val last = lastId
        if (last != null && id <= last) return false
        lastId = id
        return true
    }
}

object Backoff {
    /** 1 s, 2 s, 4 s … capped at a minute. */
    fun delayMs(attempt: Int): Long = (1_000L shl attempt.coerceIn(0, 6)).coerceAtMost(15_000L)
}

enum class StreamStatus { Stopped, Connecting, Live, Waiting }

/**
 * Keeps `/v1/stream` open: authenticates with the current access token,
 * resumes from [resume], hands each new signal to [onSignal], and reconnects
 * with backoff. On `reauth` or a 401 at the upgrade it refreshes and
 * reconnects at once. It stops when the session ends.
 */
class HubStream(
    private val client: HubClient,
    private val auth: HubAuth,
    private val resume: ResumePoint,
    private val onSignal: suspend (HubSignal) -> Unit,
    private val onStatus: (StreamStatus) -> Unit = {},
    private val onResume: (Long) -> Unit = {},
    /** Every greeting, first connect or reconnect: shared charts are read again, since frames missed while away are not replayed. */
    private val onHello: () -> Unit = {},
    /** A chart markup frame. Must not block: the socket's frames wait behind it. */
    private val onMarkup: (MarkupFrame) -> Unit = {},
    /** A live-call reminder. Must not block, like [onMarkup]. */
    private val onLiveCall: (HubFrame.LiveCall) -> Unit = {},
    /** An event notice. Must not block, like [onMarkup]. */
    private val onEvent: (HubFrame.EventNotice) -> Unit = {},
    /** A per-account cloud config update for this user. Must not block. */
    private val onAccountConfig: (HubFrame.AccountConfig) -> Unit = {},
    private val onChartWorkspace: () -> Unit = {},
    /** Order flow on this socket: subscribed after each greeting, its frames handed over, told when the socket goes. */
    private val orderFlow: com.golddesk.mobile.orderflow.OrderFlowLink? = null,
    private val http: OkHttpClient = socketClient,
    private val sleep: suspend (Long) -> Unit = { delay(it) },
) {
    private sealed interface Event {
        data class Text(val text: String) : Event
        data class Closed(val code: Int) : Event
        data class Failed(val httpCode: Int?) : Event
    }

    private enum class Outcome { Reauth, Retry }

    /** True: the network changed, so the open socket is dead too. */
    private val wakes = Channel<Boolean>(Channel.CONFLATED)
    @Volatile private var events: Channel<Event>? = null

    /**
     * Reconnect now instead of waiting out the backoff: the phone got a
     * network back or woke up. [networkChanged] also drops the open socket,
     * which is dead on the old network even if TCP has not noticed.
     */
    fun wake(networkChanged: Boolean) {
        if (networkChanged) events?.trySend(Event.Closed(0))
        wakes.trySend(networkChanged)
    }

    /** Waits [ms] or until [wake]; true when woken, so the backoff starts again. */
    private suspend fun pause(ms: Long): Boolean {
        if (wakes.tryReceive().isSuccess) return true
        var woken = false
        kotlinx.coroutines.coroutineScope {
            val nap = launch { sleep(ms) }
            val woke = launch { wakes.receive(); woken = true; nap.cancel() }
            nap.join(); woke.cancel()
        }
        return woken
    }

    /** Runs until cancelled or the session ends. */
    suspend fun run() {
        var attempt = 0
        while (coroutineContext.isActive) {
            val token = try {
                auth.accessToken()
            } catch (e: HubError) {
                if (e.unauthorized) break
                onStatus(StreamStatus.Waiting); if (pause(Backoff.delayMs(attempt++))) attempt = 0; continue
            }
            onStatus(StreamStatus.Connecting)
            val (outcome, greeted) = session(token)
            if (greeted) attempt = 0
            when (outcome) {
                Outcome.Reauth -> try {
                    auth.forceRefresh(token)
                } catch (e: HubError) {
                    if (e.unauthorized) break
                    onStatus(StreamStatus.Waiting); if (pause(Backoff.delayMs(attempt++))) attempt = 0
                }
                Outcome.Retry -> { onStatus(StreamStatus.Waiting); if (pause(Backoff.delayMs(attempt++))) attempt = 0 }
            }
        }
        onStatus(StreamStatus.Stopped)
    }

    private suspend fun session(token: String): Pair<Outcome, Boolean> {
        val events = Channel<Event>(Channel.UNLIMITED).also { this.events = it }
        // A wake from before this socket opened is used up by this connect.
        wakes.tryReceive()
        val url = client.base.replaceFirst(Regex("^http"), "ws") + "/v1/stream" + resume.query()
        val socket = http.newWebSocket(
            Request.Builder().url(url).header("Authorization", "Bearer $token").build(),
            object : WebSocketListener() {
                override fun onMessage(webSocket: WebSocket, text: String) { events.trySend(Event.Text(text)) }
                override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { webSocket.close(1000, null); events.trySend(Event.Closed(code)) }
                override fun onClosed(webSocket: WebSocket, code: Int, reason: String) { events.trySend(Event.Closed(code)) }
                override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) { events.trySend(Event.Failed(response?.code)) }
            },
        )
        var greeted = false
        var heartbeatMs = 25_000L
        try {
            while (true) {
                // Two missed heartbeats and the socket is dead even if TCP has not noticed.
                val ev = withTimeoutOrNull(heartbeatMs * 2 + 5_000) { events.receive() } ?: return Outcome.Retry to greeted
                when (ev) {
                    is Event.Failed -> return (if (ev.httpCode == 401) Outcome.Reauth else Outcome.Retry) to greeted
                    is Event.Closed -> return Outcome.Retry to greeted
                    is Event.Text -> when (val frame = HubFrame.parse(ev.text)) {
                        is HubFrame.Hello -> {
                            greeted = true
                            heartbeatMs = frame.heartbeatSecs.coerceIn(5, 120) * 1000
                            resume.onHello(frame.latestId)
                            resume.lastId?.let(onResume)
                            onStatus(StreamStatus.Live)
                            onHello()
                            // The hub keeps no order-flow subscription across sockets.
                            orderFlow?.attach { socket.send(it) }
                        }
                        is HubFrame.Markup -> onMarkup(frame.frame)
                        is HubFrame.LiveCall -> onLiveCall(frame)
                        is HubFrame.EventNotice -> onEvent(frame)
                        is HubFrame.AccountConfig -> onAccountConfig(frame)
                        is HubFrame.ChartWorkspace -> onChartWorkspace()
                        HubFrame.AccountDisarm -> AccountLease.onDisarmNotice()
                        is HubFrame.OrderFlow -> orderFlow?.onFrame(frame.text, frame.frame)
                        is HubFrame.Signal -> if (resume.accept(frame.event.id)) {
                            onSignal(frame.event)
                            onResume(frame.event.id)
                        }
                        HubFrame.Reauth -> return Outcome.Reauth to greeted
                        is HubFrame.Ping, is HubFrame.Other, null -> {}
                    }
                }
            }
        } catch (e: CancellationException) {
            throw e
        } finally {
            orderFlow?.detach()
            socket.cancel()
        }
    }

    companion object {
        val socketClient: OkHttpClient by lazy {
            HubClient.shared.newBuilder()
                .readTimeout(0, TimeUnit.MILLISECONDS)
                .pingInterval(10, TimeUnit.SECONDS)
                .build()
        }
    }
}
