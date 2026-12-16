package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import java.util.Locale

/** One step of a channel's take-profit plan: at TP[target], close [closePct] of the original position. */
@Serializable
data class TakeProfitStep(
    val target: Int = 1,
    @SerialName("close_pct") val closePct: Double = 0.0,
    /** "keep" (the ladder as before), "breakeven", or "previous_target". */
    @SerialName("stop_after") val stopAfter: String = "keep",
)

/** The part of a channel's exit policy the rules editor reads and may set. */
@Serializable
data class ChannelExitView(
    @SerialName("broker_target") val brokerTarget: Int = 2,
    @SerialName("stagger_targets") val staggerTargets: Boolean = false,
    /** Move stop to the previous target as TP2, TP3, TP4+ hit (TP2 -> TP1, TP3 -> TP2). */
    val ladder: Boolean = true,
    /** Lock this many pips past entry when TP1 hits (null/0 = flat breakeven). */
    @SerialName("lock_at_first_pips") val lockAtFirstPips: Double? = null,
)

/**
 * How one channel's signals are traded: the take-profit plan and the entry and
 * layering rules. Read out of the channel's own object and written back into
 * it key by key, never through [SignalChannel], which does not model every
 * field the engine keeps and would drop the rest on a save.
 */
@Serializable
data class ChannelRules(
    val id: Long = 0,
    val name: String = "",
    @SerialName("take_profit_plan") val takeProfitPlan: List<TakeProfitStep> = emptyList(),
    /** "near_edge", "middle" or "far_edge": where one layer goes in a zone. */
    @SerialName("zone_entry") val zoneEntry: String = "middle",
    @SerialName("range_layers") val rangeLayers: Int = 1,
    @SerialName("max_layers") val maxLayers: Int = 6,
    @SerialName("ladder_layers") val ladderLayers: Int = 0,
    /** Zero keeps the channel's own spacing. */
    @SerialName("layer_gap_pips") val layerGapPips: Double = 0.0,
    @SerialName("entry_offset_pips") val entryOffsetPips: Double = 0.0,
    /** Per cent of the account one trade idea risks, every layer together, when sized by risk. */
    @SerialName("risk_pct") val riskPct: Double = 0.5,
    /** Lots per 100 of balance; above zero the channel is sized by lot size, and [riskPct] is not used. */
    @SerialName("lots_per_100") val lotsPer100: Double = 0.01,
    /** Sized by lot size: the most one trade idea may risk, per cent of the account. */
    @SerialName("lot_rule_max_risk_pct") val lotRuleMaxRiskPct: Double = 5.0,
    /** Room to breathe: a stop closer than this is moved out to it. Zero keeps the channel's stop. */
    @SerialName("min_stop_pips") val minStopPips: Double = 0.0,
    @SerialName("layer_weights") val layerWeights: List<Double> = emptyList(),
    @SerialName("accept_relayers") val acceptRelayers: Boolean = true,
    /** Optional: a trade too small to split (0.01) closes whole at the plan's first step instead of only moving its stop. */
    @SerialName("close_all_when_too_small") val closeAllWhenTooSmall: Boolean = false,
    val exit: ChannelExitView = ChannelExitView(),
    /** "hold", "trail", or "bank_half_then_trail" once breakeven triggers. */
    @SerialName("after_breakeven") val afterBreakeven: String = "hold",
    @SerialName("trail_pips") val trailPips: Double = 30.0,
    @SerialName("trail_r") val trailR: Double = 0.0,
    /** Read only: false when the channel's brand turned trailing off. Never written by [merge]. */
    @SerialName("trailing_allowed") val trailingAllowed: Boolean = true,
    /** Optional per-channel Smart Reversal Protection (null inherits account default). */
    @SerialName("reversal_guard") val reversalGuard: ReversalGuardRule? = null,
    /** The hours it may open trades, painted on the week grid in UK time ([HoursGrid]); null is every hour. */
    @SerialName("uk_hours") val ukHours: List<Int>? = null,
) {
    /** Sized by risk (a per cent of the account) rather than by a fixed lot size. */
    val sizedByRisk: Boolean get() = lotsPer100 <= 0.0

    /** "Risks 0.5% of the account on each trade idea" / "0.01 lots per 100 of balance, at most 5% at risk". */
    fun sizeLine(): String = if (sizedByRisk) "Risks ${pct(riskPct)}% of the account on each trade idea"
        else "${pct(lotsPer100)} lots per 100 of balance, at most ${pct(lotRuleMaxRiskPct)}% at risk"

    private fun pct(v: Double): String = if (v == Math.floor(v)) v.toLong().toString() else v.toString()

    /** Per cent the steps close in all. */
    val planTotal: Double get() = takeProfitPlan.sumOf { it.closePct }

    /** What is wrong with the plan as typed, or null when the engine will take it. */
    fun problem(): String? {
        var previous = 0
        takeProfitPlan.forEachIndexed { i, s ->
            if (s.target < 1) return "Step ${i + 1}: the target must be TP1 or later"
            if (s.target <= previous) return "Step ${i + 1}: each step must be at a later target than the one before"
            if (s.closePct.isNaN() || s.closePct < 0 || s.closePct > 100) return "Step ${i + 1}: close between 0% and 100%"
            previous = s.target
        }
        if (planTotal > 100.0 + 1e-9) return "The steps close ${fmt(planTotal)}% in all; at most 100%"
        if (takeProfitPlan.isNotEmpty() && exit.staggerTargets) return "This channel closes one layer per target; a plan cannot be used with that"
        if (rangeLayers !in 1..20 || maxLayers !in 1..20) return "Layers must be between 1 and 20"
        if (layerGapPips < 0 || entryOffsetPips < 0) return "Spacing and offset cannot be negative"
        if (minStopPips < 0 || minStopPips.isNaN()) return "The smallest stop cannot be negative"
        if (lotsPer100 < 0 || lotsPer100.isNaN()) return "Lots per 100 cannot be negative"
        if (sizedByRisk && (riskPct.isNaN() || riskPct <= 0 || riskPct > 100)) return "Risk per trade idea is more than 0% and at most 100%"
        if (!sizedByRisk && (lotRuleMaxRiskPct.isNaN() || lotRuleMaxRiskPct <= 0 || lotRuleMaxRiskPct > 100)) return "The most to risk is more than 0% and at most 100%"
        if (layerWeights.any { it <= 0 || it.isNaN() }) return "Every layer size must be more than 0"
        if (trailPips < 0 || trailPips.isNaN() || trailR < 0 || trailR.isNaN()) return "Trail distance cannot be negative"
        if (exit.lockAtFirstPips != null && (exit.lockAtFirstPips < 0 || exit.lockAtFirstPips.isNaN())) return "Profit lock at TP1 cannot be negative"
        ukHours?.let { m ->
            if (m.size != 7) return "Paint the hours for each day"
            if (m.all { it and 0b1_1111 == 0 }) return "Switch on at least one block of hours"
        }
        return null
    }

    /** "50% at TP1, 20% at TP2, rest runs to TP3; stop to breakeven after TP1". */
    fun summary(): String {
        if (exit.staggerTargets) return "One target per layer: the deepest layer closes at TP1, the next at TP2"
        if (takeProfitPlan.isEmpty()) {
            return if (exit.brokerTarget == 0) "No plan: it all runs on the stop" else "No plan: all of it closes at TP${exit.brokerTarget}"
        }
        val shares = takeProfitPlan.filter { it.closePct > 0 }.map { "${fmt(it.closePct)}% at TP${it.target}" }
        val last = takeProfitPlan.maxOf { it.target }
        val rest = when {
            planTotal >= 100.0 - 1e-9 -> null
            exit.brokerTarget == 0 -> "rest runs"
            else -> "rest runs to TP${maxOf(exit.brokerTarget, last + 1)}"
        }
        val stops = takeProfitPlan.mapNotNull { s ->
            when (s.stopAfter) {
                "breakeven" -> "stop to breakeven after TP${s.target}"
                "previous_target" -> if (s.target <= 1) "stop to breakeven after TP1" else "stop to TP${s.target - 1} after TP${s.target}"
                else -> null
            }
        }
        val head = (shares + listOfNotNull(rest)).joinToString(", ").ifEmpty { "Nothing closes early" }
        return if (stops.isEmpty()) head else head + "; " + stops.joinToString(", ")
    }

    /** "Zone: middle, 3 layers, channel's spacing; relayers add layers". */
    fun entrySummary(): String {
        val zone = when (zoneEntry) { "near_edge" -> "near edge"; "far_edge" -> "far edge"; else -> "middle" }
        val layers = if (rangeLayers <= 1) "one entry at the $zone of a zone" else "$rangeLayers layers across a zone"
        val spacing = if (layerGapPips > 0) "${fmt(layerGapPips)}-pip spacing" else "channel's spacing"
        val offset = if (entryOffsetPips > 0) ", ${fmt(entryOffsetPips)} pips better" else ""
        val relayers = if (acceptRelayers) "relayers add layers" else "relayers add nothing"
        return "$layers, $spacing$offset; up to $maxLayers in all; $relayers"
    }

    companion object {
        private val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true; explicitNulls = false }

        fun fmt(v: Double): String =
            if (v == Math.floor(v) && Math.abs(v) < 1e9) v.toLong().toString() else String.format(Locale.UK, "%.1f", v)

        /** One channel's rules, read out of the whole settings document. */
        fun from(settings: JsonObject, id: Long): ChannelRules? =
            SettingsJson.channels(settings).firstOrNull { SettingsJson.idOf(it) == id }?.let { json.decodeFromJsonElement(serializer(), it) }

        /**
         * The whole settings document with this channel's rules written into
         * its own object. Every other key, on this channel and everywhere
         * else, is left exactly as it came.
         */
        fun merge(settings: JsonObject, rules: ChannelRules): JsonObject {
            val edited = json.encodeToJsonElement(serializer(), rules).jsonObject
            val channels = SettingsJson.channels(settings).map { c ->
                if (SettingsJson.idOf(c) != rules.id) return@map c
                val exit = (c["exit"] as? JsonObject ?: JsonObject(emptyMap())).toMutableMap()
                exit["broker_target"] = JsonPrimitive(rules.exit.brokerTarget)
                exit["ladder"] = JsonPrimitive(rules.exit.ladder)
                rules.exit.lockAtFirstPips?.let { pips ->
                    exit["lock_at_first_pips"] = if (pips > 0.0) JsonPrimitive(pips) else JsonNull
                }
                val out = c.toMutableMap()
                for (key in EDITED) edited[key]?.let { out[key] = it }
                if (rules.reversalGuard != null) {
                    edited["reversal_guard"]?.let { out["reversal_guard"] = it }
                } else {
                    out.remove("reversal_guard")
                }
                val hours = rules.ukHours
                if (hours == null) out.remove("uk_hours")
                else out["uk_hours"] = JsonArray(hours.map { JsonPrimitive(it and 0b1_1111) })
                out["exit"] = JsonObject(exit)
                JsonObject(out)
            }
            return JsonObject(settings + ("signal_channels" to JsonArray(channels)))
        }

        private val EDITED = listOf(
            "take_profit_plan", "zone_entry", "range_layers", "max_layers", "ladder_layers",
            "layer_gap_pips", "entry_offset_pips", "layer_weights", "accept_relayers", "min_stop_pips",
            "risk_pct", "lots_per_100", "lot_rule_max_risk_pct", "after_breakeven", "trail_pips", "trail_r",
            "close_all_when_too_small",
        )
    }
}
