package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class SetupAdoptionTest {
    private fun obj(s: String) = Json.parseToJsonElement(s).jsonObject

    /** What the hub sent last time, as the desk's settings had it. */
    private val old = obj("""{"breakeven_at_pips": 30.0, "after_breakeven": "hold", "range_layers": 3,
        "exit": {"broker_target": 2, "lock_at_first_pips": null, "ladder": true}, "risk_pct": 0.5}""")

    /** The desk's channel since: breakeven at 20, TP1 at the broker. */
    private val new = obj("""{"breakeven_at_pips": 20.0, "after_breakeven": "hold", "range_layers": 3,
        "exit": {"broker_target": 1, "lock_at_first_pips": null, "ladder": false}, "risk_pct": 0.5}""")

    /** The phone's engine: the old setup on channel -7, as it writes numbers, plus keys of its own. */
    private fun settings(channel: String = """{"id": -7, "name": "VIP", "mode": "auto", "breakeven_at_pips": 30, "after_breakeven": "hold",
        "range_layers": 3, "exit": {"lock_at_first_pips": null, "broker_target": 2, "ladder": true}, "risk_pct": 0.5,
        "trail_pips": 30.0}""") = obj("""{"poll_ms": 200, "signal_channels": [$channel, {"id": -8, "name": "Other", "mode": "off"}]}""")

    private val applied = AppliedSetup(SetupAdoption.hash(old), old)

    private fun channel(s: JsonObject, id: Long) = s["signal_channels"]!!.jsonArray.map { it.jsonObject }.first { SettingsJson.idOf(it) == id }

    @Test fun anUntouchedChannelTakesTheNewSetup() {
        val step = SetupAdoption.decide(settings(), -7, new, applied, null) as SetupStep.Adopt
        val c = channel(step.settings, -7)
        assertEquals(20.0, c["breakeven_at_pips"]!!.jsonPrimitive.content.toDouble(), 0.0)
        assertEquals("1", c["exit"]!!.jsonObject["broker_target"]!!.jsonPrimitive.content)
        assertEquals(SetupAdoption.hash(new), step.applied.hash)
        // The phone's own keys stay: its id, name, mode and what no setup sets.
        assertEquals("auto", c["mode"]!!.jsonPrimitive.content)
        assertEquals("VIP", c["name"]!!.jsonPrimitive.content)
        assertEquals("30.0", c["trail_pips"]!!.jsonPrimitive.content)
        assertEquals(channel(settings(), -8), channel(step.settings, -8))
        assertEquals(200, step.settings["poll_ms"]!!.jsonPrimitive.content.toInt())
    }

    @Test fun aModeInTheSetupNeverReachesTheChannel() {
        val withMode = JsonObject(new + ("mode" to JsonPrimitive("off")) + ("name" to JsonPrimitive("Renamed")))
        val step = SetupAdoption.decide(settings(), -7, withMode, applied, null) as SetupStep.Adopt
        assertEquals("auto", channel(step.settings, -7)["mode"]!!.jsonPrimitive.content)
        assertEquals("VIP", channel(step.settings, -7)["name"]!!.jsonPrimitive.content)
        // Nor does it count towards the setup: the same hash with or without it.
        assertEquals(SetupAdoption.hash(new), SetupAdoption.hash(withMode))
    }

    @Test fun theDesksSizingNeverReachesThePhone() {
        val bigger = JsonObject(new + mapOf(
            "risk_pct" to JsonPrimitive(3.0), "lots_per_100" to JsonPrimitive(0.5), "max_baskets" to JsonPrimitive(9),
            "symbols" to Json.parseToJsonElement("[\"BTCUSD\"]"),
        ))
        val step = SetupAdoption.decide(settings(), -7, bigger, applied, null) as SetupStep.Adopt
        val c = channel(step.settings, -7)
        assertEquals(20.0, c["breakeven_at_pips"]!!.jsonPrimitive.content.toDouble(), 0.0)
        assertEquals(0.5, c["risk_pct"]!!.jsonPrimitive.content.toDouble(), 0.0)
        assertNull(c["lots_per_100"])
        assertNull(c["max_baskets"])
        assertNull(c["symbols"])
        // A sizing change alone is no new recommendation.
        assertEquals(SetupAdoption.hash(new), SetupAdoption.hash(bigger))
    }

    @Test fun aChannelTheOwnerChangedIsOfferedNotChanged() {
        val mine = settings("""{"id": -7, "name": "VIP", "mode": "auto", "breakeven_at_pips": 50.0, "after_breakeven": "hold",
            "range_layers": 3, "exit": {"broker_target": 2, "lock_at_first_pips": null, "ladder": true}, "risk_pct": 0.5}""")
        val step = SetupAdoption.decide(mine, -7, new, applied, null) as SetupStep.Offer
        assertEquals(SetupAdoption.hash(new), step.hash)
        assertTrue(step.changes.toString(), step.changes.contains("Breakeven: at +50 pips → at +20 pips"))
        assertTrue(step.changes.toString(), step.changes.contains("Take-profit at the broker: TP2 → TP1"))
        assertTrue(step.changes.toString(), step.changes.contains("From TP2 on: stops step up behind each target → stops stay put"))
        assertEquals(3, step.changes.size)
    }

    @Test fun aDismissedSetupStaysQuietUntilANewerOne() {
        val mine = settings("""{"id": -7, "name": "VIP", "mode": "auto", "breakeven_at_pips": 50.0}""")
        assertSame(SetupStep.Unchanged, SetupAdoption.decide(mine, -7, new, applied, SetupAdoption.hash(new)))
        assertTrue(SetupAdoption.decide(mine, -7, new, applied, "an-older-one") is SetupStep.Offer)
    }

    @Test fun theSameSetupAgainDoesNothing() {
        val on = SetupAdoption.decide(settings(), -7, old, applied, null)
        assertSame(SetupStep.Unchanged, on)
        // And one the owner moved away from is not pushed back on them.
        val mine = settings("""{"id": -7, "name": "VIP", "mode": "auto", "breakeven_at_pips": 50.0}""")
        assertSame(SetupStep.Unchanged, SetupAdoption.decide(mine, -7, old, applied, null))
    }

    @Test fun numbersAndKeyOrderAreNotChanges() {
        val reordered = obj("""{"risk_pct": 0.50, "exit": {"ladder": true, "lock_at_first_pips": null, "broker_target": 2.0},
            "range_layers": 3.0, "after_breakeven": "hold", "breakeven_at_pips": 30}""")
        assertEquals(SetupAdoption.hash(old), SetupAdoption.hash(reordered))
        assertTrue(SetupAdoption.holds(channel(settings(), -7), reordered))
        assertEquals(SetupAdoption.hash(obj("""{"breakeven_at_pips": 1e9}""")), SetupAdoption.hash(obj("""{"breakeven_at_pips": 1000000000.0}""")))
    }

    @Test fun aChannelWithNoRecordIsRememberedIfItMatchesAndOfferedIfNot() {
        val matching = SetupAdoption.decide(settings(), -7, old, null, null) as SetupStep.Remember
        assertEquals(SetupAdoption.hash(old), matching.applied.hash)
        // Added before records were kept: whose changes these are is unknown, so it is only offered.
        assertTrue(SetupAdoption.decide(settings(), -7, new, null, null) is SetupStep.Offer)
    }

    @Test fun aKeyThePhonesEngineDoesNotHaveIsNoDifference() {
        val newer = JsonObject(old + ("some_future_rule" to JsonPrimitive(true)) +
            ("exit" to JsonObject(old["exit"]!!.jsonObject + ("future_exit" to JsonPrimitive(3)))))
        assertTrue(SetupAdoption.holds(channel(settings(), -7), newer))
        // So a channel on the older setup still counts as untouched and takes it.
        val step = SetupAdoption.decide(settings(), -7, JsonObject(newer + ("range_layers" to JsonPrimitive(1))), applied, null)
        assertTrue(step is SetupStep.Adopt)
    }

    @Test fun whatTheOldSetupSetAndTheNewDoesNotGoesBackToTheDefault() {
        val c = obj("""{"id": -7, "name": "VIP", "mode": "auto", "breakeven_on_total": true, "breakeven_at_pips": 40, "trail_pips": 30}""")
        val out = SetupAdoption.adopt(c, obj("""{"breakeven_on_total": true, "breakeven_at_pips": 40}"""), obj("""{"breakeven_at_pips": 20}"""))
        assertFalse("breakeven_on_total" in out)
        assertEquals("20", out["breakeven_at_pips"]!!.jsonPrimitive.content)
        assertEquals("30", out["trail_pips"]!!.jsonPrimitive.content)
    }

    @Test fun aChannelTheEngineDoesNotHaveIsLeftToBeAdded() {
        assertSame(SetupStep.Unchanged, SetupAdoption.decide(settings(), -99, new, applied, null))
    }

    @Test fun theRecordSurvivesThePrefsAndABrokenOneIsNoRecord() {
        assertEquals(applied, SetupAdoption.decode(SetupAdoption.encode(applied)))
        assertNull(SetupAdoption.decode("{not json"))
        assertNull(SetupAdoption.decode(null))
    }

    @Test fun changesAreSaidInWords() {
        val c = obj("""{"take_profit_plan": [], "entry_offset_pips": 0.0, "layer_weights": [], "ladder_layers": 0,
            "breakeven_at_pips": 20.0, "require_stated_stop": true}""")
        val s = obj("""{"take_profit_plan": [{"target": 1, "close_pct": 33.0, "stop_after": "keep"}, {"target": 2, "close_pct": 33.0, "stop_after": "breakeven"}],
            "entry_offset_pips": 50.0, "layer_weights": [1.0, 2.0, 4.0], "ladder_layers": 3, "breakeven_at_pips": 1e9, "require_stated_stop": false}""")
        assertEquals(
            listOf(
                "Partial closes: none → 33% at TP1, 33% at TP2 then stop to entry",
                "Calls without a stop: skipped → taken with the desk's default stop",
                "Our own entries on a single-price call: none → 3",
                "Lots per entry: the same on each → 1 : 2 : 4",
                "Entry: at the posted price → 50 pips better than posted",
                "Breakeven: at +20 pips → off",
            ),
            SetupAdoption.changes(c, s),
        )
    }
}
