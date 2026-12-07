package com.golddesk.mobile.ui

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ClarifyModelsTest {
    private val kindBody = """
        {"step":"ask_kind","question":"Which one is it?","other_label":"Something else","options":[
          {"metric":"losses_day","label":"Stop after losses in a day","group":"Results and losses","likely":true},
          {"metric":"day_pnl_pct","label":"Stop when I am down on the day (%)","group":"Results and losses","likely":true},
          {"metric":"risk_pct","label":"How much one trade risks (% of the account)","group":"Risk and size","likely":false},
          {"metric":"lots","label":"How big a trade can be (lots)","group":"Risk and size","likely":false},
          {"metric":"has_stop","label":"Every trade needs a stop","group":"Stops","likely":false}]}
    """.trimIndent()

    @Test fun askKindKeepsTheEnginesOrderAndGroups() {
        val step = ClarifyModels.parse(kindBody) as ClarifyStep.AskKind
        assertEquals("Which one is it?", step.question)
        assertEquals("Something else", step.otherLabel)
        assertEquals(listOf("losses_day", "day_pnl_pct"), ClarifyModels.likely(step.options).map { it.metric })
        val groups = ClarifyModels.groups(step.options)
        assertEquals(listOf("Risk and size", "Stops"), groups.map { it.first })
        assertEquals(listOf("risk_pct", "lots"), groups[0].second.map { it.metric })
        // The likely ones are not listed twice.
        assertFalse(groups.flatMap { it.second }.any { it.likely })
    }

    @Test fun everyStepKindMaps() {
        val v = ClarifyModels.parse("""{"step":"ask_value","question":"How many percent?","unit":"%","min":0.01,"max":20.0}""") as ClarifyStep.AskValue
        assertEquals(ClarifyStep.AskValue("How many percent?", "%", 0.01, 20.0, emptyList()), v)
        val trend = ClarifyModels.parse("""{"step":"ask_value","question":"Which chart?","unit":"hours","min":1,"max":24,"choices":[1,4,24]}""") as ClarifyStep.AskValue
        assertEquals(listOf(1.0, 4.0, 24.0), trend.choices)
        assertEquals(ClarifyStep.AskMarkets("Which?", listOf("XAUUSD", "BTCUSD")),
            ClarifyModels.parse("""{"step":"ask_markets","question":"Which?","options":["XAUUSD","BTCUSD"]}"""))
        assertEquals(ClarifyStep.AskWhen("When?"), ClarifyModels.parse("""{"step":"ask_when","question":"When?"}"""))
        assertEquals(ClarifyStep.AskWho("Whose?"), ClarifyModels.parse("""{"step":"ask_who","question":"Whose?"}"""))
        val a = ClarifyModels.parse(
            """{"step":"ask_action","question":"Then?","options":[{"action":"refuse","label":"Refuse new trades"},{"action":{"pause_minutes":30},"label":"Pause for 30 minutes"}]}""",
        ) as ClarifyStep.AskAction
        assertEquals(listOf("Refuse new trades", "Pause for 30 minutes"), a.options.map { it.label })
        assertEquals(JsonPrimitive("refuse"), a.options[0].action)
        assertEquals(30, (a.options[1].action as JsonObject)["pause_minutes"]!!.jsonPrimitive.content.toInt())
        assertEquals(ClarifyStep.Refuse("Closing trades only works on holding rules."),
            ClarifyModels.parse("""{"step":"refuse","message":"Closing trades only works on holding rules."}"""))
    }

    @Test fun aRuleWithStepsAsksWhichDayAgainMeans() {
        val step = ClarifyModels.parse(
            """{"step":"ask_same_day","question":"If I lose again: the same day, or any time?","options":[
              {"label":"Same day","same_day":true},{"label":"Any time","same_day":false}]}""",
        ) as ClarifyStep.AskSameDay
        assertEquals("If I lose again: the same day, or any time?", step.question)
        assertEquals(listOf(ClarifyDayChoice("Same day", true), ClarifyDayChoice("Any time", false)), step.options)
        assertTrue(ClarifyModels.parse("""{"step":"ask_same_day","question":"?","options":[]}""") is ClarifyStep.Refuse)
        assertEquals(buildJsonObject { put("same_day", true) }, ClarifyAnswers(sameDay = true).toJson())
        assertNull(ClarifyAnswers().toJson()["same_day"])
        assertEquals("Close all trades", ClarifyModels.actionWords(JsonPrimitive("close_trades")))
    }

    @Test fun confirmCarriesTheRuleUnchangedAndItsReadBack() {
        val body = """{"step":"confirm","rule":{"id":"","note":"x","when":{"event":"entry","who":"all","symbols":[],"days":[]},
            "limit":{"metric":"risk_pct","op":"max","value":1.0,"window":"trade"},"action":"refuse","since_ms":0},
            "read_back":"No trade risks more than 1% of the account"}"""
        val step = ClarifyModels.parse(body) as ClarifyStep.Confirm
        assertEquals("No trade risks more than 1% of the account", step.readBack)
        assertEquals("risk_pct", step.rule["limit"]!!.jsonObject["metric"]!!.jsonPrimitive.content)
        assertEquals("refuse", step.rule["action"]!!.jsonPrimitive.content)
    }

    @Test fun anythingUnreadableIsARefusalNeverAMadeUpQuestion() {
        for (bad in listOf(
            "not json", "{}", """{"step":"ask_kind","question":"q","options":[]}""", """{"step":"ask_value","question":"q"}""",
            """{"step":"ask_action","question":"q","options":[]}""", """{"step":"confirm","rule":{},"read_back":""}""",
            """{"step":"confirm","read_back":"x"}""", """{"step":"dance"}""",
        )) {
            val got = ClarifyModels.parse(bad)
            assertTrue("$bad -> $got", got is ClarifyStep.Refuse)
            assertEquals(ClarifyModels.FAILED, (got as ClarifyStep.Refuse).message)
        }
    }

    @Test fun answersGoToTheEngineInItsShape() {
        assertEquals(JsonObject(emptyMap()), ClarifyAnswers().toJson())
        val full = ClarifyAnswers(
            metric = "loss_streak", value = "2", symbols = listOf("XAUUSD"), days = listOf(1, 2),
            hours = ClarifyHours("8am", "5pm", "new_york"), who = "own", action = buildJsonObject { put("pause_minutes", 30) },
        ).toJson()
        assertEquals("loss_streak", full["metric"]!!.jsonPrimitive.content)
        assertEquals("2", full["value"]!!.jsonPrimitive.content)
        assertEquals(listOf("XAUUSD"), full["symbols"]!!.jsonArray.map { it.jsonPrimitive.content })
        assertEquals(listOf(1, 2), full["days"]!!.jsonArray.map { it.jsonPrimitive.content.toInt() })
        val hours = full["hours"]!!.jsonObject
        assertEquals(listOf("8am", "5pm", "new_york"), listOf("from", "to", "zone").map { hours[it]!!.jsonPrimitive.content })
        assertEquals("own", full["who"]!!.jsonPrimitive.content)
        assertEquals(30, full["action"]!!.jsonObject["pause_minutes"]!!.jsonPrimitive.content.toInt())
        // An empty list is an answer ("every market", "every day"), not a missing one.
        val every = ClarifyAnswers(symbols = emptyList(), days = emptyList()).toJson()
        assertEquals(JsonArray(emptyList()), every["symbols"])
        assertEquals(JsonArray(emptyList()), every["days"])
        assertNull(every["hours"])
    }

    @Test fun aTypedNumberIsCheckedAgainstTheStepsRange() {
        val step = ClarifyStep.AskValue("How many percent?", "%", 0.01, 20.0, emptyList())
        assertNull(ClarifyModels.valueProblem(step, "1"))
        assertNull(ClarifyModels.valueProblem(step, " 0.5 "))
        assertNull(ClarifyModels.valueProblem(step, "2%"))
        assertNotNull(ClarifyModels.valueProblem(step, ""))
        assertNotNull(ClarifyModels.valueProblem(step, "lots"))
        assertNotNull(ClarifyModels.valueProblem(step, "0"))
        assertNotNull(ClarifyModels.valueProblem(step, "50"))
        assertEquals("Use a number from 0.01 to 20.", ClarifyModels.valueProblem(step, "50"))
    }

    @Test fun answersAreSaidInShortWords() {
        assertEquals("Every day", ClarifyModels.daysWords(emptyList()))
        assertEquals("Weekdays", ClarifyModels.daysWords(listOf(5, 4, 3, 2, 1)))
        assertEquals("Mon, Fri", ClarifyModels.daysWords(listOf(5, 1)))
        assertEquals("Always", ClarifyModels.whenWords(null, null))
        assertEquals("Mon, Wed, 8am to 5pm New York", ClarifyModels.whenWords(listOf(1, 3), ClarifyHours("8am", "5pm", "new_york")))
        assertEquals("8am to 5pm UTC", ClarifyModels.whenWords(emptyList(), ClarifyHours("8am", "5pm", "fixed")))
        assertEquals("Every market", ClarifyModels.marketsWords(emptyList()))
        assertEquals("XAUUSD, BTCUSD", ClarifyModels.marketsWords(listOf("XAUUSD", "BTCUSD")))
        assertEquals("Trades I place by hand", ClarifyModels.whoWords("own"))
        assertEquals("Refuse new trades", ClarifyModels.actionWords(JsonPrimitive("refuse")))
        assertEquals("Pause for 45 minutes", ClarifyModels.actionWords(buildJsonObject { put("pause_minutes", 45) }))
        assertEquals(listOf("Which?", "You: Gold"), ClarifyModels.turns(listOf(ClarifyTurn("Which?", "Gold"))))
    }

    // ---- The assistant's conversation ----

    @Test fun anAskKeepsItsPendingAction() {
        val body = """{"reading":"ask","question":"At what price?","pending":{"action":"set_alert","symbol":"XAUUSD","above":true,"said":["alert me when gold goes above"]}}"""
        val ask = AssistantModels.parse(body) as AssistantReading.Ask
        assertEquals("At what price?", ask.question)
        assertEquals("set_alert", ask.pending!!["action"]!!.jsonPrimitive.content)
        assertEquals(listOf("alert me when gold goes above"), ask.pending!!["said"]!!.jsonArray.map { it.jsonPrimitive.content })
        // A pending object with no action in it is not carried.
        assertNull((AssistantModels.parse("""{"reading":"ask","question":"q","pending":{"said":["x"]}}""") as AssistantReading.Ask).pending)
        assertNull((AssistantModels.parse("""{"reading":"ask","question":"At what price?"}""") as AssistantReading.Ask).pending)
    }

    @Test fun theNextTurnCarriesThePendingActionOnlyAfterAQuestion() {
        val pending = buildJsonObject { put("action", "prepare_order"); put("side", "buy") }
        val ask = AssistantReading.Ask("How many lots?", pending)
        assertEquals(pending, AssistantTalk.contextAfter(ask))
        assertNull(AssistantTalk.contextAfter(AssistantReading.Ask("Which price?")))
        assertNull(AssistantTalk.contextAfter(AssistantReading.Unknown("I can't do that yet")))
        assertNull(AssistantTalk.contextAfter(AssistantReading.Action(AssistantAction.ShowPositions, "Show your open positions")))
        val withContext = AssistantTalk.body("0.02", pending)
        assertEquals("0.02", withContext["text"]!!.jsonPrimitive.content)
        assertEquals(pending, withContext["context"])
        assertNull(AssistantTalk.body("gold m15", null)["context"])
    }

    @Test fun theConversationIsShortTurnsThatFallAway() {
        var turns = emptyList<AssistantTurn>()
        turns = AssistantTalk.turnsAfter(turns, " buy gold ", AssistantReading.Ask("How many lots?", JsonObject(mapOf("action" to JsonPrimitive("prepare_order")))))
        assertEquals(listOf(AssistantTurn(true, "buy gold"), AssistantTurn(false, "How many lots?")), turns)
        turns = AssistantTalk.turnsAfter(turns, "0.02", AssistantReading.Action(AssistantAction.ShowPositions, "Prepare a buy ticket, 0.02 lots."))
        assertEquals(4, turns.size)
        assertEquals("Prepare a buy ticket, 0.02 lots.", turns.last().text)
        repeat(20) { turns = AssistantTalk.turnsAfter(turns, "x$it", AssistantReading.Unknown("no")) }
        assertEquals(AssistantTalk.MAX_TURNS, turns.size)
        assertEquals("x19", turns[turns.size - 2].text)
        assertTrue(turns[turns.size - 2].fromUser)
        assertFalse(turns.last().fromUser)
    }
}
