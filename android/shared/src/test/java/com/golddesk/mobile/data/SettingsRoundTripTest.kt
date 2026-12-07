package com.golddesk.mobile.data

import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsRoundTripTest {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }

    @Test
    fun aSaveKeepsSessionCopiesAndTheTickStore() {
        val raw = """{
            "tick_store": "/data/ticks", "record_ticks": true,
            "strategies": [{"id": "bos", "name": "Break"}, {"id": "bos-london", "name": "Break · London", "split_from": "bos"}]
        }"""
        val settings = json.decodeFromString<CoreSettings>(raw)
        assertEquals("/data/ticks", settings.tickStore)
        assertTrue(settings.recordTicks)
        assertEquals("bos", settings.strategies[1].splitFrom)
        val saved = json.parseToJsonElement(json.encodeToString(settings.copy(pollMs = 500))).jsonObject
        assertEquals("/data/ticks", saved["tick_store"]!!.toString().trim('"'))
        assertEquals("true", saved["record_ticks"]!!.toString())
        val strategies = saved["strategies"]!!.jsonArray
        assertEquals("bos", strategies[1].jsonObject["split_from"]!!.toString().trim('"'))
        // left out when empty or off, as the engine writes them
        assertFalse("split_from" in strategies[0].jsonObject)
        val plain = json.parseToJsonElement(json.encodeToString(CoreSettings())).jsonObject
        assertFalse("tick_store" in plain)
        assertFalse("record_ticks" in plain)
    }

    @Test
    fun unrelatedSettingsEditPreservesCompleteProviderConfiguration() {
        val raw = """{
            "signal_channels": [{
                "id": -100123, "name": "BTC provider", "mode": "auto",
                "symbols": ["BTCUSD"], "default_symbol": "BTCUSD", "risk_pct": 2.5,
                "risk_cap_pct": 7.0, "max_stop_pips": 1200.0, "max_entry_distance_pct": 4.0,
                "default_stop_pips": 300.0, "default_target_pips": [300.0, 600.0],
                "range_layers": 4, "max_layers": 8, "breakeven_at_pips": 75.0,
                "after_breakeven": "hold", "trail_pips": 150.0, "trail_step_pips": 25.0,
                "pending_ttl_minutes": 480, "max_baskets": 12,
                "follow_management": false, "follow_size_multiple": false, "trailing_allowed": false,
                "dialect": {"symbols": [["coin", "BTCUSD"]], "future_parser_option": ["preserve", 7]}
            }],
            "signals_ignore_risk_cap": true,
            "markup": {"max_distance_atr": 12.0}
        }"""
        val before = json.parseToJsonElement(raw).jsonObject["signal_channels"]!!.jsonArray[0].jsonObject
        val settings = json.decodeFromString<CoreSettings>(raw)
        val saved = json.parseToJsonElement(json.encodeToString(settings.copy(pollMs = 500))).jsonObject
        val after = saved["signal_channels"]!!.jsonArray[0].jsonObject
        assertEquals(before, after)
        assertTrue(json.decodeFromString<CoreSettings>(saved.toString()).signalsIgnoreRiskCap)
        assertEquals(12.0, json.decodeFromString<CoreSettings>(saved.toString()).markup.maxDistanceAtr, 0.0)
    }

    @Test
    fun strategyParametersSurviveSaving() {
        val st = Strategy(id = "research-btc", riskPct = 0.25,
            entry = Entry(kind = "level_bounce", minTouches = 4))
        val restored = json.decodeFromString<CoreSettings>(json.encodeToString(CoreSettings(strategies = listOf(st))))
        assertEquals(st, restored.strategies.single())
    }

    @Test
    fun oldSettingsDoNotSilentlyEnableLargerTrades() {
        val restored = json.decodeFromString<CoreSettings>("""{"strategies":[{"id":"legacy"}]}""")
        assertFalse(restored.strategies.single().enabled)
    }
}
