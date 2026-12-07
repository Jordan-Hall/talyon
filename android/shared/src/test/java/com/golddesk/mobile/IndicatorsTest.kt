package com.golddesk.mobile

import com.golddesk.mobile.chart.Indicator
import com.golddesk.mobile.chart.SubChart
import com.golddesk.mobile.chart.ema
import com.golddesk.mobile.chart.macd
import com.golddesk.mobile.chart.rsi
import com.golddesk.mobile.chart.sma
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class IndicatorsTest {

    private fun rising(n: Int, from: Double = 100.0, step: Double = 1.0) =
        DoubleArray(n) { from + it * step }

    @Test
    fun movingAveragesStartOnlyWhenThereIsEnoughHistory() {
        val v = rising(10)
        val s = sma(v, v.size, 5)
        for (i in 0..3) assertTrue("index $i should be NaN", s[i].isNaN())
        // 100..104 averages 102
        assertEquals(102.0, s[4], 1e-9)
        assertEquals(107.0, s[9], 1e-9)

        val e = ema(v, v.size, 5)
        for (i in 0..3) assertTrue(e[i].isNaN())
        assertEquals(102.0, e[4], 1e-9) // seeded with the SMA
        // on a straight line an EMA lags the price but keeps climbing
        assertTrue(e[9] > e[8] && e[9] < v[9])
    }

    @Test
    fun movingAveragesAreEmptyWhenTheSeriesIsShorterThanThePeriod() {
        val v = rising(3)
        assertTrue(sma(v, v.size, 10).all { it.isNaN() })
        assertTrue(ema(v, v.size, 10).all { it.isNaN() })
    }

    @Test
    fun rsiIsOneHundredWhileNothingFallsAndStaysInRange() {
        val up = rising(40)
        val r = rsi(up, up.size, 14)
        assertTrue(r[13].isNaN())
        assertEquals(100.0, r[39], 1e-9)

        val down = DoubleArray(40) { 200.0 - it }
        val rd = rsi(down, down.size, 14)
        assertEquals(0.0, rd[39], 1e-9)

        // a zig-zag stays strictly inside the band
        val zig = DoubleArray(60) { 100.0 + if (it % 2 == 0) 1.0 else -1.0 }
        for (v in rsi(zig, zig.size, 14).drop(14)) {
            assertTrue("rsi $v out of range", v in 0.0..100.0)
        }
    }

    @Test
    fun macdHistogramIsTheGapBetweenTheLineAndItsSignal() {
        val v = rising(120, step = 0.5)
        val (line, signal, hist) = macd(v, v.size)
        val last = v.size - 1
        assertTrue(!line[last].isNaN() && !signal[last].isNaN())
        assertEquals(line[last] - signal[last], hist[last], 1e-9)
        // trending up, the fast EMA leads the slow one
        assertTrue("macd should be positive in an uptrend", line[last] > 0)
    }

    @Test
    fun indicatorSpecsSurviveBeingStoredAsText() {
        val list = listOf(Indicator(Indicator.EMA, 21), Indicator(Indicator.SMA, 200), Indicator(Indicator.BB, 20))
        assertEquals("ema:21,sma:200,bb:20", Indicator.serialise(list))
        assertEquals(list, Indicator.parse(Indicator.serialise(list)))
        // rubbish in the store must not take the chart down
        assertEquals(emptyList<Indicator>(), Indicator.parse("nonsense,ema:,:9,ema:0"))

        val panes = listOf(SubChart(SubChart.RSI, 14), SubChart(SubChart.VOLUME, 1))
        assertEquals(panes, SubChart.parse(SubChart.serialise(panes)))
    }

    @Test fun vwapMatchesTheEnginesRuleAndRestartsEachBrokerDay() {
        // the engine's own test candles (gd-core rules/flow.rs): 11, then (11*1 + 14*3) / 4 = 13.25, then a new day
        val times = longArrayOf(0, 3600, 86_400)
        val (mid, sd) = com.golddesk.mobile.chart.vwapBands(times, doubleArrayOf(12.0, 15.0, 20.0), doubleArrayOf(9.0, 12.0, 20.0),
            doubleArrayOf(12.0, 15.0, 20.0), doubleArrayOf(1.0, 3.0, 5.0), 3, week = false, offsetNow = 0)
        assertEquals(11.0, mid[0], 1e-9)
        assertEquals(13.25, mid[1], 1e-9)
        assertTrue(sd[1] > 0)
        assertEquals(20.0, mid[2], 1e-9)
        val w = com.golddesk.mobile.chart.vwapBands(times, doubleArrayOf(12.0, 15.0, 20.0), doubleArrayOf(9.0, 12.0, 20.0),
            doubleArrayOf(12.0, 15.0, 20.0), doubleArrayOf(1.0, 3.0, 5.0), 3, week = true, offsetNow = 0).first
        assertTrue("same week: no restart", w[2] < 20.0)
        assertEquals(listOf("vwap:1", "vwap:7"), com.golddesk.mobile.chart.Indicator.parse("vwap:1,vwap:7,vwap:3").map { it.id })
    }
}
