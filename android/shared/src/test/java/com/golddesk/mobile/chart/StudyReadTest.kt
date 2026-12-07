package com.golddesk.mobile.chart

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class StudyReadTest {
    /** 28 Sep: a live bar made the series one longer than its studies, and the draw read past their end. */
    @Test
    fun aStudyOneBarShortReadsAsNoValueAtTheNewBar() {
        val study = DoubleArray(500) { it.toDouble() }
        assertEquals(499.0, study.at(499), 0.0)
        assertTrue(study.at(500).isNaN())
        assertTrue(study.at(-1).isNaN())
    }
    @Test fun aLive501stBarDoesNotReadPastAnyPublishedStudy() {
        val series = BarSeries(60)
        series.replaceAll((0 until 500).map { com.golddesk.mobile.data.CoreBar(it * 60L, 1.0, 2.0, 1.0, 1.5, 10.0) })
        val cache = SeriesCache()
        cache.get("ema:21", series.version) { DoubleArray(500) { 1.5 } }
        cache.getTriple("macd", series.version) { Triple(DoubleArray(500), DoubleArray(500), DoubleArray(500)) }
        series.upsert(com.golddesk.mobile.data.CoreBar(500 * 60L, 1.0, 2.0, 1.0, 1.5, 10.0))
        assertEquals(501, series.size)
        assertTrue(cache.ready("ema:21", series.version)!!.at(500).isNaN())
        val (line, signal, hist) = cache.readyTriple("macd", series.version)!!
        for (values in listOf(line, signal, hist)) assertTrue(values.at(500).isNaN())
    }

}
