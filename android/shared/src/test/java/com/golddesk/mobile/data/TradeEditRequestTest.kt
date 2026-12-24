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
 * The edit request the trade sheet sends. gd-core refuses to take a stop or
 * target off a filled position (`filled_position_keeps_stop_and_target`), but
 * one placed without them can be given either on its own.
 */
class TradeEditRequestTest {
    private val account = MobileAccount(10_000_001, "VantageMarkets-Demo", "GBP")
    private val noTarget = ManagedTrade(4_411_402, "XAUUSD", "sell", 0.03, 2_371.20, sl = 0.0, tp = 0.0, pending = false)
    private val protected = ManagedTrade(4_411_203, "XAUUSD", "buy", 0.04, 2_354.10, sl = 2_348.10, tp = 2_366.00, pending = false)
    private val order = ManagedTrade(4_411_550, "XAUUSD", "buy_limit", 0.02, 2_345.00, sl = 2_339.00, tp = 2_360.00, pending = true)

    private fun JsonObject.num(k: String) = this[k]!!.jsonPrimitive.double

    @Test
    fun aPositionWithNeitherCanBeGivenJustAStop() {
        // As the sheet opens it: the stop typed, the target field empty.
        val stopOnly = noTarget.editOperation("2381.00", "", "", removeSl = false, removeTp = false, tick = 0.01)
        assertEquals(2381.0, stopOnly.num("sl"), 0.0)
        assertEquals(0.0, stopOnly.num("tp"), 0.0)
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
    fun clearingABoxNeverTakesALevelOffAPosition() {
        for ((sl, tp) in listOf("" to "2366.00", "2348.10" to "")) {
            assertTrue(runCatching { protected.editOperation(sl, tp, "", removeSl = false, removeTp = false, tick = 0.01) }.isFailure)
        }
    }

    @Test
    fun aPendingOrderCanStillDropALevelAndCarriesItsEntry() {
        val op = order.editOperation("2339.00", "", "2346.00", removeSl = false, removeTp = true, tick = 0.01)
        assertEquals(setOf("action", "sl", "tp", "entry"), op.keys)
        assertEquals(0.0, op.num("tp"), 0.0)
        assertEquals(2346.0, op.num("entry"), 0.0)
    }

    @Test
    fun anOrderPlacedWithNeitherCanBeMovedWithoutBeingAskedForThem() {
        val bare = order.copy(sl = 0.0, tp = 0.0)
        val op = bare.editOperation("", "", "2346.00", removeSl = false, removeTp = false, tick = 0.01)
        assertEquals(listOf(0.0, 0.0, 2346.0), listOf(op.num("sl"), op.num("tp"), op.num("entry")))
        // One it has is not dropped by clearing the box.
        assertTrue(runCatching { order.editOperation("", "2360.00", "2346.00", removeSl = false, removeTp = false, tick = 0.01) }.isFailure)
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
