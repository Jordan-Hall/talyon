package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject

/*
 * One trader's own rules in a channel where several post: the engine's
 * `source_rules.<tag>` on the channel (gd-core `ChannelConfig`). Every field
 * is optional; a field left out uses the channel's own setting. Written only
 * through [SourceRules.writeOver] and [SettingsJson.channelSourceRules], so a
 * key this app does not model stays on the trader's object as it came.
 */

/** Layers of one call: [count] entries, [spacingPips] apart. */
@Serializable
data class SourceLayers(
    val count: Int? = null,
    @SerialName("spacing_pips") val spacingPips: Double? = null,
)

/** Stop to entry once TP1 prints and/or once the trade is [atPips] ahead. */
@Serializable
data class SourceBreakeven(
    @SerialName("at_tp1") val atTp1: Boolean? = null,
    @SerialName("at_pips") val atPips: Double? = null,
)

/** At TP[target], close [closePct] of the position. */
@Serializable
data class SourcePartial(
    val target: Int = 1,
    @SerialName("close_pct") val closePct: Double = 0.0,
)

/**
 * How the trade is taken off: [partials] at the targets, then the rest by
 * [runner]: "last_target" (rides to the furthest posted target), "ladder"
 * (the same, the stop stepping up behind each target) or "trail" (no target;
 * the stop steps up, then trails [trailPips] behind). Null runner: the
 * channel's own take-profit.
 */
@Serializable
data class SourceExit(
    val partials: List<SourcePartial>? = null,
    val runner: String? = null,
    @SerialName("trail_pips") val trailPips: Double? = null,
)

/** Steps away for [hours] after [losses] losses in a row. */
@Serializable
data class SourceCoolOff(
    val losses: Int? = null,
    val hours: Double? = null,
)

/** Active trading hours in UK (London, BST-aware) time: `[startHour, endHour)`. Supports overnight wrap. */
@Serializable
data class SourceActiveHours(
    @SerialName("start_hour") val startHour: Int,
    @SerialName("end_hour") val endHour: Int,
)

@Serializable
data class SourceRules(
    /** "edge", "middle", "far" or "split" (two limits, one at each edge of the zone). */
    @SerialName("zone_entry") val zoneEntry: String? = null,
    val layers: SourceLayers? = null,
    @SerialName("max_stop_pips") val maxStopPips: Double? = null,
    val breakeven: SourceBreakeven? = null,
    val exit: SourceExit? = null,
    @SerialName("follow_management") val followManagement: Boolean? = null,
    @SerialName("layer_only_when_told") val layerOnlyWhenTold: Boolean? = null,
    @SerialName("cool_off") val coolOff: SourceCoolOff? = null,
    val session: SourceActiveHours? = null,
    @SerialName("max_trades_per_day") val maxTradesPerDay: Int? = null,
    @SerialName("close_worst_first") val closeWorstFirst: Boolean? = null,
    @SerialName("pending_ttl_minutes") val pendingTtlMinutes: Int? = null,
) {
    /** Nothing of its own: the channel's settings throughout. */
    val isEmpty: Boolean get() = this == SourceRules()

    companion object {
        private val reader = Json { ignoreUnknownKeys = true; isLenient = true; coerceInputValues = true }
        private val writer = Json { encodeDefaults = true; explicitNulls = false }

        /** The keys this model owns on a trader's object, and inside each of its objects. */
        private val KEYS = setOf(
            "zone_entry", "layers", "max_stop_pips", "breakeven", "exit",
            "follow_management", "layer_only_when_told", "cool_off",
            "session", "max_trades_per_day", "close_worst_first", "pending_ttl_minutes",
        )
        private val NESTED = mapOf(
            "layers" to setOf("count", "spacing_pips"),
            "breakeven" to setOf("at_tp1", "at_pips"),
            "exit" to setOf("partials", "runner", "trail_pips"),
            "cool_off" to setOf("losses", "hours"),
            "session" to setOf("start_hour", "end_hour"),
        )

        /** One trader's rules as the engine keeps them; null when absent or unreadable. */
        fun read(e: JsonElement?): SourceRules? =
            (e as? JsonObject)?.let { runCatching { reader.decodeFromJsonElement(serializer(), it) }.getOrNull() }

        /** Only the fields set, as the engine reads them. */
        fun encode(r: SourceRules): JsonObject = writer.encodeToJsonElement(serializer(), r).jsonObject

        /**
         * [rules] written over the trader's object as it is now ([old]). Every
         * key this model owns comes from [rules], so a field set back to the
         * channel's goes; every other key, on the object and inside its
         * objects, stays as it came. Null when nothing is left.
         */
        fun writeOver(old: JsonObject?, rules: SourceRules): JsonObject? {
            val fresh = encode(rules)
            val out = LinkedHashMap<String, JsonElement>(old.orEmpty())
            for (k in KEYS) {
                val v = fresh[k]
                if (v == null) { out.remove(k); continue }
                val was = out[k]
                val inner = NESTED[k]
                out[k] = if (inner != null && was is JsonObject && v is JsonObject) JsonObject(was.filterKeys { it !in inner } + v) else v
            }
            return JsonObject(out).takeIf { it.isNotEmpty() }
        }

        /** The trader [source]'s object on channel [id], matched whatever case the tag is in. */
        fun rawFor(settings: JsonObject, id: Long, source: String): JsonObject? {
            val c = SettingsJson.channels(settings).firstOrNull { SettingsJson.idOf(it) == id } ?: return null
            return find(c["source_rules"] as? JsonObject, source)
        }

        /** [source]'s entry in a channel's `source_rules`, whatever case either is in. */
        fun find(all: JsonObject?, source: String): JsonObject? =
            all?.entries?.firstOrNull { it.key.equals(source, ignoreCase = true) }?.value as? JsonObject
    }
}

/**
 * The trader-rules editor's values. A number at 0 and a choice at null mean
 * "the channel's"; the switches stay null until the owner touches them, so a
 * switch drawn off never writes `false` over the channel's own setting.
 */
data class SourceRulesForm(
    /** "edge", "middle", "far", "split", or null for the channel's. */
    val entry: String? = null,
    /** 0: the channel's layers. */
    val layerCount: Int = 0,
    /** 0: the channel's spacing. */
    val layerSpacingPips: Double = 0.0,
    /** 0: the channel's largest stop. */
    val maxStopPips: Double = 0.0,
    val breakevenAtTp1: Boolean? = null,
    /** 0: no breakeven by pips. */
    val breakevenAtPips: Double = 0.0,
    /** 0: nothing closes at TP1. */
    val tp1ClosePct: Double = 0.0,
    /** "last_target", "ladder", "trail", or null for the channel's take-profit. */
    val runner: String? = null,
    val followUpdates: Boolean? = null,
    val layerOnlyWhenTold: Boolean? = null,
    /** 0: never steps away. */
    val coolOffLosses: Int = 0,
    val coolOffHours: Double = 3.0,
    /** -1: no session filter; otherwise 0..23 UK hour. */
    val sessionStartHour: Int = -1,
    /** -1: no session filter; otherwise 1..24 UK hour. */
    val sessionEndHour: Int = -1,
    /** 0: no daily trade cap. */
    val maxTradesPerDay: Int = 0,
    val closeWorstFirst: Boolean? = null,
) {
    /**
     * The rules this form makes, over [base]: what the form does not show (a
     * partial past TP1, the trail distance, how long a limit waits) is kept
     * from [base] as it was.
     */
    fun toRules(base: SourceRules?): SourceRules {
        val b = base ?: SourceRules()
        val later = b.exit?.partials.orEmpty().filter { it.target != 1 }
        val partials = (if (tp1ClosePct > 0) listOf(SourcePartial(1, tp1ClosePct)) else emptyList()) + later
        val trail = b.exit?.trailPips?.takeIf { runner == "trail" }
        val exit = if (partials.isEmpty() && runner == null && trail == null) null
            else SourceExit(partials.sortedBy { it.target }.ifEmpty { null }, runner, trail)
        val session = if (sessionStartHour >= 0 && sessionEndHour >= 0) SourceActiveHours(sessionStartHour, sessionEndHour) else null
        return b.copy(
            zoneEntry = entry,
            layers = if (layerCount > 0) SourceLayers(layerCount, layerSpacingPips.takeIf { it > 0 }) else null,
            maxStopPips = maxStopPips.takeIf { it > 0 },
            breakeven = if (breakevenAtTp1 == null && breakevenAtPips <= 0) null else SourceBreakeven(breakevenAtTp1, breakevenAtPips.takeIf { it > 0 }),
            exit = exit,
            followManagement = followUpdates,
            layerOnlyWhenTold = layerOnlyWhenTold,
            coolOff = if (coolOffLosses > 0) SourceCoolOff(coolOffLosses, coolOffHours) else null,
            session = session,
            maxTradesPerDay = maxTradesPerDay.takeIf { it > 0 },
            closeWorstFirst = closeWorstFirst,
        )
    }

    /** What the engine would refuse, in words, or null when it will take it. Checked over [base] as [toRules] builds it. */
    fun problem(base: SourceRules?): String? {
        val nums = listOf(layerSpacingPips, maxStopPips, breakevenAtPips, tp1ClosePct, coolOffHours)
        if (nums.any { it.isNaN() || it.isInfinite() }) return "Every number must be a number"
        if (layerCount < 0 || layerCount > 20) return "Layers must be between 1 and 20 (0 uses the channel's)"
        if (layerSpacingPips < 0) return "Layer spacing cannot be negative"
        if (maxStopPips < 0) return "The largest stop cannot be negative"
        if (breakevenAtPips < 0) return "Breakeven pips cannot be negative"
        if (tp1ClosePct < 0 || tp1ClosePct > 100) return "Close between 0% and 100% at TP1"
        val partials = toRules(base).exit?.partials.orEmpty()
        val total = partials.sumOf { it.closePct }
        if (total > 100.0 + 1e-9) return "The partials close ${ChannelRules.fmt(total)}% in all; at most 100%"
        if (partials.zipWithNext().any { (a, b) -> b.target <= a.target }) return "Each partial must be at a later target than the one before"
        if (coolOffLosses < 0) return "Losses in a row cannot be negative"
        if (coolOffLosses > 0 && (coolOffHours <= 0 || coolOffHours > 168)) return "Hours away must be more than 0 and at most 168 (a week)"
        if ((sessionStartHour >= 0) != (sessionEndHour >= 0)) return "Set both session start and end hours (or clear both)"
        if (sessionStartHour >= 0 && (sessionStartHour >= 24 || sessionEndHour !in 1..24 || sessionStartHour == sessionEndHour)) {
            return "Session hours must be 0–23 start, 1–24 end, and not equal"
        }
        if (maxTradesPerDay < 0 || maxTradesPerDay > 100) return "Max trades/day must be between 1 and 100 (0 = no cap)"
        return null
    }

    companion object {
        /** The form showing [rules] as they are. */
        fun from(rules: SourceRules?): SourceRulesForm {
            val r = rules ?: SourceRules()
            return SourceRulesForm(
                entry = r.zoneEntry,
                layerCount = r.layers?.count ?: 0,
                layerSpacingPips = r.layers?.spacingPips ?: 0.0,
                maxStopPips = r.maxStopPips ?: 0.0,
                breakevenAtTp1 = r.breakeven?.atTp1,
                breakevenAtPips = r.breakeven?.atPips ?: 0.0,
                tp1ClosePct = r.exit?.partials.orEmpty().firstOrNull { it.target == 1 }?.closePct ?: 0.0,
                runner = r.exit?.runner,
                followUpdates = r.followManagement,
                layerOnlyWhenTold = r.layerOnlyWhenTold,
                coolOffLosses = r.coolOff?.losses ?: 0,
                coolOffHours = r.coolOff?.hours ?: 3.0,
                sessionStartHour = r.session?.startHour ?: -1,
                sessionEndHour = r.session?.endHour ?: -1,
                maxTradesPerDay = r.maxTradesPerDay ?: 0,
                closeWorstFirst = r.closeWorstFirst,
            )
        }
    }
}

/** A trader's rules in plain words, for the Telegram traders sheet. */
object SourceRuleWords {
    const val CHANNELS = "Uses the channel's trading rules"

    private fun n(v: Double): String = ChannelRules.fmt(v)

    fun entry(zone: String): String = when (zone) {
        "split" -> "Two limits, one at each edge of the zone"
        "edge", "near_edge" -> "Limit at the near edge of the zone"
        "far", "far_edge" -> "Limit at the far edge of the zone"
        else -> "Limit at the middle of the zone"
    }

    /** "4 layers, 10 pips apart"; one layer is one entry. */
    fun layers(l: SourceLayers): String? {
        val count = l.count ?: return null
        if (count <= 1) return "One entry"
        val gap = l.spacingPips?.takeIf { it > 0 }?.let { "${n(it)} pips apart" } ?: "the channel's spacing"
        return "$count layers, $gap"
    }

    fun breakeven(b: SourceBreakeven): String? {
        val tp1 = b.atTp1 == true
        val pips = b.atPips?.takeIf { it > 0 }?.let { "+${n(it)} pips" }
        return when {
            tp1 && pips != null -> "Breakeven at TP1 or $pips"
            tp1 -> "Breakeven at TP1"
            pips != null -> "Breakeven at $pips"
            else -> null
        }
    }

    /** What happens to what is left after the partials. */
    fun runner(r: String?, trailPips: Double?): String? = when (r) {
        "last_target" -> "rides to the last target"
        "ladder" -> "rides to the last target, the stop stepping up behind each target"
        "trail" -> "has no target: the stop steps up behind each target, then trails" + (trailPips?.takeIf { it > 0 }?.let { " ${n(it)} pips behind" } ?: "")
        else -> null
    }

    /** "Half off at TP1, the rest rides to the last target". */
    fun exit(x: SourceExit): String? {
        val parts = x.partials.orEmpty().filter { it.closePct > 0 }
        val run = runner(x.runner, x.trailPips)
        if (parts.isEmpty()) return run?.let { "The trade $it" }
        val shares = parts.mapIndexed { i, p ->
            val share = if (p.closePct == 50.0) "Half" else "${n(p.closePct)}%"
            when {
                i == 0 && share == "Half" -> "Half off at TP${p.target}"
                i == 0 -> "$share off at TP${p.target}"
                share == "Half" -> "half at TP${p.target}"
                else -> "$share at TP${p.target}"
            }
        }
        val total = parts.sumOf { it.closePct }
        val rest = when {
            total >= 100.0 - 1e-9 -> null
            run != null -> "the rest $run"
            else -> "the rest by the channel's take-profit plan"
        }
        return (shares + listOfNotNull(rest)).joinToString(", ")
    }

    /** "3 h", "1.5 h". */
    fun hours(h: Double): String = "${n(h)} h"

    /** "24 h", "90 min". */
    fun minutes(m: Int): String = if (m >= 60 && m % 60 == 0) "${m / 60} h" else "$m min"

    /** "Active 08:00–17:00 UK" / "Active 07:00–04:00 UK". */
    fun session(s: SourceActiveHours): String =
        String.format(java.util.Locale.UK, "Active %02d:00–%02d:00 UK", s.startHour, s.endHour % 24)

    /**
     * One trader's rules, most important first, joined by " · ": entry,
     * layers, the largest stop, breakeven, how it is taken off, his updates,
     * session window, daily cap, worst-first partial close, cool-off and how long a limit waits.
     */
    fun summary(r: SourceRules?): String {
        if (r == null || r.isEmpty) return CHANNELS
        val parts = listOfNotNull(
            r.zoneEntry?.let { entry(it) },
            r.layers?.let { layers(it) },
            if (r.layerOnlyWhenTold == true) "One entry; a second only when he says to layer" else null,
            r.maxStopPips?.takeIf { it > 0 }?.let { "Stop ${n(it)} pips at most" },
            r.breakeven?.let { breakeven(it) },
            r.exit?.let { exit(it) },
            when (r.followManagement) { true -> "Follows his updates"; false -> "Ignores his updates"; null -> null },
            r.session?.let { session(it) },
            r.maxTradesPerDay?.takeIf { it > 0 }?.let { "At most $it trades/day" },
            if (r.closeWorstFirst == true) "Closes worst entries first" else null,
            r.coolOff?.let { c ->
                val losses = c.losses ?: return@let null
                val hours = c.hours ?: return@let null
                "Steps away ${hours(hours)} after " + if (losses == 1) "a loss" else "$losses losses in a row"
            },
            r.pendingTtlMinutes?.takeIf { it > 0 }?.let { "An unfilled limit waits ${minutes(it)}" },
        )
        return parts.joinToString(" · ").ifEmpty { CHANNELS }
    }

    fun runnerChoice(r: String?): String = when (r) {
        "last_target" -> "Last target"
        "ladder" -> "Ladder"
        "trail" -> "Trail"
        else -> "The channel's"
    }

    fun runnerMeaning(r: String?): String = when (r) {
        "last_target" -> "What is left rides to the furthest target he posted."
        "ladder" -> "What is left rides to the furthest target, the stop stepping up behind each target."
        "trail" -> "No target on what is left: the stop steps up behind each target, then trails."
        else -> "What is left is taken off by the channel's own take-profit plan."
    }

    fun entryChoice(e: String?): String = when (e) {
        "edge" -> "Near edge"
        "middle" -> "Middle"
        "far" -> "Far edge"
        "split" -> "Both edges"
        else -> "The channel's"
    }
}
