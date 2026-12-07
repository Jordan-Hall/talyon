package com.golddesk.mobile.orderflow.sources

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Bring-your-own gold data (docs/ORDERFLOW_GOLD.md). The member's provider
 * talks to this phone directly with the member's own key; nothing here ever
 * goes through our hub or servers.
 */

/** A price level: price in the market's own units (tenths of a dollar for gold), size in whole contracts (0 removes it). */
data class GoldLevel(val price: Long, val qty: Long)

/**
 * One normalised message, in the order-flow engine's own units for the
 * `comex_gold` preset: prices in tenths of a dollar, sizes in contracts.
 * [t] is when this phone received it (ms).
 */
sealed interface GoldMsg {
    val t: Long

    /** The whole book: every level replaces what was held. */
    data class Snapshot(override val t: Long, val bids: List<GoldLevel>, val asks: List<GoldLevel>) : GoldMsg

    /** Changed levels only; a size of 0 removes the level. */
    data class Diff(override val t: Long, val bids: List<GoldLevel>, val asks: List<GoldLevel>) : GoldMsg

    /** A trade. [buy] is the aggressor: true when a buyer took the offer. [vt] is the venue's time. */
    data class Trade(override val t: Long, val price: Long, val qty: Long, val buy: Boolean, val vt: Long) : GoldMsg

    /** The connection dropped: the book is stale until the next snapshot. */
    data class Reset(override val t: Long) : GoldMsg

    /** Best bid and ask in plain dollars. Not for the engine: for "Test connection" and the futures mid. */
    data class Quote(override val t: Long, val bid: Double, val ask: Double) : GoldMsg

    companion object {
        /** The engine's message for [m] (venue 0), or null for one the engine does not take ([Quote]). */
        fun engineJson(m: GoldMsg): String? = when (m) {
            is Snapshot -> buildJsonObject {
                put("venue", 0); put("t", m.t)
                put("snapshot", buildJsonObject { put("bids", levels(m.bids)); put("asks", levels(m.asks)) })
            }.toString()
            is Diff -> buildJsonObject {
                put("venue", 0); put("t", m.t)
                put("diff", buildJsonObject { put("bids", levels(m.bids)); put("asks", levels(m.asks)) })
            }.toString()
            is Trade -> buildJsonObject {
                put("venue", 0); put("t", m.t)
                put("trade", buildJsonObject { put("p", m.price); put("q", m.qty); put("side", if (m.buy) "buy" else "sell"); put("vt", m.vt) })
            }.toString()
            is Reset -> buildJsonObject { put("venue", 0); put("t", m.t); put("reset", true) }.toString()
            is Quote -> null
        }

        private fun levels(l: List<GoldLevel>) = JsonArray(l.map { JsonArray(listOf(JsonPrimitive(it.price), JsonPrimitive(it.qty))) })
    }
}

/** What a provider needs from the member, as the connect screen asks for it. */
data class CredentialField(
    val key: String,
    val label: String,
    val hint: String,
    /** Masked on screen. Every field is encrypted on the phone either way. */
    val secret: Boolean,
    val default: String = "",
    val optional: Boolean = false,
)

/** Whether a provider works on this phone, and if not, why, in plain words. */
sealed interface GoldSupport {
    data object Works : GoldSupport
    data class NeedsGateway(val reason: String) : GoldSupport
    data class NeedsApproval(val reason: String) : GoldSupport
}

enum class GoldProvider(val id: String, val title: String, val support: GoldSupport, val fields: List<CredentialField>, val blurb: String) {
    DXFEED(
        "dxfeed", "dxFeed (dxLink)", GoldSupport.Works,
        listOf(
            CredentialField("endpoint", "dxLink address", "The wss:// address dxFeed gave you", secret = false),
            CredentialField("token", "Token", "Your dxLink token", secret = true),
            CredentialField(
                "order_source", "Depth source", "glbx = price levels (usual); GLBX = every order",
                secret = false, default = "glbx",
            ),
        ),
        "Depth and trades with the aggressor side, straight from dxFeed over a secure WebSocket.",
    ),
    DATABENTO(
        "databento", "Databento (Live)", GoldSupport.Works,
        listOf(CredentialField("api_key", "API key", "32 characters, from your Databento portal", secret = true)),
        "Top 10 price levels and trades with the aggressor side. Your key is never sent: the phone proves it has it.",
    ),
    RITHMIC(
        "rithmic", "Rithmic", GoldSupport.NeedsApproval(
            "Rithmic only lets an app connect after it passes their conformance test. This app has not been approved yet.",
        ), emptyList(), "",
    ),
    CQG(
        "cqg", "CQG", GoldSupport.NeedsApproval(
            "CQG requires a conformance test before an app may use live data, and your broker must enable it for you. This app has not been approved yet.",
        ), emptyList(), "",
    ),
    BARCHART(
        "barchart", "Barchart", GoldSupport.NeedsApproval(
            "Barchart issues streaming logins by agreement, and its trades do not say which side was the aggressor. Not available yet.",
        ), emptyList(), "",
    );

    val usable: Boolean get() = support == GoldSupport.Works

    /** The provider's own site, where a member signs up; null for one this app cannot use yet. */
    val site: String? get() = when (this) {
        DATABENTO -> "https://databento.com"
        DXFEED -> "https://dxfeed.com"
        else -> null
    }

    /** What to ask the provider for, in one line. */
    val ask: String get() = when (this) {
        DATABENTO -> "Make an account, add the CME Globex dataset (GLBX.MDP3) for live data, then copy an API key from your portal."
        DXFEED -> "Ask dxFeed for a dxLink token with CME gold futures (GC or MGC) for non-professional use, and the wss:// address that goes with it."
        else -> ""
    }

    /** Why it cannot be used, or null when it can. */
    val reason: String? get() = when (val s = support) {
        GoldSupport.Works -> null
        is GoldSupport.NeedsGateway -> s.reason
        is GoldSupport.NeedsApproval -> s.reason
    }

    companion object {
        fun byId(id: String?): GoldProvider? = entries.firstOrNull { it.id == id }
    }
}

/**
 * The member's credentials for one provider. Never logged: [toString] names
 * the provider and the field names only.
 */
class GoldCredentials(val provider: GoldProvider, values: Map<String, String>) {
    val values: Map<String, String> = values.toMap()

    operator fun get(key: String): String = values[key].orEmpty().ifBlank {
        provider.fields.firstOrNull { it.key == key }?.default.orEmpty()
    }

    /** The first required field left empty, or null when all are filled. */
    fun missing(): CredentialField? = provider.fields.firstOrNull { !it.optional && this[it.key].isBlank() }

    override fun toString(): String = "GoldCredentials(${provider.id}, fields=${values.keys.sorted()})"
    override fun equals(other: Any?): Boolean = other is GoldCredentials && other.provider == provider && other.values == values
    override fun hashCode(): Int = provider.hashCode() * 31 + values.hashCode()
}

/** Where a connection is, in words the screen can show as they are. */
sealed interface GoldStatus {
    data object Idle : GoldStatus
    data object Connecting : GoldStatus
    data object SigningIn : GoldStatus
    data object Subscribing : GoldStatus
    data object Live : GoldStatus
    data class Failed(val reason: String) : GoldStatus
    data class Unsupported(val reason: String) : GoldStatus

    companion object {
        fun words(s: GoldStatus): String = when (s) {
            Idle -> "Not connected"
            Connecting -> "Connecting to your provider…"
            SigningIn -> "Signing in with your key…"
            Subscribing -> "Signed in, asking for gold…"
            Live -> "Live"
            is Failed -> s.reason
            is Unsupported -> s.reason
        }
    }
}

/** The provider closed the connection or failed; the runner sends a reset and connects again. */
class GoldSourceException(message: String, val fatal: Boolean = false) : Exception(message)

/**
 * One provider's connection. [connect] is cold: collecting it opens a
 * connection, which stays open until collection stops or [disconnect]. The
 * flow ends or fails when the connection is lost. Every source sends a
 * [GoldMsg.Snapshot] before any [GoldMsg.Diff] on each new connection.
 */
interface GoldSource {
    val provider: GoldProvider
    val status: StateFlow<GoldStatus>

    fun connect(credentials: GoldCredentials, contract: GoldContract): Flow<GoldMsg>

    /** The engine lost track of the book: ask for a fresh snapshot on the open connection. */
    fun resnapshot()

    fun disconnect()
}

/** The sources this build has, one per provider. */
object GoldSources {
    fun create(provider: GoldProvider, clock: () -> Long = System::currentTimeMillis): GoldSource = when (provider) {
        GoldProvider.DXFEED -> DxLinkSource(clock = clock)
        GoldProvider.DATABENTO -> DatabentoSource(clock = clock)
        GoldProvider.RITHMIC, GoldProvider.CQG, GoldProvider.BARCHART -> UnsupportedGoldSource(provider)
    }
}
