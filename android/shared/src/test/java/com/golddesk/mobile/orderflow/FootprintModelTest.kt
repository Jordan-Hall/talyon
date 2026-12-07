package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FootprintModelTest {
    // Prices in cents (pd 2), sizes in whole contracts (qd 0, lot 1).
    private val meta = OfMeta("T", "Exchange data", pd = 2, qd = 0, lot = 1, heatMs = 1000, barMs = 60_000, venues = emptyList())

    private fun reply(cells: String, extra: String = "", stacks: String = "[]") =
        """{"ok":true,"bars":[{"poc":20000,"max_volume":49,"max_abs_delta":31,$extra"cells":$cells,"stacks":$stacks}]}"""

    @Test
    fun cellsAreParsedAndRunHighestPriceFirst() {
        val m = FootprintModel.parse(reply("[[10000,1,10,0],[20000,40,9,1],[30000,50,0,1]]"), meta, 10_000)
        assertEquals(listOf(300.0, 200.0, 100.0), m.cells.map { it.price })
        val mid = m.cells[1]
        assertEquals(9.0, mid.sold, 0.0)
        assertEquals(40.0, mid.bought, 0.0)
        assertEquals(31.0, mid.delta, 0.0)
        assertEquals(0, m.digits)
    }

    @Test
    fun imbalanceFlagFollowsTheEnginesSign() {
        val m = FootprintModel.parse(reply("[[10000,1,10,-1],[20000,5,5,0],[30000,50,0,1]]"), meta, 10_000)
        assertEquals(Imbalance.BUY, m.cells[0].imbalance)
        assertNull(m.cells[1].imbalance)
        assertEquals(Imbalance.SELL, m.cells[2].imbalance)
    }

    @Test
    fun pocIsTheEnginesPriceOnly() {
        val m = FootprintModel.parse(reply("[[10000,1,10,0],[20000,40,9,0],[30000,5,0,0]]"), meta, 10_000)
        assertEquals(listOf(false, true, false), m.cells.map { it.poc })
    }

    @Test
    fun stackedOnlyWhereTheSideAndPriceMatch() {
        val stacks = """[{"side":1,"low":20000,"high":30000,"levels":2}]"""
        val m = FootprintModel.parse(reply("[[10000,1,10,-1],[20000,40,9,1],[30000,50,0,1],[40000,3,3,0]]", stacks = stacks), meta, 10_000)
        assertEquals(listOf(false, true, true, false), m.cells.map { it.stacked })
    }

    @Test
    fun summaryHasTotalsAndPlainNotes() {
        val extra = """"unfinished_high":true,"unfinished_low":false,"exhaustion_high":false,"exhaustion_low":true,"""
        val m = FootprintModel.parse(reply("[[10000,1,10,0],[20000,40,9,0]]", extra), meta, 10_000)
        val s = m.summary!!
        assertEquals(22.0, s.delta, 0.0)
        assertEquals(60.0, s.volume, 0.0)
        assertTrue(s.unfinishedHigh); assertFalse(s.unfinishedLow)
        assertFalse(s.exhaustionHigh); assertTrue(s.exhaustionLow)
        assertEquals(listOf("Unfinished at the high", "Exhaustion at the low"), s.notes())
    }

    @Test
    fun noFlagsMeansNoNotes() {
        val m = FootprintModel.parse(reply("[[10000,1,1,0]]"), meta, 10_000)
        assertTrue(m.summary!!.notes().isEmpty())
    }

    @Test
    fun emptyOrMalformedInputGivesAnEmptyModel() {
        for (bad in listOf(null, "", "   ", "not json", "[]", "{}", """{"ok":false,"error":"x"}""", """{"ok":true,"bars":[]}""",
            """{"ok":true,"bars":[{"cells":[]}]}""", """{"ok":true,"bars":[{"cells":"x"}]}""", """{"ok":true,"bars":[{"cells":[["a"],[1]]}]}""")) {
            val m = FootprintModel.parse(bad, meta, 10_000)
            assertTrue("input $bad", m.isEmpty)
            assertNull(m.summary)
        }
        assertTrue(FootprintModel.parse(reply("[[10000,1,1,0]]"), null).isEmpty)
    }

    private fun cell(price: Double, imb: Imbalance?, stacked: Boolean) = FootprintCell(price, 1.0, 1.0, imb, stacked, false)

    @Test
    fun stacksGroupsTwoSeparateRuns() {
        val cells = listOf(
            cell(5.0, Imbalance.BUY, true), cell(4.0, Imbalance.BUY, true), cell(3.0, null, false),
            cell(2.0, Imbalance.BUY, true), cell(1.0, Imbalance.BUY, true),
        )
        assertEquals(listOf(StackRange(4.0, 5.0, true), StackRange(1.0, 2.0, true)), stacks(cells))
    }

    @Test
    fun stacksSplitsWhereTheSideChanges() {
        val cells = listOf(cell(4.0, Imbalance.BUY, true), cell(3.0, Imbalance.BUY, true), cell(2.0, Imbalance.SELL, true), cell(1.0, Imbalance.SELL, true))
        assertEquals(listOf(StackRange(3.0, 4.0, true), StackRange(1.0, 2.0, false)), stacks(cells))
    }

    @Test
    fun stacksIgnoresImbalancesThatAreNotStacked() {
        val cells = listOf(cell(3.0, Imbalance.BUY, false), cell(2.0, null, false), cell(1.0, Imbalance.SELL, false))
        assertTrue(stacks(cells).isEmpty())
        assertTrue(stacks(emptyList()).isEmpty())
    }

    @Test
    fun stacksKeepsASingleStackedCell() {
        val cells = listOf(cell(3.0, null, false), cell(2.0, Imbalance.SELL, true), cell(1.0, null, false))
        assertEquals(listOf(StackRange(2.0, 2.0, false)), stacks(cells))
    }

    @Test
    fun requestsPickTheStoreBarsInsideTheChartBar() {
        fun bar(t: Long) = OfBar("T", t, 60_000, 100, 1, 2, 1, 2, 1, 1, 0, 2, true, OfLevels(longArrayOf(100), longArrayOf(1), longArrayOf(1)))
        val bars = listOf(bar(0), bar(60_000), bar(120_000), bar(180_000))
        assertEquals(listOf(60_000L, 120_000L), FootprintRequests.inChartBar(bars, 60, 120).map { it.t })
        assertTrue(FootprintRequests.footprint(bars[0]).contains(""""op":"footprint""""))
        assertTrue(FootprintRequests.merge(bars, 120_000, 100).contains(""""dur_ms":120000"""))
        assertNull(FootprintRequests.mergedBars("""{"ok":false}"""))
    }
}
