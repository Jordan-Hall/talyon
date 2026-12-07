package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.PartialPoint
import com.golddesk.mobile.data.PartialWords
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class PendingTradeEditTest {
    private val slLine = TradeLine(ticket = 101L, isOrder = false, role = "sl", price = 3790.0, isBuy = true, volume = 0.05)
    private val tpLine = TradeLine(ticket = 101L, isOrder = false, role = "tp", price = 3820.0, isBuy = true, volume = 0.05)
    private val otherSl = TradeLine(ticket = 202L, isOrder = false, role = "sl", price = 3785.0, isBuy = true, volume = 0.05)

    /** The finger's price is held in draggingTrade until release, so the drop must not be compared with it. */
    @Test
    fun releasingADraggedStopReportsTheMove() {
        val model = ChartModel(900)
        model.draggingTrade = slLine to 3795.0
        assertEquals(slLine to 3795.0, model.releaseTradeDrag())
        assertNull(model.draggingTrade)
    }

    @Test
    fun releasingAStagedLineWhereItAlreadySitsIsNotAMove() {
        val model = ChartModel(900)
        model.stageTradeEdit(slLine, 3795.0)
        model.draggingTrade = slLine to 3795.0
        assertNull(model.releaseTradeDrag())
        assertNull(model.draggingTrade)
    }

    @Test
    fun releasingAStagedLineBackAtTheBrokerPriceIsAMove() {
        val model = ChartModel(900)
        model.stageTradeEdit(slLine, 3795.0)
        model.draggingTrade = slLine to 3790.0
        assertEquals(slLine to 3790.0, model.releaseTradeDrag())
    }

    @Test
    fun draggingStopThenTargetMergesBothIntoOnePendingEdit() {
        val model = ChartModel(900)
        model.stageTradeEdit(slLine, 3795.0)
        model.stageTradeEdit(tpLine, 3835.0)

        val edit = model.pendingEdit
        assertNotNull(edit)
        assertEquals(101L, edit!!.ticket)
        assertEquals(3795.0, edit.sl!!, 0.0)
        assertEquals(3835.0, edit.tp!!, 0.0)
        assertEquals(3790.0, edit.origSl!!, 0.0)
        assertEquals(3820.0, edit.origTp!!, 0.0)
        assertEquals(2, edit.count)
        assertEquals(3795.0, model.displayPrice(slLine), 0.0)
        assertEquals(3835.0, model.displayPrice(tpLine), 0.0)
    }

    @Test
    fun draggingStagedLineBackToOriginalClearsOnlyThatLevel() {
        val model = ChartModel(900)
        model.stageTradeEdit(slLine, 3795.0)
        model.stageTradeEdit(tpLine, 3835.0)
        model.stageTradeEdit(slLine, 3790.0)

        val edit = model.pendingEdit
        assertNotNull(edit)
        assertNull(edit!!.sl)
        assertEquals(3835.0, edit.tp!!, 0.0)
        assertEquals(1, edit.count)

        model.stageTradeEdit(tpLine, 3820.0)
        assertNull(model.pendingEdit)
    }

    @Test
    fun draggingAnotherTicketStartsAFreshPendingEdit() {
        val model = ChartModel(900)
        model.stageTradeEdit(slLine, 3795.0)
        model.stageTradeEdit(otherSl, 3780.0)

        val edit = model.pendingEdit
        assertNotNull(edit)
        assertEquals(202L, edit!!.ticket)
        assertEquals(3780.0, edit.sl!!, 0.0)
        assertNull(edit.tp)
    }

    @Test
    fun partialSuggestionsAndValidationRespectMinimumLotSize() {
        val xau = CoreSpec(symbol = "XAUUSD", digits = 2, point = 0.01, tickSize = 0.01, volumeMin = 0.01, volumeStep = 0.01, volumeMax = 100.0)

        // 0.02 lots: can only close 1 x 0.01 lot while leaving 0.01 running.
        val pts02 = PartialWords.suggest(buy = true, entry = 3818.02, stop = 3808.02, target = 3848.02, pip = 0.1, volume = 0.02, spec = xau)
        assertEquals(1, pts02.size)
        assertNull(PartialWords.problem(buy = true, entry = 3818.02, points = pts02, volume = 0.02, spec = xau))

        // Invalid 50% + 25% on 0.02 lots (25% = 0.005 < 0.01 min lot) is caught BEFORE hitting the broker.
        val bad02 = listOf(PartialPoint(3823.0, 50.0), PartialPoint(3829.0, 25.0))
        assertNotNull(PartialWords.problem(buy = true, entry = 3818.02, points = bad02, volume = 0.02, spec = xau))

        // 0.03 lots: 2 valid steps (0.01 + 0.01, leaving 0.01 running).
        val pts03 = PartialWords.suggest(buy = true, entry = 3818.02, stop = 3808.02, target = 3848.02, pip = 0.1, volume = 0.03, spec = xau)
        assertEquals(2, pts03.size)
        assertNull(PartialWords.problem(buy = true, entry = 3818.02, points = pts03, volume = 0.03, spec = xau))

        // 0.01 lots: cannot split at all; explains clearly.
        val pts01 = PartialWords.suggest(buy = true, entry = 3818.02, stop = 3808.02, target = 3848.02, pip = 0.1, volume = 0.01, spec = xau)
        assertNotNull(PartialWords.problem(buy = true, entry = 3818.02, points = pts01, volume = 0.01, spec = xau))

        // 0.10 lots: default 50% + 25% works cleanly.
        val pts10 = PartialWords.suggest(buy = true, entry = 3818.02, stop = 3808.02, target = 3848.02, pip = 0.1, volume = 0.10, spec = xau)
        assertEquals(2, pts10.size)
        assertNull(PartialWords.problem(buy = true, entry = 3818.02, points = pts10, volume = 0.10, spec = xau))
    }
}
