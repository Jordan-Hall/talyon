package com.golddesk.mobile.ui

import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.CoreTick
import com.golddesk.mobile.data.ManagedTrade
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PositionsWordsTest {
    private val goldSpec = CoreSpec(
        symbol = "XAUUSD",
        digits = 2,
        point = 0.01,
        tickSize = 0.01,
        tickValue = 1.0,
        contractSize = 100.0,
        volumeMin = 0.01,
        volumeStep = 0.01,
        volumeMax = 100.0,
        stopsLevelPoints = 10,
        freezeLevelPoints = 0,
    )

    private fun sell(ticket: Long, entry: Double, lots: Double, sl: Double = 3491.0, tp: Double = 3466.0) = ManagedTrade(
        ticket = ticket,
        symbol = "XAUUSD",
        direction = "sell",
        pending = false,
        volume = lots,
        entry = entry,
        sl = sl,
        tp = tp,
        stopLimit = 0.0,
        expiry = 0L,
        net = 0.0,
        comment = "SIERRA",
    )

    @Test
    fun overallBreakevenUsesVolumeWeightedAverageAcrossBasketLegs() {
        // 5-leg sell basket: avg = (3481*0.01 + 3482*0.02 + 3483*0.04 + 3484*0.01 + 3485*0.01) / 0.09 = 3482.8888... -> floor 3482.88
        val legs = listOf(
            sell(1, 3481.0, 0.01),
            sell(2, 3482.0, 0.02),
            sell(3, 3483.0, 0.04),
            sell(4, 3484.0, 0.01),
            sell(5, 3485.0, 0.01),
        )
        val plan = PositionsWords.overallBreakevenPlan(
            positions = legs,
            specs = mapOf("XAUUSD" to goldSpec),
            quotes = mapOf("XAUUSD" to CoreTick(bid = 3481.50, ask = 3481.80, timeMs = 1000L)),
        )
        assertEquals(5, plan.moves.size)
        assertTrue(plan.moves.all { it.price == 3482.88 && !it.useBreakevenAction })
    }

    @Test
    fun overallBreakevenSkipsAlreadyProtectedLegsAndRefusesWhenInDrawdown() {
        val legs = listOf(
            sell(1, 3481.0, 0.01, sl = 3482.0), // already better than 3482.88
            sell(2, 3485.0, 0.01, sl = 3491.0),
        )
        val avgPlan = PositionsWords.overallBreakevenPlan(
            positions = legs,
            specs = mapOf("XAUUSD" to goldSpec),
            quotes = mapOf("XAUUSD" to CoreTick(bid = 3481.00, ask = 3481.20, timeMs = 1000L)),
        )
        // Average is 3483.00; leg 1 already has SL 3482.00 (tighter than 3483.00), so only leg 2 moves.
        assertEquals(1, avgPlan.moves.size)
        assertEquals(2L, avgPlan.moves.single().trade.ticket)
        assertEquals(3483.0, avgPlan.moves.single().price, 1e-9)

        val drawdownPlan = PositionsWords.overallBreakevenPlan(
            positions = legs,
            specs = mapOf("XAUUSD" to goldSpec),
            quotes = mapOf("XAUUSD" to CoreTick(bid = 3486.00, ask = 3486.30, timeMs = 1000L)),
        )
        assertTrue(drawdownPlan.moves.isEmpty())
        assertFalse(drawdownPlan.reason.isBlank())
    }
}
