package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RuleDraftTest {
    private fun obj(s: String): JsonObject = Json.parseToJsonElement(s).jsonObject

    @Test fun valueMetricBuildsItsJson() {
        val d = RuleDraft(metric = RuleMetric.RiskPct, value = "1.5", markets = "xauusd, btcusd", days = setOf(5, 1), who = RuleWho.Own)
        assertNull(d.problem())
        assertEquals(obj("""{"when":{"event":"entry","who":"own","symbols":["XAUUSD","BTCUSD"],"days":[1,5]},
            "limit":{"metric":"risk_pct","op":"max","value":1.5,"window":"trade"},"action":"refuse"}"""), d.toJson())
    }

    @Test fun lossLimitIsSentNegative() {
        val d = RuleDraft(metric = RuleMetric.DayPnlPct, value = "3", action = RuleAction.StopForDay)
        assertNull(d.problem())
        val limit = d.toJson()["limit"]!!.jsonObject
        assertEquals(obj("""{"metric":"day_pnl_pct","op":"min","value":-3,"window":"day"}"""), limit)
        assertEquals("stop_for_day", d.toJson()["action"].toString().trim('"'))
    }

    @Test fun yesNoMetricNeedsNoValue() {
        val d = RuleDraft(metric = RuleMetric.AddToLoser)
        assertNull(d.problem())
        assertEquals(obj("""{"metric":"add_to_loser","op":"is","value":1,"window":"trade"}"""), d.toJson()["limit"]!!.jsonObject)
        val stop = RuleDraft(metric = RuleMetric.HasStop)
        assertEquals(obj("""{"metric":"has_stop","op":"is","value":0,"window":"trade"}"""), stop.toJson()["limit"]!!.jsonObject)
    }

    @Test fun holdingMetricWithCloseTrades() {
        val d = RuleDraft(metric = RuleMetric.HoldingWeekend, action = RuleAction.CloseTrades)
        assertNull(d.problem())
        val json = d.toJson()
        assertEquals("holding", json["when"]!!.jsonObject["event"].toString().trim('"'))
        assertEquals("close_trades", json["action"].toString().trim('"'))
    }

    @Test fun pauseIsATaggedObject() {
        val d = RuleDraft(metric = RuleMetric.LossStreak, value = "2", action = RuleAction.Pause, pauseMinutes = "45")
        assertEquals(obj("""{"pause_minutes":45}"""), d.toJson()["action"]!!.jsonObject)
    }

    @Test fun hoursCarryTheirZone() {
        val d = RuleDraft(metric = RuleMetric.TradesDay, value = "3", from = "8:00", to = "16:30", zone = RuleZone.NewYork)
        assertNull(d.problem())
        assertEquals(obj("""{"from_min":480,"to_min":990,"utc_offset_min":-300,"zone":"new_york"}"""), d.toJson()["when"]!!.jsonObject["hours"]!!.jsonObject)
        assertNotNull(d.copy(from = "09:00", to = "").problem())
        assertNotNull(d.copy(from = "09:00", to = "09:00").problem())
    }

    @Test fun closeTradesIsOnlyOfferedForHoldingMetrics() {
        for (m in RuleMetric.values()) {
            val offered = RuleDraft.allowedActions(m)
            assertEquals(m.key, m.isHolding, RuleAction.CloseTrades in offered)
            // A holding rule can only close trades: refusing or pausing would never act on a held trade.
            assertEquals(m.key, !m.isHolding, RuleAction.Refuse in offered)
        }
        val entry = RuleDraft(metric = RuleMetric.HoldingOvernight, action = RuleAction.CloseTrades).withMetric(RuleMetric.RiskPct)
        assertEquals(RuleAction.Refuse, entry.action)
        assertFalse(entry.copy(action = RuleAction.CloseTrades).problem() == null)
    }

    @Test fun valueIsChecked() {
        assertNotNull(RuleDraft(metric = RuleMetric.RiskPct, value = "").problem())
        assertNotNull(RuleDraft(metric = RuleMetric.RiskPct, value = "50").problem())
        assertNotNull(RuleDraft(metric = RuleMetric.WithTrend, value = "2").problem())
        assertNull(RuleDraft(metric = RuleMetric.WithTrend, value = "4").problem())
    }

    @Test fun roundTripKeepsTheRulesFields() {
        val originals = listOf(
            """{"id":"r0a1b2c","note":"my words","when":{"event":"entry","who":"auto","symbols":["XAUUSD"],"days":[1,2,3],
                "hours":{"from_min":420,"to_min":600,"utc_offset_min":0,"zone":"london"}},
                "limit":{"metric":"spread_pips","op":"max","value":25,"window":"now"},"action":{"pause_minutes":30},"since_ms":1000}""",
            """{"id":"r123456","note":"","when":{"event":"entry","who":"all","symbols":[],"days":[]},
                "limit":{"metric":"week_pnl_pct","op":"min","value":-5,"window":"week"},"action":"stop_for_day","since_ms":0}""",
            """{"id":"rabcdef","note":"","when":{"event":"holding","who":"own","symbols":[],"days":[],"hours":{"from_min":0,"to_min":1260,"utc_offset_min":-300,"zone":"new_york"}},
                "limit":{"metric":"holding_overnight","op":"is","value":1,"window":"now"},"action":"close_trades","since_ms":5}""",
        )
        for (s in originals) {
            val rule = obj(s)
            val draft = RuleDraft.from(rule)!!
            assertNull(draft.problem())
            assertEquals(s, rule, draft.toJson())
        }
    }

    private fun streak() = RuleDraft(metric = RuleMetric.LossStreak, value = "2", action = RuleAction.Pause, pauseMinutes = "30")

    @Test fun aRuleWithoutStepsSendsNoThen() {
        assertNull(streak().toJson()["then"])
    }

    @Test fun stepsGoToTheEngineInItsShape() {
        val d = streak().copy(steps = listOf(
            StepDraft(StepTrigger.MoreLosses, "1", RuleAction.StopForDay, sameDay = true),
            StepDraft(StepTrigger.StraightAfter, "", RuleAction.CloseTrades),
        ))
        assertNull(d.problem())
        assertEquals(Json.parseToJsonElement("""[
            {"after":{"metric":"losses_day","op":"max","value":1,"window":"day"},"same_day":true,"action":"stop_for_day"},
            {"same_day":false,"action":"close_trades"}]"""), d.toJson()["then"])
        assertEquals(". Then, 1 more loss today: stop all trading for the day", d.steps[0].tail())
        assertEquals(". Then: close all trades", d.steps[1].tail())
        assertEquals(". Then, 2 more losses: pause trading for 15 min",
            StepDraft(StepTrigger.MoreLosses, "2", RuleAction.Pause, "15", sameDay = false).tail())
        assertEquals(obj("""{"metric":"day_pnl_pct","op":"min","value":-3,"window":"day"}"""),
            StepDraft(StepTrigger.DayDown, "3", RuleAction.StopForDay).toJson()["after"])
    }

    @Test fun stepsComeBackFromTheEnginesJson() {
        val d = streak().copy(steps = listOf(
            StepDraft(StepTrigger.DayDown, "3", RuleAction.Pause, "60", sameDay = false),
            StepDraft(StepTrigger.MoreLosses, "1", RuleAction.StopForDay, sameDay = false),
            StepDraft(StepTrigger.StraightAfter, "", RuleAction.CloseTrades, sameDay = false),
        ))
        val back = RuleDraft.from(d.toJson())!!
        assertEquals(d.toJson(), back.toJson())
        assertEquals(3, back.steps.size)
        assertEquals(StepTrigger.DayDown, back.steps[0].trigger)
        assertEquals("60", back.steps[0].pauseMinutes)
    }

    @Test fun onlyWhatCanFollowTheStepAboveIsOffered() {
        assertEquals(emptyList<StepTrigger>(), StepDraft.triggersAfter(RuleAction.CloseTrades))
        assertEquals(listOf(StepTrigger.StraightAfter), StepDraft.triggersAfter(RuleAction.StopForDay))
        assertEquals(3, StepDraft.triggersAfter(RuleAction.Pause).size)
        assertEquals(listOf(RuleAction.CloseTrades), StepDraft.actionsFor(RuleAction.Pause, StepTrigger.StraightAfter))
        assertEquals(listOf(RuleAction.CloseTrades), StepDraft.actionsFor(RuleAction.StopForDay, StepTrigger.StraightAfter))
        assertEquals(StepDraft(StepTrigger.StraightAfter, action = RuleAction.CloseTrades), StepDraft.after(RuleAction.StopForDay))
    }

    @Test fun aStepThatCanNeverHappenIsAProblem() {
        val stopped = streak().copy(action = RuleAction.StopForDay, steps = listOf(StepDraft(StepTrigger.MoreLosses, "1", RuleAction.StopForDay)))
        assertEquals("Step 2: That cannot come after the step above.", stopped.problem())
        val shallow = RuleDraft(metric = RuleMetric.DayPnlPct, value = "3", action = RuleAction.Pause, pauseMinutes = "30",
            steps = listOf(StepDraft(StepTrigger.DayDown, "2", RuleAction.StopForDay)))
        assertEquals("Step 2: The day must be down more than 3% for this step to happen.", shallow.problem())
        assertNotNull(streak().copy(steps = listOf(StepDraft(StepTrigger.MoreLosses, "0"))).problem())
        // A rule about trade size cannot have steps, and changing to one drops them.
        assertTrue(streak().copy(steps = listOf(StepDraft())).withMetric(RuleMetric.RiskPct).steps.isEmpty())
    }

    @Test fun stepsStopAtFiveLinksAndAfterClosing() {
        var d = streak()
        assertTrue(d.canAddStep)
        d = d.copy(steps = List(4) { StepDraft(StepTrigger.MoreLosses, "1", RuleAction.Pause, "10") })
        assertFalse(d.canAddStep)
        assertFalse(streak().copy(steps = listOf(StepDraft(StepTrigger.StraightAfter, "", RuleAction.CloseTrades))).canAddStep)
    }

    @Test fun aStepGoesOnTheEndOfARuleReadFromWords() {
        val rule = streak().toJson()
        assertTrue(RuleDraft.canAddStep(rule))
        val one = RuleDraft.withStep(rule, StepDraft(StepTrigger.MoreLosses, "1", RuleAction.StopForDay))
        assertEquals(RuleAction.StopForDay, RuleDraft.lastAction(one))
        val two = RuleDraft.withStep(one, StepDraft.after(RuleAction.StopForDay))
        assertEquals(2, RuleDraft.stepsOf(two).size)
        assertEquals(RuleAction.CloseTrades, RuleDraft.lastAction(two))
        assertFalse(RuleDraft.canAddStep(two))
        assertFalse(RuleDraft.canAddStep(RuleDraft(metric = RuleMetric.RiskPct, value = "1").toJson()))
        assertEquals(3.0, RuleDraft.lowestDayDown(RuleDraft(metric = RuleMetric.DayPnlPct, value = "3", action = RuleAction.Pause).toJson())!!, 0.0)
    }

    @Test fun unknownMetricIsNotEditable() {
        assertNull(RuleDraft.from(obj("""{"when":{"event":"entry"},"limit":{"metric":"mystery","op":"max","value":1},"action":"refuse"}""")))
    }
}
