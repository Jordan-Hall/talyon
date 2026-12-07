package com.golddesk.mobile.engine

import com.golddesk.mobile.data.RulebookReading
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull

/** How the on-device model helps with a sentence the keyword reader left unread. */
enum class AssistantMode {
    /** The model (no grammar) rewrites the sentence into the reader's own phrasing; the engine reader then reads that. */
    REWRITE,

    /** The model writes the rule directly, constrained by the grammar. */
    JSON,
}

/**
 * The prompts and the checks around the model's answer. The prompts are
 * constants kept together here so the measured ones from T6a replace them in
 * one edit. Everything the model says goes through the engine's own checks
 * afterwards; nothing here saves a rule.
 */
object AssistantPrompts {
    /**
     * Direct grammar-constrained JSON rules wrote a wrong but valid rule 28% of the
     * time in the T6a spike, so that path stays off and nothing in the UI reaches it.
     */
    const val JSON_MODE_ENABLED = false

    /** Which way the model is used: REWRITE unless [JSON_MODE_ENABLED]. */
    val MODE: AssistantMode = if (JSON_MODE_ENABLED) AssistantMode.JSON else AssistantMode.REWRITE

    /** Said when the model gave nothing the engine could read. */
    const val COULD_NOT_READ = "Couldn't read this one — add it with the form"

    /** Shown beside every proposal, whichever mode made it. */
    const val LABEL = "Read by the on-device assistant — check it"

    /** The metrics a rule can use, as the keyword reader knows them. TODO(T6a): from the measured table. */
    const val METRIC_TABLE = """Rules the app can keep:
- risk per trade as a percent of the account
- loss for the day as a percent of the account
- losses in a row before stopping for the day
- trades per day
- minutes around big news with no trades
- a stop loss on every trade
- hours to hold a trade at most"""

    /** Sentences in the reader's canonical phrasing, each with how a person might say it. TODO(T6a): measured examples. */
    val REWRITE_EXAMPLES: List<Pair<String, String>> = listOf(
        "don't let me lose more than 3 percent in a day" to "Stop me for the day after losing 3% of the account.",
        "after two losers in a row I'm done" to "Stop me for the day after 2 losses in a row.",
        "I should never put more than one percent on a trade" to "Never risk more than 1% a trade.",
        "no more than 5 trades a day" to "No more than 5 trades a day.",
        "stay out for 15 minutes either side of news" to "No trades 15 minutes around big news.",
    )

    /** Direct-rule examples for JSON mode. TODO(T6a): the measured ones, with the grammar's real field names. */
    val JSON_EXAMPLES: List<Pair<String, String>> = emptyList()

    fun rewritePrompt(sentence: String): String = buildString {
        append("Rewrite the sentence as ONE short rule in the exact style of the examples. ")
        append("Keep every number from the sentence. Do not add numbers. If it is not one of these rules, answer: none.\n\n")
        append(METRIC_TABLE).append("\n\n")
        for ((from, to) in REWRITE_EXAMPLES) append("Sentence: ").append(from).append("\nRule: ").append(to).append("\n\n")
        append("Sentence: ").append(clean(sentence)).append("\nRule:")
    }

    fun jsonPrompt(sentence: String): String = buildString {
        append("Write the trading rule in the sentence as one JSON object. Use only these rules:\n")
        append(METRIC_TABLE).append("\n\n")
        for ((from, to) in JSON_EXAMPLES) append("Sentence: ").append(from).append("\nJSON: ").append(to).append("\n\n")
        append("Sentence: ").append(clean(sentence)).append("\nJSON:")
    }

    fun prompt(mode: AssistantMode, sentence: String): String = if (mode == AssistantMode.REWRITE) rewritePrompt(sentence) else jsonPrompt(sentence)

    fun maxTokens(mode: AssistantMode): Int = if (mode == AssistantMode.REWRITE) ModelConfig.MAX_TOKENS_REWRITE else ModelConfig.MAX_TOKENS_JSON

    /** One line, no stray quotes or newlines going into the prompt. */
    private fun clean(s: String): String = s.replace(Regex("\\s+"), " ").trim().take(400)

    /** The first line of a rewrite, or null when the model declined or said nothing. */
    fun rewriteLine(output: String): String? {
        val line = output.trim().lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() } ?: return null
        val bare = line.removePrefix("Rule:").trim().trim('"')
        return bare.takeUnless { it.isEmpty() || it.equals("none", ignoreCase = true) || it.equals("none.", ignoreCase = true) }
    }

    // ---- numbers must come from what the person typed ----------------------

    private val WORDS = mapOf(
        "zero" to 0.0, "one" to 1.0, "two" to 2.0, "three" to 3.0, "four" to 4.0, "five" to 5.0, "six" to 6.0, "seven" to 7.0,
        "eight" to 8.0, "nine" to 9.0, "ten" to 10.0, "eleven" to 11.0, "twelve" to 12.0, "fifteen" to 15.0, "twenty" to 20.0,
        "thirty" to 30.0, "forty" to 40.0, "fifty" to 50.0, "sixty" to 60.0, "half" to 0.5, "once" to 1.0, "twice" to 2.0,
    )

    /** Every number in [text]: digits (with thousands commas, decimals) and the simple number words. */
    fun numbersIn(text: String): Set<Double> {
        val out = mutableSetOf<Double>()
        val t = text.lowercase().replace(Regex("(?<=\\d),(?=\\d{3})"), "")
        for (m in Regex("\\d+(?:\\.\\d+)?").findAll(t)) m.value.toDoubleOrNull()?.let { out += it }
        for (w in Regex("[a-z]+").findAll(t)) WORDS[w.value]?.let { out += it }
        return out
    }

    /** The numbers held as values in a rule (the id and version are not values). 0 is allowed through: "never" and "no" read as 0. */
    fun numbersInRule(rule: JsonObject): List<Double> {
        val out = mutableListOf<Double>()
        fun walk(e: JsonElement, key: String?) {
            when (e) {
                is JsonObject -> e.forEach { (k, v) -> walk(v, k) }
                is JsonArray -> e.forEach { walk(it, key) }
                is JsonPrimitive -> if (!e.isString && key !in SKIPPED_KEYS) e.doubleOrNull?.let { out += it }
                JsonNull -> {}
            }
        }
        walk(rule, null)
        return out
    }

    private val SKIPPED_KEYS = setOf("id", "version", "v", "created_ms", "enabled")

    /** True when every number the rule carries occurs in the ORIGINAL sentence (0 excepted). */
    fun numbersFromSentence(original: String, rule: JsonObject): Boolean {
        val typed = numbersIn(original)
        return numbersInRule(rule).all { n -> n == 0.0 || typed.any { kotlin.math.abs(it - n) < 1e-9 } }
    }

    // ---- proposals --------------------------------------------------------

    /**
     * One rule the model proposed for [sentence]. [text] is the engine's
     * read-back when the engine has read it (REWRITE mode); in JSON mode the
     * engine describes it only once it accepts it, so [text] is null and the
     * app shows [summary].
     */
    data class Proposal(val sentence: String, val rule: JsonObject, val text: String?, val mode: AssistantMode) {
        val label: String get() = LABEL
        val summary: String get() = text ?: ruleSummary(rule)
    }

    fun ruleSummary(rule: JsonObject): String =
        rule.entries.filter { it.key != "id" }.joinToString(", ") { (k, v) -> "$k: ${(v as? JsonPrimitive)?.content ?: v.toString()}" }

    /** Reads the model's JSON answer; null when it is not one JSON object. */
    fun parseRule(output: String): JsonObject? {
        val s = output.trim()
        if (!s.startsWith("{")) return null
        return try { Json.parseToJsonElement(s) as? JsonObject } catch (_: Exception) { null }
    }

    /**
     * Proposals for the sentences the keyword reader left unread. [generate]
     * runs the on-device model on a prompt; [read] is the engine reader
     * (CoreClient.readRulebook). Rules whose numbers are not all in the
     * original sentence are dropped. Never saves anything.
     */
    suspend fun propose(
        mode: AssistantMode,
        unread: List<String>,
        generate: suspend (prompt: String, maxTokens: Int) -> String,
        read: suspend (String) -> RulebookReading,
    ): List<Proposal> {
        val out = mutableListOf<Proposal>()
        for (sentence in unread) {
            val answer = generate(prompt(mode, sentence), maxTokens(mode))
            if (mode == AssistantMode.REWRITE) {
                val line = rewriteLine(answer) ?: continue
                for (r in read(line).rules) {
                    if (numbersFromSentence(sentence, r.rule)) out += Proposal(sentence, r.rule, r.text, mode)
                }
            } else {
                val rule = parseRule(answer) ?: continue
                if (numbersFromSentence(sentence, rule)) out += Proposal(sentence, rule, null, mode)
            }
        }
        return out
    }
}
