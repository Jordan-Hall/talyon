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
    private val tap = ChartToolbarLayout.ICON
    private val all = listOf(ToolbarIconKind.CROSSHAIR, ToolbarIconKind.STUDIES, ToolbarIconKind.DRAW, ToolbarIconKind.ASSISTANT, ToolbarIconKind.ORDER)

    /** A phone's real width in dp, as the app measures it (drawn at DENSITY_SCALE). */
    private fun appWidth(realDp: Int) = realDp / DENSITY_SCALE

    private val roomNeeded = ChartToolbarLayout.MARKET_MIN + ChartToolbarLayout.TIMEFRAME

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

    @Test fun studiesDrawAndOrdersFitTheOwnersPhone() {
        // A Pixel 7 with its display size turned up is 378 dp wide.
        for (real in listOf(378, 393, 411)) {
            val shown = ChartToolbarLayout.plan(appWidth(real), tap, tap, all).shown
            assertTrue("$real: $shown", shown.containsAll(listOf(ToolbarIconKind.STUDIES, ToolbarIconKind.DRAW, ToolbarIconKind.ORDER)))
        }
        assertEquals(listOf(ToolbarIconKind.ORDER), ChartToolbarLayout.plan(ChartToolbarLayout.START + 3 * tap + roomNeeded + 1f, tap, tap, all).shown)
    }

    @Test fun theAccountUnderTheMarketSaysWhatStopsIt() {
        assertEquals("● live usd", AccountWords.Chip("live usd", "● Armed", "").short)
        assertEquals("○ live usd", AccountWords.Chip("live usd", "○ Disarmed", "").short)
        assertEquals("◆ Not connected", AccountWords.Chip("live usd", "◆ Not connected", "").short)
    }

    @Test fun theBarSaysWhatATapWillDo() {
        val d = com.golddesk.mobile.data.QuickTradeDefaults()
        assertEquals("lots ⌄", barCaption(d, oneClick = false, protection = false))
        assertEquals("1-click SL+TP ⌄", barCaption(d, oneClick = true, protection = true))
        assertEquals("risk SL ⌄", barCaption(d.copy(mode = "percent", targetDistance = 0.0), oneClick = false, protection = true))
    }

    @Test fun theCrosshairLeavesFirst() {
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
