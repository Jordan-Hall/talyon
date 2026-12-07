package com.golddesk.mobile.engine

import com.golddesk.mobile.ui.marketName
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.util.Locale

/**
 * Trade and signal notifications in words a person reads on a lock screen.
 *
 * The title leads with what happened and the market ("Pending gold order
 * cancelled"), with the channel's short name after it only when both fit; a
 * long channel name in front used to push the news off the end. The body is
 * plain sentences with the price, the size and whether anything was lost.
 *
 * The engine (gd-core signals::words) writes the words for signal events and
 * sends them as `title` and `what`/`summary`. An engine older than 30 Sep
 * sends no `title`, so these fall back to a neutral headline and tidy its
 * text into a sentence. Pure, so it is unit-tested.
 */
object TradeWords {
    /** Roughly what a lock screen shows of a title before it cuts it off. */
    const val TITLE_ROOM = 40

    /**
     * A channel's short name: "Alpha Desks & Rooms 2:0" is "Alpha Desks
     * Zones". The same rule the engine tags orders with
     * (gd-core engine_ops::channel_tag).
     */
    fun shortChannel(channel: String): String {
        val name = channel.trim()
        fun clean(t: String) = t.filter { (it.code < 128 && it.isLetterOrDigit()) || it == ' ' || it == '-' }
            .split(' ').filter { it.isNotEmpty() }.joinToString(" ")
        val words = name.split(' ').filter { it.isNotEmpty() }
            .filter { it.lowercase(Locale.ROOT).trimEnd(':') !in setOf("2:0", "signals", "signal", "&") }
        val stripped = clean(words.joinToString(" "))
        return if (stripped.count { it.isLetterOrDigit() } >= 4) stripped else clean(name)
    }

    /** The headline, then " · channel" when both fit on a lock screen. */
    fun title(headline: String, source: String): String {
        if (source.isBlank()) return headline
        val full = "$headline · $source"
        return if (full.length <= TITLE_ROOM) full else headline
    }

    fun price(v: Double): String = String.format(Locale.UK, "%.2f", v)

    /** "1 lot", "0.02 lots", "2 lots". */
    fun lots(v: Double): String {
        val s = String.format(Locale.UK, "%.2f", v).removeSuffix(".00")
        return if (s == "1") "1 lot" else "$s lots"
    }

    private fun market(symbol: String) = marketName(symbol).let { if (it == symbol) it else it.lowercase(Locale.ROOT) }
    private fun cap(s: String) = s.replaceFirstChar { it.titlecase(Locale.ROOT) }

    /**
     * An older engine's log-style line as a sentence: a capital first, a
     * full stop last, "order(s)" counted, and no dashes between clauses.
     */
    fun sentence(text: String): String {
        var t = text.trim()
            .replace(" \u2014 ", ", ").replace(" - ", ", ").replace("; ", ". ")
        t = Regex("(\\d+) ([A-Za-z]+) ([A-Za-z]+)\\(s\\)").replace(t) { m ->
            val (n, adj, noun) = m.destructured
            "$n $adj " + if (n == "1") noun else noun + "s"
        }
        t = Regex("(\\d+) ([A-Za-z]+)\\(s\\)").replace(t) { m ->
            val (n, noun) = m.destructured
            "$n " + if (n == "1") noun else noun + "s"
        }
        t = t.replace("(s)", "s")
        if (t.isEmpty()) return t
        t = cap(t)
        return if (t.endsWith(".")) t else "$t."
    }

    private fun JsonObject.str(k: String) = this[k]?.jsonPrimitive?.content
    private fun JsonObject.num(k: String) = this[k]?.jsonPrimitive?.doubleOrNull

    /** The channel a signal event came from, short, or null. */
    fun source(d: JsonObject): String? = d.str("channel")?.let(::shortChannel)?.takeIf { it.isNotBlank() }

    /** A signal the engine placed on its own. */
    fun placed(d: JsonObject): Pair<String, String> {
        val headline = d.str("title").orEmpty().ifBlank { "Signal placed" }
        return title(headline, source(d).orEmpty()) to d.str("summary").orEmpty()
    }

    /**
     * A signal whose orders went to the broker and whose answer is still to
     * come ("Gold buy sent, awaiting broker"). Not a failure: a slow dealer
     * or mobile data can answer after the send stops waiting. The engine says
     * "placed" once the broker confirms.
     */
    fun sent(d: JsonObject): Pair<String, String> {
        val headline = d.str("title").orEmpty().ifBlank { SENT_TITLE }
        return title(headline, source(d).orEmpty()) to d.str("summary").orEmpty().ifBlank { SENT_BODY }
    }

    const val SENT_TITLE = "Signal sent, awaiting broker"
    const val SENT_BODY = "Waiting for the broker to confirm it. You will be told when it is placed."
    private const val NOT_PLACED = "Signal not placed"

    /** A channel's follow-up, or the engine's own care of a signal's trade. */
    fun managed(d: JsonObject): Pair<String, String> {
        val headline = d.str("title").orEmpty()
        val what = d.str("what").orEmpty()
        return if (headline.isNotBlank()) title(headline, source(d).orEmpty()) to what
        else title("Trade update", source(d).orEmpty()) to sentence(what)
    }

    /** A signal waiting for Place trade / Decline. */
    fun waiting(channel: String, summary: String, risk: Double, headline: String = ""): Pair<String, String> {
        val head = headline.ifBlank { "New signal" }
        val body = if (risk > 0) "$summary\nRisk if the stop is hit: ${price(risk)}" else summary
        return title(head, shortChannel(channel)) to body
    }

    /**
     * Lock-screen & heads-up layout for a waiting signal notification.
     * Always surfaces the channel name prominently in BOTH the collapsed
     * line and expanded body so the trader knows which channel sent it
     * before tapping Place trade or Decline.
     */
    data class WaitingNotice(
        val title: String,
        val collapsed: String,
        val expanded: String,
        val channelTag: String,
    )

    fun waitingNotification(channel: String, summary: String, risk: Double, headline: String = ""): WaitingNotice {
        val tag = shortChannel(channel).ifBlank { channel.trim() }
        val (title, baseBody) = waiting(channel, summary, risk, headline)
        val collapsed = if (tag.isNotBlank() && !title.contains(tag, ignoreCase = true)) {
            "$tag · $summary"
        } else if (tag.isNotBlank()) {
            "$tag · $summary"
        } else {
            summary
        }
        val expanded = if (tag.isNotBlank()) {
            "Channel: $tag\n$baseBody"
        } else {
            baseBody
        }
        return WaitingNotice(title = title, collapsed = collapsed, expanded = expanded, channelTag = tag)
    }

    /**
     * An order the engine sent by itself (a strategy on Auto, a rule), from
     * its `mutation` event. Three outcomes, never mixed up: confirmed by the
     * broker; refused, with the reason; or sent and not confirmed yet (a slow
     * dealer, a timeout) — which is not a failure and not a placement, and
     * the engine says how it ended once the account shows it.
     */
    /**
     * The engine's own checks before sending (gd-core execution.rs): a stop on
     * the wrong side, a volume off the broker's step, a bad quote. Nothing
     * reached the broker and the engine simply skips that trade.
     */
    private val preSendChecks = setOf(
        "protective_stop_required_on_correct_side", "target_on_wrong_side", "stop_inside_broker_minimum",
        "volume_not_on_broker_step", "minimum_lot_exceeds_budget", "non_finite_volume_calculation", "non_finite_cash_risk",
        "provider_owned_position",
    )

    /**
     * An auto action the engine turned down itself before sending. The owner,
     * 16 Nov: these came too often and read as alarming ("Protective stop
     * required on correct side"), so they are left out of notifications.
     */
    fun isQuietAutoRefusal(d: JsonObject): Boolean {
        val result = runCatching { d["result"]?.jsonObject }.getOrNull() ?: return false
        if (result["ok"]?.jsonPrimitive?.content == "true") return false
        var e = result.str("error").orEmpty().trim().lowercase(Locale.ROOT)
        for (p in listOf("invalid:", "rejected:", "supervision:")) e = e.removePrefix(p).trim()
        return e in preSendChecks || e.startsWith("invalid_")
    }

    fun autoMutation(d: JsonObject): Pair<String, String> {
        val cmd = runCatching { d["command"]?.jsonObject }.getOrNull()
        val type = cmd?.str("type").orEmpty()
        val what = when (type) { "market", "pending" -> "trade"; "close_position" -> "close"; "modify_position" -> "stop change"; else -> type.replace('_', ' ').ifBlank { "order" } }
        val sym = cmd?.str("symbol")?.let { market(it) }
        val side = cmd?.str("side").orEmpty()
        val label = listOfNotNull(sym?.let(::cap), side.takeIf { it.isNotBlank() }).joinToString(" ")
        val result = runCatching { d["result"]?.jsonObject }.getOrNull()
        val ok = result?.get("ok")?.jsonPrimitive?.content == "true"
        val error = result?.str("error").orEmpty()
        val ticket = result?.num("position") ?: result?.num("order")
        val head = if (label.isBlank()) "Auto $what" else "Auto $what · $label"
        return when {
            ok -> "$head confirmed" to ("Confirmed by the broker" + (ticket?.let { " · #${it.toLong()}" } ?: "") + ".")
            error.isBlank() || stillWaiting.any { error.lowercase(Locale.ROOT).contains(it) } || error.lowercase(Locale.ROOT).contains("unsettled") ->
                "$head sent, not confirmed yet" to "Checking with the broker. Nothing is sent twice; you will be told how it ends."
            else -> "$head not placed" to sentence(reason(error))
        }
    }

    /**
     * Which signal a result is about, for its title: "Omegas Pulses · ▼ Sell
     * gold 2651.40". From the waiting signal's channel and the engine's
     * summary ("Sell gold at 2651.40, 0.02 lots. …"); the headline stands in
     * when the summary is not in that shape.
     */
    fun label(channel: String, headline: String, summary: String): String {
        val m = Regex("^(Buy|Sell) (.+?) at (market|[0-9][0-9.,]*[0-9])").find(summary.trim())
        val what = if (m != null) {
            val (side, mkt, at) = m.destructured
            "${if (side == "Buy") "▲" else "▼"} $side $mkt ${if (at == "market") "at market" else at}"
        } else headline.removeSuffix(" signal waiting").trim().ifBlank { "Signal" }
        val ch = shortChannel(channel)
        return if (ch.isBlank()) what else "$ch · $what"
    }

    /** [result] (from [approved] or [approveFailed]) with the signal named in its title. */
    fun named(label: String, result: Pair<String, String>): Pair<String, String> {
        if (label.isBlank()) return result
        val (head, body) = result
        val outcome = when (head) {
            NOT_PLACED -> "not placed"
            SENT_TITLE -> "sent, awaiting broker"
            "Signal partly placed" -> "partly placed"
            "Signal already answered" -> "already answered"
            "No answer from the desk" -> "no answer yet"
            else -> if (head.endsWith(" placed")) "placed" else return result
        }
        return "$label — $outcome" to body
    }

    /** A setting the owner can change that would let this go on next time. */
    data class Fix(val label: String, val screen: String)

    /** The fix for a refusal, when the cause is a setting on this phone; null otherwise. */
    fun fixFor(error: String, detail: String): Fix? {
        val text = "$error $detail".lowercase(Locale.ROOT)
        return when {
            "not_armed" in text || "not armed" in text || "switched off on this phone" in text -> Fix("Turn trading on", "engine")
            "risk_cap" in text || "risk limit" in text -> Fix("Open risk settings", "settings")
            "hedging" in text -> Fix("Open risk settings", "settings")
            else -> null
        }
    }

    fun opened(d: JsonObject): Pair<String, String>? {
        val sym = d.str("symbol") ?: return null
        val side = d.str("side").orEmpty().lowercase(Locale.ROOT)
        val vol = d.num("volume") ?: 0.0
        val at = d.num("price") ?: 0.0
        val verb = if (side == "sell") "Sold" else "Bought"
        val head = if (side.isBlank()) "${cap(market(sym))} trade filled" else "${cap(market(sym))} $side filled"
        return head to "$verb ${lots(vol)} of ${market(sym)} at ${price(at)}."
    }

    fun closed(d: JsonObject): Pair<String, String>? {
        val sym = d.str("symbol") ?: return null
        val side = d.str("side").orEmpty().lowercase(Locale.ROOT)
        val vol = d.num("volume") ?: 0.0
        val profit = d.num("profit") ?: 0.0
        val money = String.format(Locale.UK, "%+.2f", profit)
        // Say which channel (or strategy) the trade came from: a close you
        // cannot attribute tells you nothing about what is working.
        val src = d.str("source").orEmpty()
        val what = if (side.isBlank()) "trade" else side
        val head = title("${cap(market(sym))} $what closed, $money", src)
        val result = when {
            profit > 0 -> "with a profit of ${price(profit)}"
            profit < 0 -> "with a loss of ${price(-profit)}"
            else -> "at breakeven"
        }
        return head to "Your ${market(sym)} $what of ${lots(vol)} closed $result."
    }

    /**
     * What the engine answered to Place trade. A current engine names what went
     * on, and says `status: "awaiting"` when the broker has yet to confirm
     * it; an older one says only that it did.
     */
    fun approved(response: String): Pair<String, String> {
        val o = runCatching { Json.parseToJsonElement(response).jsonObject }.getOrNull()
        val awaiting = o?.str("status") == "awaiting"
        val head = o?.str("title").orEmpty().ifBlank { if (awaiting) SENT_TITLE else "Signal placed" }
        val body = o?.str("summary").orEmpty().ifBlank { if (awaiting) SENT_BODY else "Its orders are at the broker." }
        return head to body
    }

    /** Words a broker's answer still in doubt is reported in, old engines included. */
    private val stillWaiting = listOf("still awaiting", "deadline exceeded", "no final broker result", "uncertain", "timeout", "timed out", "in doubt")

    /** A refusal cut to its reason: "market closed", not "invalid:market closed". */
    private fun reason(text: String): String {
        var t = text.trim()
        for (p in listOf("invalid:", "transport:", "rejected:", "invalid: ", "transport: ")) t = t.removePrefix(p).trim()
        return when {
            t == "risk_cap_exceeded" -> "it would go over your risk limit"
            t.startsWith("stale_quote") || t.startsWith("stale_state") -> "prices were out of date"
            t.startsWith("hedging_not_allowed") -> "a trade the other way is open and hedging is off"
            t.startsWith("not armed") -> "the account is not armed"
            "unresolved_entry" in t -> "an earlier order is not confirmed yet, so new trades are paused until it is settled (within about 10 minutes)"
            t.startsWith("not at the broker") -> "it never reached the broker, so nothing was placed"
            else -> t.trimEnd('.')
        }
    }

    /**
     * Place trade did not come back as done: what to say, in plain words and
     * never the engine's own text. A leg the broker has not answered yet is
     * sent, not failed; an older engine reported it as an error ("basket
     * bkt-..: 0/3 receipts recorded; leg 0: ... still awaiting final broker
     * result"). Only a refusal says it was not placed.
     */
    fun approveFailed(error: String, detail: String): Pair<String, String> {
        val lower = detail.lowercase(Locale.ROOT)
        val receipts = Regex("(\\d+)/(\\d+) receipts recorded").find(detail)
        if (error == "uncertain" || stillWaiting.any { lower.contains(it) }) {
            return SENT_TITLE to SENT_BODY
        }
        when (error) {
            "not_armed" -> return NOT_PLACED to "The account is not armed. Arm it on the Account page, then place it again."
            "risk_cap_exceeded" -> return NOT_PLACED to "It would go over your risk limit. Nothing went on."
            "stale_quote", "stale_state" -> return NOT_PLACED to "Prices were out of date. Nothing went on; try again in a moment."
            "lease_held_by" -> return NOT_PLACED to "Another device is trading this account. Nothing went on."
        }
        if (lower.contains("no such signal waiting")) return "Signal already answered" to "It was placed or turned down already."
        if (receipts != null) {
            val (went, total) = receipts.destructured
            val why = detail.split("; ").mapNotNull { part -> Regex("^leg \\d+: (.*)$").find(part.trim())?.groupValues?.get(1) }
                .map(::reason).distinct().joinToString("; ")
            val because = if (why.isBlank()) "" else ": $why"
            return if (went == "0") NOT_PLACED to "None of it went on$because."
            else "Signal partly placed" to "$went of the $total orders went on. The rest did not$because."
        }
        val said = reason(detail)
        return NOT_PLACED to if (said.isBlank()) "Nothing went on." else sentence(said)
    }

    /** As [approveFailed], for what the request threw. */
    fun approveFailed(e: Throwable): Pair<String, String> = when (e) {
        is com.golddesk.mobile.data.CoreError -> approveFailed(e.error, e.detail)
        // No answer at all: it may have gone through, so do not say it did not.
        is java.io.IOException -> "No answer from the desk" to "It may still have been placed. Check your trades before trying again."
        else -> approveFailed("", e.message.orEmpty())
    }
}
