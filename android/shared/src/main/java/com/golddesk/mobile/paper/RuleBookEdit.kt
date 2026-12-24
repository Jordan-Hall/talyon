package com.golddesk.mobile.paper

import com.golddesk.mobile.data.RuleMetric
import com.golddesk.mobile.hub.RuleBookSide
import com.golddesk.mobile.hub.RuleOp
import com.golddesk.mobile.hub.RuleSync
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull
import java.util.UUID

/**
 * Changing a paper account's own rules, exactly as the engine changes an MT5
 * account's (talyon-core rulebook.rs): a new rule is in force at once and free
 * to change for 24 hours; after that a change or a removal waits 24 hours.
 * Pure: it is given the book and the time, and answers the book after.
 */
internal object RuleBookEdit {
    const val WAIT_MS = 24 * 3_600_000L
    private const val MOST_LINKS = 5
    const val NO_RULE = "There is no rule with that id."

    fun since(rule: JsonObject): Long = long(rule, "since_ms")
    fun long(o: JsonObject, key: String): Long = (o[key] as? JsonPrimitive)?.let { it.longOrNull ?: it.doubleOrNull?.toLong() } ?: 0L

    /** [rule] with a number of its own, made once: asked again after a lost answer, it is still the same rule. */
    fun named(rule: JsonObject): JsonObject = if (RuleSync.id(rule).isNotEmpty()) rule
        else JsonObject(rule + ("id" to JsonPrimitive("r" + UUID.randomUUID().toString().replace("-", "").take(6))))

    fun apply(side: RuleBookSide, op: RuleOp, now: Long): RuleBookSide {
        fun at(id: String) = side.rules.indexOfFirst { RuleSync.id(it) == id }.also { if (it < 0) throw PaperRefused(NO_RULE) }
        fun with(rule: JsonObject, id: String, since: Long) = JsonObject(rule + mapOf("id" to JsonPrimitive(id), "since_ms" to JsonPrimitive(since)))
        fun rest(id: String) = side.pending.filter { RuleSync.id(it) != id }
        fun waits(id: String, to: JsonObject?) = side.copy(pending = rest(id) + JsonObject(mapOf(
            "id" to JsonPrimitive(id), "to" to (to ?: JsonNull), "requested_ms" to JsonPrimitive(now), "effective_ms" to JsonPrimitive(now + WAIT_MS))))
        fun check(rule: JsonObject) = problem(rule)?.let { throw PaperRefused(it) }
        return when (op) {
            is RuleOp.Add -> {
                check(op.rule)
                val rule = named(op.rule)
                if (side.rules.any { RuleSync.id(it) == RuleSync.id(rule) }) throw PaperRefused("There is already a rule with that id.")
                side.copy(rules = side.rules + with(rule, RuleSync.id(rule), now))
            }
            is RuleOp.Change -> {
                val i = at(op.id); check(op.rule)
                val began = since(side.rules[i])
                if (now - began < WAIT_MS) RuleBookSide(side.rules.toMutableList().also { it[i] = with(op.rule, op.id, began) }, rest(op.id))
                else waits(op.id, with(op.rule, op.id, 0L))
            }
            is RuleOp.Remove -> {
                val i = at(op.id)
                if (now - since(side.rules[i]) < WAIT_MS) RuleBookSide(side.rules.filterIndexed { n, _ -> n != i }, rest(op.id)) else waits(op.id, null)
            }
            is RuleOp.Cancel -> side.copy(pending = rest(op.id))
            is RuleOp.TakeOver -> throw PaperRefused("That isn't available on a paper account.")
        }
    }

    /** Whether [side] already holds what [op] asks for: an answer that was lost was then a yes. */
    fun done(side: RuleBookSide, op: RuleOp): Boolean {
        fun rule(id: String) = side.rules.firstOrNull { RuleSync.id(it) == id }
        fun waiting(id: String) = side.pending.firstOrNull { RuleSync.id(it) == id }
        fun says(a: JsonObject?, b: JsonObject) = a != null && RuleSync.said(a, withId = false) == RuleSync.said(b, withId = false)
        return when (op) {
            is RuleOp.Add -> says(rule(RuleSync.id(op.rule)), op.rule)
            is RuleOp.Change -> waiting(op.id).let { w -> if (w == null) says(rule(op.id), op.rule) else says(w["to"] as? JsonObject, op.rule) }
            is RuleOp.Remove -> rule(op.id) == null || waiting(op.id)?.let { it["to"] !is JsonObject } == true
            is RuleOp.Cancel -> waiting(op.id) == null
            is RuleOp.TakeOver -> false
        }
    }

    /** Why this rule can't be kept, in the engine's own words (rulebook.rs `validate`), or null. */
    fun problem(rule: JsonObject): String? {
        val r = try { TradeRule.read(rule) } catch (_: RuleUnread) { return "That rule could not be read, so it was not saved." }
        if ((rule["note"] as? JsonPrimitive)?.contentOrNull.orEmpty().let { it.codePointCount(0, it.length) } > 200) return "The note is too long: 200 characters at most."
        if (r.symbols.size > 10) return "A rule can name at most 10 markets."
        if (r.symbols.any { it.isBlank() }) return "A market name is empty."
        if (r.days.any { it !in 1..7 }) return "Days run from 1 (Monday) to 7 (Sunday)."
        r.hours?.let { h ->
            if (h.from !in 0..1439 || h.to !in 0..1439) return "Hours must be within the day, 00:00 to 23:59."
            if (h.from == h.to) return "The hours must start and end at different times."
            if (h.offsetMin !in -1440..1440) return "The time zone is out of range."
        }
        val m = RuleMetric.byKey(r.measure.key) ?: return "That rule could not be read, so it was not saved."
        if (m.event != r.moment.key) return "That measure cannot be used at this moment of a trade."
        if (m.op != r.op) return "That measure is not compared that way."
        if (r.value < m.least || r.value > m.most) return "The value must be between ${RuleCheck.num(m.least)} and ${RuleCheck.num(m.most)}${if (m.unit.isEmpty()) "" else " (${m.unit})"}."
        if (r.measure == Measure.WITH_TREND && r.value !in setOf(1.0, 4.0, 24.0)) return "The trend chart must be 1, 4 or 24 hours."
        if (m.yesNo) {
            if (r.value != 0.0 && r.value != 1.0) return "This value must be 0 or 1."
            if (r.measure != Measure.HAS_STOP && r.value != 1.0) return "This value must be 1."
        }
        if (r.action == RuleAction.CloseTrades && r.moment != RuleMoment.HOLDING) return "Closing trades only works on rules about trades being held."
        if (badPause(r.action)) return PAUSE
        return steps(r)
    }

    private const val PAUSE = "A pause is 1 to 1,440 minutes."
    private fun badPause(a: RuleAction) = a is RuleAction.Pause && a.minutes !in 1..1440

    /** Each later step must be able to happen after the one above it. */
    private fun steps(r: TradeRule): String? {
        if (r.then.isEmpty()) return null
        if (r.then.size + 1 > MOST_LINKS) return "A rule can have at most $MOST_LINKS steps."
        if (r.measure !in setOf(Measure.LOSSES_DAY, Measure.LOSS_STREAK, Measure.DAY_PNL_PCT, Measure.WEEK_PNL_PCT, Measure.DRAWDOWN_PCT)) return "Only a rule about losses or the day's result can have steps after it."
        var lowest = r.value.takeIf { r.measure == Measure.DAY_PNL_PCT }
        var above = r.action
        for ((i, s) in r.then.withIndex()) {
            val n = i + 2
            if (above == RuleAction.CloseTrades) return "Step $n can never happen: nothing comes after closing all trades."
            if (above == RuleAction.StopForDay && s.action != RuleAction.CloseTrades) return "Step $n can never happen: trading has already stopped for the day. Only closing trades can come after that."
            if (s.action == RuleAction.Refuse) return "Step $n needs an action: pause, stop for the day, or close all trades."
            if (badPause(s.action)) return PAUSE
            when (s.measure) {
                null -> if (s.action != RuleAction.CloseTrades) return "Step $n needs something to happen first, such as 1 more loss."
                Measure.LOSSES_DAY -> if (s.value % 1.0 != 0.0 || s.value !in 1.0..10.0) return "Step $n: more losses must be a whole number from 1 to 10."
                else -> {
                    if (!(s.value < 0.0 && s.value >= -100.0)) return "Step $n: the day's loss must be between 0% and 100%."
                    if (lowest != null && s.value + 1e-9 >= lowest) return "Step $n can never happen after the step above: the day must be down more than ${RuleCheck.num(-lowest)}% for it."
                    lowest = s.value
                }
            }
            above = s.action
        }
        return null
    }
}
