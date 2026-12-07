package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Locale

class RulePresetsTest {
    @Test
    fun everyRulePackIsValidAndProducesEngineJson() {
        assertTrue(RulePresets.ALL.size >= 7)
        for (pack in RulePresets.ALL) {
            assertTrue("Pack ${pack.id} should have at least 1 rule", pack.rules.isNotEmpty())
            assertTrue("Pack ${pack.id} should have preview steps", pack.previewSteps().isNotEmpty())
            for (draft in pack.rules) {
                assertNull("Pack ${pack.id} has invalid draft: ${draft.problem()}", draft.problem())
                val json = draft.toJson()
                val roundTripped = RuleDraft.from(json)
                assertEquals("Pack ${pack.id} metric round-trip", draft.metric, roundTripped?.metric)
            }
        }
    }

    @Test
    fun newsPacksAutoDetectChartImportanceAndChainsHaveMultipleSteps() {
        val red = RulePresets.ALL.first { it.id == "news_red_folder" }
        assertEquals("high", RulePresets.newsImportanceForRule(red.toJsonList().first()))

        val all = RulePresets.ALL.first { it.id == "news_all" }
        assertEquals("low", RulePresets.newsImportanceForRule(all.toJsonList().first()))

        val session = RulePresets.ALL.first { it.id == "session_open_discipline" }
        assertEquals(RuleMetric.SessionOpenWait, session.rules.first().metric)
        assertEquals("15", session.rules.first().value)

        val chain = RulePresets.ALL.first { it.id == "chain_loss_escalation" }
        assertEquals(3, chain.previewSteps().size)
    }

    @Test
    fun quickValuesAndComplianceCopyAreClean() {
        val forbidden = listOf("recommend", "institutional", "sniper", "proven")
        assertTrue(RuleDraft.quickValues(RuleMetric.SessionOpenWait).isNotEmpty())
        assertTrue(RuleDraft.quickValues(RuleMetric.MinutesToAllNews).isNotEmpty())
        for (pack in RulePresets.ALL) {
            val text = "${pack.title} ${pack.subtitle} ${pack.previewSteps().joinToString(" ")}".lowercase(Locale.UK)
            for (bad in forbidden) {
                assertFalse("Pack '${pack.id}' contains forbidden word '$bad'", text.contains(bad))
            }
        }
    }
}
