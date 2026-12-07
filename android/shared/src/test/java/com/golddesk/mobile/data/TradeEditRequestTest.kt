package com.golddesk.mobile.data

import com.golddesk.mobile.trading.TradeMath
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The edit request the trade sheet sends. gd-core refuses a zero stop or
 * target on a filled position (`filled_position_keeps_stop_and_target`), and
 * the sheet's Remove target switch used to start on for a position with no
 * target, so Set stop / Move stop on such a position always failed.
 */
class TradeEditRequestTest {
    private val account = MobileAccount(10_000_001, "VantageMarkets-Demo", "GBP")
    private val noTarget = ManagedTrade(4_411_402, "XAUUSD", "sell", 0.03, 2_371.20, sl = 0.0, tp = 0.0, pending = false)
    private val protected = ManagedTrade(4_411_203, "XAUUSD", "buy", 0.04, 2_354.10, sl = 2_348.10, tp = 2_366.00, pending = false)
    private val order = ManagedTrade(4_411_550, "XAUUSD", "buy_limit", 0.02, 2_345.00, sl = 2_339.00, tp = 2_360.00, pending = true)

    private fun JsonObject.num(k: String) = this[k]!!.jsonPrimitive.double

    @Test
    fun aPositionWithNoTargetAsksForOneInsteadOfSendingZero() {
        // As the sheet opens it: the stop typed, the target field empty.
        val blank = runCatching { noTarget.editOperation("2381.00", "", "", removeSl = false, removeTp = true, tick = 0.01) }
        assertTrue(blank.isFailure)
        assertTrue(blank.exceptionOrNull()!!.message!!, "target" in blank.exceptionOrNull()!!.message!!)
        val op = noTarget.editOperation("2381.00", "2360.00", "", removeSl = false, removeTp = true, tick = 0.01)
        assertEquals(setOf("action", "sl", "tp"), op.keys)
        assertEquals("edit", op["action"]!!.jsonPrimitive.content)
        assertEquals(2381.0, op.num("sl"), 0.0)
        assertEquals(2360.0, op.num("tp"), 0.0)
    }

    @Test
    fun movingTheStopKeepsTheExistingTargetAndNeverSendsZeroForAPosition() {
        val op = protected.editOperation("2352.00", TradeMath.format(protected.tp), "", removeSl = true, removeTp = true, tick = 0.01)
        assertEquals(setOf("action", "sl", "tp"), op.keys)
        assertEquals(2352.0, op.num("sl"), 0.0)
        assertEquals(protected.tp, op.num("tp"), 0.0)
    }

    @Test
    fun aPendingOrderCanStillDropALevelAndCarriesItsEntry() {
        val op = order.editOperation("2339.00", "", "2346.00", removeSl = false, removeTp = true, tick = 0.01)
        assertEquals(setOf("action", "sl", "tp", "entry"), op.keys)
        assertEquals(0.0, op.num("tp"), 0.0)
        assertEquals(2346.0, op.num("entry"), 0.0)
    }

    @Test
    fun theRequestCarriesTheReviewedTradeAndTheOperation() {
        val op = protected.editOperation("2352.00", "2366.00", "", removeSl = false, removeTp = false, tick = 0.01)
        val r = protected.request(account, "mobile:5f0c1d2e-8a4b-4c3d-9e2f-1a2b3c4d5e6f", op)
        assertEquals(setOf("mutation_id", "account", "ticket", "expected", "operation"), r.keys)
        assertEquals(protected.ticket, r["ticket"]!!.jsonPrimitive.content.toLong())
        assertEquals(protected.tp, r["expected"]!!.jsonObject.num("tp"), 0.0)
        assertEquals(op, r["operation"])
    }
}
