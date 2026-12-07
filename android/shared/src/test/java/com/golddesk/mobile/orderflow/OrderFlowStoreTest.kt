package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class OrderFlowStoreTest {
    private fun heat(t: Long, q: IntArray = intArrayOf(5)) = OfHeat("BTCUSD", t, 1000, 100, 100_000, q, 0, 0, 0, 0, 0, 0)

    private fun bar(t: Long, n: Long, final: Boolean, buy: Long = 0, sell: Long = 0) =
        OfBar("BTCUSD", t, 60_000, 100, null, null, null, null, buy, sell, buy - sell, n, final, OfLevels(LongArray(0), LongArray(0), LongArray(0)))

    @Test
    fun theRecordedStreamFillsTheStore() {
        val store = OrderFlowStore()
        orderFlowFixture().forEach { store.accept(requireNotNull(OrderFlowFrames.parse(it))) }
        store.read {
            assertEquals(4, heat.size)
            assertEquals(4, trades.size)
            assertEquals(5, marks.size)
            assertEquals(10, tape.size)
            // five versions of one minute arrived; one bar is held, the final one
            assertEquals(1, barCount)
            assertTrue(bar(0).final)
            assertEquals(398L, bar(0).n)
            assertEquals(11_169L, bar(0).buy)
        }
        val info = store.info.value
        assertTrue(info.live)
        assertEquals("Exchange data", info.meta?.source)
        assertEquals(3, info.status?.venues?.size)
        assertFalse(info.historyStale)
        assertEquals(1_791_045_562_043L, store.dom.value?.t)
        // the middle of the last ladder's best bid and ask, in dollars
        assertEquals((8_483_195 + 8_482_860) / 2.0 / 100.0, store.mid()!!, 1e-9)
    }

    @Test
    fun ringsKeepOnlyTheNewest() {
        val store = OrderFlowStore(heatCap = 3)
        for (i in 1..5) store.accept(heat(i * 1000L))
        store.read {
            assertEquals(3, heat.size)
            assertEquals(3000L, heat[0].t)
            assertEquals(5000L, heat[2].t)
        }
    }

    @Test
    fun aColumnAgainReplacesItAndAnOlderOneIsDropped() {
        val store = OrderFlowStore()
        store.accept(heat(1000, intArrayOf(1)))
        store.accept(heat(2000, intArrayOf(2)))
        store.accept(heat(2000, intArrayOf(3)))
        store.accept(heat(1500, intArrayOf(4)))
        store.read {
            assertEquals(2, heat.size)
            assertEquals(3, heat[1].q[0])
        }
    }

    @Test
    fun theBarInProgressIsReplacedUntilItIsFinal() {
        val store = OrderFlowStore()
        store.accept(bar(60_000, n = 1, final = false))
        store.accept(bar(60_000, n = 2, final = false))
        store.read { assertEquals(1, barCount); assertEquals(2L, bar(0).n) }
        store.accept(bar(60_000, n = 3, final = true))
        // a late copy still in progress never undoes the close
        store.accept(bar(60_000, n = 4, final = false))
        store.read { assertEquals(1, barCount); assertEquals(3L, bar(0).n); assertTrue(bar(0).final) }
        // an earlier bar from history goes before it
        store.accept(bar(0, n = 9, final = true))
        store.read { assertEquals(listOf(0L, 60_000L), (0 until barCount).map { bar(it).t }) }
    }

    @Test
    fun barsAreCapped() {
        val store = OrderFlowStore(barCap = 2)
        for (i in 0 until 3) store.accept(bar(i * 60_000L, n = 1, final = true))
        store.read { assertEquals(listOf(60_000L, 120_000L), (0 until barCount).map { bar(it).t }) }
    }

    @Test
    fun aGapMarksTheHistoryIncompleteUntilTheNextSubscription() {
        val store = OrderFlowStore()
        val meta = OfMeta("BTCUSD", "Exchange data", 2, 8, 10_000, 1000, 60_000, emptyList())
        store.accept(meta)
        store.accept(heat(1000))
        store.accept(OfGap("BTCUSD", 7))
        store.accept(OfGap("BTCUSD", 2))
        assertTrue(store.info.value.historyStale)
        assertEquals(9L, store.info.value.dropped)
        // a new subscription starts clean: history again, nothing stale
        store.accept(meta)
        assertFalse(store.info.value.historyStale)
        store.read { assertEquals(0, heat.size) }
        assertNull(store.dom.value)
    }

    @Test
    fun aDroppedSocketKeepsThePastButSaysSo() {
        val store = OrderFlowStore()
        store.accept(OfMeta("BTCUSD", "Exchange data", 2, 8, 10_000, 1000, 60_000, emptyList()))
        store.accept(OfBacklogEnd("BTCUSD"))
        assertTrue(store.info.value.live)
        store.accept(heat(1000))
        store.disconnected()
        assertFalse(store.info.value.live)
        assertTrue(store.info.value.disconnected)
        store.read { assertEquals(1, heat.size) }
    }

    @Test
    fun withoutTheHubsScaleThePhoneUsesPercentilesOfTheCells() {
        val store = OrderFlowStore()
        // 1..100 lots, with empty cells that must not count
        val q = IntArray(201) { if (it % 2 == 0) 0 else it / 2 + 1 }
        store.accept(heat(1000, q))
        assertEquals(20L, store.autoLo)
        assertEquals(98L, store.autoHi)
        // later columns move it a tenth of the way
        store.accept(heat(2000, IntArray(100) { 1000 }))
        assertEquals(20L + (1000L - 20L) / 10, store.autoLo)
        assertEquals(98L + (1000L - 98L) / 10, store.autoHi)
        // the recorded stream has no scale yet, so it learns one
        val recorded = OrderFlowStore()
        orderFlowFixture().forEach { recorded.accept(requireNotNull(OrderFlowFrames.parse(it))) }
        assertTrue(recorded.autoLo > 0)
        assertTrue(recorded.autoHi > recorded.autoLo)
    }
}
