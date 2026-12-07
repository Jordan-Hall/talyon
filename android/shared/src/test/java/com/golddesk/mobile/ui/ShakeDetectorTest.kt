package com.golddesk.mobile.ui

import android.hardware.SensorManager
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ShakeDetectorTest {
    @Test
    fun normalGravityHandlingAndSingleOrSameDirectionBumpsDoNotTrigger() {
        val d = ShakeDetector()
        val g = SensorManager.GRAVITY_EARTH
        // Prime gravity estimate while phone is held still.
        assertFalse(d.onSample(0f, 0f, g, 1_000L))
        assertFalse(d.onSample(0f, 0f, g, 1_100L))
        // Everyday tilt / walking movement never triggers.
        assertFalse(d.onSample(g * 1.4f, 0f, g, 1_250L))
        assertFalse(d.onSample(-g * 1.4f, 0f, g, 1_400L))
        assertFalse(d.onSample(g * 1.4f, 0f, g, 1_550L))
        // Isolated bump or repeated same-direction jolts do not trigger.
        assertFalse(d.onSample(g * 3.8f, 0f, g, 2_000L))
        assertFalse(d.onSample(g * 3.8f, 0f, g, 2_180L))
        assertFalse(d.onSample(g * 3.8f, 0f, g, 2_360L))
        // Two reversals alone are not enough (requires 3 firm reversals).
        assertFalse(d.onSample(g * 3.8f, 0f, g, 4_000L))
        assertFalse(d.onSample(-g * 3.8f, 0f, g, 4_180L))
    }

    @Test
    fun resumeGraceWindowSuppressesMotionWhenReopeningApp() {
        val d = ShakeDetector()
        val g = SensorManager.GRAVITY_EARTH
        d.reset(resumeAtMs = 10_000L)
        // Gravity warms up during the 2s grace window while vigorous pickup motion is ignored.
        assertFalse(d.onSample(0f, 0f, g, 10_050L))
        assertFalse(d.onSample(g * 4.0f, 0f, g, 10_300L))
        assertFalse(d.onSample(-g * 4.0f, 0f, g, 10_480L))
        assertFalse(d.onSample(g * 4.0f, 0f, g, 10_660L))
        // Still inside 2_000ms grace window.
        assertFalse(d.onSample(-g * 4.0f, 0f, g, 11_900L))
        // After grace window expires, a deliberate 3-reversal shake triggers cleanly.
        assertFalse(d.onSample(0f, 0f, g, 12_100L))
        assertFalse(d.onSample(g * 4.0f, 0f, g, 12_300L))
        assertFalse(d.onSample(-g * 4.0f, 0f, g, 12_480L))
        assertTrue(d.onSample(g * 4.0f, 0f, g, 12_660L))
    }

    @Test
    fun firmBackAndForthShakeTriggersOnceAndRespectsCooldown() {
        val d = ShakeDetector()
        val g = SensorManager.GRAVITY_EARTH
        assertFalse(d.onSample(0f, 0f, g, 1_000L))
        assertFalse(d.onSample(g * 3.6f, 0f, g, 1_200L))
        assertFalse(d.onSample(-g * 3.6f, 0f, g, 1_380L))
        assertTrue(d.onSample(g * 3.6f, 0f, g, 1_560L))

        // Inside 6s cooldown: ignored even for vigorous shaking.
        assertFalse(d.onSample(-g * 4.0f, 0f, g, 3_000L))
        assertFalse(d.onSample(g * 4.0f, 0f, g, 3_180L))
        assertFalse(d.onSample(-g * 4.0f, 0f, g, 3_360L))

        // After 6s cooldown: triggers again on deliberate back-and-forth shake.
        assertFalse(d.onSample(0f, 0f, g, 8_000L))
        assertFalse(d.onSample(g * 3.6f, 0f, g, 8_200L))
        assertFalse(d.onSample(-g * 3.6f, 0f, g, 8_380L))
        assertTrue(d.onSample(g * 3.6f, 0f, g, 8_560L))
    }
}
