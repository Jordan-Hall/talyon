package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TicketRuleLinesTest {
    private fun line(status: String, blocking: Boolean = false) = TicketRuleLine("r1", "rule", status, blocking)

    @Test fun blockingLinesComeFirstAndBlankOrRepeatedOnesAreDropped() {
        val shown = TicketRuleLines.shown(listOf(
            line("2 of 3 left today"), line(""), line("2 of 3 left today"), line("would refuse: too big", true),
        ))
        assertEquals(listOf("would refuse: too big", "2 of 3 left today"), shown.map { it.words })
        assertEquals(listOf(true, false), shown.map { it.blocking })
    }

    @Test fun nothingIsShownForAnEmptyBook() {
        assertTrue(TicketRuleLines.shown(emptyList()).isEmpty())
        assertFalse(TicketRuleLines.anyBlocking(emptyList()))
    }

    @Test fun theEngineAnswerReads() {
        val json = Json { ignoreUnknownKeys = true }
        val s = json.decodeFromString(TicketRuleStatus.serializer(),
            """{"lines":[{"rule_id":"latch","text":"x","status":"Paused by your rule until 14:30 UTC","blocking":true}]}""")
        assertEquals("latch", s.lines[0].ruleId)
        assertTrue(TicketRuleLines.anyBlocking(s.lines))
        assertEquals("buy", TicketRuleLines.side(true))
        assertEquals("sell", TicketRuleLines.side(false))
    }
}
