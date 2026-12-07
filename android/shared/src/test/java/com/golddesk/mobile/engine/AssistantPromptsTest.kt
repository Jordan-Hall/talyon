package com.golddesk.mobile.engine

import com.golddesk.mobile.data.ReadRule
import com.golddesk.mobile.data.RulebookReading
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AssistantPromptsTest {
    private fun rule(kind: String, value: Double): JsonObject = buildJsonObject { put("id", "r1"); put("kind", kind); put("value", value) }

    @Test fun defaultModeIsRewrite() {
        assertEquals(AssistantMode.REWRITE, AssistantPrompts.MODE)
        assertFalse(AssistantPrompts.JSON_MODE_ENABLED)
        assertEquals("Couldn't read this one — add it with the form", AssistantPrompts.COULD_NOT_READ)
    }

    @Test fun rewritePromptHoldsTableExamplesAndTheSentence() {
        val p = AssistantPrompts.rewritePrompt("no more than  5 trades\na day please")
        assertTrue(p.contains(AssistantPrompts.METRIC_TABLE))
        assertTrue(p.contains("Rule: Never risk more than 1% a trade."))
        assertTrue(p.endsWith("Sentence: no more than 5 trades a day please\nRule:"))
    }

    @Test fun jsonPromptEndsAskingForJson() {
        assertTrue(AssistantPrompts.jsonPrompt("x").endsWith("Sentence: x\nJSON:"))
        assertEquals(AssistantPrompts.jsonPrompt("x"), AssistantPrompts.prompt(AssistantMode.JSON, "x"))
        assertEquals(AssistantPrompts.rewritePrompt("x"), AssistantPrompts.prompt(AssistantMode.REWRITE, "x"))
    }

    @Test fun tokenLimitsFollowTheMode() {
        assertEquals(60, AssistantPrompts.maxTokens(AssistantMode.REWRITE))
        assertEquals(200, AssistantPrompts.maxTokens(AssistantMode.JSON))
    }

    @Test fun rewriteLineTakesTheFirstLineAndHonoursNone() {
        assertEquals("Never risk more than 1% a trade.", AssistantPrompts.rewriteLine("  Never risk more than 1% a trade.\nSentence: more"))
        assertEquals("Never risk more than 1% a trade.", AssistantPrompts.rewriteLine("Rule: \"Never risk more than 1% a trade.\""))
        assertNull(AssistantPrompts.rewriteLine("none"))
        assertNull(AssistantPrompts.rewriteLine("  "))
    }

    @Test fun numbersReadDigitsWordsAndCommas() {
        assertEquals(setOf(2.0, 1.5, 1000.0), AssistantPrompts.numbersIn("two losses, 1.5% and 1,000 dollars"))
        assertEquals(setOf(15.0), AssistantPrompts.numbersIn("Fifteen minutes"))
    }

    @Test fun ruleNumbersSkipTheId() {
        assertEquals(listOf(3.0), AssistantPrompts.numbersInRule(rule("daily_loss", 3.0)))
    }

    @Test fun aRuleWithANumberNotTypedIsRefused() {
        assertTrue(AssistantPrompts.numbersFromSentence("don't lose more than 3 percent a day", rule("daily_loss", 3.0)))
        assertFalse(AssistantPrompts.numbersFromSentence("don't lose more than 3 percent a day", rule("daily_loss", 5.0)))
        assertTrue(AssistantPrompts.numbersFromSentence("after two losers I'm done", rule("loss_streak", 2.0)))
        assertFalse(AssistantPrompts.numbersFromSentence("stop after a few losers", rule("loss_streak", 3.0)))
    }

    @Test fun proposalsAreLabelledAndKeepTheEnginesReadBack() {
        val p = AssistantPrompts.Proposal("s", rule("k", 1.0), "No trade risks more than 1%", AssistantMode.REWRITE)
        assertEquals("Read by the on-device assistant — check it", p.label)
        assertEquals("No trade risks more than 1%", p.summary)
        val j = AssistantPrompts.Proposal("s", rule("k", 1.0), null, AssistantMode.JSON)
        assertEquals("kind: k, value: 1.0", j.summary)
    }

    @Test fun rewriteModeSendsTheRewriteToTheEngineAndKeepsOnlyRulesWithTypedNumbers() = runBlocking {
        val sent = mutableListOf<String>()
        val got = AssistantPrompts.propose(
            AssistantMode.REWRITE, listOf("I can't take more than three percent a day"),
            generate = { _, _ -> "Stop me for the day after losing 3% of the account." },
            read = { text ->
                sent += text
                RulebookReading(listOf(
                    ReadRule("x", rule("daily_loss", 3.0), "Stop for the day after losing 3%"),
                    ReadRule("x", rule("daily_loss", 7.0), "Stop for the day after losing 7%"),
                ))
            },
        )
        assertEquals(listOf("Stop me for the day after losing 3% of the account."), sent)
        assertEquals(1, got.size)
        assertEquals("Stop for the day after losing 3%", got[0].text)
        assertEquals("I can't take more than three percent a day", got[0].sentence)
    }

    @Test fun rewriteModeSkipsADeclinedSentence() = runBlocking {
        val got = AssistantPrompts.propose(AssistantMode.REWRITE, listOf("hello"), generate = { _, _ -> "none" }, read = { error("not read") })
        assertTrue(got.isEmpty())
    }

    @Test fun jsonModeParsesTheAnswerAndChecksNumbers() = runBlocking {
        val got = AssistantPrompts.propose(
            AssistantMode.JSON, listOf("max 5 trades a day", "max 5 trades a day"),
            generate = { _, _ -> if (true) """{"kind":"max_trades","value":5}""" else "" },
            read = { error("JSON mode does not use the reader") },
        )
        assertEquals(2, got.size)
        assertNull(got[0].text)
        val bad = AssistantPrompts.propose(AssistantMode.JSON, listOf("max 5 trades a day"),
            generate = { _, _ -> """{"kind":"max_trades","value":9}""" }, read = { error("no") })
        assertTrue(bad.isEmpty())
        assertNull(AssistantPrompts.parseRule("not json"))
        assertNull(AssistantPrompts.parseRule("[1]"))
    }
}
