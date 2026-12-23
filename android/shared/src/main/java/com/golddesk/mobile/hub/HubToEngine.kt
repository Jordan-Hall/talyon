package com.golddesk.mobile.hub

import android.content.Context
import android.os.PowerManager
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.engine.EngineService
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.util.concurrent.ConcurrentHashMap

/**
 * Ultra-low-latency handoff from a live Hub signal to the local engine on this phone.
 *
 * Known channels bypass `setup()` and `GET /settings` (`ensureChannel`) completely and
 * fire `POST /signals/inbound` over a reused loopback `CoreClient` in < 2 ms, while
 * holding a brief CPU WakeLock so Android Doze/screen-off throttling never delays order send.
 */
object HubToEngine {
    private const val FRESH_MS = 10 * 60_000L
    /** How long after it was posted a message about a trade already on still counts. */
    private const val LATE_MS = 24 * 60 * 60_000L
    private const val SETUP_WAIT_MS = 3_000L

    private val knownChannels = ConcurrentHashMap.newKeySet<Long>()
    @Volatile private var cachedClientKey: String = ""
    @Volatile private var cachedClient: CoreClient? = null

    /** Mark channels already registered on the local engine so live signals take the zero-overhead fast path. */
    fun markKnown(channelIds: Iterable<Long>) {
        for (id in channelIds) knownChannels.add(id)
    }

    /** Clear cached channel registrations when signing out or switching engine ports. */
    fun resetCache() {
        knownChannels.clear()
        cachedClientKey = ""
        cachedClient = null
    }

    private fun fastClient(port: Int, token: String): CoreClient {
        val key = "$port:$token"
        cachedClient?.takeIf { cachedClientKey == key }?.let { return it }
        return synchronized(this) {
            cachedClient?.takeIf { cachedClientKey == key } ?: CoreClient("http://127.0.0.1:$port", token).also {
                // Engine restarted on a new port/token (or switched accounts): drop stale channel cache.
                knownChannels.clear()
                cachedClientKey = key
                cachedClient = it
            }
        }
    }

    /**
     * The channel's reader on this engine before its first message is read
     * there: without it a followed trader's calls carry no tag and are all
     * refused. Once per channel and engine; a failure never holds a signal up
     * and is tried again with the next one.
     */
    internal suspend fun ensureReader(client: CoreClient, channelId: Long, setup: suspend () -> JsonObject?) {
        if (channelId in client.readersDone) return
        runCatching {
            // A slow hub must not hold a signal up: the next message tries again.
            val rec = withTimeoutOrNull(SETUP_WAIT_MS) { setup() } ?: return
            if ((rec["dialect"] as? JsonObject)?.get("reader") != null) client.putReading(mapOf(channelId to rec))
            client.readersDone.add(channelId)
        }
    }

    /**
     * True when the engine took the message, so its own alert replaces the
     * hub's. [onAdded] hears of a channel this put on the engine, so it can
     * be taken off again when the user loses it or signs out.
     */
    suspend fun deliver(
        s: HubSignal,
        now: Long = System.currentTimeMillis(),
        setup: suspend () -> JsonObject? = { null },
        onAdded: (Long) -> Unit = {},
        source: com.golddesk.mobile.data.SignalSource? = null,
        context: Context? = null,
    ): Boolean {
        val engine = EngineService.state.value
        val age = if (s.atMs > 0) now - s.atMs else 0L
        // The phone was off when it was posted. A call is history, but "Close trade" is not while
        // that trade is still on: the engine takes it as late, for trades opened before it only.
        val late = age > FRESH_MS
        if (late && (age > LATE_MS || s.edited || s.kind !in setOf("management", "cancel"))) return false
        val message = buildJsonObject {
            source?.let { attribution ->
                put("source", buildJsonObject {
                    put("kind", "hub")
                    put("hub_id", attribution.hubId)
                    put("tenant_id", attribution.tenantId)
                    put("member_id", attribution.memberId)
                })
            }
            put("channel_id", s.parentChannelId ?: s.channelId)
            put("channel", s.channel)
            put("message_id", s.messageId)
            s.replyTo?.let { put("reply_to", it) }
            s.topicId?.let { put("topic_id", it) }
            s.topic?.let { put("topic", it) }
            put("edited", s.edited)
            put("at_ms", s.atMs)
            put("text", s.text)
            put("voice", s.voice)
            if (late) put("late", true)
        }
        // Armed accounts that are not on screen follow their channels too, entries and management.
        EngineService.toBackgroundEngines(if (engine.running) engine.key else "", message) { ensureReader(it, s.channelId, setup) }
        if (!engine.running || engine.port == 0) return false
        val wakeLock = runCatching {
            val pm = context?.applicationContext?.getSystemService(Context.POWER_SERVICE) as? PowerManager
            pm?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "golddesk:signal-fastpath")?.apply {
                setReferenceCounted(false)
                acquire(10_000L)
            }
        }.getOrNull()
        val client = fastClient(engine.port, engine.token)
        return try {
            runCatching {
                // Fast path: skip remote setup() + GET /settings round-trip for known channels.
                if (s.channelId !in knownChannels) {
                    if (client.ensureChannel(s.channelId, s.channel, mode = "notify", setup = setup())) onAdded(s.channelId)
                    knownChannels.add(s.channelId)
                }
                ensureReader(client, s.channelId, setup)
                client.inbound(message)
            }.isSuccess
        } finally {
            runCatching { if (wakeLock?.isHeld == true) wakeLock.release() }
        }
    }
}
