package com.golddesk.mobile.orderflow

/**
 * How many marks the chart draws. Quiet hides the smaller half by displayed size;
 * Normal and Busy draw every mark that is not hidden by kind.
 *
 * Each level also tunes the engine's detectors ([sensitivityPct], the size
 * thresholds as a percent of the defaults): Quiet asks for bigger prints
 * before it marks absorption or a wall, Busy for smaller. Normal sends none.
 */
enum class MarkLevel(val words: String, val sensitivityPct: Int?) {
    QUIET("Quiet", 150), NORMAL("Normal", null), BUSY("Busy", 70);
}

/** Decides which order-flow marks are drawn. Pure: no Android imports. */
object MarkFilter {
    /** Every mark kind the detectors send (OfMark.what), in the order the settings list them. */
    val KINDS: List<String> = listOf("large_lot", "sweep", "stop_run", "iceberg", "absorption", "pulled", "wall")

    /** Below this displayed size a mark is cut. Nothing is cut at this value. */
    const val NO_CUTOFF = Long.MIN_VALUE

    /**
     * The size cut for Quiet: the median displayed size of the marks not hidden by kind
     * (the upper middle one when the count is even). [NO_CUTOFF] when no mark is left.
     * Only Quiet needs it, so Normal and Busy never build a list.
     */
    fun quietCutoff(marks: List<OfMark>, hidden: Set<String>): Long {
        val sizes = marks.filter { it.what !in hidden }.map { it.q }.sorted()
        return if (sizes.isEmpty()) NO_CUTOFF else sizes[sizes.size / 2]
    }

    /** Whether one mark is drawn, given the hidden kinds and the size cut from [quietCutoff]. */
    fun shows(m: OfMark, hidden: Set<String>, cutoff: Long): Boolean = m.what !in hidden && m.q >= cutoff

    /**
     * The marks to draw, in their order. Marks whose kind is in [hidden] are dropped.
     * Quiet also drops the marks below the median of the rest, so about half go.
     */
    fun keep(marks: List<OfMark>, hidden: Set<String>, level: MarkLevel): List<OfMark> {
        val cutoff = if (level == MarkLevel.QUIET) quietCutoff(marks, hidden) else NO_CUTOFF
        return marks.filter { shows(it, hidden, cutoff) }
    }
}
