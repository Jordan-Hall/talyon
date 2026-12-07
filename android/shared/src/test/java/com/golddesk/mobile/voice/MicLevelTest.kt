package com.golddesk.mobile.voice

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.PI
import kotlin.math.sin

class MicLevelTest {
    private fun tone(amplitude: Double, n: Int = 320) = ShortArray(n) { (amplitude * 32767 * sin(2 * PI * 440 * it / 16_000.0)).toInt().toShort() }

    @Test fun silenceIsNoLevel() {
        assertEquals(0.0, MicLevel.rms(ShortArray(320)), 0.0)
        assertEquals(0f, MicLevel.fromPcm(ShortArray(320)), 0f)
        assertEquals(0f, MicLevel.fromPcm(ShortArray(0)), 0f)
    }

    @Test fun fullScaleFillsTheWaves() {
        val square = ShortArray(320) { if (it % 2 == 0) Short.MAX_VALUE else Short.MIN_VALUE }
        assertEquals(1.0, MicLevel.rms(square), 0.001)
        assertEquals(1f, MicLevel.fromPcm(square), 0f)
    }

    @Test fun aSineWaveHasTheRmsOfASine() {
        assertEquals(0.5 / kotlin.math.sqrt(2.0), MicLevel.rms(tone(0.5, 16_000)), 0.002)
    }

    @Test fun onlyTheCountedSamplesAreMeasured() {
        val chunk = ShortArray(320)
        val loud = tone(0.5, 160)
        System.arraycopy(loud, 0, chunk, 0, 160)
        assertEquals(MicLevel.rms(loud), MicLevel.rms(chunk, 160), 1e-9)
        assertEquals(0.0, MicLevel.rms(chunk, -5), 0.0)
        assertEquals(MicLevel.rms(chunk), MicLevel.rms(chunk, 10_000), 1e-9)
    }

    @Test fun louderIsHigherAndStaysInRange() {
        var last = -1f
        for (a in listOf(0.0005, 0.002, 0.01, 0.03, 0.08, 0.2, 0.6, 1.0)) {
            val v = MicLevel.fromPcm(tone(a))
            assertTrue("$a gave $v", v in 0f..1f)
            assertTrue("$a gave $v after $last", v >= last)
            last = v
        }
        // A quiet room barely moves the waves; ordinary speech moves them well.
        assertTrue(MicLevel.fromPcm(tone(0.001)) < 0.1f)
        assertTrue(MicLevel.fromPcm(tone(0.05)) > 0.4f)
    }

    @Test fun dbfsMapsBetweenFloorAndCeiling() {
        assertEquals(0f, MicLevel.fromDbfs(-100.0), 0f)
        assertEquals(0f, MicLevel.fromDbfs(MicLevel.FLOOR_DB), 0f)
        assertEquals(1f, MicLevel.fromDbfs(MicLevel.CEILING_DB), 0f)
        assertEquals(1f, MicLevel.fromDbfs(0.0), 0f)
        assertEquals(0.5f, MicLevel.fromDbfs((MicLevel.FLOOR_DB + MicLevel.CEILING_DB) / 2), 0.001f)
    }

    @Test fun androidsRmsFigureIsMappedAndClamped() {
        assertEquals(0f, MicLevel.fromPlatformRms(-2f), 0f)
        assertEquals(0f, MicLevel.fromPlatformRms(-10f), 0f)
        assertEquals(1f, MicLevel.fromPlatformRms(10f), 0f)
        assertEquals(1f, MicLevel.fromPlatformRms(25f), 0f)
        assertEquals(0f, MicLevel.fromPlatformRms(Float.NaN), 0f)
        assertTrue(MicLevel.fromPlatformRms(3f) < MicLevel.fromPlatformRms(6f))
    }

    @Test fun theLevelRisesFastAndFallsSlowly() {
        val s = LevelSmoother()
        val up = s.next(1f)
        assertTrue(up > 0.4f)
        repeat(10) { s.next(1f) }
        assertEquals(1f, s.value, 0.01f)
        val down = 1f - s.next(0f)
        assertTrue("rise $up, fall $down", down < up)
        repeat(100) { s.next(0f) }
        assertEquals(0f, s.value, 0.01f)
    }

    @Test fun theSmootherNeverLeavesZeroToOne() {
        val s = LevelSmoother(attack = 1f, release = 1f)
        assertEquals(1f, s.next(7f), 0f)
        assertEquals(0f, s.next(-3f), 0f)
        assertEquals(0f, s.next(Float.NaN), 0f)
        s.next(0.8f); s.reset()
        assertEquals(0f, s.value, 0f)
    }

    @Test fun theHistoryKeepsTheNewestLast() {
        val h = LevelHistory(4)
        assertArrayEquals(floatArrayOf(0f, 0f, 0f, 0f), h.values(), 0f)
        h.push(0.1f); h.push(0.2f)
        assertArrayEquals(floatArrayOf(0f, 0f, 0.1f, 0.2f), h.values(), 0f)
        h.push(0.3f); h.push(0.4f); h.push(2f)
        assertArrayEquals(floatArrayOf(0.2f, 0.3f, 0.4f, 1f), h.values(), 0f)
        h.clear()
        assertArrayEquals(floatArrayOf(0f, 0f, 0f, 0f), h.values(), 0f)
    }
}
