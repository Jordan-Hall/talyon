package com.golddesk.mobile.hub

import com.golddesk.mobile.ui.marketName
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonPrimitive
import java.util.Locale

/**
 * The hub's states and signals in the app's words (docs/DESIGN.md, Wording).
 * The iOS app says exactly the same (DeskKit HubWords); change both together.
 */
object HubWords {
    /** An MT5 account's kind in words: its broker and whether it is real money. */
    fun accountKind(a: HubAccount): String =
        listOf(a.broker, when (a.mode) { "demo" -> "demo"; "contest" -> "contest"; else -> "real money" }).filter { it.isNotBlank() }.joinToString(" · ")

    /** A hub signal as a sentence and a detail line, the way a waiting desk signal reads. */
    fun signal(s: HubSignal): Pair<String, String> {
        val (head, detail) = when (s.kind) {
            "call" -> call(s)
            "cancel" -> "${channel(s)} cancelled a signal" to "Cancel unfilled orders"
            "management" -> "${channel(s)} changed a trade" to
                (s.actions.map(::action).joinToString(" · ").ifEmpty { firstLine(s) })
            else -> "${channel(s)} posted a message" to firstLine(s)
        }
        return (if (s.edited) "Edited: $head" else head) to detail
    }

    /** Which way a call points, for the direction tag; null when the channel did not say. */
    fun buy(s: HubSignal): Boolean? = when (s.call?.side?.lowercase(Locale.ROOT)) {
        "buy" -> true
        "sell" -> false
        else -> null
    }

    /** The label under a shared-feed signal: the channel name plus feed badge (never implies the app brand authored the trade). */
    fun source(s: HubSignal, @Suppress("UNUSED_PARAMETER") brand: String): String = "${channel(s)} · Cloud feed"

    private fun channel(s: HubSignal) = s.channel.ifBlank { "A channel" }
    private fun firstLine(s: HubSignal) = s.text.lineSequence().firstOrNull { it.isNotBlank() }?.trim().orEmpty()

    private fun call(s: HubSignal): Pair<String, String> {
        val c = s.call ?: return "${channel(s)} posted a signal" to s.text.lineSequence().firstOrNull().orEmpty()
        val market = marketName(c.symbol.ifBlank { "?" })
        val at = when {
            c.market || c.entries.isEmpty() -> "at market"
            c.entries.size > 1 && c.entryIsRange -> "at ${p(c.entries.first())}–${p(c.entries.last())}"
            c.entries.size > 1 -> "at ${p(c.entries.first())}, ${c.entries.size} entries"
            else -> "at ${p(c.entries.first())}"
        }
        val head = when (c.side?.lowercase(Locale.ROOT)) {
            "buy" -> "Buy $market $at"
            "sell" -> "Sell $market $at"
            else -> "$market, direction not given"
        }
        val stop = c.stop?.let { "Stop ${p(it)}" } ?: "No stop given"
        val targets = c.targets.take(3).mapIndexed { i, t -> "TP${i + 1} ${p(t)}" }.joinToString(", ")
        return head to listOf(stop, targets).filter { it.isNotEmpty() }.joinToString(" · ")
    }

    /** One management instruction, from the hub's tagged action. */
    fun action(a: JsonObject): String {
        fun d(k: String) = a[k]?.jsonPrimitive?.doubleOrNull
        fun i(k: String) = a[k]?.jsonPrimitive?.intOrNull
        return when (val type = a["type"]?.jsonPrimitive?.content.orEmpty()) {
            "set_stop" -> "Stop to ${p(d("price"))}"
            "stop_pips" -> "Stop ${n(d("pips"))} pips from entry"
            "stop_to_target" -> "Stop to TP${i("target") ?: "?"}"
            "breakeven" -> "Stop to breakeven"
            "close_at" -> String.format(Locale.UK, "Close at %02d:%02d", i("hour") ?: 0, i("minute") ?: 0)
            "trail" -> "Trail by ${n(d("pips"))} pips"
            "set_targets" -> "Targets " + (runCatching { a["targets"]!!.jsonArray.map { p(it.jsonPrimitive.doubleOrNull) } }.getOrDefault(emptyList())).joinToString(", ")
            "partial_close" -> "Close ${Math.round((d("fraction") ?: 0.0) * 100)}%"
            "close_all" -> "Close everything"
            "cancel" -> "Cancel the order"
            "cancel_at_candle_close" -> "Cancel if not filled by the ${i("minutes") ?: "?"}-minute close"
            "entry_missed" -> "Entry missed; order cancelled"
            "target_hit" -> "TP${i("target") ?: "?"} reached"
            "stop_on_close" -> "Stop if a ${i("minutes") ?: "?"}-minute candle closes past ${p(d("level"))}"
            "cancel_pending" -> "Cancel unfilled orders"
            else -> type.replace('_', ' ').replaceFirstChar { it.uppercase() }
        }
    }

    /** Title and body for the phone notification: the channel, then the sentence and its detail. */
    fun notification(s: HubSignal): Pair<String, String> {
        val (head, detail) = signal(s)
        return channel(s) to listOf(head, detail).filter { it.isNotBlank() }.joinToString("\n")
    }

    /** An error from the hub, said plainly: what failed and what to do. */
    fun error(e: Throwable, brand: String): String = when {
        e is HubError && e.code == 0 -> "Cannot reach $brand. Check your connection and try again."
        e is HubError && e.error == "password_change_required" -> "Choose your own password first: open $brand account in the menu."
        e is HubError && e.forbidden -> "Not allowed: ${e.error.replaceFirstChar { it.uppercase() }}."
        e is HubError -> e.error.replaceFirstChar { it.uppercase() }.trimEnd('.') + "."
        else -> "Something went wrong talking to $brand."
    }

    private fun p(v: Double?): String = v?.let { String.format(Locale.UK, "%.2f", it) } ?: "?"
    private fun n(v: Double?): String = when {
        v == null -> "?"
        v == Math.floor(v) -> v.toLong().toString()
        else -> String.format(Locale.UK, "%.1f", v)
    }
}

/** A part of the in-app admin area, and the capability that shows it. */
enum class AdminSection(val title: String, val capability: String) {
    Members("Members", "users.view"),
    Users("Users", "users.view"),
    Accounts("MT5 accounts", "accounts.view"),
    Channels("Channel access", "channels.grant"),
    Audit("Audit log", "audit.view"),
    Branding("Branding", "branding.manage"),
    Profiles("Broker profiles", "profiles.manage"),
    TelegramBot("Telegram bot", "branding.manage"),
    Health("Service health", "channels.manage"),
    PlatformBrands("Platform brands", "tenants.manage"),
    PlatformChannels("Platform channels", "channels.manage");

    companion object {
        /** What the signed-in user may open, in this order. Empty: no admin area at all. */
        fun visible(capabilities: Collection<String>): List<AdminSection> =
            entries.filter { it.capability in capabilities }
    }
}

/** What a user's capabilities allow inside the admin screens, beyond opening them. */
data class AdminPowers(val capabilities: Set<String>, val owner: Boolean = false) {
    val changeRoles: Boolean get() = "users.promote" in capabilities
    val grantChannels: Boolean get() = "channels.grant" in capabilities
    val manageUsers: Boolean get() = "users.manage" in capabilities
    /** Allow or forbid trailing stops on a brand channel. */
    val channelTrailing: Boolean get() = "channels.trailing" in capabilities
    /** Only the brand's owner sets its switches (chart sharing, live charts, copying). */
    val setSwitches: Boolean get() = owner && "branding.manage" in capabilities
}
