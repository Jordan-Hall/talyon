package com.golddesk.mobile.ui

import com.golddesk.mobile.data.CoreOrder
import com.golddesk.mobile.data.CorePending
import com.golddesk.mobile.data.CorePlan
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.SignalBasket
import com.golddesk.mobile.data.SignalRecord
import com.golddesk.mobile.hub.HubCall
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import java.util.Locale
import kotlin.math.abs
import kotlin.math.pow

/**
 * The Signals feed without Compose: each signal's status line, its updates
 * from the channel, the source chips and the levels for its bar. Built only
 * from what the engine records (the journal's outcome, the open baskets, the
 * account's positions and orders); nothing here guesses a reason or reads
 * the channel's words a second time.
 */
internal object SignalFeed {
    /** "4,061.20": prices in a status line, grouped as the owner reads them. */
    fun price(v: Double, digits: Int = 2): String = String.format(Locale.UK, "%,.${digits.coerceIn(0, 8)}f", v)

    /** "1 lot", "0.02 lots", "2 lots", as the engine says them. */
    fun lots(v: Double): String {
        val s = String.format(Locale.UK, "%.2f", v).removeSuffix(".00")
        return if (s == "1") "1 lot" else "$s lots"
    }

    fun outcome(r: SignalRecord): String = r.result["outcome"]?.jsonPrimitive?.contentOrNull.orEmpty()

    /** The basket a placed or managed record names; null when the record names none. */
    fun basketId(r: SignalRecord): String? = r.result["id"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() }

    private fun field(r: SignalRecord, name: String): String? = r.result[name]?.jsonPrimitive?.contentOrNull

    private val refused = Regex("""^Refused\("(.*)"\)$""", RegexOption.DOT_MATCHES_ALL)

    /**
     * Why the desk skipped a message, short enough to follow "Skipped: ".
     * Null when the engine gave no reason, so the line says "Skipped" alone.
     */
    fun skipReason(raw: String?): String? {
        val r = raw?.trim().orEmpty()
        refused.find(r)?.let { return it.groupValues[1].replace("\\\"", "\"").trim().trimEnd('.').ifBlank { null } }
        return when (r) {
            "" -> null
            "ChannelOff" -> "channel is off"
            "UnknownChannel" -> "channel not added"
            "NotASignal" -> "no trade in it"
            "AlreadySeen" -> "already handled"
            "NothingToManage" -> "no open trade to update"
            "TooManyOpen" -> "most trades at once reached"
            "NotFollowingManagement" -> "set not to follow updates"
            "signal_already_decided" -> "you already answered"
            "duplicate_of_open_basket" -> "same trade already open"
            "owner rejected" -> "you declined it"
            else -> r.replace('_', ' ').trimEnd('.')
        }
    }

    /**
     * How far the price is from the nearest entry: "Waiting: price is 3.10
     * from entry". Null when there is no entry price or no live price to
     * measure from.
     */
    fun waiting(entries: List<Double>, now: Double, digits: Int = 2): String? {
        val levels = entries.filter { it > 0 }
        if (levels.isEmpty() || now <= 0) return null
        val d = levels.minOf { abs(now - it) }
        return if (d < 0.5 * 10.0.pow(-digits.coerceIn(0, 8))) "Waiting: price is at entry"
            else "Waiting: price is ${price(d, digits)} from entry"
    }

    /** What of a basket is on the account now: filled lots at their average price, and the orders still resting. */
    data class Fill(val lots: Double, val price: Double, val resting: List<Double>)

    fun fill(basket: SignalBasket?, positions: List<CorePosition>, orders: List<CoreOrder>): Fill? {
        val tickets = basket?.tickets?.toSet()?.takeIf { it.isNotEmpty() } ?: return null
        val pos = positions.filter { it.ticket in tickets }
        val ord = orders.filter { it.ticket in tickets }
        if (pos.isEmpty() && ord.isEmpty()) return null
        val lots = pos.sumOf { it.volume }
        val avg = if (lots > 0) pos.sumOf { it.priceOpen * it.volume } / lots else 0.0
        return Fill(lots, avg, ord.map { it.price }.filter { it > 0 })
    }

    // "Buy gold at 4185.00, 0.02 lots." / "Sell gold at 4180.00 to 4190.00 in 3 layers, 0.06 lots in all."
    private val planSummary = Regex(
        """^(?:Buy|Sell) .+? at (market|\d+(?:\.\d+)?)(?: to (\d+(?:\.\d+)?))?(?: in \d+ layers)?, (\d+(?:\.\d+)?) lots?(?: in all)?\.""")

    /**
     * "0.02 lots at 4,185.00" from the engine's own summary of what it placed.
     * Null when some of it did not go on (the summary's lots are then the
     * plan, not what was placed) or the summary is not in the engine's form.
     */
    fun placedFromSummary(summary: String?, digits: Int = 2): String? {
        val s = summary?.trim().orEmpty()
        if (s.isEmpty() || s.contains("did not go on")) return null
        val m = planSummary.find(s) ?: return null
        val volume = m.groupValues[3].toDoubleOrNull() ?: return null
        val at = m.groupValues[1]
        val from = if (at == "market") "market" else price(at.toDouble(), digits)
        val to = m.groupValues[2].toDoubleOrNull()?.let { " to " + price(it, digits) }.orEmpty()
        return "${lots(volume)} at $from$to"
    }

    /**
     * A signal's one status line in plain words: "Copied 0.02 lots at
     * 4,061.20", "Waiting: price is 3.10 from entry", "Skipped: most trades
     * at once reached". [pending] is the signal still waiting for an answer,
     * [fill] what its basket holds on the account now, [now] the live price.
     */
    fun status(r: SignalRecord, pending: CorePending? = null, fill: Fill? = null, now: Double = 0.0, digits: Int = 2): String =
        when (val o = outcome(r)) {
            "placed" -> when {
                fill != null && fill.lots > 0 -> "Copied ${lots(fill.lots)} at ${price(fill.price, digits)}"
                fill != null && fill.resting.isNotEmpty() -> waiting(fill.resting, now, digits) ?: "Waiting to fill"
                r.result["awaiting"]?.jsonPrimitive?.booleanOrNull == true -> "Sent, waiting for broker"
                else -> placedFromSummary(field(r, "summary"), digits)?.let { "Copied $it" } ?: "Copied"
            }
            "queued" -> if (pending == null) "No longer waiting" else pendingStatus(pending.plan, now, digits)
            "ignored" -> skipReason(field(r, "reason"))?.let { "Skipped: $it" } ?: "Skipped"
            "managed" -> "Updated a trade"
            "failed" -> "Failed"
            "withdrawn" -> "Cancelled"
            "uncertain" -> "Not confirmed: check MT5"
            "" -> "Being read"
            else -> o.replace('_', ' ').replaceFirstChar { it.uppercase() }
        }

    /** A signal waiting for your answer: how far price is from its entry, or plainly waiting when it is at market. */
    fun pendingStatus(plan: CorePlan, now: Double, digits: Int = 2): String =
        waiting(plan.legs.map { it.entry }, now, digits) ?: "Waiting for your answer"

    // --- updates: the channel's follow-ups, folded under their call ----------

    /** One call, its edits oldest first, and the channel's follow-ups to it, each with its own edits. */
    data class Thread(val revs: List<SignalRecord>, val updates: List<List<SignalRecord>>)

    private fun key(r: SignalRecord) = r.message.channelId to r.message.messageId

    /**
     * Folds follow-ups under the call they belong to. A follow-up is a reply
     * to the call's message, or an update the engine applied to the call's
     * trade (an unreplied "move SL to BE" goes to the channel's last trade).
     * A reply that is itself a new trade stays a card of its own. [groups]
     * are each message's revisions oldest first, newest message first; the
     * result keeps that order, with each thread's updates oldest first.
     */
    fun threads(groups: List<List<SignalRecord>>): List<Thread> {
        if (groups.isEmpty()) return emptyList()
        val byKey = groups.associateBy { key(it.last()) }
        val byBasket = groups.filter { outcome(it.last()) == "placed" }
            .mapNotNull { g -> basketId(g.last())?.let { it to key(g.last()) } }.toMap()
        fun parentOf(g: List<SignalRecord>): Pair<Long, Long>? {
            val last = g.last()
            val o = outcome(last)
            if (o == "placed" || o == "queued") return null
            last.message.replyTo?.let { reply ->
                val k = last.message.channelId to reply
                if (k != key(last) && byKey.containsKey(k)) return k
            }
            if (o == "managed") basketId(last)?.let { byBasket[it] }?.takeIf { it != key(last) }?.let { return it }
            return null
        }
        val parent = groups.mapNotNull { g -> parentOf(g)?.let { key(g.last()) to it } }.toMap()
        // A follow-up to a follow-up belongs to the call at the top.
        fun root(k: Pair<Long, Long>): Pair<Long, Long> {
            var at = k
            repeat(groups.size) { at = parent[at] ?: return at }
            return at
        }
        val updates = groups.filter { parent.containsKey(key(it.last())) }
            .groupBy { root(key(it.last())) }
            .mapValues { (_, list) -> list.sortedBy { it.first().id } }
        return groups.filter { !parent.containsKey(key(it.last())) }
            .map { Thread(it, updates[key(it.last())].orEmpty()) }
    }

    /** A follow-up's first line as the channel wrote it, cut short for one timeline line. */
    fun said(text: String, max: Int = 60): String {
        val line = text.lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() }.orEmpty()
        return if (line.length <= max) line else line.take(max - 1).trimEnd() + "…"
    }

    /** What the app did about a follow-up, in plain words. */
    fun did(r: SignalRecord): String = when (outcome(r)) {
        "managed" -> field(r, "what")?.trim()?.trimEnd('.')?.ifBlank { null } ?: "Updated the trade"
        "placed" -> "Copied"
        else -> status(r)
    }

    /** "All", then each source once, in the order given. */
    fun sourceChips(names: List<String>): List<String> = listOf("All") + names.map { it.trim() }.filter { it.isNotEmpty() && it != "All" }.distinct()

    // --- levels for the bar ------------------------------------------------

    /**
     * A plan's levels for [LevelBar]: one entry per layer (the bar draws no
     * zone), the stop and each target.
     */
    fun planLevels(plan: CorePlan): List<Rail.Level> =
        levels(plan.legs.map { it.entry }.filter { it > 0 }.map { it to "waiting" }, plan.stop, plan.targets, plan.stopAssumed)

    /** An open basket's levels: its filled entries, its resting orders, the stop and targets it holds now. */
    fun basketLevels(b: SignalBasket, positions: List<CorePosition>, orders: List<CoreOrder>): List<Rail.Level> {
        val t = b.tickets.toSet()
        val entries = positions.filter { it.ticket in t && it.priceOpen > 0 }.map { it.priceOpen to "filled" } +
            orders.filter { it.ticket in t && it.price > 0 }.map { it.price to "waiting" }
        return levels(entries, b.stop, b.targets, false)
    }

    /** A hub call's levels: its entries unless at market, its stop and targets. */
    fun hubLevels(c: HubCall): List<Rail.Level> =
        levels(if (c.market) emptyList() else c.entries.filter { it > 0 }.map { it to "waiting" }, c.stop ?: 0.0, c.targets, false)

    private fun levels(entries: List<Pair<Double, String>>, stop: Double, targets: List<Double>, stopAssumed: Boolean): List<Rail.Level> = buildList {
        entries.forEachIndexed { i, (p, state) ->
            add(Rail.Level(p, Rail.Kind.ENTRY, if (entries.size > 1) "layer ${i + 1}" else "entry", state, Rail.Tone.MUTED))
        }
        if (stop > 0) add(Rail.Level(stop, Rail.Kind.STOP, "stop", if (stopAssumed) "ours" else "", Rail.Tone.DOWN))
        val tps = targets.filter { it > 0 }
        tps.forEachIndexed { i, p -> add(Rail.Level(p, Rail.Kind.TARGET, if (tps.size > 1) "TP${i + 1}" else "target", "", Rail.Tone.UP)) }
    }
}
