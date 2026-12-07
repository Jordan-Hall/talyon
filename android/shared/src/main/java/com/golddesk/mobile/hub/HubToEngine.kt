package com.golddesk.mobile.hub

import android.content.Context
import android.os.PowerManager
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.engine.EngineService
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
        if (s.atMs > 0 && now - s.atMs > FRESH_MS) return false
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
        }
        // Armed accounts that are not on screen follow their channels too, entries and management.
        EngineService.toBackgroundEngines(if (engine.running) engine.key else "", message)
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
                client.inbound(message)
            }.isSuccess
        } finally {
            runCatching { if (wakeLock?.isHeld == true) wakeLock.release() }
        }
    }
}
