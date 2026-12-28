package com.golddesk.mobile.data

import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SizeBoxesTest {
    private val gold = CoreSpec(symbol = "XAUUSD", digits = 2, point = 0.01, tickSize = 0.01, tickValue = 0.8, volumeMin = 0.01, volumeStep = 0.01, volumeMax = 50.0)
    private val state = CoreState(login = 7, currency = "GBP", equity = 5_000.129, specs = mapOf("XAUUSD" to gold))

    @Test fun `what is not known is left empty, never a usual figure`() {
        assertEquals(SizeBoxes(), SizeBoxes.of(null, "XAUUSD", null))
        // Another market than the one the broker described.
        val b = SizeBoxes.of(state, "EURUSD", null, 0.002)
        assertEquals(SizeBoxes(equity = "5000.12"), b)
        val n = b.form(SizeBoxes.terms(state, "EURUSD", null))["n"]!!.jsonObject
        assertEquals(JsonNull, n["risk_pct"])
        assertEquals(JsonNull, n["pip_value"])
        assertFalse("max_lots" in n || "step" in n || "spread_pips" in n)
    }

    @Test fun `the broker's own terms and the account's money are used`() {
        val b = SizeBoxes.of(state, "XAUUSD", 1.0, 5.0)
        assertEquals(SizeBoxes("5000.12", "1", "50", "8"), b)
        val f = b.form(SizeBoxes.terms(state, "XAUUSD", CoreTick(symbol = "XAUUSD", bid = 2000.0, ask = 2000.2)))
        assertEquals("GBP", (f["currency"] as JsonPrimitive).content)
        val n = f["n"]!!.jsonObject
        assertEquals(2.0, (n["spread_pips"] as JsonPrimitive).content.toDouble(), 1e-6)
        assertEquals("50.0", (n["max_lots"] as JsonPrimitive).content)
        assertNull(n["commission"])
    }

    @Test fun `only an answer that allows it is one`() {
        assertTrue(AdviserDecision("ALLOW").allowed)
        for (v in listOf("BLOCK", "MISSING", "CONFIRM", "")) assertFalse(AdviserDecision(v).allowed)
    }
}
