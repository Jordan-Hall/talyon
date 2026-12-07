package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreDeal
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TradeReplayTest {
    private val t0 = 1_789_380_000L

    private fun times(n: Int, tf: Long = 300) = LongArray(n) { t0 + it * tf }

    @Test
    fun replayPlaysToTheEndThenStopsAndPlayRestartsFromTheStart() {
        var r = Replay(total = 5, start = 2, cursor = 2)
        assertFalse(r.playing)
        assertEquals(r, r.tick()) // paused: a tick does nothing
        r = r.play()
        r = r.tick(); assertEquals(3, r.cursor); assertTrue(r.playing)
        r = r.tick(); assertEquals(4, r.cursor)
        r = r.tick(); assertEquals(5, r.cursor); assertFalse("stops on the last candle", r.playing)
        assertTrue(r.atEnd)
        assertEquals(r, r.tick())
        r = r.play()
        assertEquals("play at the end starts again", 2, r.cursor)
        assertTrue(r.playing)
    }

    @Test
    fun stepsPauseAndStayInBoundsAndScrubClamps() {
        var r = Replay(total = 3, start = 1, cursor = 1).play()
        r = r.stepBack(); assertEquals(1, r.cursor); assertFalse(r.playing)
        r = r.stepForward().stepForward().stepForward(); assertEquals(3, r.cursor)
        assertEquals(1, r.scrub(-40).cursor)
        assertEquals(3, r.scrub(99).cursor)
        assertEquals(2, r.scrub(2).cursor)
        assertEquals(3, Replay(total = 3, start = 1, cursor = 1).showAll().cursor)
        assertEquals(1, Replay(total = 3, start = 1, cursor = 3).restart().cursor)
    }

    @Test
    fun speedsAreOneTwoFiveTenAndSetTheInterval() {
        val r = Replay(total = 10, start = 1, cursor = 1)
        assertEquals(listOf(1000L, 500L, 200L, 100L), Replay.SPEEDS.map { r.withSpeed(it).intervalMs })
        assertEquals("an unknown speed is ignored", 1, r.withSpeed(3).speed)
    }

    @Test
    fun replayStartsWithTheCandlesBeforeItsStartAlreadyShown() {
        val ts = times(100)
        assertEquals(40, Replay.over(ts, 100, ts[40]).start)
        assertEquals("from before the data shows the first candle", 1, Replay.over(ts, 100, t0 - 9999).start)
        assertEquals(100, Replay.over(ts, 100, ts[99] + 1).start)
    }

    @Test
    fun marksSitOnTheCandleContainingThemAndShowOnlyOnceRevealed() {
        val ts = times(10)
        assertEquals(3, candleAt(ts, 10, ts[3], 300))
        assertEquals(3, candleAt(ts, 10, ts[3] + 299, 300))
        assertEquals(4, candleAt(ts, 10, ts[4], 300))
        assertNull("before the first candle", candleAt(ts, 10, t0 - 1, 300))
        assertNull("after the last candle closed", candleAt(ts, 10, ts[9] + 300, 300))
        assertEquals(9, candleAt(ts, 10, ts[9] + 299, 300))
        // A gap (weekend): the last candle at or before the time.
        val gappy = longArrayOf(t0, t0 + 300, t0 + 90_000)
        assertEquals(1, candleAt(gappy, 3, t0 + 50_000, 300))

        val marks = listOf(
            TradeMark(MarkKind.SIGNAL, ts[2] + 10, null),
            TradeMark(MarkKind.ENTRY, ts[3] + 40, 2650.0),
            TradeMark(MarkKind.EXIT, ts[7] + 5, 2660.0),
            TradeMark(MarkKind.EXIT, ts[9] + 900, 2661.0),
        )
        val placed = placeMarks(marks, ts, 10, 300)
        assertEquals(listOf(2, 3, 7), placed.map { it.index })
        assertEquals(listOf(MarkKind.SIGNAL), placed.revealed(3).map { it.mark.kind })
        assertEquals(listOf(MarkKind.SIGNAL, MarkKind.ENTRY), placed.revealed(4).map { it.mark.kind })
        assertEquals(3, placed.revealed(10).size)
    }

    @Test
    fun structureIsShownOnlyFromTheCandleItBecameKnown() {
        val swing = MarketStructureEvent("swing_high", "bearish", index = 5, time = 0, knownAt = 7, knownTime = 0, price = 10.0, bottom = 10.0)
        val bos = MarketStructureEvent("bos", "bullish", index = 5, time = 0, knownAt = 12, knownTime = 0, price = 10.0, bottom = 10.0)
        val events = listOf(swing, bos)
        assertEquals(emptyList<MarketStructureEvent>(), MarketStructure.known(events, 7))
        assertEquals(listOf(swing), MarketStructure.known(events, 8))
        assertEquals(listOf(swing), MarketStructure.known(events, 12))
        assertEquals(events, MarketStructure.known(events, 13))
        assertEquals("BOS ▲", bos.label)
        assertEquals("H", swing.label)
    }

    @Test
    fun decodesTheSharedStudyAndRefusesItsErrors() {
        val raw = """{"ok":true,"events":[{"kind":"choch","direction":"bearish","index":5,"time":1,"known_at":16,"known_time":2,"price":10.75,"bottom":10.75}]}"""
        val e = MarketStructure.decode(raw).single()
        assertEquals(16, e.knownAt); assertFalse(e.bullish); assertEquals("CHoCH ▼", e.label)
        assertTrue(runCatching { MarketStructure.decode("""{"ok":false,"error":"invalid_structure_input"}""") }.isFailure)
        val request = MarketStructure.request(listOf(CoreBar(t0, 1.0, 2.0, 0.5, 1.5, 3.0)), left = 3, right = 4, orderBlocks = false)
        assertTrue(request.contains("\"left\":3") && request.contains("\"right\":4") && request.contains("\"order_blocks\":false"))
        assertFalse("volume is not sent", request.contains("volume"))
    }

    @Test
    fun windowTakesWarmupBeforeEntryAndATailAfterExit() {
        val open = t0 + 17 // inside the M5 candle at t0
        val close = open + 3600
        assertEquals("M1", ReviewWindows.defaultTimeframe(open, close))
        assertEquals("M5", ReviewWindows.defaultTimeframe(open, open + 5 * 3600))
        assertEquals("M15", ReviewWindows.defaultTimeframe(open, open + 20 * 3600))
        assertEquals("H1", ReviewWindows.defaultTimeframe(open, open + 30 * 86_400))
        val w = ReviewWindows.window("M5", open, close)
        assertEquals(300L, w.tfSeconds)
        assertEquals(150 + 13 + 30, w.count)
        assertEquals(t0 + 3600 + 31 * 300, w.before)
        assertEquals(t0 - 40 * 300, w.replayFrom)
        assertFalse(w.truncated)
        val long = ReviewWindows.window("M1", open, open + 10 * 86_400)
        assertEquals(ReviewWindows.MAX_BARS, long.count)
        assertTrue(long.truncated)
    }

    @Test
    fun aTradeFromItsDealsHasEntriesPartialsExitAndTheStampedLevels() {
        fun deal(entry: String, time: Long, price: Double, volume: Double, comment: String = "", profit: Double = 0.0) =
            CoreDeal(ticket = time, positionId = 7, symbol = "XAUUSD", side = if (entry == "in") "buy" else "sell", entry = entry,
                volume = volume, price = price, profit = profit, commission = -0.2, time = time, comment = comment)
        val review = TradeReview.fromDeals(listOf(
            deal("out", t0 + 900, 2670.0, 0.1, "[tp 2670]", profit = 30.0),
            deal("in", t0, 2650.0, 0.2, "Omegas Pulses 4203"),
            deal("out", t0 + 300, 2660.0, 0.1, profit = 10.0),
        ), signalTime = t0 - 30)!!
        assertTrue(review.isBuy)
        assertEquals(listOf(MarkKind.SIGNAL, MarkKind.ENTRY, MarkKind.PARTIAL, MarkKind.EXIT), review.marks.map { it.kind })
        assertEquals(2665.0, review.exit!!, 1e-9)
        assertEquals(listOf(2670.0), review.targets)
        assertNull(review.stop)
        assertEquals(40.0 - 0.6, review.net!!, 1e-9)
        assertEquals(t0, review.openTime); assertEquals(t0 + 900, review.closeTime)
        assertNull("no entry, no review", TradeReview.fromDeals(listOf(deal("out", t0, 1.0, 1.0))))
    }

    @Test
    fun aJournalEntryIsReadInSeconds() {
        val r = TradeReview.fromJournal("BTCUSD", "sell", t0 * 1000 + 999, (t0 + 60) * 1000, 65_000.0, 64_500.0, 65_500.0, 64_000.0, 25.0)!!
        assertFalse(r.isBuy)
        assertEquals(t0, r.openTime); assertEquals(t0 + 60, r.closeTime)
        assertEquals(listOf(MarkKind.ENTRY, MarkKind.EXIT), r.marks.map { it.kind })
        assertEquals(65_500.0, r.stop!!, 0.0); assertEquals(listOf(64_000.0), r.targets)
        assertNull("no entry price, no review", TradeReview.fromJournal("BTCUSD", "buy", t0 * 1000, null, null, null, null, null, null))
    }

    @Test
    fun aJournalEntrysDealsGiveItsPartialsAndItsSignal() {
        val deals = listOf(
            JournalDealRow((t0 + 600) * 1000, 0.05, 2640.0, "out", "[sl 2620.5]"),
            JournalDealRow(t0 * 1000, 0.1, 2630.0, "in", "Omegas Pulses 4203"),
            JournalDealRow((t0 + 300) * 1000, 0.05, 2635.0, "partial"),
        )
        val r = TradeReview.fromJournalDeals("XAUUSD", "buy", deals, null, 2650.0, 7.5, signalTime = t0 - 30)!!
        assertEquals(listOf(MarkKind.SIGNAL, MarkKind.ENTRY, MarkKind.PARTIAL, MarkKind.EXIT), r.marks.map { it.kind })
        assertEquals(t0 + 300, r.marks[2].time)
        assertEquals(2630.0, r.entry, 1e-9)
        assertEquals(2637.5, r.exit!!, 1e-9)
        assertEquals(2620.5, r.stop!!, 1e-9)
        assertEquals(listOf(2650.0), r.targets)
        assertEquals(7.5, r.net!!, 1e-9)
        assertEquals(t0, r.openTime); assertEquals(t0 + 600, r.closeTime)
        assertNull("no opening deal, no review", TradeReview.fromJournalDeals("XAUUSD", "buy", deals.filter { it.type != "in" }, null, null, null))
    }

    @Test
    fun theSignalBehindATradeIsFoundByChannelAndMessageId() {
        val signals = listOf(
            SignalRef("Omegas Pulses", 4203, (t0 - 30) * 1000),
            SignalRef("Other Channel", 4203, (t0 - 20) * 1000),
            SignalRef("Omegas Pulses", 4204, (t0 - 10) * 1000),
        )
        assertEquals(t0 - 30, signalTimeFor("Omegas Pulses 4203", t0, signals))
        assertEquals("a cut-short channel name still matches", t0 - 30, signalTimeFor("Omegas Pul 4203", t0, signals))
        assertNull(signalTimeFor("AUTO h1_breakout_v1", t0, signals))
        assertNull(signalTimeFor("mobile", t0, signals))
        assertNull("a message after the entry is not its signal", signalTimeFor("Omegas Pulses 4203", t0 - 3600, signals))
    }

    @Test
    fun reviewBarsAreSortedDistinctAndCoverTheirBodies() {
        val bars = reviewBars(listOf(
            CoreBar(t0 + 60, 2.0, 2.5, 1.5, 2.2, 0.0),
            CoreBar(t0, 1.0, 1.1, 0.9, 1.2, 0.0), // close above the high
            CoreBar(t0 + 60, 2.0, 2.6, 1.5, 2.3, 0.0), // same time: the later one
            CoreBar(t0 + 120, Double.NaN, 1.0, 1.0, 1.0, 0.0),
        ))
        assertEquals(listOf(t0, t0 + 60), bars.map { it.time })
        assertEquals(1.2, bars[0].high, 0.0)
        assertEquals(2.3, bars[1].close, 0.0)
    }
}
