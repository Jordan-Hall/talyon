package com.golddesk.mobile.hub

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** A computer of this member's own whose AI answers their other devices. */
@Serializable
data class OwnComputer(
    val id: Long,
    val name: String,
    @SerialName("expires_ms") val expiresMs: Long = 0,
    val online: Boolean = false,
    val tools: List<OwnComputerTool> = emptyList(),
) {
    val readyTools: List<OwnComputerTool> get() = if (online) tools.filter { it.state == "ready" } else emptyList()
    val ready: OwnComputerTool? get() = readyTools.firstOrNull()

    /** What this computer can do now, or what to do about it. */
    val words: String get() {
        val readyList = readyTools
        val tool = tools.firstOrNull()
        return when {
            !online -> "Not connected. Turn it on and start the computer app."
            readyList.isNotEmpty() -> "Ready with " + readyList.joinToString(", ") { it.name.ifBlank { it.id } } + "."
            tool == null || tools.all { it.state == "missing" } -> "Connected. Install Claude Code, Codex, Gemini, or Ollama on it."
            tools.any { it.state == "signed_out" } -> {
                val signedOut = tools.first { it.state == "signed_out" }
                "Connected. Sign in to ${signedOut.name.ifBlank { signedOut.id }} on it."
            }
            else -> "Connected. It could not tell whether ${tool.name} is signed in."
        }
    }
}

@Serializable
data class OwnComputerTool(
    val id: String,
    val name: String = "",
    val state: String = "",
    val models: List<String> = emptyList(),
    val efforts: List<String> = emptyList(),
)

/** The one command that installs, pairs and starts the computer app, by system, from the brand's own hub (web/src/pages/computers.tsx). */
fun computerInstallCommands(hub: String): List<Pair<String, String>> = listOf(
    "Windows, in PowerShell" to "\$hub='$hub'; irm \"\$hub/pkg/computer/install.ps1\" | iex",
    "Linux, in a terminal" to "curl -fsSL $hub/pkg/computer/install.sh | sh -s -- $hub",
)

@Serializable
data class PairingComputer(val name: String, val os: String = "")

@Serializable
data class ComputerThreads(val threads: List<ComputerThread> = emptyList())

@Serializable
data class ComputerThread(
    val id: String,
    val title: String = "",
    val provider: String = "claude",
    val model: String? = null,
    val running: Boolean = false,
)

@Serializable
data class ComputerNewThread(val id: String)

@Serializable
data class ComputerEvent(
    val seq: Long,
    val kind: String,
    val text: String = "",
    val name: String = "",
    val id: String = "",
    val args: JsonObject = JsonObject(emptyMap()),
    val accepted: Boolean = false,
)

@Serializable
data class ComputerEvents(
    val title: String = "",
    val seq: Long = 0,
    val events: List<ComputerEvent> = emptyList(),
    val live: String = "",
    @SerialName("live_len") val liveLen: Long = 0,
    val running: Boolean = false,
)

/** Something the AI suggested, checked here again: the words come from these fields, never from the AI's own. */
sealed interface Suggestion {
    data class Study(val key: String, val name: String) : Suggestion
    data class Chart(val symbol: String, val timeframe: String) : Suggestion
    data class Level(val symbol: String, val price: Double, val label: String) : Suggestion
    data class Shape(val symbol: String, val zone: Boolean, val price: Double, val price2: Double, val time: Long?, val time2: Long?, val label: String) : Suggestion
    data class Alert(val symbol: String, val price: Double) : Suggestion
    data class Order(val symbol: String, val buy: Boolean, val entry: Double, val stop: Double, val target: Double) : Suggestion
    data class PineScript(val title: String, val source: String, val overlay: Boolean = true) : Suggestion
}

object Suggestions {
    private val TIMEFRAMES = setOf("M1", "M5", "M15", "M30", "H1", "H4", "D1")

    /** [studies]: key to name, as this app offers them. [symbols]: this broker's markets. Null when it cannot be done here. */
    fun read(name: String, args: JsonObject, studies: Map<String, String>, symbols: List<String>): Suggestion? {
        fun word(k: String) = (args[k] as? JsonPrimitive)?.contentOrNull?.trim().orEmpty()
        fun price(k: String) = (args[k] as? JsonPrimitive)?.doubleOrNull?.takeIf { it.isFinite() && it > 0 }
        fun time(k: String) = (args[k] as? JsonPrimitive)?.longOrNull?.takeIf { it in 1..4_102_444_800L }
        fun market(): String? {
            val said = word("symbol").ifEmpty { return null }
            val key = ChartWorkspaceMerge.marketKey(said)
            return symbols.firstOrNull { it.equals(said, ignoreCase = true) }
                ?: symbols.filter { ChartWorkspaceMerge.marketKey(it) == key }.singleOrNull()
        }
        val label = word("label").filterNot(Char::isISOControl).take(60)
        return when (name) {
            "propose_study" -> {
                val said = word("study")
                studies.entries.firstOrNull { it.key.equals(said, true) || it.value.equals(said, true) }?.let { Suggestion.Study(it.key, it.value) }
            }
            "propose_chart" -> Suggestion.Chart(market() ?: return null, word("timeframe").takeIf { it in TIMEFRAMES } ?: return null)
            "propose_drawing" -> {
                val symbol = market() ?: return null
                val p = price("price") ?: return null
                when (word("kind")) {
                    "level" -> Suggestion.Level(symbol, p, label)
                    "zone" -> Suggestion.Shape(symbol, true, p, price("price2") ?: return null, time("time"), time("time2"), label)
                    "trend" -> {
                        val from = time("time") ?: return null
                        val to = time("time2") ?: return null
                        if (from == to) null else Suggestion.Shape(symbol, false, p, price("price2") ?: return null, from, to, label)
                    }
                    else -> null
                }
            }
            "propose_alert" -> Suggestion.Alert(market() ?: return null, price("price") ?: return null)
            "propose_order" -> {
                val symbol = market() ?: return null
                val buy = when (word("side")) { "buy" -> true; "sell" -> false; else -> return null }
                val e = price("entry") ?: return null
                val s = price("stop") ?: return null
                val t = price("target") ?: return null
                if (if (buy) s < e && e < t else t < e && e < s) Suggestion.Order(symbol, buy, e, s, t) else null
            }
            "propose_pine_script" -> {
                val title = word("title").filterNot(Char::isISOControl).take(60).ifEmpty { "AI Pine Script" }
                val source = (args["source"] as? JsonPrimitive)?.contentOrNull?.trim().orEmpty()
                val overlay = (args["overlay"] as? JsonPrimitive)?.contentOrNull?.toBooleanStrictOrNull() ?: true
                if (source.isNotEmpty() && source.length <= 24_000) Suggestion.PineScript(title, source, overlay) else null
            }
            else -> null
        }
    }

    fun words(s: Suggestion, price: (Double) -> String): String = when (s) {
        is Suggestion.Study -> "Add ${s.name} to the chart"
        is Suggestion.Chart -> "Show ${s.symbol} on ${s.timeframe}"
        is Suggestion.Level -> "Draw a level on ${s.symbol} at ${price(s.price)}" + named(s.label)
        is Suggestion.Shape -> "Draw a ${if (s.zone) "zone" else "trend line"} on ${s.symbol} from ${price(s.price)} to ${price(s.price2)}" + named(s.label)
        is Suggestion.Alert -> "Alert when ${s.symbol} reaches ${price(s.price)}"
        is Suggestion.Order -> "${if (s.buy) "Buy" else "Sell"} ${s.symbol} at ${price(s.entry)}, stop ${price(s.stop)}, target ${price(s.target)}"
        is Suggestion.PineScript -> "Add Pine script \"${s.title}\" to the chart (${if (s.overlay) "overlay" else "indicator pane"})"
    }

    private fun named(label: String) = if (label.isEmpty()) "" else ": $label"

    /** The button says what happens. */
    fun action(s: Suggestion): String = when (s) {
        is Suggestion.Study -> "Add it"
        is Suggestion.Chart -> "Show it"
        is Suggestion.Level, is Suggestion.Shape -> "Draw it"
        is Suggestion.Alert -> "Set up the alert"
        is Suggestion.Order -> "Open the order ticket"
        is Suggestion.PineScript -> "Add to chart"
    }

    /** What the computer's AI is shown: this chart and nothing else on the device. Each bar is time, open, high, low, close, volume. */
    fun context(symbol: String, timeframe: String, replay: Boolean, bars: List<DoubleArray>, studies: Map<String, String>, showing: Set<String>): JsonObject = buildJsonObject {
        put("symbol", symbol)
        put("timeframe", timeframe)
        if (replay) put("note", "The trader is replaying past candles; these are not current prices.")
        put("candles_are", "time (unix seconds), open, high, low, close, tick volume; oldest first, and the last one may still be forming")
        put("candles", buildJsonArray {
            for (b in bars) add(JsonArray(listOf(JsonPrimitive(b[0].toLong())) + b.drop(1).map { JsonPrimitive(it) }))
        })
        put("indicators_available", JsonObject(studies.mapValues { JsonPrimitive(it.value) }))
        put("indicators_showing", JsonArray(showing.map { JsonPrimitive(it) }))
    }
}
