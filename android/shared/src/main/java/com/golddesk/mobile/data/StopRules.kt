package com.golddesk.mobile.data

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull

/** What was typed in a number box: 0 when it is blank, null when it cannot be read. "2381,50" is read like "2381.50". */
object TypedNumber {
    fun read(text: String): Double? =
        if (text.isBlank()) 0.0 else text.trim().replace(',', '.').toDoubleOrNull()?.takeIf { it.isFinite() && it >= 0 }
}

/**
 * The trader's own rules that say a trade placed by hand must have a stop.
 * Nothing else asks for one. The engine checks every rule when the order is
 * sent; this only lets the app ask before that. The web app reads the same
 * rules the same way (web/src/trading/rules.ts).
 */
object StopRules {
    /** The rule that asks for a stop on [symbol], in the engine's words, or null. */
    fun forSymbol(book: RulebookView?, symbol: String): String? = book?.rules?.firstOrNull { line ->
        val whenPart = line.rule["when"] as? JsonObject
        val limit = line.rule["limit"] as? JsonObject
        fun word(o: JsonObject?, k: String) = (o?.get(k) as? JsonPrimitive)?.contentOrNull
        val symbols = (whenPart?.get("symbols") as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
        word(whenPart, "event") == "entry" && word(whenPart, "who") != "auto" &&
            word(limit, "metric") == "has_stop" && (limit?.get("value") as? JsonPrimitive)?.doubleOrNull == 0.0 &&
            (symbols.isEmpty() || symbols.any { symbol.startsWith(it, ignoreCase = true) })
    }?.let { it.text.ifBlank { "Every trade carries a stop" } }

    /** What an order form says when [rule] is in force and there is no stop yet. */
    fun ask(rule: String) = "Add a stop. Your rule: ${rule.trim().trimEnd('.')}."
}
