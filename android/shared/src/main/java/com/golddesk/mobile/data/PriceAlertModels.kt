package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/**
 * A member's price alert: the shared rule (gd-core `alert_rules`), as the hub
 * keeps it per member (`/v1/me/alerts`) and the engine watches it per broker
 * account (`/alerts`). The same JSON everywhere, so the native app, the React
 * Native app and the website show and edit one list.
 */
@Serializable
data class AlertTrigger(
    /** above, below, cross, pct_move or orderflow. */
    val type: String,
    val level: Double? = null,
    /** up, down or either (cross and pct_move). */
    val direction: String? = null,
    val pct: Double? = null,
    @SerialName("window_ms") val windowMs: Long? = null,
    /** large_trade, sweep or iceberg (orderflow, Bitcoin only). */
    val event: String? = null,
    @SerialName("min_qty") val minQty: Double? = null,
)

/** What a form, the chart or a drag sends: the rule without what the hub sets. */
@Serializable
data class AlertDraft(
    val id: String? = null,
    val symbol: String,
    val trigger: AlertTrigger,
    val side: String = "mid",
    /** once or every. */
    val repeat: String = "once",
    @SerialName("cooldown_ms") val cooldownMs: Long = 60_000,
    @SerialName("expires_ms") val expiresMs: Long? = null,
    val note: String = "",
    val sound: String = "default",
    val paused: Boolean = false,
    @SerialName("webhook_url") val webhookUrl: String = "",
)

/** An alert as a list shows it: the rule and where it stands. */
@Serializable
data class AlertInfo(
    val id: String,
    val symbol: String,
    val trigger: AlertTrigger,
    val side: String = "mid",
    val repeat: String = "once",
    @SerialName("cooldown_ms") val cooldownMs: Long = 60_000,
    @SerialName("expires_ms") val expiresMs: Long? = null,
    val note: String = "",
    val sound: String = "default",
    val paused: Boolean = false,
    @SerialName("webhook_url") val webhookUrl: String = "",
    val version: Long = 1,
    @SerialName("created_ms") val createdMs: Long = 0,
    @SerialName("updated_ms") val updatedMs: Long = 0,
    /** watching, paused, fired or expired. */
    val status: String = "watching",
    @SerialName("fired_count") val firedCount: Long = 0,
    @SerialName("last_fired_ms") val lastFiredMs: Long? = null,
    /** An order-flow alert while the live order flow is down: it starts again by itself. */
    @SerialName("flow_paused") val flowPaused: Boolean = false,
    @SerialName("flow_note") val flowNote: String? = null,
) {
    val level: Double? get() = trigger.level.takeIf { trigger.type in PriceAlertWords.LEVEL_TYPES }

    fun draft(): AlertDraft = AlertDraft(id, symbol, trigger, side, repeat, cooldownMs, expiresMs, note, sound, paused, webhookUrl)

    /** The same alert at another price (a dragged line). */
    fun movedTo(price: Double): AlertDraft = draft().copy(trigger = if (trigger.type in PriceAlertWords.LEVEL_TYPES) trigger.copy(level = price) else trigger)
}

@Serializable
data class AlertList(val alerts: List<AlertInfo> = emptyList(), val orderflow: Boolean = false)

@Serializable
data class AlertClaim(
    @SerialName("trigger_id") val triggerId: String,
    val version: Long,
    @SerialName("at_ms") val atMs: Long,
    val price: Double? = null,
)

@Serializable
data class AlertClaimAnswer(val notify: Boolean, val reason: String = "")

/** The words every app uses for an alert (docs/UX_GUIDE.md). */
object PriceAlertWords {
    val LEVEL_TYPES = setOf("above", "below", "cross")
    val SOUNDS = listOf("default", "chime", "bell", "silent")

    private val MARKETS = listOf("XAUUSD", "BTCUSD", "XAGUSD", "EURUSD", "GBPUSD", "USDJPY", "US30", "NAS100", "SP500", "GER40", "DXY")

    /** The broker-neutral market (`XAUUSDm` → `XAUUSD`), as gd-core `canonical_symbol`. */
    fun canonical(symbol: String): String {
        val s = symbol.trim().uppercase().filter { it.isLetterOrDigit() }
        // SP500 / NAS100 / GER40 and their other names, as gd-core `index_symbol`.
        INDEX_NAMES.firstOrNull { s.startsWith(it.first) }?.let { return it.second }
        return MARKETS.firstOrNull { s.startsWith(it) } ?: s
    }

    private val INDEX_NAMES = listOf("SP500" to "SP500", "US500" to "SP500", "NAS100" to "NAS100", "US100" to "NAS100",
        "USTEC" to "NAS100", "GER40" to "GER40", "GER30" to "GER40")

    fun sameMarket(a: String, b: String): Boolean = canonical(a) == canonical(b)

    /**
     * The markets the alert form offers. A broker lists hundreds of symbols
     * (the native transport's specs are every one of them), and a button per
     * symbol overflowed the screen's layout and closed the app. So: this
     * build's own markets when it has them, else the ones the engine streams
     * prices for, else the well-known ones the broker lists; at most [max].
     */
    fun formMarkets(broker: Collection<String>, brand: List<String>, streaming: Collection<String>, max: Int = 12): List<String> {
        val known = broker.filter { s -> MARKETS.any { canonical(s) == it } }.sortedBy { s -> MARKETS.indexOf(canonical(s)) }
        val base = brand.ifEmpty { broker.filter { it in streaming }.sortedBy { s -> MARKETS.indexOf(canonical(s)).let { if (it < 0) MARKETS.size else it } } }
            .ifEmpty { known }.ifEmpty { broker.sorted() }
        return base.distinct().take(max)
    }

    /** Gold, Bitcoin, Dollar index; else the broker's symbol. */
    fun market(symbol: String): String {
        val s = symbol.trim().uppercase()
        return when {
            s.startsWith("XAU") || s.startsWith("GOLD") -> "Gold"
            s.startsWith("BTC") -> "Bitcoin"
            s.startsWith("DXY") || s.startsWith("USDX") -> "Dollar index"
            s.startsWith("SP500") || s.startsWith("US500") -> "S&P 500"
            s.startsWith("NAS100") || s.startsWith("US100") || s.startsWith("USTEC") -> "Nasdaq 100"
            s.startsWith("GER40") || s.startsWith("GER30") -> "Germany 40"
            else -> symbol.trim()
        }
    }

    fun window(ms: Long): String {
        val m = ms / 60_000
        fun unit(n: Long, w: String) = "$n $w${if (n == 1L) "" else "s"}"
        return when {
            m % 1440 == 0L -> unit(m / 1440, "day")
            m % 60 == 0L -> unit(m / 60, "hour")
            else -> unit(m, "minute")
        }
    }

    private fun num(v: Double): String = if (v == Math.floor(v) && !v.isInfinite()) v.toLong().toString() else v.toBigDecimal().stripTrailingZeros().toPlainString()

    /** One line for a list: "Gold crosses up 2400". */
    fun describe(symbol: String, t: AlertTrigger, price: (Double) -> String = ::num): String {
        val market = market(symbol)
        val dir = when (t.direction) { "up" -> " up"; "down" -> " down"; else -> "" }
        return when (t.type) {
            "above" -> "$market at or above ${price(t.level ?: 0.0)}"
            "below" -> "$market at or below ${price(t.level ?: 0.0)}"
            "cross" -> "$market crosses$dir ${price(t.level ?: 0.0)}"
            "pct_move" -> "$market moves$dir ${num(t.pct ?: 0.0)}% within ${window(t.windowMs ?: 0)}"
            "orderflow" -> "$market: ${when (t.event) { "sweep" -> "a sweep"; "iceberg" -> "an iceberg"; else -> "a large trade" }} in the order flow"
            else -> "$market alert"
        }
    }

    /** What an order-flow alert says while the live order flow is down. */
    const val FLOW_PAUSED = "Paused: no live order flow"

    /** An alert's status; an order-flow alert the hub paused for a stopped feed says so. */
    fun status(a: AlertInfo): String =
        if (a.flowPaused && a.status == "watching") "○ ${a.flowNote?.takeIf { it.isNotBlank() } ?: FLOW_PAUSED}" else status(a.status)

    /** The one notice of a pause, from the hub's `alert_pause` push: (title, body), or null for any other push. */
    fun pausePush(content: String): Pair<String, String>? = runCatching {
        val o = kotlinx.serialization.json.Json.parseToJsonElement(content) as? kotlinx.serialization.json.JsonObject ?: return null
        fun str(k: String) = (o[k] as? kotlinx.serialization.json.JsonPrimitive)?.takeIf { it.isString }?.content
        if (str("kind") != "alert_pause") return null
        (str("title") ?: "Order-flow alerts paused") to (str("body") ?: "Live order flow has stopped. Your order-flow alerts start again by themselves when it is back.")
    }.getOrNull()

    /** Status with a shape and a word, never colour alone. */
    fun status(status: String): String = when (status) {
        "paused" -> "○ Paused"
        "fired" -> "✓ Fired"
        "expired" -> "– Expired"
        else -> "● Watching"
    }

    /** The one line Settings and the alerts screen say about the backstop. */
    fun backstop(brand: String): String =
        "If your phone is off, $brand's server watches your alerts with its own prices; they can differ slightly from your broker's."

    /** Why a draft cannot be saved yet, or null. */
    fun problem(d: AlertDraft): String? = when {
        d.symbol.isBlank() -> "Choose a market."
        d.trigger.type in LEVEL_TYPES && (d.trigger.level == null || !d.trigger.level.isFinite() || d.trigger.level <= 0) -> "Enter the price to watch."
        d.trigger.type == "pct_move" && (d.trigger.pct == null || d.trigger.pct <= 0 || d.trigger.pct > 100) -> "Enter a move between 0 and 100%."
        d.trigger.type == "pct_move" && (d.trigger.windowMs ?: 0) < 60_000 -> "Choose a window of a minute or more."
        d.trigger.type == "orderflow" && !d.symbol.trim().uppercase().startsWith("BTC") -> "Order-flow alerts work on Bitcoin for now: gold's order flow is read on your phone, not by the engine."
        d.repeat == "every" && d.cooldownMs < 0 -> "Enter the pause between repeats."
        d.sound !in SOUNDS -> "Choose a sound."
        d.note.length > 1000 -> "Keep the note to 1000 characters."
        d.webhookUrl.isNotBlank() && (!d.webhookUrl.trim().startsWith("https://") || d.webhookUrl.trim().length > 500 || d.webhookUrl.trim().any { it.isWhitespace() }) -> "The webhook must be an https:// address."
        else -> null
    }
}
