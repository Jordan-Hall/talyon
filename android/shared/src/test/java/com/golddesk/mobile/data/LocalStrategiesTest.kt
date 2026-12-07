package com.golddesk.mobile.data

import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalStrategiesTest {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }
    private val btc = LocalStrategies.Preset.BTC
    private val gold = LocalStrategies.Preset.GOLD

    @Test fun presetsStartOffAndCarryTheDesksParameters() {
        val st = LocalStrategies.strategy(btc, "BTCUSD")
        assertFalse(st.enabled)
        assertEquals("h1_breakout", st.id)
        assertEquals("H1", st.timeframe)
        assertEquals(3.0, st.tpR, 0.0)
        assertEquals(0, st.cooldownBars)
        assertFalse(st.withBiasOnly)
        assertEquals(List(7) { true }, st.session.days)
        val model = st.entry.model
        assertEquals("h1_breakout", st.entry.kind)
        assertEquals("1.5", model["stop_atr"]!!.jsonPrimitive.content)
        assertEquals("not_against", model["h4"]!!.jsonPrimitive.content)
        assertEquals("3.0", model["max_mom_atr"]!!.jsonPrimitive.content)
        assertEquals("65.0", model["min_stop"]!!.jsonPrimitive.content)
        assertEquals("true", model["continuous"]!!.jsonPrimitive.content)
        assertEquals("false", LocalStrategies.strategy(gold, "XAUUSD").entry.model["continuous"]!!.jsonPrimitive.content)
        assertFalse(gold.proven)
        assertFalse(btc.proven) // 23 Nov replay as the phone runs it: out-of-sample PF 0.84
        assertTrue(gold.note.contains("Unverified edge in out-of-sample testing"))
        assertEquals("gold_breakout_h1", gold.id)
        assertFalse("daily results match by tag substring", gold.id.contains(btc.id))
    }

    @Test fun defaultSettingsHaveNothingOn() {
        val fresh = CoreSettings()
        for (p in LocalStrategies.Preset.values()) assertFalse(LocalStrategies.isOn(p, fresh.strategies))
    }

    @Test fun oneTapAddsThePresetOnAndWatchesItsMarket() {
        val before = CoreSettings(symbols = listOf("XAUUSD"))
        val on = LocalStrategies.set(before, btc, "BTCUSD.r", on = true)
        assertTrue(LocalStrategies.isOn(btc, on.strategies))
        assertEquals(listOf("BTCUSD.r"), on.strategies.single().symbols)
        assertTrue("BTCUSD.r" in on.symbols)
        assertFalse(LocalStrategies.isOn(gold, on.strategies))
        // Off keeps the strategy (and the owner's edits) and only flips the switch.
        val edited = on.copy(strategies = on.strategies.map { it.copy(riskPct = 0.5) })
        val off = LocalStrategies.set(edited, btc, "BTCUSD.r", on = false)
        assertEquals(1, off.strategies.size)
        assertFalse(off.strategies[0].enabled)
        assertEquals(0.5, off.strategies[0].riskPct, 0.0)
    }

    @Test fun onlyTheBuiltInRuleCountsAsThePresetOn() {
        // Same id, different rule: not the built-in strategy.
        assertFalse(LocalStrategies.isOn(btc, listOf(Strategy(id = "h1_breakout", enabled = true))))
    }

    @Test fun theModelSurvivesASettingsRoundTrip() {
        val settings = LocalStrategies.set(CoreSettings(), btc, "BTCUSD", on = true)
        val text = json.encodeToString(settings)
        val back = json.decodeFromString<CoreSettings>(text)
        assertEquals(settings.strategies, back.strategies)
        val entry = json.parseToJsonElement(text).jsonObject["strategies"]!!.jsonArray[0].jsonObject["entry"]!!.jsonObject
        assertEquals("h1_breakout", entry["kind"]!!.jsonPrimitive.content)
    }

    @Test fun theHourlyExitIsOnForBtcAndOffForGoldUntilChosen() {
        assertTrue(LocalStrategies.h1AgainstOn(btc, null))
        assertFalse(LocalStrategies.h1AgainstOn(gold, null))
        assertTrue(LocalStrategies.h1AgainstOn(btc, LocalStrategies.strategy(btc, "BTCUSD")))
        assertFalse(LocalStrategies.h1AgainstOn(gold, LocalStrategies.strategy(gold, "XAUUSD")))
        assertFalse(LocalStrategies.h1AgainstOn(btc, LocalStrategies.strategy(btc, "BTCUSD").copy(exitH1Against = false)))
        assertTrue(LocalStrategies.h1AgainstOn(gold, LocalStrategies.strategy(gold, "XAUUSD").copy(exitH1Against = true)))
        // Unchosen, the preset's default is left to the engine: CoreClient's JSON writes nothing.
        val wire = Json { ignoreUnknownKeys = true; encodeDefaults = true; explicitNulls = false }
        val o = wire.parseToJsonElement(wire.encodeToString(LocalStrategies.strategy(btc, "BTCUSD"))).jsonObject
        assertFalse(o.containsKey("exit_h1_against"))
        assertFalse(o.containsKey("silence_posts"))
    }

    @Test fun optionsKeepTheSwitchAndEveryOtherEdit() {
        val on = LocalStrategies.set(CoreSettings(symbols = listOf("XAUUSD")), btc, "BTCUSD", on = true)
        val edited = on.copy(strategies = on.strategies.map { it.copy(tpR = 4.0, maxPositions = 2) } + Strategy(id = "mine", enabled = true))
        val after = LocalStrategies.setOptions(edited, btc, "BTCUSD", 2.0, false)
        val st = after.strategies.first { it.id == btc.id }
        assertTrue(st.enabled)
        assertEquals(2.0, st.riskPct, 0.0)
        assertEquals(false, st.exitH1Against)
        assertEquals(4.0, st.tpR, 0.0)
        assertEquals(2, st.maxPositions)
        assertEquals(edited.strategies.first { it.id == "mine" }, after.strategies.first { it.id == "mine" })
        assertEquals(edited.symbols, after.symbols)
        // A preset not there yet is added, switched off.
        val added = LocalStrategies.setOptions(CoreSettings(), gold, "XAUUSD", 0.5, true)
        assertFalse(added.strategies.single().enabled)
        assertEquals(0.5, added.strategies.single().riskPct, 0.0)
        assertEquals(true, added.strategies.single().exitH1Against)
        // The options survive the settings round trip with the contract's keys.
        val o = json.parseToJsonElement(json.encodeToString(after)).jsonObject["strategies"]!!.jsonArray[0].jsonObject
        assertEquals("false", o["exit_h1_against"]!!.jsonPrimitive.content)
    }

    @Test(expected = IllegalArgumentException::class) fun riskPerTradeMustBeAboveZero() {
        LocalStrategies.setOptions(CoreSettings(), btc, "BTCUSD", 0.0, true)
    }

    @Test(expected = IllegalArgumentException::class) fun riskPerTradeIsAtMostAHundred() {
        LocalStrategies.setOptions(CoreSettings(), btc, "BTCUSD", 100.5, true)
    }

    @Test fun brokerNamesAreResolved() {
        assertEquals("BTCUSD", LocalStrategies.brokerSymbol(btc, emptyList()))
        assertEquals("BTCUSD", LocalStrategies.brokerSymbol(btc, listOf("XAUUSD", "BTCUSD")))
    }
}
