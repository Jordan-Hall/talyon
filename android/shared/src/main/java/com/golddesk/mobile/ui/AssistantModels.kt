package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonObject

/**
 * What the engine's assistant reader (gd-core assistant.rs, `POST /assistant/read`) says a request came to.
 * Pure Kotlin: no Android types, so it can be tested on the JVM.
 */
sealed interface AssistantAction {
    data class OpenChart(val symbol: String, val timeframe: String?) : AssistantAction
    data class AddStudy(val study: String) : AssistantAction
    data class RemoveStudy(val study: String) : AssistantAction
    data class DrawLevel(val price: Double) : AssistantAction
    data class MarkPrice(val price: Double) : AssistantAction
    data class SetAlert(val symbol: String?, val price: Double, val above: Boolean?) : AssistantAction
    data object ShowPositions : AssistantAction
    data object ShowHistory : AssistantAction
    data class ReadMarket(val symbol: String?) : AssistantAction
    data class StartRule(val text: String) : AssistantAction
    data class ToggleOverlay(val overlay: String, val show: Boolean) : AssistantAction
    data class StartStrategy(val text: String) : AssistantAction
    data class OpenPine(val prompt: String) : AssistantAction
    /** Every field the request did not give is null, and stays null all the way to the ticket. */
    data class PrepareOrder(
        val buy: Boolean, val symbol: String?, val lots: Double?, val sl: Double?, val tp: Double?, val riskPct: Double?,
    ) : AssistantAction
}

sealed interface AssistantReading {
    /** [words] is the engine's own fixed read-back of the action. */
    data class Action(val action: AssistantAction, val words: String) : AssistantReading
    data class Unknown(val message: String) : AssistantReading
    /** [pending] is the order or alert the engine understood so far: sent back as the context of the next turn. */
    data class Ask(val question: String, val pending: JsonObject? = null) : AssistantReading
}

/** A study the engine named, as the chart's own kinds. */
sealed interface AssistantStudy {
    data class Average(val kind: String, val period: Int) : AssistantStudy
    data class Vwap(val week: Boolean) : AssistantStudy
    data object Bollinger : AssistantStudy
    data class Rsi(val period: Int) : AssistantStudy
    data object Macd : AssistantStudy
    data object Volume : AssistantStudy
}

/** One fact on the confirm bar: what it is, and the number or word shown large. */
data class AssistantFact(val label: String, val value: String)

object AssistantModels {
    const val UNKNOWN_WORDS = "I can't do that yet"

    private val json = Json { ignoreUnknownKeys = true }

    /** The engine's answer as a model. Anything unreadable, or an action this app does not know, is [AssistantReading.Unknown]. */
    fun parse(body: String): AssistantReading {
        val root = runCatching { json.parseToJsonElement(body).jsonObject }.getOrNull() ?: return AssistantReading.Unknown(UNKNOWN_WORDS)
        return when (root.str("reading")) {
            "action" -> {
                val action = root["action"]?.let { it as? JsonObject }?.let(::readAction)
                if (action == null) AssistantReading.Unknown(UNKNOWN_WORDS)
                else AssistantReading.Action(action, root.str("words").orEmpty())
            }
            "ask" -> AssistantReading.Ask(
                root.str("question")?.takeIf { it.isNotBlank() } ?: "Can you say that another way?",
                (root["pending"] as? JsonObject)?.takeIf { it.str("action") != null },
            )
            else -> AssistantReading.Unknown(root.str("message")?.takeIf { it.isNotBlank() } ?: UNKNOWN_WORDS)
        }
    }

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
    private fun JsonObject.num(key: String): Double? = (this[key] as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull?.takeIf { it.isFinite() }
    private fun JsonObject.flag(key: String): Boolean? = (this[key] as? JsonPrimitive)?.takeIf { !it.isString }?.booleanOrNull

    private fun readAction(o: JsonObject): AssistantAction? = when (o.str("action")) {
        "open_chart" -> o.str("symbol")?.let { AssistantAction.OpenChart(it, o.str("timeframe")) }
        "add_study" -> o.str("study")?.let { AssistantAction.AddStudy(it) }
        "remove_study" -> o.str("study")?.let { AssistantAction.RemoveStudy(it) }
        "draw_level" -> o.num("price")?.let { AssistantAction.DrawLevel(it) }
        "mark_price" -> o.num("price")?.let { AssistantAction.MarkPrice(it) }
        "set_alert" -> o.num("price")?.let { AssistantAction.SetAlert(o.str("symbol"), it, o.flag("above")) }
        "show_positions" -> AssistantAction.ShowPositions
        "show_history" -> AssistantAction.ShowHistory
        "read_market" -> AssistantAction.ReadMarket(o.str("symbol"))
        "start_rule" -> o.str("text")?.let { AssistantAction.StartRule(it) }
        "toggle_overlay" -> o.str("overlay")?.let { ov -> AssistantAction.ToggleOverlay(ov, o.flag("show") ?: true) }
        "start_strategy" -> o.str("text")?.let { AssistantAction.StartStrategy(it) }
        "open_pine" -> o.str("prompt")?.let { AssistantAction.OpenPine(it) }
        "prepare_order" -> when (o.str("side")) {
            "buy", "sell" -> AssistantAction.PrepareOrder(
                buy = o.str("side") == "buy", symbol = o.str("symbol"),
                lots = o.num("lots"), sl = o.num("sl"), tp = o.num("tp"), riskPct = o.num("risk_pct"),
            )
            else -> null
        }
        else -> null
    }

    /** "ema:21", "vwap_week", "rsi", "macd"... as the chart's studies; null when the chart cannot draw it. */
    fun study(name: String): AssistantStudy? {
        val kind = name.substringBefore(':')
        val period = name.substringAfter(':', "").takeIf { it.isNotEmpty() }?.toIntOrNull()
        return when (kind) {
            "ema", "sma" -> period?.takeIf { it in 2..500 }?.let { AssistantStudy.Average(kind, it) }
            "vwap" -> AssistantStudy.Vwap(false)
            "vwap_week" -> AssistantStudy.Vwap(true)
            "bollinger" -> AssistantStudy.Bollinger
            "rsi" -> AssistantStudy.Rsi(period?.takeIf { it in 1..500 } ?: 14)
            "macd" -> AssistantStudy.Macd
            "volume" -> AssistantStudy.Volume
            else -> null
        }
    }

    /** A number the way it was said: 0.02, 3950, 1.5. */
    fun num(v: Double): String = java.math.BigDecimal.valueOf(v).stripTrailingZeros().toPlainString()

    /**
     * The one-tap bar can state a whole order only when the request carried a size in lots and a stop. A size by
     * risk percent would need a computed number, so that goes to the ticket, with everything else left empty.
     */
    fun canConfirmInBar(o: AssistantAction.PrepareOrder): Boolean = o.lots != null && o.sl != null && o.riskPct == null

    /**
     * What the bar states, large: side and market, then only the numbers the request gave (size, stop, target)
     * and, when the app could work it out from them, the money at risk. A missing size or stop is never shown as a number.
     */
    fun orderFacts(o: AssistantAction.PrepareOrder, market: String, riskMoney: Double? = null, currency: String = ""): List<AssistantFact> = buildList {
        add(AssistantFact(if (o.buy) "Buy" else "Sell", market))
        o.lots?.let { add(AssistantFact("Size", num(it) + if (it == 1.0) " lot" else " lots")) }
        o.riskPct?.let { add(AssistantFact("Risk", num(it) + "% of equity")) }
        o.sl?.let { add(AssistantFact("Stop", num(it))) }
        o.tp?.let { add(AssistantFact("Target", num(it))) }
        riskMoney?.takeIf { it > 0 && it.isFinite() }?.let {
            add(AssistantFact("Risk in money", Money.format(it, currency)))
        }
    }

    /** The bar's one sentence: exactly what Send will send. */
    fun orderSentence(facts: List<AssistantFact>): String {
        val head = facts.firstOrNull() ?: return ""
        return (head.label + " " + head.value + facts.drop(1).joinToString("") { ", " + it.label.lowercase() + " " + it.value })
    }

    /** The empty fields the ticket opens with, in words. */
    fun missingForOrder(o: AssistantAction.PrepareOrder): List<String> = buildList {
        if (o.lots == null && o.riskPct == null) add("size")
        if (o.sl == null) add("stop")
    }
}
