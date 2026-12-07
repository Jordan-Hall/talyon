package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RunModeTest {
    @Test fun aPresetCanBeSetToEachModeAndWatchesItsMarket() {
        val alert = StrategyBuilder.withMode(CoreSettings(), "h1_breakout", RunMode.ALERT, listOf("BTCUSD"))
        val st = alert.strategies.single { it.id == "h1_breakout" }
        assertEquals(RunMode.ALERT, st.mode)
        assertTrue("an older engine still sees it running", st.enabled)
        assertTrue("BTCUSD" in alert.symbols)
        val auto = StrategyBuilder.withMode(alert, "h1_breakout", RunMode.AUTO, listOf("BTCUSD"))
        assertEquals(RunMode.AUTO, auto.strategies.single { it.id == "h1_breakout" }.mode)
        val off = StrategyBuilder.withMode(auto, "h1_breakout", RunMode.OFF, listOf("BTCUSD"))
        val o = off.strategies.single { it.id == "h1_breakout" }
        assertEquals(RunMode.OFF, o.mode)
        assertFalse(o.alert)
    }

    @Test fun theModeTravelsAsEnabledAndAlert() {
        val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }
        val s = Strategy(id = "x", enabled = true).withMode(RunMode.ALERT)
        val text = json.encodeToString(Strategy.serializer(), s)
        assertTrue(text, text.contains("\"alert\":true"))
        assertEquals(RunMode.ALERT, json.decodeFromString(Strategy.serializer(), text).mode)
        // An engine from before modes sends no "alert": on is Auto.
        assertEquals(RunMode.AUTO, json.decodeFromString(Strategy.serializer(), """{"id":"y","enabled":true}""").mode)
    }
}
