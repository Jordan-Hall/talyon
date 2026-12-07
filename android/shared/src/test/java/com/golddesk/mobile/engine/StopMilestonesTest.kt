package com.golddesk.mobile.engine

import com.golddesk.mobile.data.CorePosition
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StopMilestonesTest {
    private fun ev(ticket: Long, sl: Double, ok: Boolean = true, error: String = ""): JsonObject = Json.parseToJsonElement(
        """{"auto":true,"command":{"type":"modify_position","ticket":$ticket,"sl":$sl,"tp":0},"result":{"ok":$ok${if (error.isNotBlank()) ",\"error\":\"$error\"" else ""}}}"""
    ).jsonObject

    private val buy = CorePosition(ticket = 1, symbol = "XAUUSD", side = "buy", priceOpen = 3880.0)
    private val sell = CorePosition(ticket = 2, symbol = "XAUUSD", side = "sell", priceOpen = 3880.0)
    private fun find(t: Long) = listOf(buy, sell).firstOrNull { it.ticket == t }

    @Test fun trailingBelowEntryIsQuiet() {
        assertNull(StopMilestones.decide(ev(1, 3870.0), StopMilestones.Log(), ::find))
    }

    @Test fun breakevenThenProfitThenQuiet() {
        val log = StopMilestones.Log()
        val be = StopMilestones.decide(ev(1, 3880.3), log, ::find)!!
        assertTrue(be.first.startsWith("Stop at break-even"))
        assertNull(StopMilestones.decide(ev(1, 3880.5), log, ::find))
        val profit = StopMilestones.decide(ev(1, 3886.11), log, ::find)!!
        assertTrue(profit.first.startsWith("Stop locks profit"))
        assertNull(StopMilestones.decide(ev(1, 3890.0), log, ::find))
        assertNull(StopMilestones.decide(ev(1, 3895.0), log, ::find))
    }

    @Test fun straightToProfitSkipsBreakeven() {
        val log = StopMilestones.Log()
        assertTrue(StopMilestones.decide(ev(1, 3886.0), log, ::find)!!.first.startsWith("Stop locks profit"))
        assertNull(StopMilestones.decide(ev(1, 3880.0), log, ::find))
    }

    @Test fun sellSideMirrors() {
        assertEquals(StopMilestones.PROFIT, StopMilestones.reached(false, 3880.0, 3874.0))
        assertNull(StopMilestones.reached(false, 3880.0, 3886.0))
        assertEquals(StopMilestones.BREAKEVEN, StopMilestones.reached(false, 3880.0, 3880.0))
    }

    @Test fun eachTicketOwnMilestones() {
        val log = StopMilestones.Log()
        assertTrue(StopMilestones.decide(ev(1, 3880.0), log, ::find) != null)
        assertTrue(StopMilestones.decide(ev(2, 3880.0), log, ::find) != null)
    }

    @Test fun refusedIsStillTold() {
        val told = StopMilestones.decide(ev(1, 3870.0, ok = false, error = "invalid stops"), StopMilestones.Log(), ::find)
        assertTrue(told!!.first.endsWith("not placed"))
    }

    @Test fun notConfirmedYetIsQuiet() {
        assertNull(StopMilestones.decide(ev(1, 3870.0, ok = false, error = "timeout"), StopMilestones.Log(), ::find))
    }
}
