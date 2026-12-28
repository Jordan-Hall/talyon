package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreSpec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChartOrderTest {
    private val spec = CoreSpec(digits = 2, tickSize = 0.01, tickValue = 1.0, volumeMin = 0.01, volumeStep = 0.01, volumeMax = 50.0)
    private val bid = 4000.0
    private val ask = 4000.4
    private fun draft(buy: Boolean, price: Double) = ChartOrder.new("XAUUSD", buy, price, bid, ask, 0.1, 2)
    private fun problem(d: OrderDraft, rule: String? = null, b: Double = bid, a: Double = ask) = ChartOrder.problem(d, b, a, spec, rule)

    @Test fun `the side and the price decide the kind`() {
        assertEquals("Buy limit", ChartOrder.words(draft(true, 3990.0)))
        assertEquals("Buy stop", ChartOrder.words(draft(true, 4010.0)))
        assertEquals("Sell limit", ChartOrder.words(draft(false, 4010.0)))
        assertEquals("Sell stop", ChartOrder.words(draft(false, 3990.0)))
        // Inside the spread each side is judged by its own price.
        assertEquals("limit", draft(true, 4000.2).kind)
        assertEquals("limit", draft(false, 4000.2).kind)
        assertEquals("stop", draft(true, ask).kind)
        assertEquals("stop", draft(false, bid).kind)
    }

    @Test fun `a new order has no stop or target and nothing asks for one`() {
        val d = draft(true, 3990.0)
        assertEquals(0.0, d.sl, 0.0); assertEquals(0.0, d.tp, 0.0)
        assertNull(problem(d))
        assertTrue(problem(d, "Always use a stop.")!!.contains("Always use a stop"))
        assertNull(problem(d.copy(sl = 3980.0), "Always use a stop."))
    }

    @Test fun `a price button let go off the candles places nothing`() {
        assertTrue(ChartOrder.dropped(10f, 20f, 300f, 400f))
        for ((x, y) in listOf(-1f to 20f, 10f to -1f, 301f to 20f, 10f to 401f)) assertTrue("$x $y", !ChartOrder.dropped(x, y, 300f, 400f))
    }

    @Test fun `lines start on their own sides and move with the entry`() {
        val d = ChartOrder.addLine(ChartOrder.addLine(draft(false, 4010.0), OrderLine.STOP, 100.0, 2), OrderLine.TARGET, 100.0, 2)
        assertEquals(4020.0, d.sl, 1e-9); assertEquals(3990.0, d.tp, 1e-9)
        val m = ChartOrder.move(d, OrderLine.ENTRY, 4005.0, bid, ask, 2)
        assertEquals(4015.0, m.sl, 1e-9); assertEquals(3985.0, m.tp, 1e-9)
        assertEquals("stop", ChartOrder.move(d, OrderLine.ENTRY, 3995.0, bid, ask, 2).kind)
        assertEquals(0.0, ChartOrder.move(draft(true, 3990.0), OrderLine.ENTRY, 3980.0, bid, ask, 2).sl, 0.0)
    }

    @Test fun `the price passing the entry stops the order and never changes its kind`() {
        val d = draft(true, 3990.0)
        assertTrue(problem(d, b = 3980.0, a = 3980.4)!!.contains("passed your entry"))
        assertEquals("limit", d.kind)
        assertEquals("Waiting for a live price.", problem(d, b = 0.0, a = 0.0))
    }

    @Test fun `what is half typed or on the wrong side is said in words`() {
        val d = draft(true, 3990.0)
        assertEquals("Enter the price.", problem(d.copy(entry = Double.NaN)))
        assertEquals("Enter the stop, or remove it.", problem(d.copy(sl = Double.NaN)))
        assertEquals("Enter the target, or remove it.", problem(d.copy(tp = Double.NaN)))
        assertEquals("The stop must be below the entry.", problem(d.copy(sl = 3995.0)))
        assertEquals("The target must be above the entry.", problem(d.copy(tp = 3985.0)))
        for ((lots, why) in listOf(0.0 to "Enter a size in lots.", Double.NaN to "The size isn’t a number.", 0.015 to "The size must go up in steps of 0.01 lots.", 51.0 to "The most you can enter is 50 lots.", 59990.29 to "The most you can enter is 50 lots."))
            assertEquals("$lots", why, problem(d.copy(lots = lots)))
    }

    @Test fun `size, money and what is sent`() {
        assertEquals(0.01, ChartOrder.brokerLots(0.0, spec), 1e-12)
        assertEquals(0.12, ChartOrder.brokerLots(0.123, spec), 1e-12)
        assertEquals(50.0, ChartOrder.brokerLots(900.0, spec), 1e-12)
        val d = draft(true, 3990.0).copy(sl = 3980.0, tp = 4010.0)
        assertEquals(-100.0, ChartOrder.money(d, OrderLine.STOP, spec)!!, 1e-6)
        assertEquals(200.0, ChartOrder.money(d, OrderLine.TARGET, spec)!!, 1e-6)
        assertNull(ChartOrder.money(draft(true, 3990.0), OrderLine.STOP, spec))
        assertNull(ChartOrder.money(d, OrderLine.STOP, spec.copy(tickValue = 0.0)))
        assertTrue(ChartOrder.command(d).toString().contains("buy_limit"))
    }
}
