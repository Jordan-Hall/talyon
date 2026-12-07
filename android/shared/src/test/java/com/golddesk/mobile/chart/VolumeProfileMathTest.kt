package com.golddesk.mobile.chart

import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VolumeProfileMathTest {

    @Test
    fun computesPocAndValueAreaAcrossVisibleRange() {
        val opens = doubleArrayOf(100.0, 101.0, 102.0, 101.5, 102.2, 101.8, 104.0, 105.0)
        val highs = doubleArrayOf(101.5, 102.4, 102.8, 102.5, 102.7, 102.6, 105.2, 106.0)
        val lows  = doubleArrayOf(99.5,  100.8, 101.5, 101.0, 101.6, 101.2, 103.5, 104.5)
        val closes = doubleArrayOf(101.0, 102.0, 101.5, 102.2, 101.8, 102.3, 105.0, 105.5)
        val vols  = doubleArrayOf(50.0,  200.0, 450.0, 500.0, 480.0, 420.0, 60.0,  40.0)

        val vp = VolumeProfileMath.compute(opens, highs, lows, closes, vols, 0, opens.lastIndex, bins = 20)
        assertNotNull(vp)
        assertTrue(vp!!.pocPrice in 101.0..103.0)
        assertTrue(vp.valueAreaHigh >= vp.pocPrice)
        assertTrue(vp.valueAreaLow <= vp.pocPrice)
    }
}
