package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AtmPresetsTest {
    @Test
    fun defaultsProvideThreeApprovedPresetsAndRoundTripJson() {
        assertEquals(3, AtmPresets.DEFAULTS.size)
        assertEquals(0.5, AtmPresets.DEFAULTS[0].sizingValue, 1e-6)
        assertEquals(1.0, AtmPresets.DEFAULTS[1].sizingValue, 1e-6)
        assertTrue(AtmPresets.DEFAULTS[1].usesSplitTarget)
        assertEquals(0.25, AtmPresets.DEFAULTS[2].sizingValue, 1e-6)

        val encoded = AtmPresets.encodeList(AtmPresets.DEFAULTS)
        val decoded = AtmPresets.parseList(encoded)
        assertEquals(AtmPresets.DEFAULTS, decoded)
    }
}
