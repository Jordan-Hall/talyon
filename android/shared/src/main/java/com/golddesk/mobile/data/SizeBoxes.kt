package com.golddesk.mobile.data

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject

/** What the adviser said (gd-core adviser.rs): the verdict, its fixed sentence, and the figures in it. */
@Serializable
data class AdviserDecision(val verdict: String = "", val sentence: String = "", val numbers: Map<String, Double> = emptyMap(), val missing: List<String> = emptyList()) {
    val allowed: Boolean get() = verdict == "ALLOW"
}
@Serializable
data class AdviserAnswer(val decision: AdviserDecision = AdviserDecision(), val empty: List<String> = emptyList())

/**
 * The boxes "how many lots fit my risk" is worked out from. A figure the app does not know is left out, so the person is
 * asked for it: a stand-in would look like a fact and give a confident wrong size.
 */
data class SizeBoxes(val equity: String = "", val riskPct: String = "", val stopPips: String = "", val pipValue: String = "") {
    /** What only the broker can say, sent as it is or not at all. */
    data class Terms(val currency: String = "", val spreadPips: Double? = null, val step: Double? = null, val least: Double? = null, val most: Double? = null)

    fun form(terms: Terms): JsonObject = buildJsonObject {
        put("kind", JsonPrimitive("size"))
        if (terms.currency.isNotBlank()) put("currency", JsonPrimitive(terms.currency))
        put("n", buildJsonObject {
            for ((key, text) in listOf("equity" to equity, "risk_pct" to riskPct, "stop_pips" to stopPips, "pip_value" to pipValue)) put(key, text.takeIf { it.isNotBlank() }?.let(TypedNumber::read)?.let { JsonPrimitive(it) } ?: JsonNull)
            for ((key, value) in listOf("spread_pips" to terms.spreadPips, "step" to terms.step, "min_lots" to terms.least, "max_lots" to terms.most)) if (value != null && value.isFinite() && value >= 0.0) put(key, JsonPrimitive(value))
        })
    }

    companion object {
        private fun plain(v: Double): String = java.math.BigDecimal(v).setScale(5, java.math.RoundingMode.HALF_UP).stripTrailingZeros().toPlainString()

        /** Filled with what is known. [savedRiskPct]: only one they set themselves. [stopDistance]: in price, from an order already being written. */
        fun of(state: CoreState?, symbol: String?, savedRiskPct: Double?, stopDistance: Double? = null): SizeBoxes {
            // A market the broker has not described has no pip value: never the usual one.
            val spec = symbol?.let { state?.specs?.get(it) }?.takeIf { it.tickValue > 0 && it.tickSize > 0 && it.pipSize > 0 }
            return SizeBoxes(
                equity = state?.equity?.takeIf { it > 0 }?.let { java.math.BigDecimal(it).setScale(2, java.math.RoundingMode.DOWN).toPlainString() }.orEmpty(),
                riskPct = savedRiskPct?.takeIf { it > 0 }?.let(::plain).orEmpty(),
                stopPips = if (spec != null && stopDistance != null && stopDistance > 0) plain(stopDistance / spec.pipSize) else "",
                pipValue = spec?.pipValue(1.0)?.let(::plain).orEmpty(),
            )
        }

        fun terms(state: CoreState?, symbol: String?, quote: CoreTick?): Terms {
            val spec = symbol?.let { state?.specs?.get(it) }
            return Terms(
                currency = state?.currency.orEmpty(),
                spreadPips = if (spec != null && quote != null && quote.bid > 0 && quote.ask >= quote.bid && spec.pipSize > 0) (quote.ask - quote.bid) / spec.pipSize else null,
                step = spec?.volumeStep?.takeIf { it > 0 }, least = spec?.volumeMin?.takeIf { it > 0 }, most = spec?.volumeMax?.takeIf { it > 0 },
            )
        }
    }
}
