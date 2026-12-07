package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BacktestMoneyTest {
    private fun read(body: String): JsonObject = Json.parseToJsonElement(body).jsonObject

    @Test fun aTestStartsFromTheAccountsBalanceWhenKnownElseTenThousand() {
        assertEquals(2_345.67, BacktestMoneySettings.startFor(2_345.67), 0.0)
        assertEquals(10_000.0, BacktestMoneySettings.startFor(null), 0.0)
        assertEquals("an empty account starts at the engine's 10,000", 10_000.0, BacktestMoneySettings.startFor(0.0), 0.0)
        assertEquals(10_000.0, BacktestMoneySettings.startFor(Double.NaN), 0.0)
        assertFalse(BacktestMoneySettings().compounding)
    }

    @Test fun aTypedStartBalanceIsReadOrRefusedInPlainWords() {
        assertEquals(12_500.0, BacktestMoneySettings.parse("12,500")!!, 0.0)
        assertEquals(250.5, BacktestMoneySettings.parse(" 250.5 ")!!, 0.0)
        assertNull(BacktestMoneySettings.parse("abc"))
        assertNull(BacktestMoneySettings.parse("0"))
        assertEquals("Start balance: type a number", BacktestMoneySettings.problem(""))
        assertEquals("Start balance: more than 0", BacktestMoneySettings.problem("-5"))
        assertEquals("Start balance: at most 1,000,000,000", BacktestMoneySettings.problem("2000000000"))
        assertNull(BacktestMoneySettings.problem("10,000"))
    }

    @Test fun theSavedStrategysBacktestSendsTheStartBalanceAndCompounding() {
        val body = read(BacktestRequests.backtestBody(BacktestMoneySettings(2_500.0, compounding = true)))
        assertEquals(setOf("start_balance", "compounding"), body.keys)
        assertEquals(2_500.0, body["start_balance"]!!.jsonPrimitive.double, 0.0)
        assertTrue(body["compounding"]!!.jsonPrimitive.boolean)
        // Off is sent too, so the engine never guesses.
        assertFalse(read(BacktestRequests.backtestBody(BacktestMoneySettings())).getValue("compounding").jsonPrimitive.boolean)
        assertEquals("{}", BacktestRequests.backtestBody(null))
    }

    @Test fun anUnsavedStrategysTestSendsTheMoneyBesideTheStrategy() {
        val st = Strategy(id = "s1", timeframe = "H1")
        val body = read(BacktestRequests.testBody(st, "XAUUSD", 900, BacktestMoneySettings(50_000.0, compounding = true)))
        assertEquals("s1", body.getValue("strategy").jsonObject.getValue("id").jsonPrimitive.content)
        assertEquals("XAUUSD", body.getValue("symbol").jsonPrimitive.content)
        assertEquals(900.0, body.getValue("bars").jsonPrimitive.double, 0.0)
        assertEquals(50_000.0, body.getValue("start_balance").jsonPrimitive.double, 0.0)
        assertTrue(body.getValue("compounding").jsonPrimitive.boolean)
        // Without money settings the engine's own: 0 reads as 10,000, not compounding.
        val plain = read(BacktestRequests.testBody(st))
        assertEquals(0.0, plain.getValue("start_balance").jsonPrimitive.double, 0.0)
        assertFalse(plain.getValue("compounding").jsonPrimitive.boolean)
    }
}
