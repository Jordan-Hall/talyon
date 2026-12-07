package com.golddesk.mobile.data

import com.golddesk.mobile.hub.HubClient
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

/**
 * Live exchange order flow for this phone's strategies with an order-flow
 * check. The engine says which markets it wants (`GET /orderflow/live`); the
 * hub has the live Bitcoin feed (`GET /v1/orderflow/live`); each answer goes
 * back to the engine (`POST /orderflow/live`). Run every [EVERY_MS]: the
 * engine treats a report older than a minute as a stopped feed and switches
 * those strategies off with a notice, so a missed poll or two is fine and an
 * offline phone is safe.
 */
class LiveFlowFeed {
    /** Per market, the newest minute already sent, so each poll sends only what is new. */
    private val sent = HashMap<String, Long>()

    suspend fun tick(hub: HubClient?, core: CoreClient, nowMs: Long = System.currentTimeMillis()) {
        val want = try { decodeWanted(core.liveFlowWanted()) } catch (c: CancellationException) { throw c } catch (_: Throwable) { return }
        if (want.wanted.isEmpty()) { sent.clear(); return }
        // Not signed in: no hub, no feed. The engine says so after its start-up grace.
        hub ?: return
        for (symbol in want.wanted) {
            val since = if (symbol in want.available) sent[symbol] ?: (nowMs - DAY_MS) else nowMs - DAY_MS
            val answer = try { decodeHub(hub.liveOrderFlow(HUB_SYMBOL, since)) } catch (c: CancellationException) { throw c } catch (_: Throwable) { continue }
            val report = report(symbol, answer)
            try { core.liveFlowReport(json.encodeToString(Report.serializer(), report)) } catch (c: CancellationException) { throw c } catch (_: Throwable) { continue }
            if (report.live) report.minutes.lastOrNull()?.let { sent[symbol] = it[0].jsonPrimitive.longOrNull ?: return@let } else sent.remove(symbol)
        }
    }

    @Serializable
    data class Wanted(val wanted: List<String> = emptyList(), val available: List<String> = emptyList())

    /** The hub's answer: `minutes` are `[start ms, bought, sold]`. */
    @Serializable
    data class HubAnswer(
        val sym: String = "",
        val live: Boolean = false,
        val reason: String = "",
        @SerialName("last_ms") val lastMs: Long = 0,
        val minutes: List<JsonArray> = emptyList(),
    )

    /** What the engine takes (rules::live_flow::Report). */
    @Serializable
    data class Report(val symbol: String, val live: Boolean, val reason: String = "", val minutes: List<JsonArray> = emptyList())

    companion object {
        const val EVERY_MS = 20_000L
        private const val DAY_MS = 86_400_000L
        /** The hub's name for the one market with live exchange order flow. */
        const val HUB_SYMBOL = "BTCUSD"
        private val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true }

        fun decodeWanted(text: String): Wanted = json.decodeFromString(Wanted.serializer(), text)
        fun decodeHub(text: String): HubAnswer = json.decodeFromString(HubAnswer.serializer(), text)

        /** The hub's answer for the engine's own name of the market; only well-formed minutes. */
        fun report(symbol: String, a: HubAnswer): Report = Report(
            symbol = symbol,
            live = a.live,
            reason = if (a.live) "" else a.reason.ifBlank { "stale" },
            minutes = if (a.live) a.minutes.mapNotNull(::minute) else emptyList(),
        )

        /** `[start ms, bought, sold]` with the start a whole number, as the engine reads it. */
        private fun minute(m: JsonArray): JsonArray? = runCatching {
            if (m.size < 3) return null
            val t = m[0].jsonPrimitive.let { it.longOrNull ?: it.doubleOrNull?.toLong() } ?: return null
            val b = m[1].jsonPrimitive.doubleOrNull?.takeIf { it.isFinite() } ?: return null
            val s = m[2].jsonPrimitive.doubleOrNull?.takeIf { it.isFinite() } ?: return null
            JsonArray(listOf(JsonPrimitive(t), JsonPrimitive(b), JsonPrimitive(s)))
        }.getOrNull()
    }
}
