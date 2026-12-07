package com.golddesk.mobile.chart

/** One chart in a split view: its market (the broker's name) and timeframe. */
data class ChartPane(val symbol: String, val timeframe: String)

/**
 * The chart screen as one, two or three stacked charts, e.g. gold over the
 * dollar index. Each pane has its own market and timeframe; exactly one is the
 * trading pane, the one the order bar, the ticket and the drawing tools act
 * on. [weights] are the panes' shares of the height, summing to their count.
 */
data class SplitLayout(
    val panes: List<ChartPane>,
    val focus: Int = 0,
    val weights: List<Float> = List(panes.size) { 1f },
) {
    init {
        require(panes.size in 1..MAX_PANES && focus in panes.indices && weights.size == panes.size)
    }

    val focused: ChartPane get() = panes[focus]

    /**
     * [count] panes. The trading pane always stays; new panes open on a market
     * not yet on screen, at the trading pane's timeframe, and heights reset to
     * equal because a divider dragged for two panes means nothing for three.
     */
    fun withCount(count: Int, choices: List<String>): SplitLayout {
        val n = count.coerceIn(1, MAX_PANES)
        if (n == panes.size) return this
        if (n < panes.size) {
            val keep = (listOf(focus) + panes.indices.filter { it != focus }).take(n).sorted()
            return SplitLayout(keep.map { panes[it] }, keep.indexOf(focus))
        }
        val grown = panes.toMutableList()
        while (grown.size < n) {
            val symbol = choices.firstOrNull { c -> grown.none { it.symbol == c } } ?: focused.symbol
            grown += ChartPane(symbol, focused.timeframe)
        }
        return SplitLayout(grown, focus)
    }

    fun focusOn(index: Int): SplitLayout = if (index in panes.indices) copy(focus = index) else this

    fun withPane(index: Int, pane: ChartPane): SplitLayout =
        if (index in panes.indices && panes[index] != pane) copy(panes = panes.toMutableList().also { it[index] = pane }) else this

    /**
     * The divider under pane [divider] moved by [fraction] of the whole
     * height. Neither neighbour shrinks below [MIN_SHARE] of it, so a pane can
     * be made small but never lost.
     */
    fun resized(divider: Int, fraction: Float): SplitLayout {
        if (divider !in 0 until panes.size - 1) return this
        val n = panes.size
        val min = MIN_SHARE * n
        val pair = weights[divider] + weights[divider + 1]
        val upper = (weights[divider] + fraction * n).coerceIn(min, pair - min)
        return copy(weights = weights.toMutableList().also { it[divider] = upper; it[divider + 1] = pair - upper })
    }

    fun equalHeights(): SplitLayout = copy(weights = List(panes.size) { 1f })

    /**
     * Panes on a market outside [choices] (a brand's own list, as this broker
     * names it) move to one that is not already shown. The trading pane is
     * left alone: the chart moves that one itself.
     */
    fun limitedTo(choices: List<String>): SplitLayout {
        if (choices.isEmpty()) return this
        var next = this
        for (i in panes.indices) {
            if (i == focus || next.panes[i].symbol in choices) continue
            val symbol = choices.firstOrNull { c -> next.panes.none { it.symbol == c } } ?: choices.first()
            next = next.withPane(i, next.panes[i].copy(symbol = symbol))
        }
        return next
    }

    /** `focus|weights|SYMBOL:TF;SYMBOL:TF`, for the preferences. */
    fun encode(): String =
        "$focus|${weights.joinToString(",")}|${panes.joinToString(";") { "${it.symbol}:${it.timeframe}" }}"

    companion object {
        const val MAX_PANES = 4
        const val MIN_SHARE = 0.15f

        /** A saved layout, or the single chart [fallback] when there is none or it is unreadable. */
        fun parse(text: String, fallback: ChartPane): SplitLayout = runCatching {
            val (focus, weights, panes) = text.split('|').also { require(it.size == 3) }
            val parsed = panes.split(';').map { p -> p.split(':').let { (s, tf) -> require(s.isNotBlank() && tf.isNotBlank()); ChartPane(s, tf) } }
            val shares = weights.split(',').map { it.toFloat() }.also { w -> require(w.all { it.isFinite() && it > 0f }) }
            SplitLayout(parsed, focus.toInt(), shares)
        }.getOrDefault(SplitLayout(listOf(fallback)))
    }
}
