package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChannelRulesTest {
    private val owners = listOf(
        TakeProfitStep(target = 1, closePct = 50.0, stopAfter = "breakeven"),
        TakeProfitStep(target = 2, closePct = 20.0),
    )

    @Test
    fun theOwnersPlanReadsTheWayHeSaidIt() {
        val rules = ChannelRules(takeProfitPlan = owners)
        assertEquals("50% at TP1, 20% at TP2, rest runs to TP3; stop to breakeven after TP1", rules.summary())
        assertEquals(
            "50% at TP1, 20% at TP2, rest runs; stop to breakeven after TP1",
            rules.copy(exit = ChannelExitView(brokerTarget = 0)).summary(),
        )
    }

    @Test
    fun theSummarySaysWhatTodayDoesWithoutAPlan() {
        assertEquals("No plan: all of it closes at TP2", ChannelRules().summary())
        assertEquals("No plan: it all runs on the stop", ChannelRules(exit = ChannelExitView(brokerTarget = 0)).summary())
        val all = ChannelRules(takeProfitPlan = listOf(TakeProfitStep(1, 60.0), TakeProfitStep(2, 40.0, "previous_target")))
        assertEquals("60% at TP1, 40% at TP2; stop to TP1 after TP2", all.summary())
    }

    @Test
    fun aPlanTheEngineWouldRefuseIsCaughtBeforeSaving() {
        assertNull(ChannelRules(takeProfitPlan = owners).problem())
        assertNotNull(ChannelRules(takeProfitPlan = listOf(TakeProfitStep(1, 80.0), TakeProfitStep(2, 30.0))).problem())
        assertNotNull(ChannelRules(takeProfitPlan = listOf(TakeProfitStep(2, 10.0), TakeProfitStep(1, 10.0))).problem())
        assertNotNull(ChannelRules(takeProfitPlan = listOf(TakeProfitStep(0, 10.0))).problem())
        assertNotNull(ChannelRules(layerWeights = listOf(1.0, 0.0)).problem())
    }

    /** Saving the rules must not lose anything the app does not model. */
    /** Owner, 29 Nov: signal trades with 15-pip stops had no room to breathe. */
    @Test
    fun theSmallAccountCloserIsOffUnlessTurnedOnAndCanBeTurnedOffAgain() {
        val settings = Json.parseToJsonElement("""{"signal_channels": [{"id": -1, "name": "A", "mode": "auto"}]}""").jsonObject
        val start = ChannelRules.from(settings, -1)!!
        assertEquals(false, start.closeAllWhenTooSmall)
        val on = ChannelRules.merge(settings, start.copy(closeAllWhenTooSmall = true))
        assertEquals("true", on["signal_channels"]!!.jsonArray[0].jsonObject["close_all_when_too_small"].toString())
        val off = ChannelRules.merge(on, ChannelRules.from(on, -1)!!.copy(closeAllWhenTooSmall = false))
        assertEquals(false, ChannelRules.from(off, -1)!!.closeAllWhenTooSmall)
    }

    @Test
    fun theSmallestStopIsSavedReadBackAndCanBeTurnedOffAgain() {
        val settings = Json.parseToJsonElement("""{"signal_channels": [{"id": -1, "name": "A", "mode": "auto", "max_stop_pips": 400.0}]}""").jsonObject
        val start = ChannelRules.from(settings, -1)!!
        assertEquals(0.0, start.minStopPips, 0.0)
        val on = ChannelRules.merge(settings, start.copy(minStopPips = 40.0))
        assertEquals(40.0, ChannelRules.from(on, -1)!!.minStopPips, 0.0)
        assertEquals("400.0", on["signal_channels"]!!.jsonArray[0].jsonObject["max_stop_pips"].toString())
        val off = ChannelRules.merge(on, ChannelRules.from(on, -1)!!.copy(minStopPips = 0.0))
        assertEquals(0.0, ChannelRules.from(off, -1)!!.minStopPips, 0.0)
        assertEquals("The smallest stop cannot be negative", start.copy(minStopPips = -5.0).problem())
        assertEquals(1, com.golddesk.mobile.ui.moreOptionsChanged(start.copy(minStopPips = 40.0)) - com.golddesk.mobile.ui.moreOptionsChanged(start))
    }

    /** Owner, 23 Nov: set how much to risk per channel. */
    @Test
    fun riskPerChannelIsReadSavedAndSaidInWords() {
        val settings = Json.parseToJsonElement("""{"signal_channels": [
            {"id": -1, "name": "A", "mode": "auto", "risk_pct": 0.5, "lots_per_100": 0.01, "lot_rule_max_risk_pct": 5.0, "risk_cap_pct": 1.0},
            {"id": -2, "name": "B", "mode": "auto", "risk_pct": 0.5, "lots_per_100": 0.01}
        ]}""").jsonObject
        val a = ChannelRules.from(settings, -1)!!
        assertEquals(false, a.sizedByRisk)
        assertEquals("0.01 lots per 100 of balance, at most 5% at risk", a.sizeLine())
        val byRisk = a.copy(lotsPer100 = 0.0, riskPct = 0.25)
        assertEquals("Risks 0.25% of the account on each trade idea", byRisk.sizeLine())
        val saved = ChannelRules.merge(settings, byRisk)
        val back = ChannelRules.from(saved, -1)!!
        assertEquals(true, back.sizedByRisk)
        assertEquals(0.25, back.riskPct, 0.0)
        // The other channel and the fields this screen does not edit are untouched.
        assertEquals(false, ChannelRules.from(saved, -2)!!.sizedByRisk)
        assertEquals("1.0", saved["signal_channels"]!!.jsonArray[0].jsonObject["risk_cap_pct"].toString())
        assertEquals("Risk per trade idea is more than 0% and at most 100%", byRisk.copy(riskPct = 0.0).problem())
        assertEquals("Lots per 100 cannot be negative", a.copy(lotsPer100 = -0.01).problem())
        assertEquals(null, byRisk.problem())
    }

    @Test
    fun savingRulesChangesOnlyTheRules() {
        val raw = """{
            "symbols": ["XAUUSD"], "auto_cull": {"enabled": true, "approved_holds": [-2]},
            "signal_channels": [
                {"id": -1, "name": "A", "mode": "auto", "breakeven_at_r": 1.0, "trail_r": 0.5,
                 "exit": {"broker_target": 2, "lock_at_first_pips": 20.0, "ladder": true, "bank_total_pips": null, "stagger_targets": false},
                 "dialect": {"future_parser_option": [1]}},
                {"id": -2, "name": "B", "mode": "notify", "take_profit_plan": [{"target": 1, "close_pct": 100.0, "stop_after": "keep"}]}
            ]
        }"""
        val settings = Json.parseToJsonElement(raw).jsonObject
        val base = ChannelRules.from(settings, -1)!!
        val rules = base.copy(
            takeProfitPlan = owners, zoneEntry = "far_edge", acceptRelayers = false, exit = base.exit.copy(brokerTarget = 0),
        )
        val merged = ChannelRules.merge(settings, rules)
        val a = merged["signal_channels"]!!.jsonArray[0].jsonObject
        val before = settings["signal_channels"]!!.jsonArray[0].jsonObject
        for (key in listOf("mode", "breakeven_at_r", "trail_r", "dialect")) assertEquals(key, before[key], a[key])
        val exit = a["exit"] as JsonObject
        assertEquals("0", exit["broker_target"]!!.jsonPrimitive.content)
        assertEquals(before["exit"]!!.jsonObject["lock_at_first_pips"], exit["lock_at_first_pips"])
        assertEquals("true", exit["ladder"]!!.jsonPrimitive.content)
        assertTrue(exit.containsKey("bank_total_pips"))
        assertEquals("far_edge", a["zone_entry"]!!.jsonPrimitive.content)
        assertEquals(rules, ChannelRules.from(merged, -1))
        assertEquals(settings["signal_channels"]!!.jsonArray[1], merged["signal_channels"]!!.jsonArray[1])
        assertEquals(settings["auto_cull"], merged["auto_cull"])

        // Profit-lock fields round-trip cleanly when edited explicitly.
        val locked = rules.copy(
            afterBreakeven = "trail",
            trailPips = 35.0,
            exit = rules.exit.copy(ladder = false, lockAtFirstPips = 10.0),
        )
        val mergedLocked = ChannelRules.merge(settings, locked)
        assertEquals(locked, ChannelRules.from(mergedLocked, -1))
    }
}
