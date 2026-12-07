package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OrderFlowReplayTest {
    private fun heat(t: Long) = OfHeat("BTCUSD", t, 1000, 100, 100_000, intArrayOf(5), 0, 0, 0, 0, 0, 0)

    /** Ten columns at 1 s: 1000, 2000 ... 10000. */
    private fun items() = (1L..10L).map { ReplayItem(it * 1000, heat(it * 1000)) }

    private fun clock() = OrderFlowReplayClock(items(), 0, 10_000)

    private fun times(d: ReplayDue) = d.frames.map { (it as OfHeat).t }

    @Test
    fun playsAtTheChosenSpeed() {
        val c = clock()
        c.play(0)
        assertEquals(listOf(1000L, 2000L), times(c.due(2_000)))
        c.setSpeed(5, 2_000)
        // one real second at 5x is five seconds of history
        assertEquals(listOf(3000L, 4000L, 5000L, 6000L, 7000L), times(c.due(3_000)))
        assertEquals(7_000L, c.positionMs)
    }

    @Test
    fun speedsAreOneTwoFiveTen() {
        assertEquals(listOf(1, 2, 5, 10), OrderFlowReplayClock.SPEEDS)
        val c = clock()
        c.play(0)
        c.setSpeed(10, 0)
        assertEquals(10, c.due(1_000).frames.size)
        assertTrue(c.finished)
        assertFalse(c.playing)
    }

    @Test
    fun pauseHoldsTheClock() {
        val c = clock()
        c.play(0)
        assertEquals(3, c.due(3_000).frames.size)
        c.pause(3_000)
        assertEquals(0, c.due(60_000).frames.size)
        assertEquals(3_000L, c.positionMs)
        c.play(60_000)
        assertEquals(listOf(4000L), times(c.due(61_000)))
    }

    @Test
    fun pauseKeepsFramesAlreadyPassedButNotYetHandedOut() {
        val c = clock()
        c.play(0)
        c.pause(2_500)
        assertEquals(listOf(1000L, 2000L), times(c.due(9_999)))
        assertEquals(0, c.due(10_000).frames.size)
    }

    @Test
    fun seekForwardHandsOutTheSkippedFramesOnce() {
        val c = clock()
        c.seekFraction(0.5, 0)
        val d = c.due(0)
        assertFalse(d.reset)
        assertEquals(listOf(1000L, 2000L, 3000L, 4000L, 5000L), times(d))
        assertEquals(0, c.due(0).frames.size)
    }

    @Test
    fun seekBackAsksForAResetThenReplaysFromTheStart() {
        val c = clock()
        c.seekTo(8_000, 0)
        assertEquals(8, c.due(0).frames.size)
        c.seekTo(3_000, 0)
        val d = c.due(0)
        assertTrue(d.reset)
        assertEquals(listOf(1000L, 2000L, 3000L), times(d))
        // and then forward again continues without repeating
        c.play(0)
        val next = c.due(1_000)
        assertFalse(next.reset)
        assertEquals(listOf(4000L), times(next))
    }

    @Test
    fun seekIsKeptInsideTheRange() {
        val c = clock()
        c.seekTo(-5_000, 0)
        assertEquals(0L, c.positionMs)
        c.seekTo(99_000, 0)
        assertEquals(10_000L, c.positionMs)
        assertEquals(1.0, c.fraction, 0.0)
    }

    @Test
    fun dueFramesNeverRepeat() {
        val c = clock()
        c.play(0)
        val seen = ArrayList<Long>()
        var now = 0L
        repeat(40) {
            now += 333
            seen += times(c.due(now))
        }
        assertEquals((1L..10L).map { it * 1000 }, seen)
    }

    @Test
    fun playFromTheEndStartsAgain() {
        val c = clock()
        c.seekTo(10_000, 0)
        assertEquals(10, c.due(0).frames.size)
        c.play(0)
        val d = c.due(0)
        assertTrue(d.reset)
        assertEquals(0, d.frames.size)
        assertTrue(c.playing)
    }

    @Test
    fun emptyHistoryGivesNothingAndDoesNotCrash() {
        val c = OrderFlowReplayClock(emptyList(), 0, 10_000)
        assertTrue(c.isEmpty)
        c.play(0)
        assertEquals(0, c.due(5_000).frames.size)
        c.seekFraction(0.2, 5_000)
        c.seekFraction(0.9, 5_000)
        assertEquals(0, c.due(5_000).frames.size)
        val none = OrderFlowReplayClock(emptyList(), 5_000, 5_000)
        assertEquals(0.0, none.fraction, 0.0)
        none.play(0)
        assertEquals(0, none.due(100).frames.size)
    }

    @Test
    fun framesAreSortedByTimeAndKindsReplayDoesNotPlayAreLeftOut() {
        val frames = listOf(heat(3000), heat(1000), OfBacklogEnd("BTCUSD"), heat(2000))
        val c = OrderFlowReplayClock(OrderFlowReplayTimes.items(frames), 0, 5_000)
        c.seekTo(5_000, 0)
        assertEquals(listOf(1000L, 2000L, 3000L), times(c.due(0)))
    }

    @Test
    fun historyAnswerIsRead() {
        val h = OrderFlowHistory.parse("""{"meta":null,"frames":[],"truncated":true}""")
        assertTrue(h.truncated)
        assertTrue(h.frames.isEmpty())
        assertEquals(null, h.meta)
    }

    @Test
    fun controllerFeedsItsOwnStoreAndNeverTheLiveOne() {
        val live = object : OrderFlowFeed {
            override val store = OrderFlowStore()
            override val align = OffsetAverager()
        }
        val meta = OfMeta("BTCUSD", "Exchange data", 2, 3, 1000, 1000, 60_000, listOf(OfVenue(0, "A")))
        val ctl = OrderFlowReplayController(live) { _, _, _ ->
            OrderFlowHistory(meta, (1L..5L).map { heat(it * 1000) }, false)
        }
        kotlinx.coroutines.runBlocking { ctl.start(15, 10_000_000L) }
        assertTrue(ctl.state.value.active)
        // 15 minutes of history, first column about 15 min before "now"; jump to the end
        ctl.seek(1.0, 10_000_000L)
        // the history frames are far in the past of the range, so all five were due
        assertEquals(0, live.store.read { heat.size })
        assertEquals(5, ctl.store.read { heat.size })
        ctl.stop()
        assertFalse(ctl.state.value.active)
        assertEquals(0, ctl.store.read { heat.size })
    }
}
