package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SwipeSnapMathTest {
    @Test
    fun clampPreventsRightDragAndAppliesResistancePastOpenWidth() {
        val w = 200f
        assertEquals(0f, SwipeSnapMath.clampDrag(0f, 50f, w), 0.01f)
        assertEquals(-120f, SwipeSnapMath.clampDrag(-100f, -20f, w), 0.01f)
        // Past -200f, resistance compresses excess by 0.25x and caps at -236f (1.18x).
        val over = SwipeSnapMath.clampDrag(-200f, -40f, w)
        assertTrue(over < -200f && over >= -w * SwipeSnapMath.OVERDRAG_FACTOR)
        assertEquals(-w * SwipeSnapMath.OVERDRAG_FACTOR, SwipeSnapMath.clampDrag(-200f, -500f, w), 0.01f)
    }

    @Test
    fun snapDecisionRespectsDistanceAndFlingVelocity() {
        val w = 200f
        assertFalse(SwipeSnapMath.shouldSnapOpen(-40f, 0f, w))
        assertTrue(SwipeSnapMath.shouldSnapOpen(-90f, 0f, w))
        // Fast left flick opens even from a short drag.
        assertTrue(SwipeSnapMath.shouldSnapOpen(-20f, -900f, w))
        // Fast right flick closes even when dragged well past halfway.
        assertFalse(SwipeSnapMath.shouldSnapOpen(-180f, 900f, w))
    }

    @Test
    fun progressClampsCleanlyBetweenZeroAndOne() {
        assertEquals(0f, SwipeSnapMath.revealProgress(0f, 200f), 0.001f)
        assertEquals(0.5f, SwipeSnapMath.revealProgress(-100f, 200f), 0.001f)
        assertEquals(1f, SwipeSnapMath.revealProgress(-230f, 200f), 0.001f)
    }
}
