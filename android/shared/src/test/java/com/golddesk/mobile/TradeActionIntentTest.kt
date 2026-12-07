package com.golddesk.mobile

import com.golddesk.mobile.engine.TradeActionIntent
import com.golddesk.mobile.engine.TradeActionRequest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TradeActionIntentTest {
    @Test
    fun extrasParseOnlyWhenWholeAndKnown() {
        assertEquals(TradeActionRequest(42, "XAUUSD", "close"), TradeActionIntent.parse(42, "XAUUSD", "close"))
        assertEquals(TradeActionRequest(42, "XAUUSD", "breakeven"), TradeActionIntent.parse(42, "XAUUSD", "breakeven"))
        assertNull(TradeActionIntent.parse(0, "XAUUSD", "close"))
        assertNull(TradeActionIntent.parse(42, " ", "close"))
        assertNull(TradeActionIntent.parse(42, null, "close"))
        assertNull(TradeActionIntent.parse(42, "XAUUSD", "delete"))
        assertNull(TradeActionIntent.parse(42, "XAUUSD", null))
    }

    @Test
    fun ticketComesFromEventData() {
        assertEquals(77L, TradeActionIntent.ticketOf(JsonObject(mapOf("ticket" to JsonPrimitive(77)))))
        assertEquals(77L, TradeActionIntent.ticketOf(JsonObject(mapOf("ticket" to JsonPrimitive(77.0)))))
        assertNull(TradeActionIntent.ticketOf(JsonObject(emptyMap())))
        assertNull(TradeActionIntent.ticketOf(JsonObject(mapOf("ticket" to JsonPrimitive(0)))))
    }

    @Test
    fun everyTicketAndActionHasItsOwnRequestCode() {
        val codes = listOf(
            TradeActionIntent.requestCode(1, "close"), TradeActionIntent.requestCode(1, "breakeven"),
            TradeActionIntent.requestCode(2, "close"), TradeActionIntent.requestCode(2, "breakeven"),
        )
        assertEquals(4, codes.toSet().size)
        assertEquals(TradeActionIntent.requestCode(9, "close"), TradeActionIntent.requestCode(9, "close"))
        assertNotEquals(TradeActionIntent.requestCode(9, "close"), TradeActionIntent.requestCode(9, "breakeven"))
    }

    @Test
    fun wordsSayWhatTheButtonDoes() {
        assertEquals("Close…", TradeActionIntent.buttonLabel("close"))
        assertEquals("Breakeven…", TradeActionIntent.buttonLabel("breakeven"))
        assertEquals("Close this trade", TradeActionIntent.confirmLabel("close"))
        assertEquals("Move stop to breakeven", TradeActionIntent.confirmLabel("breakeven"))
        assertEquals("Trade #5 on XAUUSD is already closed. Nothing was sent.",
            TradeActionIntent.closedWords(TradeActionRequest(5, "XAUUSD", "close")))
    }
}
