package com.golddesk.mobile.chart

import com.golddesk.mobile.data.PartialPoint
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PartialLinesTest {
    private val pts = listOf(PartialPoint(2010.0, 50.0), PartialPoint(2020.0, 25.0))

    @Test fun labelsReadTp1Fifty() {
        assertEquals("TP1 50%", PartialLines.label(0, 50.0))
        assertEquals("TP2 12.5%", PartialLines.label(1, 12.5))
    }

    @Test fun priceFromYIsLinear() {
        assertEquals(2100.0, PartialLines.priceFromY(0f, 400f, 2100.0, 2000.0), 1e-9)
        assertEquals(2000.0, PartialLines.priceFromY(400f, 400f, 2100.0, 2000.0), 1e-9)
        assertEquals(2050.0, PartialLines.priceFromY(200f, 400f, 2100.0, 2000.0), 1e-9)
    }

    @Test fun snapsToTheTick() {
        assertEquals(2010.35, PartialLines.snap(2010.3449, 0.05), 1e-9)
        assertEquals(2010.3, PartialLines.snap(2010.3249, 0.05), 1e-9)
        assertEquals(2010.3449, PartialLines.snap(2010.3449, 0.0), 1e-12)
    }

    @Test fun movingKeepsThePercentAndSnaps() {
        val r = PartialLines.move(pts, 0, 2012.34, true, 2000.0, 0.01) as PartialEdit.Ok
        assertEquals(2012.34, r.points[0].price, 1e-9)
        assertEquals(50.0, r.points[0].closePct, 1e-9)
    }

    @Test fun passingAnotherPointReordersNearestFirst() {
        val r = PartialLines.move(pts, 0, 2030.0, true, 2000.0, 0.01) as PartialEdit.Ok
        assertEquals(listOf(2020.0, 2030.0), r.points.map { it.price })
        assertEquals(listOf(25.0, 50.0), r.points.map { it.closePct })
    }

    @Test fun sellSideSortsDownward() {
        val sell = listOf(PartialPoint(1990.0, 50.0), PartialPoint(1980.0, 25.0))
        val r = PartialLines.move(sell, 1, 1995.0, false, 2000.0, 0.01) as PartialEdit.Ok
        assertEquals(listOf(1995.0, 1990.0), r.points.map { it.price })
    }

    @Test fun refusesTheLosingSideAndTheSamePrice() {
        assertTrue(PartialLines.move(pts, 0, 1999.0, true, 2000.0, 0.01) is PartialEdit.Refused)
        assertTrue(PartialLines.move(pts, 0, 2000.0, true, 2000.0, 0.01) is PartialEdit.Refused)
        assertTrue(PartialLines.move(pts, 0, 2020.0, true, 2000.0, 0.01) is PartialEdit.Refused)
        assertTrue(PartialLines.move(pts, 5, 2020.0, true, 2000.0, 0.01) is PartialEdit.Refused)
    }

    @Test fun addingChecksCountAndSharesLeft() {
        val ok = PartialLines.add(pts, 2030.0, 10.0, true, 2000.0, 0.01) as PartialEdit.Ok
        assertEquals(3, ok.points.size)
        assertTrue(PartialLines.add(pts, 2030.0, 40.0, true, 2000.0, 0.01) is PartialEdit.Refused)
        val four = ok.points + PartialPoint(2040.0, 5.0)
        assertTrue(PartialLines.add(four, 2050.0, 1.0, true, 2000.0, 0.01) is PartialEdit.Refused)
    }

    @Test fun removeDropsOne() {
        assertEquals(listOf(2020.0), PartialLines.remove(pts, 0).map { it.price })
    }

    @Test fun ticketRowsStartFromAThirdAndTwoThirds() {
        val rows = PartialLines.suggestRows(true, 2000.0, 1990.0, 2030.0, 0.1, 2)
        assertEquals(listOf(PartialRow("2010.00", "50"), PartialRow("2020.00", "25")), rows)
        assertNull(PartialLines.problem(true, 2000.0, rows))
    }

    @Test fun ticketRowsAreValidatedAndMapped() {
        assertNotNull(PartialLines.problem(true, 2000.0, listOf(PartialRow("", "50"))))
        assertNotNull(PartialLines.problem(true, 2000.0, listOf(PartialRow("1990", "50"))))
        assertNotNull(PartialLines.problem(true, 2000.0, listOf(PartialRow("2010", "60"), PartialRow("2020", "40"))))
        val sent = PartialLines.toSend(2000.0, listOf(PartialRow("2020,5", "25"), PartialRow("2010", "50")))
        assertEquals(listOf(2010.0, 2020.5), sent.map { it.price })
        assertEquals(listOf(50.0, 25.0), sent.map { it.closePct })
    }

    @Test fun attachFailureSaysTheTradeIsOpen() {
        assertEquals("The trade is open, but its partials could not be saved: no. Add them from the trade.", PartialLines.attachFailure("no"))
    }
}
