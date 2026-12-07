package com.golddesk.mobile.ui

import com.golddesk.mobile.data.ChainProgress
import com.golddesk.mobile.data.RuleChange
import com.golddesk.mobile.data.RuleLine
import com.golddesk.mobile.data.RulebookReading
import com.golddesk.mobile.data.RulebookView
import com.golddesk.mobile.data.RulebookWords
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RulebookWordsTest {
    private val min = 60_000L
    private val hour = 60 * min
    private fun rule(id: String): JsonObject = buildJsonObject { put("id", id) }
    private fun line(freeUntil: Long) = RuleLine(rule("r1a2b3c"), "No trade risks more than 1% of the account", freeUntil)

    @Test fun ageInsideTheFreeDayCountsDown() {
        assertEquals("Free to change for 5 h 12 min more", RulebookWords.age(5 * hour + 12 * min, 0))
    }

    @Test fun ageUnderAnHourShowsMinutes() {
        assertEquals("Free to change for 45 min more", RulebookWords.age(1_000_000 + 45 * min, 1_000_000))
    }

    @Test fun ageAfterTheFreeDayIsTwentyFourHours() {
        assertEquals("Changes take 24 hours", RulebookWords.age(1_000, 1_000))
        assertEquals("Changes take 24 hours", RulebookWords.age(1_000, 5_000))
    }

    @Test fun waitingRemovalSaysComesOff() {
        val c = RuleChange("r1a2b3c", 0, 23 * hour + 10 * min, null, null)
        assertEquals("Comes off in 23 h 10 min", RulebookWords.waiting(c, 0))
    }

    @Test fun waitingChangeShowsTheNewText() {
        val c = RuleChange("r1a2b3c", 0, 45 * min, rule("r1a2b3c"), "No trade risks more than 2% of the account")
        assertEquals("Changes in 45 min to: No trade risks more than 2% of the account", RulebookWords.waiting(c, 0))
    }

    @Test fun removeAskInsideAndOutsideTheFreeDay() {
        assertEquals("Remove this rule now?", RulebookWords.removeAsk(line(10 * hour), 0))
        assertEquals(
            "This rule has been on for more than 24 hours, so removing it takes 24 hours. It stays in force until then.",
            RulebookWords.removeAsk(line(10 * hour), 10 * hour))
    }

    @Test fun decodesTheEngineAnswerAndKeepsRulesOpaque() {
        val body = """
            {"rules":[
              {"rule":{"id":"r1a2b3c","when":{"losses_in_a_row":2},"action":{"pause_minutes":45},"extra":1},
               "text":"After two losses in a row, stop for 45 minutes","free_until_ms":123456},
              {"rule":{"id":"r9z8y7","max_risk_pct":1.0},"text":"No trade risks more than 1% of the account","free_until_ms":99}
             ],
             "pending":[{"id":"r9z8y7","requested_ms":1,"effective_ms":86400001,"to":null,"text":null},
                        {"id":"r1a2b3c","requested_ms":2,"effective_ms":86400002,"to":{"id":"r1a2b3c","action":{"pause_minutes":30}},"text":"stop for 30 minutes"}],
             "now_ms":1000,"unknown_field":true}
        """.trimIndent()
        val view = Json { ignoreUnknownKeys = true }.decodeFromString(RulebookView.serializer(), body)
        assertEquals(2, view.rules.size)
        assertEquals("r1a2b3c", view.rules[0].id)
        assertEquals(123456L, view.rules[0].freeUntilMs)
        assertEquals("""{"pause_minutes":45}""", view.rules[0].rule["action"].toString())
        assertEquals(2, view.pending.size)
        assertNull(view.pending[0].to)
        assertEquals("stop for 30 minutes", view.pending[1].text)
        assertEquals(86400002L, view.pending[1].effectiveMs)
        assertEquals(1000L, view.nowMs)
    }

    @Test fun decodesAReading() {
        val body = """{"rules":[{"sentence":"Never risk more than 1% a trade","rule":{"id":"x","max_risk_pct":1.0},"text":"No trade risks more than 1% of the account"}],"unread":["Be nice"]}"""
        val r = Json { ignoreUnknownKeys = true }.decodeFromString(RulebookReading.serializer(), body)
        assertEquals("Never risk more than 1% a trade", r.rules.single().sentence)
        assertTrue(r.unread == listOf("Be nice"))
    }

    private val chainText = "Pause trading for 30 min after 2 losses in a row. Then, 1 more loss today: stop all trading for the day. Then: close all trades"

    @Test fun aReadBackWithStepsIsCutIntoItsLinks() {
        assertEquals(
            listOf("Pause trading for 30 min after 2 losses in a row", "1 more loss today: stop all trading for the day", "Straight after: close all trades"),
            RulebookWords.links(chainText),
        )
        assertEquals(listOf("No trade risks more than 1% of the account"), RulebookWords.links("No trade risks more than 1% of the account"))
        assertEquals(listOf("A", "Once the day is down 3%: stop all trading for the day"),
            RulebookWords.links("A. Then, once the day is down 3%: stop all trading for the day"))
    }

    @Test fun progressSaysHowFarTheRuleGotToday() {
        assertEquals("No step reached today", RulebookWords.progress(ChainProgress(), 3))
        assertEquals("Step 2 of 3 reached today", RulebookWords.progress(ChainProgress(fired = 2), 3))
        assertEquals("Step 3 of 3 reached today", RulebookWords.progress(ChainProgress(fired = 7), 3))
        assertEquals("Starts over at the next trading day", RulebookWords.STARTS_OVER)
    }

    @Test fun decodesARuleWithStepsAndItsProgress() {
        val body = """{"rules":[{"rule":{"id":"c1","then":[{"after":null,"same_day":false,"action":"close_trades"}]},"text":"$chainText",
            "free_until_ms":5,"links":["a","b","c"],"progress":{"fired":1,"fired_ms":[1000],"resets_ms":86400000}}],"pending":[
            {"id":"c1","requested_ms":1,"effective_ms":2,"to":{"id":"c1"},"text":"x","links":["x"]}],"now_ms":1}"""
        val view = Json { ignoreUnknownKeys = true }.decodeFromString(RulebookView.serializer(), body)
        val line = view.rules.single()
        assertEquals(listOf("a", "b", "c"), line.linkLines)
        assertEquals(ChainProgress(1, listOf(1000L), 86_400_000L), line.progress)
        assertEquals(listOf("x"), view.pending.single().links)
    }

    @Test fun anOlderEngineSendsNoLinksAndTheyComeFromTheText() {
        val body = """{"rules":[{"rule":{"id":"c1"},"text":"$chainText"},{"rule":{"id":"r2"},"text":"Max 2 trades a day"}]}"""
        val view = Json { ignoreUnknownKeys = true }.decodeFromString(RulebookView.serializer(), body)
        assertEquals(3, view.rules[0].linkLines.size)
        assertNull(view.rules[0].progress)
        assertEquals(listOf("Max 2 trades a day"), view.rules[1].linkLines)
        assertNull(view.rules[1].progress)
    }
}
