package com.golddesk.mobile.ui

import com.golddesk.mobile.chart.ChartHidden
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.StudyKeys
import com.golddesk.mobile.data.AccountInUse
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.paper.MemoryPrefs
import com.golddesk.mobile.paper.gold
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Waiting orders and optional stops on the paper accounts this phone keeps. */
class PhonePaperOrdersTest {
    private val prefs = MemoryPrefs(); private val store = AnonymousPaperStore(prefs); private val now = listOf(gold())
    private fun wait(buy: Boolean, price: Double, sl: Double = 0.0, tp: Double = 0.0) = store.place(1, "XAUUSD", if (buy) "buy" else "sell", 0.0, sl, tp, now, 0.1, price).second
    private fun fails(work: () -> Unit) = assertTrue(runCatching(work).isFailure)

    @Test fun thePriceSaysWhichKindItIs() {
        wait(true, 3990.0); wait(true, 4010.0); wait(false, 4010.0); wait(false, 3990.0)
        assertEquals(listOf("sell_stop", "sell_limit", "buy_stop", "buy_limit"), store.list(now).single().orders.map { it.kind })
        assertTrue(store.list(now).single().positions.isEmpty())
        // Kept across a restart, each under its own number.
        assertEquals(4, AnonymousPaperStore(prefs).list(now).single().orders.map { it.id }.toSet().size)
        fails { wait(true, 4000.2) }; fails { wait(true, 3990.0, sl = 3995.0) }; fails { wait(false, 4010.0, tp = 4020.0) }
    }

    @Test fun itFillsOnceItsPriceComesAndCarriesItsLevels() {
        wait(true, 3990.0, sl = 3980.0)
        assertEquals("the bid is there, the ask is not", 0, store.list(listOf(gold(3989.9))).single().positions.size)
        val a = store.list(listOf(gold(3989.0))).single(); val p = a.positions.single()
        assertTrue(a.orders.isEmpty()); assertEquals(3989.2, p.entryPrice, 1e-9); assertEquals(3980.0 to 0.0, p.sl to p.tp)
        assertEquals("filled once", 1, store.list(listOf(gold(3985.0))).single().positions.size)
        assertTrue(store.list(listOf(gold(3979.0))).single().positions.isEmpty())
    }

    @Test fun ordersMoveAndGo() {
        val o = wait(true, 3990.0)
        assertEquals(3985.0, store.modifyOrder(1, o.id, 3985.0, 0.0, 4100.0, now).single().orders.single().price, 0.0)
        fails { store.modifyOrder(1, o.id, 4005.0, 0.0, 0.0, now) }
        assertTrue(store.cancelOrder(1, o.id, now).single().orders.isEmpty()); fails { store.cancelOrder(1, o.id, now) }
        wait(true, 3990.0); assertTrue(store.reset(1, now).single().orders.isEmpty())
    }

    @Test fun aTradesLevelsComeOffAndBreakevenNeedsAProfit() {
        val id = store.place(1, "XAUUSD", "buy", 0.0, 3990.0, 4020.0, now, 0.1).second.id
        assertEquals(0.0 to 0.0, store.modifyPosition(1, id, 0.0, 0.0, now).single().positions.single().let { it.sl to it.tp })
        fails { store.moveToBe(1, id, now) }
        assertEquals(4000.2, store.moveToBe(1, id, listOf(gold(4010.0))).single().positions.single().sl, 1e-9)
    }

    @Test fun eachPageSaysWhichAccountItIsAbout() {
        for (s in listOf(Screen.Home, Screen.Signals, Screen.Strategies, Screen.Rules, Screen.Engine)) aboutMt5(s, "Live", "Practice")!!.let { assertTrue(it, "Live (MT5)" in it && "Practice" in it) }
        assertNull(aboutMt5(Screen.Chart, "Live", "Practice"))
    }

    @Test fun theOpeningRangeAndOltgHideLikeTheRest() {
        val m = ChartModel(900)
        m.studies = m.studies.copy(orb = m.studies.orb.copy(enabled = true), oltg = m.studies.oltg.copy(enabled = true))
        assertTrue(m.orbShown && m.oltgShown)
        var saved = ChartHidden.edited("", StudyKeys.ORB, true); m.hidden = ChartHidden.parse(saved)
        assertFalse(m.orbShown); assertTrue(m.oltgShown); assertTrue("hidden, not removed", m.studies.orb.enabled)
        saved = ChartHidden.edited(ChartHidden.edited(saved, StudyKeys.OLTG, true), StudyKeys.ORB, false); m.hidden = ChartHidden.parse(saved)
        assertTrue(m.orbShown); assertFalse(m.oltgShown)
    }

    @Test fun aSwitchInTheMiddleOfAGroupIsAPlainNo() = assertTrue(definiteRefusal(CoreError(409, AccountInUse.REFUSED, "Nothing was sent.")))
}
