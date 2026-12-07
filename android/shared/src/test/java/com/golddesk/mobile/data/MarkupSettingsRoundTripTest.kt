package com.golddesk.mobile.data

import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkupSettingsRoundTripTest {
    @Test
    fun savingStrategiesPreservesConfiguredMarkupDistance() {
        val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }
        val original = json.decodeFromString<CoreSettings>("""{"markup":{"max_distance_atr":12.5},"signals_ignore_risk_cap":true}""")
        val edited = original.copy(strategies = listOf(Strategy(id = "test", enabled = false)))
        val restored = json.decodeFromString<CoreSettings>(json.encodeToString(edited))
        assertEquals(12.5, restored.markup.maxDistanceAtr, 0.0)
        assertTrue(restored.signalsIgnoreRiskCap)
    }
}
