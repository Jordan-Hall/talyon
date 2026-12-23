package com.golddesk.mobile.hub

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull

/** One thing to ask of the engine. It decides itself whether a change is made at once or waits its 24 hours. */
internal sealed interface RuleOp {
    data class Add(val rule: JsonObject) : RuleOp
    data class Change(val id: String, val rule: JsonObject) : RuleOp
    data class Remove(val id: String) : RuleOp
    data class Cancel(val id: String) : RuleOp
    /** A wait asked for on the other side, taken over with its own dates. [otherwise] is for an engine that can't: null leaves it for later. */
    data class TakeOver(val change: JsonObject, val otherwise: RuleOp?) : RuleOp
}

/**
 * What both sides held after the last sync that worked, and which waiting
 * changes were asked of the engine because of the other side (id to what was
 * asked). Without it nobody can tell "removed there" from "added here".
 */
internal data class RuleBase(val rules: List<JsonObject>, val asked: Map<String, String> = emptyMap()) {
    fun json(): JsonObject = JsonObject(mapOf("rules" to JsonArray(rules), "asked" to JsonObject(asked.mapValues { JsonPrimitive(it.value) })))

    companion object {
        /** Null when nothing usable is kept: then nothing is ever removed. */
        fun parse(raw: String?): RuleBase? {
            val o = raw?.let { runCatching { kotlinx.serialization.json.Json.parseToJsonElement(it) }.getOrNull() } as? JsonObject ?: return null
            val rules = (o["rules"] as? JsonArray)?.map { it as? JsonObject ?: return null } ?: return null
            val asked = (o["asked"] as? JsonObject)?.mapNotNull { (k, v) -> (v as? JsonPrimitive)?.contentOrNull?.let { k to it } }?.toMap().orEmpty()
            return RuleBase(rules, asked)
        }
    }
}

/** A side's rules and the changes waiting on it. */
internal data class RuleBookSide(val rules: List<JsonObject>, val pending: List<JsonObject>)

internal data class RulePlan(
    val ops: List<RuleOp>,
    /** The rules the other side should hold after this, its own copies wherever nothing changed. */
    val rules: List<JsonObject>,
    /** `rulebook_pending` for the other side, or null to leave the key as it is. */
    val pending: JsonArray?,
    val push: Boolean,
    /** What was asked of the engine and is expected to wait there: kept only once the engine says it does. */
    val asked: Map<String, String>,
)

/**
 * The trader's rules, kept the same on the phone's engine and in the saved
 * setup the web uses. Pure: it only says what to do.
 *
 * A rule is only ever taken off or changed here through the engine's own
 * remove and change, so its 24 hours always hold. A side that cannot be read
 * in full is an error before it gets here, never an empty book.
 */
internal object RuleSync {
    const val PENDING_KEY = "rulebook_pending"
    private const val WAIT_MS = 24 * 3_600_000L
    const val REMOVED = "removed"

    class Unreadable(message: String) : IllegalStateException(message)

    fun id(rule: JsonObject): String = (rule["id"] as? JsonPrimitive)?.contentOrNull.orEmpty()
    private fun long(o: JsonObject, key: String): Long = (o[key] as? JsonPrimitive)?.let { it.longOrNull ?: it.doubleOrNull?.toLong() } ?: 0L

    /** Every entry a whole rule, or nothing is touched. */
    fun rules(raw: JsonElement?, where: String): List<JsonObject> {
        val list = raw as? JsonArray ?: throw Unreadable("Your rules $where could not be read, so none were changed.")
        val out = list.map { el ->
            (el as? JsonObject)?.takeIf { it["when"] is JsonObject && it["limit"] is JsonObject && it["action"] != null && it["action"] !is JsonNull }
                ?: throw Unreadable("One of your rules $where could not be read, so none were changed.")
        }
        if (out.map(::id).filter { it.isNotEmpty() }.let { it.size != it.toSet().size }) throw Unreadable("Two of your rules $where share one id, so none were changed.")
        return out
    }

    /** `/rulebook` as the engine answers it: each rule sits under "rule". */
    fun engineBook(raw: JsonObject): RuleBookSide {
        val lines = raw["rules"] as? JsonArray ?: throw Unreadable("Your rules on this phone could not be read, so none were changed.")
        val rules = rules(JsonArray(lines.map { (it as? JsonObject)?.get("rule") ?: it }), "on this phone")
        val pending = when (val p = raw["pending"]) {
            null, JsonNull -> emptyList()
            else -> changes(p) ?: throw Unreadable("The changes waiting on your rules could not be read, so none were changed.")
        }
        return RuleBookSide(rules, pending)
    }

    /** The changes in a waiting list, or null when it is not one this app understands. */
    fun changes(raw: JsonElement?): List<JsonObject>? {
        if (raw == null || raw is JsonNull) return emptyList()
        return (raw as? JsonArray)?.map { el ->
            (el as? JsonObject)?.takeIf { id(it).isNotEmpty() && long(it, "effective_ms") > 0 && (it["to"] == null || it["to"] is JsonNull || it["to"] is JsonObject) } ?: return null
        }
    }

    private val DEFAULTS = mapOf("who" to "all", "window" to "now", "zone" to "fixed", "same_day" to "false", "utc_offset_min" to "0.0")

    /** What a rule says, however it was written down: not when it began, not empty fields, not 2 against 2.0. */
    fun said(rule: JsonObject, withId: Boolean = true): String {
        fun plain(el: JsonElement): String? = when (el) {
            is JsonNull -> null
            is JsonPrimitive -> (if (el.isString) el.content else el.doubleOrNull?.toString() ?: el.content).ifEmpty { null }
            is JsonArray -> el.mapNotNull(::plain).takeIf { it.isNotEmpty() }?.joinToString(",", "[", "]")
            is JsonObject -> el.entries.sortedBy { it.key }.mapNotNull { (k, v) -> plain(v)?.takeIf { DEFAULTS[k] != it }?.let { "$k=$it" } }.joinToString(",", "{", "}")
        }
        return plain(JsonObject(rule.filterKeys { it != "since_ms" && (withId || it != "id") })).orEmpty()
    }

    private fun target(change: JsonObject): String = (change["to"] as? JsonObject)?.let { said(it, withId = false) } ?: REMOVED

    /** Rules by id. One saved without an id takes the id of the same rule on this phone, else stands on its own. */
    private fun byId(rules: List<JsonObject>, local: List<JsonObject>): LinkedHashMap<String, JsonObject> {
        val out = LinkedHashMap<String, JsonObject>()
        for ((i, r) in rules.withIndex()) {
            val key = id(r).ifEmpty { local.firstOrNull { said(it, false) == said(r, false) }?.let(::id).orEmpty().ifEmpty { "?$i" } }
            out[key] = r
        }
        return out
    }

    /** [side] with every wait that is over applied, as the engine and the web do it themselves. */
    fun settled(side: RuleBookSide, now: Long): RuleBookSide {
        val rules = side.rules.toMutableList()
        val (due, waiting) = side.pending.partition { long(it, "effective_ms") <= now }
        for (c in due) {
            val at = rules.indexOfFirst { id(it) == id(c) }.takeIf { it >= 0 } ?: continue
            val to = c["to"] as? JsonObject
            if (to == null) rules.removeAt(at) else rules[at] = JsonObject(to + mapOf("id" to JsonPrimitive(id(c)), "since_ms" to JsonPrimitive(long(c, "effective_ms"))))
        }
        return RuleBookSide(rules, waiting)
    }

    /**
     * [remote] null: nothing has ever been saved there. [remotePending] null:
     * its waiting list could not be understood; it is left exactly as it is.
     */
    fun plan(local: RuleBookSide, remote: List<JsonObject>?, remotePending: List<JsonObject>?, base: RuleBase?, now: Long): RulePlan {
        if (remote == null) return RulePlan(emptyList(), local.rules, null, push = true, asked = emptyMap())
        val there = settled(RuleBookSide(remote, remotePending.orEmpty()), now)
        val here = local.rules.associateBy(::id)
        val far = byId(there.rules, local.rules)
        val last = base?.let { byId(it.rules, local.rules) }
        val localWait = local.pending.associateBy(::id)
        // Waits the other side has already served: settled() applied them, and their dates are the proof.
        val served = remotePending.orEmpty().filter { long(it, "effective_ms") <= now }.associateBy(::id)
        val farWait = there.pending.associateBy(::id).toMutableMap()
        val ops = mutableListOf<RuleOp>()
        val asked = LinkedHashMap<String, String>()
        val keep = LinkedHashMap<String, JsonObject>()
        var calledOff = false

        /**
         * Asks the engine for [to] (null: take it off), once: asked twice, its 24 hours would start again.
         * With the dates of a [wait] asked for elsewhere, that one goes on here instead of a new one starting.
         * [ordinary] false: the engine's own change would be done at once, so without the dates nothing is asked.
         */
        fun ask(key: String, to: JsonObject?, wait: Pair<Long, Long>? = null, ordinary: Boolean = true) {
            val want = to?.let { said(it, false) } ?: REMOVED
            asked[key] = want
            val rule = to?.let { JsonObject(it + ("id" to JsonPrimitive(key))) }
            val waiting = localWait[key]?.takeIf { target(it) == want }
            val plain = (if (rule == null) RuleOp.Remove(key) else RuleOp.Change(key, rule)).takeIf { ordinary && waiting == null }
            // The engine refuses a wait with no start, or one that starts later than now.
            if (wait == null || wait.first !in 1..now) { plain?.let { ops += it }; return }
            val end = maxOf(wait.second, maxOf(wait.first, here[key]?.let { long(it, "since_ms") } ?: 0L) + WAIT_MS)
            if (waiting != null && long(waiting, "effective_ms") <= end) return
            ops += RuleOp.TakeOver(JsonObject(mapOf("id" to JsonPrimitive(key), "to" to (rule ?: JsonNull),
                "requested_ms" to JsonPrimitive(wait.first), "effective_ms" to JsonPrimitive(wait.second))), plain)
        }
        fun dates(change: JsonObject): Pair<Long, Long> = long(change, "requested_ms") to long(change, "effective_ms")

        for (key in far.keys + here.keys) {
            val l = here[key]; val r = far[key]; val b = last?.get(key)
            val sl = l?.let { said(it, false) }; val sr = r?.let { said(it, false) }; val sb = b?.let { said(it, false) }
            val was = base?.asked?.get(key)
            // Asked of the engine for the other side, no longer waiting there and the rule unchanged: called off on this phone.
            val off = was != null && l != null && sl == sb && localWait[key]?.let(::target) != was
            when {
                sl == sr -> {
                    if (r != null) keep[key] = r
                    val waiting = farWait[key]
                    when {
                        l == null -> Unit
                        waiting != null && off && target(waiting) == was -> { farWait.remove(key); calledOff = true }
                        // Asked in the ordinary way of a rule under a day old, it would be done at once.
                        waiting != null -> ask(key, waiting["to"] as? JsonObject, dates(waiting), ordinary = now - long(l, "since_ms") >= WAIT_MS)
                        was != null && localWait[key]?.let(::target) == was -> ops += RuleOp.Cancel(key)
                    }
                }
                last == null -> when {
                    // Never synced before: nobody can say which side is right about a missing rule, so it stays.
                    l == null -> { ops += RuleOp.Add(r!!); keep[key] = r }
                    r == null -> keep[key] = l
                    long(r, "since_ms") > long(l, "since_ms") -> { ask(key, r, served[key]?.let(::dates)); keep[key] = r }
                    else -> keep[key] = l
                }
                // Changed on this phone only, or the other side's change was called off here.
                sr == sb || off && was == (sr ?: REMOVED) -> if (l != null) keep[key] = l
                // Changed on the other side only.
                sl == sb -> {
                    if (l == null) ops += RuleOp.Add(r!!) else {
                        // A later start there means its wait was served there. The same start is an edit in its free day,
                        // and a rule gone with no wait seen proves nothing: both go the ordinary way.
                        val since = r?.let { long(it, "since_ms") } ?: 0L
                        ask(key, r, served[key]?.let(::dates) ?: (since - WAIT_MS to since).takeIf { since > long(l, "since_ms") })
                    }
                    if (r != null) keep[key] = r
                }
                // Both changed. A rule still held on either side is never lost.
                l == null -> { ops += RuleOp.Add(r!!); keep[key] = r }
                r == null -> keep[key] = l
                long(r, "since_ms") >= long(l, "since_ms") -> { ask(key, r, served[key]?.let(::dates)); keep[key] = r }
                else -> keep[key] = l
            }
        }
        fun all(m: Map<String, JsonObject>) = m.mapValues { said(it.value, false) }
        return RulePlan(ops, keep.values.toList(), remotePending?.let { JsonArray(farWait.values.toList()) }, push = calledOff || all(keep) != all(far), asked = asked)
    }
}
