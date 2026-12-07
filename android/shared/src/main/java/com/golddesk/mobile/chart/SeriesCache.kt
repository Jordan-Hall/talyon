package com.golddesk.mobile.chart

/**
 * Derived series — moving averages, RSI, MACD — kept until the bars change.
 *
 * Without this, every indicator and every pane recomputed its whole array on
 * every frame: a 500-bar EMA allocated and walked 500 doubles, times the number
 * of indicators, times every redraw (a tick, a crosshair move, a drag). The
 * values only actually change when a bar does, which [BarSeries.version] already
 * tracks, so one pass per bar update serves every frame in between.
 *
 * A worker builds a private instance, then the UI receives it as read-only.
 * Never mutate an instance after publishing it to the chart model.
 */
class SeriesCache {
    private var version = -1
    private val values = HashMap<String, DoubleArray>()
    private val triples = HashMap<String, Triple<DoubleArray, DoubleArray, DoubleArray>>()
    // The generation before this one, kept only so a draw that lands between a
    // new bar and the worker finishing has something to show. Clearing outright
    // made the MACD pane blank on every tick and then reappear -- from the
    // outside, a flashing chart.
    private val staleValues = HashMap<String, DoubleArray>()
    private val staleTriples = HashMap<String, Triple<DoubleArray, DoubleArray, DoubleArray>>()

    private fun reset(seriesVersion: Int) {
        if (version != seriesVersion) {
            version = seriesVersion
            // Demote rather than discard. Only one generation is held, so this
            // stays bounded by the number of studies on screen.
            staleValues.clear(); staleValues.putAll(values)
            staleTriples.clear(); staleTriples.putAll(triples)
            values.clear()
            triples.clear()
        }
    }

    fun get(key: String, seriesVersion: Int, compute: () -> DoubleArray): DoubleArray {
        reset(seriesVersion)
        return values.getOrPut(key, compute)
    }

    fun getTriple(
        key: String,
        seriesVersion: Int,
        compute: () -> Triple<DoubleArray, DoubleArray, DoubleArray>,
    ): Triple<DoubleArray, DoubleArray, DoubleArray> {
        reset(seriesVersion)
        return triples.getOrPut(key, compute)
    }

    /** How many derived series are held, for the tests. */
    val size: Int get() = values.size + triples.size

    /** Draw passes only read completed worker results; they never compute studies. */
    /**
     * The best values available for this key: this generation's if the worker
     * has finished, otherwise the previous generation's.
     *
     * `seriesVersion` is no longer consulted. A study one bar out of date is
     * invisible; a pane that disappears for a frame is not, and that is the
     * only difference the old version check made. Nothing stale can belong to
     * another instrument because [ChartModel.resetSeries] builds a whole new
     * cache when the symbol or timeframe changes.
     */
    @Suppress("UNUSED_PARAMETER")
    fun ready(key: String, seriesVersion: Int): DoubleArray? = values[key] ?: staleValues[key]

    @Suppress("UNUSED_PARAMETER")
    fun readyTriple(key: String, seriesVersion: Int): Triple<DoubleArray, DoubleArray, DoubleArray>? =
        triples[key] ?: staleTriples[key]
}

/**
 * A study's value at bar [i], or NaN past its end. The cache hands the draw
 * the previous generation while the worker computes the next, and a new live
 * bar makes that one bar shorter than the series: read at the new bar's
 * index, it threw and closed the app on opening an H4 chart (28 Sep).
 */
fun DoubleArray.at(i: Int): Double = if (i in indices) this[i] else Double.NaN
