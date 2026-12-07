package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test

class SettingsJsonTest {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true; explicitNulls = false }

    private val live = Json.parseToJsonElement("""{
        "symbols": ["XAUUSD"], "poll_ms": 200, "auto_cull": {"enabled": true},
        "signal_channels": [
            {"id": -1, "name": "A", "mode": "auto",
             "take_profit_plan": [{"target": 1, "close_pct": 50.0, "stop_after": "breakeven"}],
             "exit": {"broker_target": 0, "lock_at_first_pips": 20.0, "ladder": true}},
            {"id": -2, "name": "B", "mode": "notify", "accept_relayers": false}
        ]
    }""").jsonObject

    private fun channel(s: JsonObject, i: Int) = s["signal_channels"]!!.jsonArray[i].jsonObject

    /** 26 Sep: a mode tap sent every channel back without its trading rules. */
    @Test
    fun settingAModeKeepsEveryChannelsRules() {
        val after = SettingsJson.channelMode(live, -2, "auto")
        assertEquals("auto", channel(after, 1)["mode"]!!.jsonPrimitive.content)
        assertEquals(channel(live, 1)["accept_relayers"], channel(after, 1)["accept_relayers"])
        assertEquals(channel(live, 0), channel(after, 0))
        assertEquals(live["auto_cull"], after["auto_cull"])
    }

    @Test
    fun anotherScreensSaveTakesItsOwnKeysAndLeavesTheChannels() {
        val edited = json.encodeToJsonElement(CoreSettings.serializer(), CoreSettings(pollMs = 500)).jsonObject
        val after = SettingsJson.overlay(live, edited)
        assertEquals("500", after["poll_ms"]!!.jsonPrimitive.content)
        assertEquals(live["signal_channels"], after["signal_channels"])
        assertEquals(live["auto_cull"], after["auto_cull"])
    }

    /** A Rules or Strategies save carries a stale copy of the protections; it must not write them. */
    @Test
    fun aScreensSaveNeverWritesTheProtections() {
        val edited = json.encodeToJsonElement(CoreSettings.serializer(),
            CoreSettings(pollMs = 500, accountRiskCapPct = 42.0, maxQuoteAgeMs = 9_000, forbidHedging = true)).jsonObject
        val after = SettingsJson.overlay(live, edited)
        assertEquals("500", after["poll_ms"]!!.jsonPrimitive.content)
        for (key in SettingsJson.PROTECTION_KEYS) assertEquals(key, live[key], after[key])
    }

    @Test
    fun aChannelIsAddedOnce() {
        val fresh = json.encodeToJsonElement(SignalChannel.serializer(), SignalChannel(id = -3, name = "C")).jsonObject
        val after = SettingsJson.addChannel(live, fresh)
        assertEquals(3, after["signal_channels"]!!.jsonArray.size)
        assertSame(live, SettingsJson.addChannel(live, channel(live, 0)))
    }

    @Test
    fun theBrandsSetupReplacesAChannelsRulesButNotItsModeOrName() {
        val setup = Json.parseToJsonElement("""{"name": "Desk name", "mode": "off", "max_layers": 1,
            "exit": {"broker_target": 4, "lock_at_first_pips": 5.0, "ladder": true}}""").jsonObject
        val after = SettingsJson.applySetup(live, -1, setup)
        val a = channel(after, 0)
        assertEquals("auto", a["mode"]!!.jsonPrimitive.content)
        assertEquals("A", a["name"]!!.jsonPrimitive.content)
        assertEquals(setup["exit"], a["exit"])
        assertEquals("1", a["max_layers"]!!.jsonPrimitive.content)
        assertEquals(channel(live, 0)["take_profit_plan"], a["take_profit_plan"])
        assertEquals(channel(live, 1), channel(after, 1))
    }

    @Test fun aStrategySavedFromTheAppKeepsTheEnginesNewerFields() {
        val liveS = Json.parseToJsonElement("""{"strategies": [{"id": "s1", "name": "A", "rollover_guard": true, "future_key": 7,
            "exits": {"trail_bars": 20, "future_exit": 2}}]}""").jsonObject
        val edited = Json.parseToJsonElement("""{"strategies": [{"id": "s1", "name": "B", "exits": {"trail_bars": 30}}, {"id": "s2", "name": "C"}]}""").jsonObject
        val out = SettingsJson.overlay(liveS, edited)["strategies"]!!.jsonArray
        val s1 = out[0].jsonObject
        assertEquals("B", s1["name"]!!.jsonPrimitive.content)
        assertEquals("7", s1["future_key"]!!.jsonPrimitive.content)
        // A field the app models and left out is off now: not brought back.
        assertEquals(null, s1["rollover_guard"])
        assertEquals("30", s1["exits"]!!.jsonObject["trail_bars"]!!.jsonPrimitive.content)
        assertEquals("2", s1["exits"]!!.jsonObject["future_exit"]!!.jsonPrimitive.content)
        assertEquals("C", out[1].jsonObject["name"]!!.jsonPrimitive.content)
    }
}

