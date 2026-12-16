package com.golddesk.mobile.engine

import com.golddesk.mobile.data.CoreClient
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** One measured vote. The points are the engine's, not the language model's. */
@Serializable
data class DecisionFactor(
    val name: String = "",
    val points: Int = 0,
    val detail: String = "",
)

/** One chart structure mark surfaced by the decision review. */
@Serializable
data class DecisionChartLabel(
    val kind: String = "",
    val text: String = "",
    val price: Double? = null,
)

/** The scored lean. `sends_orders` is always false. */
@Serializable
data class DecisionLean(
    val symbol: String = "",
    val stance: String = "",
    val score: Int = 0,
    val confidence: Int = 0,
    val factors: List<DecisionFactor> = emptyList(),
    val unseen: List<String> = emptyList(),
    val blocks: List<String> = emptyList(),
    val summary: String = "",
    val caution: String = "",
    val sends_orders: Boolean = false,
    val headlines: List<String> = emptyList(),
    val announcements: List<String> = emptyList(),
    val model: String = "untrained",
    val p_buy: Double = 0.0,
    val p_sell: Double = 0.0,
    val p_flat: Double = 0.0,
    val labels: List<DecisionChartLabel> = emptyList(),
)

/** One pass of the review loop. `prompt` and `grammar` are for the on-device model. */
@Serializable
data class DecisionReviewStep(
    val decision: DecisionLean = DecisionLean(),
    val done: Boolean = false,
    val prompt: String = "",
    val grammar: String = "",
    val fallback: String = "accept",
    val fetched: List<String> = emptyList(),
    val asks: List<String> = emptyList(),
)

/**
 * Local market review.
 *
 * The small on-device model may only accept the scored lean or ask the engine
 * to fetch the calendar, Google News headlines, or a fresh high-impact print.
 * The score is computed in the engine from those measurements. The model cannot
 * change a number or send an order. With no model loaded, the engine walks the
 * same gaps itself.
 */
object DecisionReview {
    private val json = Json { ignoreUnknownKeys = true }

    suspend fun run(client: CoreClient, symbol: String, tf: String, modelHandle: Long): DecisionReviewStep {
        if (modelHandle == 0L || !LocalModel.available) {
            return json.decodeFromString(client.decisionReview(symbol, tf, emptyList(), auto = true))
        }
        val replies = mutableListOf<String>()
        var last = DecisionReviewStep()
        repeat(4) {
            last = json.decodeFromString(client.decisionReview(symbol, tf, replies, auto = false))
            if (last.done) return last
            val said = runCatching {
                LocalModel.generate(modelHandle, last.prompt, last.grammar, maxTokens = 16, temperature = 0f)
            }.getOrDefault(last.fallback)
            val line = said.lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() } ?: last.fallback
            replies += line
        }
        return json.decodeFromString(client.decisionReview(symbol, tf, replies, auto = true))
    }
}
