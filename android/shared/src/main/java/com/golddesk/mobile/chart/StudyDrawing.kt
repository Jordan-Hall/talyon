package com.golddesk.mobile.chart

import com.golddesk.mobile.data.StudyOutputDto

/** What the engine's studies need to be asked for and drawn, apart from the drawing itself. */
internal object StudyDrawing {
    const val TPO = "tpo"
    /** Panes the app has had from the start, drawn by the engine under the same keys. */
    val PANE_KINDS = setOf(SubChart.ATR, SubChart.STOCH, SubChart.ADX, SubChart.CVD)

    fun keys(active: Set<String>, panes: List<SubChart>): List<String> =
        ((active - TPO).sorted() + panes.map { it.kind }.filter { it in PANE_KINDS }).distinct()

    fun ownPanes(drawn: List<StudyOutputDto>, active: Set<String>, have: List<SubChart>): List<SubChart> =
        drawn.filter { it.pane == "sub" && it.key in active && have.none { p -> p.kind == it.key } }.map { SubChart(it.key) }

    fun failed(keys: List<String>, answer: com.golddesk.mobile.data.ChartStudiesResponse): Set<String> =
        answer.failed.mapNotNull { keys.getOrNull(it.index) }.toSet()

    /** The pane's fixed scale, or what is on screen with the levels that belong to it. Null when there is nothing to draw. */
    fun scale(study: StudyOutputDto, from: Int, to: Int): ClosedFloatingPointRange<Double>? {
        val shown = study.lines.flatMap { line -> (from..to).mapNotNull { line.values.getOrNull(it)?.takeIf(Double::isFinite) } }
        if (shown.isEmpty()) return null
        study.range?.takeIf { it.size == 2 && it[1] > it[0] }?.let { return it[0]..it[1] }
        val zero = if ("histogram" in study.roles) listOf(0.0) else study.levels
        val lo = minOf(shown.min(), zero.minOrNull() ?: shown.min())
        val hi = maxOf(shown.max(), zero.maxOrNull() ?: shown.max())
        if (hi > lo) return lo..hi
        val pad = if (lo == 0.0) 1.0 else kotlin.math.abs(lo) * 0.01
        return lo - pad..hi + pad
    }

    fun paneName(study: StudyOutputDto, lengths: String = ""): String = study.name.ifEmpty { study.key } + lengths + when {
        study.key == SubChart.CVD -> ", estimated from candles"
        study.volume -> ", tick volume"
        else -> ""
    }

    /** Enough figures to read whether the value is 1.0842 or 54,000. */
    fun value(v: Double): String = String.format(java.util.Locale.UK, when {
        kotlin.math.abs(v) >= 1000 -> "%,.0f"
        kotlin.math.abs(v) >= 10 -> "%.1f"
        kotlin.math.abs(v) >= 0.1 -> "%.2f"
        else -> "%.5f"
    }, v)
}
