package com.golddesk.mobile.ui

import com.golddesk.mobile.chart.Timeframes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The chart toolbar must always leave room for the timeframe drop-down. The
 * redesign added the menu button (and later the assistant) to the row, the
 * market kept its full width and the timeframe was squeezed to nothing on
 * ordinary phones, so members could not change timeframe.
 */
class ChartToolbarLayoutTest {
    private val tap = MinTap.value
    private val all = listOf(ToolbarIconKind.CROSSHAIR, ToolbarIconKind.STUDIES, ToolbarIconKind.DRAW, ToolbarIconKind.ASSISTANT)

    /** A phone's real width in dp, as the app measures it (drawn at DENSITY_SCALE). */
    private fun appWidth(realDp: Int) = realDp / DENSITY_SCALE

    private val roomNeeded = ChartToolbarLayout.MARKET_MIN + ChartToolbarLayout.DOT + ChartToolbarLayout.TIMEFRAME

    @Test fun theTimeframeAlwaysHasRoomOnCommonPhones() {
        for (real in listOf(320, 360, 375, 393, 411, 430, 480, 600, 800)) {
            for (menu in listOf(null, tap)) for (wanted in listOf(all, all - ToolbarIconKind.ASSISTANT)) {
                val plan = ChartToolbarLayout.plan(appWidth(real), tap, menu, wanted)
                assertTrue("$real dp, menu=$menu, $wanted: ${plan.marketAndTimeframe} < $roomNeeded",
                    plan.marketAndTimeframe >= roomNeeded)
            }
        }
    }

    @Test fun theRedesignRowOnAPixelKeepsTheTimeframe() {
        // The row that hid it: menu, market, timeframe, crosshair, studies, draw, assistant, ⋮ on a 393 dp phone.
        val plan = ChartToolbarLayout.plan(appWidth(393), tap, tap, all)
        assertTrue(plan.marketAndTimeframe >= roomNeeded)
        assertTrue("studies stays on the row", ToolbarIconKind.STUDIES in plan.shown)
        assertTrue("something moved into the menu", plan.inMenu.isNotEmpty())
    }

    @Test fun nothingIsLostOnlyMoved() {
        for (real in 280..900 step 7) {
            val plan = ChartToolbarLayout.plan(appWidth(real), tap, tap, all)
            assertEquals(all.toSet(), (plan.shown + plan.inMenu).toSet())
            assertEquals(all.size, plan.shown.size + plan.inMenu.size)
            assertEquals("row order kept", all.filter { it in plan.shown }, plan.shown)
        }
    }

    @Test fun theCrosshairLeavesFirstAndStudiesLast() {
        val tight = ChartToolbarLayout.plan(appWidth(393), tap, tap, all)
        if (tight.inMenu.isNotEmpty()) assertTrue(ToolbarIconKind.CROSSHAIR in tight.inMenu)
        val none = ChartToolbarLayout.plan(10f, tap, tap, all)
        assertEquals(emptyList<ToolbarIconKind>(), none.shown)
    }

    @Test fun aTabletShowsEveryIcon() {
        val plan = ChartToolbarLayout.plan(appWidth(800), tap, tap, all)
        assertEquals(all, plan.shown)
        assertEquals(emptyList<ToolbarIconKind>(), plan.inMenu)
    }

    @Test fun thePickerListsEveryTimeframe() {
        assertEquals(Timeframes.ALL, Timeframes.GROUPS.flatMap { it.second })
        assertEquals(21, Timeframes.ALL.size)
        assertTrue(Timeframes.ALL.containsAll(listOf("M1", "H2", "W1", "MN1")))
    }
}
