package com.golddesk.mobile.engine

import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The words for an order's outcome: placed only when the broker said so, and every refusal says why. */
class OutcomeWordsTest {
    private fun mutation(ok: Boolean, error: String = "", position: Long? = null) = buildJsonObject {
        put("auto", true)
        put("command", buildJsonObject { put("type", "market"); put("symbol", "BTCUSD"); put("side", "buy") })
        put("result", buildJsonObject { put("ok", ok); put("error", error); position?.let { put("position", it) } })
    }

    @Test fun anAutoTradeIsConfirmedOnlyWithTheBrokersOk() {
        val (title, body) = TradeWords.autoMutation(mutation(true, position = 77))
        assertEquals("Auto trade · Bitcoin buy confirmed", title)
        assertEquals("Confirmed by the broker · #77.", body)
    }

    @Test fun anAnswerInDoubtIsSentNotFailedAndNotPlaced() {
        for (error in listOf("transport:native trade outcome uncertain: no final broker result after 30 s", "timeout", "unsettled native broker result 10008: ")) {
            val (title, body) = TradeWords.autoMutation(mutation(false, error))
            assertTrue(title, title.endsWith("sent, not confirmed yet"))
            assertFalse(body.contains("failed"))
        }
    }

    @Test fun aRefusalSaysWhy() {
        val (title, body) = TradeWords.autoMutation(mutation(false, "the market is closed (broker code 10018)"))
        assertEquals("Auto trade · Bitcoin buy not placed", title)
        assertTrue(body, body.contains("market is closed"))
    }

    @Test fun aSignalResultNamesTheSignal() {
        val label = TradeWords.label("Alpha Desks & Rooms 2:0", "Gold sell signal waiting", "Sell gold at 2651.40, 0.02 lots. Stop 2660.00, target 2640.00.")
        assertEquals("Alpha Desks Rooms · ▼ Sell gold 2651.40", label)
        val (title, body) = TradeWords.named(label, TradeWords.approveFailed("invalid", "None of it went on: the market is closed (broker code 10018)."))
        assertEquals("$label — not placed", title)
        assertTrue(body, body.contains("market is closed"))
        assertEquals("Signal", TradeWords.label("", "", "").substringAfterLast(" · "))
    }

    @Test fun aRefusalCausedByASettingOffersTheSetting() {
        assertEquals("engine", TradeWords.fixFor("not_armed", "")?.screen)
        assertEquals("settings", TradeWords.fixFor("risk_cap_exceeded", "")?.screen)
        assertNull(TradeWords.fixFor("invalid", "the market is closed"))
    }
}
