package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.nio.CharBuffer
import java.nio.charset.Charset
import java.security.MessageDigest

/** A recommended setup this phone put on a channel: its [hash] and the keys it set. */
data class AppliedSetup(val hash: String, val setup: JsonObject)

/** What one sync does with one channel's recommended setup. */
sealed interface SetupStep {
    /** Nothing: already on it, the owner moved away from this very one, or dismissed it. */
    object Unchanged : SetupStep

    /** The channel already runs the recommendation: remember that, change nothing. */
    data class Remember(val applied: AppliedSetup) : SetupStep

    /** Untouched since the last recommendation: [settings] has the new one on it. */
    data class Adopt(val settings: JsonObject, val applied: AppliedSetup) : SetupStep

    /** The owner has set the channel up their own way: the new one is only offered. */
    data class Offer(val hash: String, val setup: JsonObject, val changes: List<String>) : SetupStep
}

/**
 * An updated recommended setup reaching channels this phone already has.
 *
 * A channel is taken onto a new recommendation only when it still holds the
 * last one this phone put on it, key for key: then the owner has not changed
 * it and the new one replaces the old. A channel the owner has changed, or one
 * this phone has no record for, is left alone and the new setup is offered.
 * Its id, name and mode are never taken from a setup: Off, Ask me or Auto is
 * the owner's alone, and so is which traders of a channel it follows
 * (`sources`) and each trader's own rules (`source_rules`), both set on the
 * Telegram traders screen. Nor is its sizing (risk, lots, how many trades at once,
 * which symbols): the desk's account is not this phone's, so a
 * recommendation carries the trading rules only.
 *
 * Pure functions over the settings document; the record of what was applied
 * lives in the phone's prefs ([SetupRecords]), because the engine drops keys
 * it does not know from its settings.
 */
object SetupAdoption {
    private val OWN = setOf(
        "id", "name", "mode", "sources", "source_rules",
        "risk_pct", "risk_cap_pct", "lots_per_100", "lot_rule_max_risk_pct", "max_baskets",
        "follow_size_multiple", "symbols", "default_symbol",
    )
    private val json = Json { ignoreUnknownKeys = true }

    /** The setup without the keys a phone keeps for itself: who the channel is, its mode, its traders' rules and its sizing. */
    fun strip(setup: JsonObject): JsonObject = JsonObject(setup.filterKeys { it !in OWN })

    /** The same for the same setup however it was written: key order and 20 against 20.0 do not count. */
    fun hash(setup: JsonObject): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(canonical(strip(setup)).toByteArray(Charsets.UTF_8))
        return digest.joinToString("") { "%02x".format(it) }.take(16)
    }

    internal fun canonical(e: JsonElement): String = when (e) {
        is JsonObject -> e.keys.sorted().joinToString(",", "{", "}") { k -> JsonPrimitive(k).toString() + ":" + canonical(e.getValue(k)) }
        is JsonArray -> e.joinToString(",", "[", "]") { canonical(it) }
        is JsonNull -> "null"
        is JsonPrimitive -> number(e)?.let { d -> if (d == Math.floor(d) && Math.abs(d) < 1e15) d.toLong().toString() else d.toString() } ?: e.toString()
    }

    private fun number(p: JsonPrimitive): Double? = if (p.isString || p is JsonNull) null else p.content.toDoubleOrNull()

    /**
     * Whether the phone's value holds what [setup] sets. A key the phone does
     * not have is no difference: a newer desk engine sends keys an older
     * phone engine has never heard of and drops.
     */
    fun holds(phone: JsonElement, setup: JsonElement): Boolean = when (setup) {
        is JsonObject -> phone is JsonObject && setup.all { (k, v) -> phone[k]?.let { holds(it, v) } ?: true }
        is JsonArray -> phone is JsonArray && phone.size == setup.size && phone.indices.all { holds(phone[it], setup[it]) }
        is JsonPrimitive -> phone is JsonPrimitive && samePrimitive(phone, setup)
    }

    private fun samePrimitive(a: JsonPrimitive, b: JsonPrimitive): Boolean {
        if (a is JsonNull || b is JsonNull) return a is JsonNull && b is JsonNull
        val (x, y) = number(a) to number(b)
        if (x != null && y != null) return x == y
        return a.isString == b.isString && a.content == b.content
    }

    /** The channel's keys under the new setup: what the old one set and the new one does not goes back to the engine's default. */
    fun adopt(channel: JsonObject, old: JsonObject?, new: JsonObject): JsonObject {
        val next = strip(new)
        val dropped = old?.let { strip(it).keys - next.keys }.orEmpty()
        return JsonObject(channel.filterKeys { it !in dropped } + next)
    }

    /**
     * [settings] with each channel read the way the hub says, or null when they
     * already are.
     *
     * Which reader understands a channel's messages is a fact about the channel,
     * not a choice of the owner's, so it is never offered or remembered: it is
     * put right. A phone set up before readers moved to the hub has none, and
     * without one no call carries its trader's tag, so a channel that follows
     * one trader refuses every call. [holds] cannot see it: to that a missing
     * key is no difference.
     *
     * The filter words and names an earlier version garbled ("âœ…" for "✅") are
     * put right with it, or those filters never match.
     */
    fun reading(settings: JsonObject, recommended: Map<Long, JsonObject>): JsonObject? {
        val channels = SettingsJson.channels(settings)
        val next = channels.map { c ->
            val reader = ((recommended[SettingsJson.idOf(c)]?.get("dialect") as? JsonObject)?.get("reader") as? JsonPrimitive)?.takeIf { it.isString }
            val old = c["dialect"] as? JsonObject
            val dialect = (old?.let { ungarble(it) as JsonObject } ?: JsonObject(emptyMap())).let { if (reader == null) it else JsonObject(it + ("reader" to reader)) }
            val name = c["name"]?.let { mapOf("name" to ungarble(it)) }.orEmpty()
            JsonObject(c + name + if (old == null && reader == null) emptyMap() else mapOf("dialect" to dialect))
        }
        return if (next == channels) null else JsonObject(settings + ("signal_channels" to JsonArray(next)))
    }

    private fun ungarble(e: JsonElement): JsonElement = when (e) {
        is JsonObject -> JsonObject(e.mapValues { ungarble(it.value) })
        is JsonArray -> JsonArray(e.map { ungarble(it) })
        is JsonPrimitive -> if (e.isString) JsonPrimitive(ungarble(e.content)) else e
    }

    /** UTF-8 once read as Windows-1252, read back; anything else is returned as it is. */
    internal fun ungarble(s: String): String {
        if (GARBLED.none { it in s }) return s
        val bytes = runCatching { Charset.forName("windows-1252").newEncoder().encode(CharBuffer.wrap(s)) }.getOrNull() ?: return s
        return runCatching { Charsets.UTF_8.newDecoder().decode(bytes).toString() }.getOrDefault(s)
    }

    private val GARBLED = listOf("\u00e2\u20ac", "\u00e2\u0153", "\u00f0\u0178")

    /**
     * One sync's step for channel [id]. [applied] is the last setup this phone
     * put on it, [dismissed] the hash of one the owner said no to.
     */
    fun decide(settings: JsonObject, id: Long, recommended: JsonObject, applied: AppliedSetup?, dismissed: String?): SetupStep {
        val channel = SettingsJson.channels(settings).firstOrNull { SettingsJson.idOf(it) == id } ?: return SetupStep.Unchanged
        val rec = strip(recommended)
        val h = hash(rec)
        if (holds(channel, rec)) return if (applied?.hash == h) SetupStep.Unchanged else SetupStep.Remember(AppliedSetup(h, rec))
        // Put on here and changed since: the owner's choice.
        if (applied?.hash == h) return SetupStep.Unchanged
        if (applied != null && holds(channel, applied.setup)) {
            val next = SettingsJson.channels(settings).map { c -> if (SettingsJson.idOf(c) == id) adopt(c, applied.setup, rec) else c }
            return SetupStep.Adopt(JsonObject(settings + ("signal_channels" to JsonArray(next))), AppliedSetup(h, rec))
        }
        if (dismissed == h) return SetupStep.Unchanged
        return SetupStep.Offer(h, rec, changes(channel, rec))
    }

    /** The record as the prefs keep it, and back; anything unreadable is no record. */
    fun encode(a: AppliedSetup): String = buildJsonObject { put("hash", JsonPrimitive(a.hash)); put("setup", a.setup) }.toString()

    fun decode(raw: String?): AppliedSetup? = raw?.let {
        runCatching {
            val o = json.parseToJsonElement(it).jsonObject
            AppliedSetup(o.getValue("hash").jsonPrimitive.content, o.getValue("setup").jsonObject)
        }.getOrNull()
    }

    // --- What changes, in plain words -------------------------------------

    /** One line per setting the setup would change on this channel: "Breakeven: at +30 pips → at +20 pips". */
    fun changes(channel: JsonObject, setup: JsonObject): List<String> {
        val out = mutableListOf<String>()
        for ((k, v) in strip(setup).entries.sortedBy { ORDER.indexOf(it.key).let { i -> if (i < 0) ORDER.size else i } }) {
            val now = channel[k] ?: continue
            if (holds(now, v)) continue
            if (k == "exit" && now is JsonObject && v is JsonObject) {
                for ((ek, ev) in v) {
                    val en = now[ek] ?: continue
                    if (!holds(en, ev)) out += "${EXIT_LABELS[ek] ?: words(ek)}: ${exitValue(ek, en)} → ${exitValue(ek, ev)}"
                }
                continue
            }
            out += "${LABELS[k] ?: words(k)}: ${value(k, now)} → ${value(k, v)}"
        }
        return out
    }

    private val LABELS = mapOf(
        "take_profit_plan" to "Partial closes",
        "require_stated_stop" to "Calls without a stop",
        "range_layers" to "Entries across a zone",
        "max_layers" to "Most entries in all",
        "ladder_layers" to "Our own entries on a single-price call",
        "layer_gap_pips" to "Gap between entries",
        "layer_weights" to "Lots per entry",
        "entry_offset_pips" to "Entry",
        "offset_moves_stop" to "Stop with a better entry",
        "zone_entry" to "One entry in a zone",
        "breakeven_at_pips" to "Breakeven",
        "breakeven_at_r" to "Breakeven by risk",
        "breakeven_on_total" to "Breakeven counted",
        "after_breakeven" to "After breakeven",
        "trail_pips" to "Trail",
        "trail_r" to "Trail by risk",
        "risk_pct" to "Risk per trade",
        "risk_cap_pct" to "Risk cap per trade",
        "lots_per_100" to "Lots per £100",
        "accept_relayers" to "Relayer messages",
        "max_baskets" to "Trades open at once",
        "pending_ttl_minutes" to "Unfilled orders expire after",
    )

    private val ORDER = LABELS.keys.toList().let { it.take(1) + "exit" + it.drop(1) }

    private val EXIT_LABELS = mapOf(
        "broker_target" to "Take-profit at the broker",
        "lock_at_first_pips" to "At TP1 the stops go to",
        "ladder" to "From TP2 on",
        "bank_total_pips" to "Close everything",
        "stagger_targets" to "One target per entry",
    )

    private fun words(key: String) = key.replace('_', ' ').replaceFirstChar { it.uppercase() }

    private fun num(e: JsonElement): Double? = (e as? JsonPrimitive)?.let { number(it) }

    private fun fmt(d: Double) = ChannelRules.fmt(d)

    private fun bool(e: JsonElement): Boolean? = (e as? JsonPrimitive)?.takeIf { !it.isString }?.content?.toBooleanStrictOrNull()

    private fun value(key: String, e: JsonElement): String {
        val n = num(e)
        val b = bool(e)
        return when (key) {
            "take_profit_plan" -> (e as? JsonArray)?.let { plan ->
                if (plan.isEmpty()) "none" else plan.joinToString(", ") { s ->
                    val o = s.jsonObject
                    val after = when (o["stop_after"]?.jsonPrimitive?.content) { "breakeven" -> " then stop to entry"; "previous_target" -> " then stop to the target before"; else -> "" }
                    "${fmt(num(o["close_pct"] ?: JsonNull) ?: 0.0)}% at TP${o["target"]?.jsonPrimitive?.content}$after"
                }
            }
            "require_stated_stop" -> if (b == true) "skipped" else "taken with the desk's default stop"
            "entry_offset_pips" -> if (n == null || n == 0.0) "at the posted price" else "${fmt(n)} pips better than posted"
            "layer_gap_pips" -> if (n == null || n == 0.0) "the channel's own" else "${fmt(n)} pips"
            "ladder_layers" -> if (n == null || n <= 1.0) "none" else fmt(n)
            "layer_weights" -> (e as? JsonArray)?.let { w -> if (w.isEmpty()) "the same on each" else w.joinToString(" : ") { fmt(num(it) ?: 0.0) } }
            "breakeven_at_pips" -> if (n != null && n >= 100_000) "off" else n?.let { "at +${fmt(it)} pips" }
            "breakeven_at_r", "trail_r" -> if (n == null || n == 0.0) "off" else "${fmt(n)}R"
            "breakeven_on_total" -> if (b == true) "across all entries together" else "per entry"
            "after_breakeven" -> when ((e as? JsonPrimitive)?.content) { "hold" -> "hold the stop there"; "trail" -> "trail the price"; "bank_half_then_trail" -> "bank half, then trail"; else -> null }
            "trail_pips" -> n?.let { "${fmt(it)} pips behind" }
            "risk_pct", "risk_cap_pct" -> n?.let { "${fmt(it)}%" }
            "zone_entry" -> (e as? JsonPrimitive)?.content?.replace('_', ' ')
            "accept_relayers" -> if (b == false) "ignored" else "add entries"
            "pending_ttl_minutes" -> n?.let { "${fmt(it)} minutes" }
            else -> null
        } ?: plain(e)
    }

    private fun exitValue(key: String, e: JsonElement): String {
        val n = num(e)
        val b = bool(e)
        return when (key) {
            "broker_target" -> if (n == null || n == 0.0) "none" else "TP${fmt(n)}"
            "lock_at_first_pips" -> when { e is JsonNull -> "stay where they are"; n == 0.0 -> "the entry price"; n != null -> "the entry +${fmt(n)} pips"; else -> null }
            "ladder" -> if (b == true) "stops step up behind each target" else "stops stay put"
            "bank_total_pips" -> if (e is JsonNull) "at the targets or the stop" else n?.let { "once the entries together are +${fmt(it)} pips" }
            "stagger_targets" -> if (b == true) "on" else "off"
            else -> null
        } ?: plain(e)
    }

    private fun plain(e: JsonElement): String = when {
        e is JsonPrimitive && e.isString -> e.content
        e is JsonPrimitive -> num(e)?.let(::fmt) ?: e.content
        else -> e.toString()
    }
}
