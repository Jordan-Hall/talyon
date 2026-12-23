package com.golddesk.mobile.chart

import com.golddesk.mobile.data.StudyInfoDto
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull

/** One thing that can be set on a study, as it is set now. [options] is for a choice of words. */
data class StudyField(val name: String, val label: String, val value: JsonPrimitive, val fraction: Boolean, val options: List<String> = emptyList()) {
    val onOff: Boolean get() = !value.isString && value.booleanOrNull != null
}

/** Whose numbers a settings sheet changes: a study, and the length in its saved name when it has one there. */
data class StudyTarget(val key: String, val period: Int? = null) {
    val id: String get() = PREFIX + key + (period?.let { ":$it" } ?: "")

    companion object {
        private const val PREFIX = "values:"
        fun parse(id: String): StudyTarget? = id.takeIf { it.startsWith(PREFIX) }?.removePrefix(PREFIX)?.split(':')?.let { StudyTarget(it[0], it.getOrNull(1)?.toIntOrNull()) }
    }
}

/**
 * What each study is set to, as every app saves it (`chart_study_settings`, web
 * studySettings.ts): {"mfi":{"period":5}}, holding only what is not the usual.
 * The object is kept as it came, so what this app does not know is never lost.
 */
object StudyValues {
    const val BOLLINGER = "bollinger"
    private fun numbers(vararg v: Pair<String, Number>) = JsonObject(v.associate { (k, n) -> k to JsonPrimitive(n) })

    /** The studies this app draws itself, with their usual settings. */
    private val OWN = mapOf(
        BOLLINGER to numbers("period" to 20, "deviations" to 2),
        SubChart.RSI to numbers("period" to 14),
        SubChart.MACD to numbers("fast" to 12, "slow" to 26, "signal" to 9),
        SubChart.ATR to numbers("period" to 14),
    )
    /** The ones whose length is part of their saved name (`bb:20`, `rsi:7`): there it wins. */
    private val NAMED = setOf(BOLLINGER, SubChart.RSI, SubChart.ATR)

    private val WORDS = mapOf(
        "period" to "Length, in candles", "multiplier" to "Distance, in ATRs", "deviations" to "Width, in deviations", "step" to "Step", "max_step" to "Largest step",
        "fast" to "Fast length", "slow" to "Slow length", "signal" to "Signal length", "tenkan" to "Conversion line", "kijun" to "Base line", "senkou_b" to "Second cloud line",
        "bb_period" to "Bollinger length", "bb_mult" to "Bollinger width", "kc_period" to "Keltner length", "kc_mult" to "Keltner width",
        "k_period" to "Length, in candles", "d_period" to "Signal length", "smooth" to "Smoothing", "rsi_period" to "RSI length", "stoch_period" to "Stochastic length",
        "k_smooth" to "Smoothing", "d_smooth" to "Signal smoothing", "width" to "Candles each side of a turn", "tolerance" to "How close counts as equal, in ATRs",
        "mode" to "How they are worked out", "weekly" to "Weekly instead of daily",
    )
    private val CHOICES = mapOf("mode" to listOf("classic", "fibonacci", "camarilla"))
    /** Fractions; every other number counts candles. */
    private val FRACTIONS = setOf("multiplier", "deviations", "step", "max_step", "bb_mult", "kc_mult", "tolerance")

    fun parse(raw: String): JsonObject = ChartBoxStore.element(raw) as? JsonObject ?: JsonObject(emptyMap())

    fun of(all: JsonObject, key: String): JsonObject = all[key] as? JsonObject ?: JsonObject(emptyMap())

    /** A study's usual settings: this app's own, else the engine's from its catalogue; null when neither knows it. */
    fun specOf(key: String, catalogue: List<StudyInfoDto>): JsonObject? = OWN[key] ?: catalogue.firstOrNull { it.key == key }?.spec

    /** [value] when this setting can take it, or null. */
    private fun usable(name: String, usual: JsonElement, value: JsonElement?): JsonPrimitive? {
        if (usual !is JsonPrimitive || value !is JsonPrimitive || usual.isString != value.isString) return null
        if (usual.isString) return value.takeIf { it.content in CHOICES[name].orEmpty() }
        if (usual.booleanOrNull != null) return value.takeIf { it.booleanOrNull != null }
        val v = value.doubleOrNull?.takeIf { usual.doubleOrNull != null && it.isFinite() && it > 0 } ?: return null
        return if (name in FRACTIONS) value.takeIf { v <= 100 } else JsonPrimitive(v.toInt()).takeIf { v % 1.0 == 0.0 && v <= 500 }
    }

    private fun same(a: JsonElement?, b: JsonElement?): Boolean = a == b ||
        a is JsonPrimitive && b is JsonPrimitive && !a.isString && !b.isString && a.doubleOrNull != null && a.doubleOrNull == b.doubleOrNull

    /** [spec] with the member's own numbers in it; one that can't be used stays at its usual. */
    fun with(spec: JsonObject, own: JsonObject): JsonObject =
        JsonObject(spec.mapValues { (name, usual) -> if (name == "kind") usual else usable(name, usual, own[name]) ?: usual })

    /** What is set for [t], the length in its saved name first. */
    fun own(all: JsonObject, t: StudyTarget): JsonObject =
        of(all, t.key).let { if (t.period != null && t.key in NAMED) JsonObject(it + ("period" to JsonPrimitive(t.period))) else it }

    fun fields(spec: JsonObject, own: JsonObject): List<StudyField> = with(spec, own).mapNotNull { (name, v) ->
        if (name == "kind" || v !is JsonPrimitive || v.contentOrNull == null) null
        else StudyField(name, WORDS[name] ?: name.replace('_', ' ').replaceFirstChar { it.uppercase() }, v, name in FRACTIONS, CHOICES[name].orEmpty())
    }

    /** [all] with one setting changed; back at the usual it is no longer kept. Null when the study can't take [value]. */
    fun put(all: JsonObject, key: String, spec: JsonObject, name: String, value: JsonPrimitive): JsonObject? {
        val usual = spec[name]?.takeIf { name != "kind" } ?: return null
        val good = usable(name, usual, value) ?: return null
        val kept = of(all, key) - name + if (same(good, usual)) emptyMap() else mapOf(name to good)
        return JsonObject(if (kept.isEmpty()) all - key else all + (key to JsonObject(kept)))
    }

    /** What the chart shows and what its studies are set to: the three that change together. */
    data class Shown(val indicators: List<Indicator>, val subCharts: List<SubChart>, val values: JsonObject)

    /** One setting of [t] changed, in its saved name too when its length is there. Null when it can't be used. */
    fun change(now: Shown, t: StudyTarget, spec: JsonObject, name: String, value: JsonPrimitive): Shown? {
        val values = put(now.values, t.key, spec, name, value) ?: return null
        if (name != "period" || t.key !in NAMED) return now.copy(values = values)
        val to = value.doubleOrNull?.toInt() ?: return null
        if (t.key == BOLLINGER) {
            if (to < 2) return null
            return now.copy(indicators = now.indicators.map { if (it.kind == Indicator.BB && it.period == t.period) it.copy(period = to) else it }.distinctBy { it.id }, values = values)
        }
        return now.copy(subCharts = now.subCharts.map { if (it.kind == t.key && it.period == t.period) it.copy(period = to) else it }.distinctBy { it.id }, values = values)
    }

    /** [t] back at its usual settings. */
    fun reset(now: Shown, t: StudyTarget, spec: JsonObject): Shown {
        val base = spec["period"] as? JsonPrimitive
        val back = if (base != null && t.key in NAMED) change(now, t, spec, "period", base) ?: now else now
        val left = of(back.values, t.key) - spec.keys
        return back.copy(values = JsonObject(if (left.isEmpty()) back.values - t.key else back.values + (t.key to JsonObject(left))))
    }

    /** The specs to draw [keys] with: the usual one by its name, or a whole one with the member's numbers. The engine reads those only without the name. */
    fun specs(keys: List<String>, panes: List<SubChart>, catalogue: List<StudyInfoDto>, all: JsonObject): List<JsonObject> = keys.map { key ->
        val spec = catalogue.firstOrNull { it.key == key }?.spec
        val full = spec?.let { with(it, own(all, targetOf(key, panes))) }
        if (full == null || full.all { (k, v) -> same(v, spec[k]) }) JsonObject(mapOf("key" to JsonPrimitive(key))) else full
    }

    fun targetOf(key: String, panes: List<SubChart>): StudyTarget = StudyTarget(key, if (key in NAMED) panes.firstOrNull { it.kind == key }?.period else null)
    fun targetOf(sub: SubChart): StudyTarget = StudyTarget(sub.kind, sub.period.takeIf { sub.kind in NAMED })

    fun number(all: JsonObject, key: String, name: String): Double = (with(OWN.getValue(key), of(all, key))[name] as JsonPrimitive).doubleOrNull ?: 0.0
    fun deviations(all: JsonObject): Double = number(all, BOLLINGER, "deviations")
    fun macd(all: JsonObject): MacdLengths = MacdLengths(number(all, SubChart.MACD, "fast").toInt(), number(all, SubChart.MACD, "slow").toInt(), number(all, SubChart.MACD, "signal").toInt())

    /** " (5, 3)" after a name when something is not at its usual, so what is drawn says what it is. */
    fun suffix(key: String, catalogue: List<StudyInfoDto>, all: JsonObject): String {
        val spec = specOf(key, catalogue) ?: return ""; val own = of(all, key)
        if (fields(spec, own).all { same(it.value, spec[it.name]) }) return ""
        return fields(spec, own).filter { !it.onOff || it.value.booleanOrNull == true }.joinToString(", ", " (", ")") { if (it.onOff) it.label.lowercase() else plain(it.value) }
    }

    fun plain(v: JsonPrimitive): String = v.doubleOrNull?.takeIf { !v.isString }?.let { if (it % 1.0 == 0.0) it.toLong().toString() else it.toString() } ?: v.content

    /** A pane's name with the lengths it has. */
    fun name(sub: SubChart, catalogue: List<StudyInfoDto>, all: JsonObject): String = when (sub.kind) {
        SubChart.MACD -> macd(all).let { "MACD ${it.fast}/${it.slow}/${it.signal}" }
        SubChart.STOCH, SubChart.ADX -> suffix(sub.kind, catalogue, all).let { s -> if (s.isEmpty()) sub.label else sub.label.substringBefore(' ') + s }
        else -> sub.label
    }
    fun name(ind: Indicator, all: JsonObject): String =
        if (ind.kind != Indicator.BB || deviations(all) == 2.0) ind.label else ind.label + ", " + plain(JsonPrimitive(deviations(all)))
}

data class MacdLengths(val fast: Int = 12, val slow: Int = 26, val signal: Int = 9) { val id: String get() = "macd:$fast:$slow:$signal" }
