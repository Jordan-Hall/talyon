package com.golddesk.mobile.ui

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

/**
 * The follow-up dialogue for a rule sentence the reader could not read (gd-core clarify.rs,
 * `POST /rulebook/clarify`). The engine says what to ask next; this file only turns its JSON into models and
 * the user's taps into the answers it wants. Pure Kotlin, no Android types: tested on the JVM.
 * Nothing is saved by a step: the rule is added only by the user's tap on the read-back.
 */
data class ClarifyKind(val metric: String, val label: String, val group: String, val likely: Boolean)

data class ClarifyActionChoice(val label: String, val action: JsonElement)

/** One answer to "If I lose again: the same day, or any time?". */
data class ClarifyDayChoice(val label: String, val sameDay: Boolean)

sealed interface ClarifyStep {
    /** Which kind of rule: [options] has every kind, the likely ones first; [otherLabel] opens the form. */
    data class AskKind(val question: String, val options: List<ClarifyKind>, val otherLabel: String) : ClarifyStep
    data class AskValue(val question: String, val unit: String, val min: Double, val max: Double, val choices: List<Double>) : ClarifyStep
    data class AskMarkets(val question: String, val options: List<String>) : ClarifyStep
    data class AskWhen(val question: String) : ClarifyStep
    data class AskWho(val question: String) : ClarifyStep
    data class AskAction(val question: String, val options: List<ClarifyActionChoice>) : ClarifyStep
    /** A rule with steps whose "again" could mean today or any time: the user picks, nothing is guessed. */
    data class AskSameDay(val question: String, val options: List<ClarifyDayChoice>) : ClarifyStep
    /** The rule as the engine built it, and its fixed read-back. The user's tap on "Add this rule" saves it. */
    data class Confirm(val rule: JsonObject, val readBack: String) : ClarifyStep
    data class Refuse(val message: String) : ClarifyStep
}

data class ClarifyHours(val from: String, val to: String, val zone: String)

/** What the user has chosen so far, in the shape the engine reads. Every change is a new value. */
data class ClarifyAnswers(
    val metric: String? = null,
    val value: String? = null,
    val symbols: List<String>? = null,
    val days: List<Int>? = null,
    val hours: ClarifyHours? = null,
    val who: String? = null,
    val action: JsonElement? = null,
    val sameDay: Boolean? = null,
) {
    fun toJson(): JsonObject = buildJsonObject {
        metric?.let { put("metric", it) }
        value?.let { put("value", it) }
        symbols?.let { list -> put("symbols", JsonArray(list.map { JsonPrimitive(it) })) }
        days?.let { list -> put("days", JsonArray(list.map { JsonPrimitive(it) })) }
        hours?.let { h ->
            put("hours", buildJsonObject { put("from", h.from); put("to", h.to); put("zone", h.zone) })
        }
        who?.let { put("who", it) }
        action?.let { put("action", it) }
        sameDay?.let { put("same_day", it) }
    }
}

/** One line of the conversation so far: what was asked and what the user picked or typed. */
data class ClarifyTurn(val question: String, val answer: String)

object ClarifyModels {
    const val OTHER_FALLBACK = "Something else"
    const val FAILED = "That could not be worked out just now. Try again, or add the rule with the form."

    private val json = Json { ignoreUnknownKeys = true }

    /** The engine's next step. Anything unreadable is a refusal with plain words, never a made-up question. */
    fun parse(body: String): ClarifyStep {
        val root = runCatching { json.parseToJsonElement(body).jsonObject }.getOrNull() ?: return ClarifyStep.Refuse(FAILED)
        val question = root.str("question").orEmpty()
        return when (root.str("step")) {
            "ask_kind" -> {
                val options = (root["options"] as? JsonArray).orEmpty().mapNotNull { e ->
                    val o = e as? JsonObject ?: return@mapNotNull null
                    val metric = o.str("metric") ?: return@mapNotNull null
                    ClarifyKind(metric, o.str("label") ?: metric, o.str("group").orEmpty(), (o["likely"] as? JsonPrimitive)?.content == "true")
                }
                if (options.isEmpty()) ClarifyStep.Refuse(FAILED)
                else ClarifyStep.AskKind(question, options, root.str("other_label")?.takeIf { it.isNotBlank() } ?: OTHER_FALLBACK)
            }
            "ask_value" -> {
                val min = root.num("min") ?: return ClarifyStep.Refuse(FAILED)
                val max = root.num("max") ?: return ClarifyStep.Refuse(FAILED)
                val choices = (root["choices"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.doubleOrNull }
                ClarifyStep.AskValue(question, root.str("unit").orEmpty(), min, max, choices)
            }
            "ask_markets" -> ClarifyStep.AskMarkets(question, (root["options"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.content })
            "ask_when" -> ClarifyStep.AskWhen(question)
            "ask_who" -> ClarifyStep.AskWho(question)
            "ask_action" -> {
                val options = (root["options"] as? JsonArray).orEmpty().mapNotNull { e ->
                    val o = e as? JsonObject ?: return@mapNotNull null
                    val action = o["action"] ?: return@mapNotNull null
                    ClarifyActionChoice(o.str("label") ?: actionWords(action), action)
                }
                if (options.isEmpty()) ClarifyStep.Refuse(FAILED) else ClarifyStep.AskAction(question, options)
            }
            "ask_same_day" -> {
                val options = (root["options"] as? JsonArray).orEmpty().mapNotNull { e ->
                    val o = e as? JsonObject ?: return@mapNotNull null
                    val same = (o["same_day"] as? JsonPrimitive)?.booleanOrNull ?: return@mapNotNull null
                    ClarifyDayChoice(o.str("label") ?: if (same) "Same day" else "Any time", same)
                }
                if (options.isEmpty()) ClarifyStep.Refuse(FAILED) else ClarifyStep.AskSameDay(question, options)
            }
            "confirm" -> {
                val rule = root["rule"] as? JsonObject
                val words = root.str("read_back")
                if (rule == null || words.isNullOrBlank()) ClarifyStep.Refuse(FAILED) else ClarifyStep.Confirm(rule, words)
            }
            "refuse" -> ClarifyStep.Refuse(root.str("message")?.takeIf { it.isNotBlank() } ?: FAILED)
            else -> ClarifyStep.Refuse(FAILED)
        }
    }

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
    private fun JsonObject.num(key: String): Double? = (this[key] as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull?.takeIf { it.isFinite() }

    /** The kinds the sentence's own words point at, in the engine's order. */
    fun likely(options: List<ClarifyKind>): List<ClarifyKind> = options.filter { it.likely }

    /** The rest of the kinds under their group headings, in the engine's order, without the likely ones. */
    fun groups(options: List<ClarifyKind>): List<Pair<String, List<ClarifyKind>>> {
        val rest = options.filter { !it.likely }
        return rest.map { it.group }.distinct().map { g -> g to rest.filter { it.group == g } }
    }

    /** Why [text] cannot be sent for this question, or null. The engine checks again; this only saves a round trip. */
    fun valueProblem(step: ClarifyStep.AskValue, text: String): String? {
        val t = text.trim().removeSuffix("%").trim()
        val v = t.toDoubleOrNull() ?: return "Type a number, like ${num(step.min.coerceAtLeast(1.0))}."
        if (!v.isFinite()) return "Type a number."
        if (kotlin.math.abs(v) < step.min || kotlin.math.abs(v) > step.max) return "Use a number from ${num(step.min)} to ${num(step.max)}."
        return null
    }

    fun num(v: Double): String = java.math.BigDecimal.valueOf(v).stripTrailingZeros().toPlainString()

    /** The days on offer, Monday first (1 = Monday .. 7 = Sunday, as the engine counts). */
    val DAYS: List<Pair<String, Int>> = listOf("Mon" to 1, "Tue" to 2, "Wed" to 3, "Thu" to 4, "Fri" to 5, "Sat" to 6, "Sun" to 7)
    val WEEKDAYS: List<Int> = listOf(1, 2, 3, 4, 5)

    /** The clocks hours can be read on: the label and the engine's name. */
    val ZONES: List<Pair<String, String>> = listOf("UTC" to "fixed", "London" to "london", "New York" to "new_york")

    /** Who a rule is for: the label and the engine's name. */
    val WHO: List<Pair<String, String>> = listOf("All my trades" to "all", "Trades I place by hand" to "own", "Signals and strategies" to "auto")

    /** The words for one answer, as the short turns show it. */
    fun daysWords(days: List<Int>): String = when {
        days.isEmpty() -> "Every day"
        days.sorted() == WEEKDAYS -> "Weekdays"
        else -> days.sorted().mapNotNull { d -> DAYS.firstOrNull { it.second == d }?.first }.joinToString(", ")
    }

    fun whenWords(days: List<Int>?, hours: ClarifyHours?): String {
        val parts = mutableListOf<String>()
        if (days != null && (days.isNotEmpty() || hours == null)) parts.add(daysWords(days))
        if (hours != null) parts.add("${hours.from} to ${hours.to} ${ZONES.firstOrNull { z -> z.second == hours.zone }?.first ?: ""}".trim())
        return if (parts.isEmpty()) "Always" else parts.joinToString(", ")
    }

    fun whoWords(who: String): String = WHO.firstOrNull { it.second == who }?.first ?: who

    fun marketsWords(symbols: List<String>): String = if (symbols.isEmpty()) "Every market" else symbols.joinToString(", ")

    /** An action the engine offers, in words, when it sent no label. */
    fun actionWords(action: JsonElement): String = when {
        action is JsonPrimitive && action.content == "refuse" -> "Refuse new trades"
        action is JsonPrimitive && action.content == "stop_for_day" -> "Stop me for the day"
        action is JsonPrimitive && action.content == "close_trades" -> "Close all trades"
        action is JsonObject && action["pause_minutes"] != null -> "Pause for ${(action["pause_minutes"] as? JsonPrimitive)?.content ?: "?"} minutes"
        else -> "Do it"
    }

    /** The conversation so far as short turns: each question with the answer the user gave. */
    fun turns(log: List<ClarifyTurn>): List<String> = log.flatMap { listOf(it.question, "You: ${it.answer}") }
}

/** One line of the assistant conversation: what the user said, or what the engine said back. */
data class AssistantTurn(val fromUser: Boolean, val text: String)

/** The assistant's multi-turn bookkeeping: pure, so it can be tested. */
object AssistantTalk {
    const val MAX_TURNS = 12

    /** What to send with the user's next turn: the pending action of the last answer, only when it was a question. */
    fun contextAfter(reading: AssistantReading): JsonObject? = (reading as? AssistantReading.Ask)?.pending

    /** The engine's words for a reading, for the conversation. */
    fun reply(reading: AssistantReading): String = when (reading) {
        is AssistantReading.Ask -> reading.question
        is AssistantReading.Unknown -> reading.message
        is AssistantReading.Action -> reading.words
    }

    /** The turns after the user said [said] and the engine answered [reading]; the oldest fall away. */
    fun turnsAfter(turns: List<AssistantTurn>, said: String, reading: AssistantReading): List<AssistantTurn> =
        (turns + AssistantTurn(true, said.trim()) + AssistantTurn(false, reply(reading))).takeLast(MAX_TURNS)

    /** The request body for the engine: the text, and the pending action when the last answer was a question. */
    fun body(text: String, context: JsonObject?): JsonObject = buildJsonObject {
        put("text", text)
        if (context != null) put("context", context)
    }
}
