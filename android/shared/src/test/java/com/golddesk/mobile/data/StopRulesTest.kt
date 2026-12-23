package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StopRulesTest {
    private fun book(rule: String, text: String = "Every trade carries a stop") =
        RulebookView(rules = listOf(RuleLine(Json.parseToJsonElement(rule).jsonObject, text)))
    private fun rule(whenPart: String = "", value: Int = 0, metric: String = "has_stop") =
        """{"id":"r1","when":{"event":"entry"$whenPart},"limit":{"metric":"$metric","op":"is","value":$value}}"""

    @Test fun nothingAsksForAStopUntilTheTraderMakesARule() {
        assertNull(StopRules.forSymbol(null, "XAUUSD"))
        assertNull(StopRules.forSymbol(RulebookView(), "XAUUSD"))
        assertNull(StopRules.forSymbol(book(rule(metric = "lots")), "XAUUSD"))
        assertNull(StopRules.forSymbol(book(rule(value = 1)), "XAUUSD"))
        assertNull(StopRules.forSymbol(book("""{"id":"r1"}"""), "XAUUSD"))
    }

    @Test fun theTradersRuleIsSaidInItsOwnWords() {
        assertEquals("Every trade carries a stop", StopRules.forSymbol(book(rule()), "XAUUSD"))
        assertEquals("Add a stop. Your rule: Every trade carries a stop.", StopRules.ask("Every trade carries a stop."))
    }

    @Test fun aRuleForOtherMarketsOrForAutomaticTradesDoesNotCount() {
        val gold = book(rule(""","symbols":["XAUUSD"]"""))
        assertEquals("Every trade carries a stop", StopRules.forSymbol(gold, "xauusd+"))
        assertNull(StopRules.forSymbol(gold, "EURUSD"))
        assertNull(StopRules.forSymbol(book(rule(""","who":"auto"""")), "XAUUSD"))
    }

    @Test fun onlyAnEmptyBoxMeansNone() {
        assertEquals(0.0, TypedNumber.read("  ")!!, 0.0)
        assertEquals(2381.5, TypedNumber.read("2381,50")!!, 0.0)
        for (bad in listOf("23.8.1", "abc", "-5", "NaN", "2,381.50")) assertNull(bad, TypedNumber.read(bad))
    }

    @Test fun onlyAnOrderWithNoStopTakesTheRouteThatAllowsNone() {
        assertTrue(CoreCommands.withoutStop(CoreCommands.market("XAUUSD", true, 0.1, 0.0, 0.0)))
        assertTrue(CoreCommands.withoutStop(CoreCommands.pending("XAUUSD", "buy_limit", 0.1, 1990.0, 0.0, 0.0)))
        assertFalse(CoreCommands.withoutStop(CoreCommands.market("XAUUSD", true, 0.1, 1980.0, 0.0)))
        assertFalse(CoreCommands.withoutStop(CoreCommands.pending("XAUUSD", "buy_stop_limit", 0.1, 1990.0, 0.0, 0.0, stopLimit = 1989.0)))
    }
}
