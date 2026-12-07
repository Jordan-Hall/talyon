package com.golddesk.mobile.widget

import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.CoreTick
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

class WidgetLiveTest {
    @Test
    fun throttleDrawsAChangeAtOnceThenWaitsOutTheGap() {
        val t = WidgetThrottle(gapMs = 2_500L)
        assertEquals(0L, t.offer("account", "a", 1_000L))
        t.drew("account", "a", 1_000L)
        // The same values: never drawn again, however long after.
        assertNull(t.offer("account", "a", 1_100L))
        assertNull(t.offer("account", "a", 90_000L))
        // A change inside the gap waits for the rest of it.
        assertEquals(1_500L, t.offer("account", "b", 2_000L))
        assertEquals(0L, t.offer("account", "b", 3_500L))
        assertEquals(0L, t.offer("account", "b", 9_000L))
        t.drew("account", "b", 3_500L)
        assertEquals(2_400L, t.offer("account", "c", 3_600L))
        // Each widget has its own gap.
        assertEquals(0L, t.offer("guard", "x", 3_600L))
        // A clock that went back draws rather than waiting for ever.
        assertEquals(0L, t.offer("account", "c", 100L))
    }

    @Test
    fun resetDrawsEverythingAgain() {
        val t = WidgetThrottle(gapMs = 2_500L)
        t.drew("account", "a", 1_000L)
        t.reset()
        assertEquals(0L, t.offer("account", "a", 10_000L))
    }

    private fun snap(equity: Double = 252.91, bid: Double = 3912.40) = WidgetSnapshot(
        equity = equity, currency = "GBP", today = 3.2, connected = true, armed = true, live = true,
        lossUsed = 0.0, lossLimit = 100.0, atMs = 1_000L,
        watch = listOf(WatchRow("XAUUSD", "Gold", 3912.0, 0.4, 2)),
        quotes = mapOf("XAUUSD" to WidgetQuote(bid, bid + 0.3, 5L, 2)),
    )

    @Test
    fun fingerprintsChangeOnlyForTheWidgetsThatShowTheChange() {
        val a = WidgetLive.fingerprints(snap())
        // Only the age moved: nothing is drawn.
        assertEquals(a, WidgetLive.fingerprints(snap().copy(atMs = 99_000L)))
        // A tick below the shown digits: nothing is drawn.
        assertEquals(a, WidgetLive.fingerprints(snap(bid = 3912.401)))
        // A tick that moves the price: the market widgets, not the account or the guard.
        val b = WidgetLive.fingerprints(snap(bid = 3912.50))
        assertNotEquals(a[WidgetLive.WATCHLIST], b[WidgetLive.WATCHLIST])
        assertNotEquals(a[WidgetLive.MARKETS], b[WidgetLive.MARKETS])
        assertNotEquals(a[WidgetLive.CHART], b[WidgetLive.CHART])
        assertEquals(a[WidgetLive.ACCOUNT], b[WidgetLive.ACCOUNT])
        assertEquals(a[WidgetLive.GUARD], b[WidgetLive.GUARD])
        // Equity a cent up: the account widget.
        val c = WidgetLive.fingerprints(snap(equity = 252.92))
        assertNotEquals(a[WidgetLive.ACCOUNT], c[WidgetLive.ACCOUNT])
        assertEquals(a[WidgetLive.WATCHLIST], c[WidgetLive.WATCHLIST])
        // The guard reaching its limit: account, guard and trades.
        val d = WidgetLive.fingerprints(snap().copy(lossUsed = 100.0))
        assertNotEquals(a[WidgetLive.GUARD], d[WidgetLive.GUARD])
        assertNotEquals(a[WidgetLive.ACCOUNT], d[WidgetLive.ACCOUNT])
        assertNotEquals(a[WidgetLive.TRADES], d[WidgetLive.TRADES])
        assertEquals(7, a.size)
    }

    @Test
    fun newCandlesRedrawOnlyTheWidgetsThatDrawCandles() {
        val a = WidgetLive.fingerprints(snap(), candles = 1)
        val b = WidgetLive.fingerprints(snap(), candles = 2)
        for (k in listOf(WidgetLive.WATCHLIST, WidgetLive.MARKETS, WidgetLive.CHART)) assertNotEquals(k, a[k], b[k])
        for (k in listOf(WidgetLive.ACCOUNT, WidgetLive.GUARD, WidgetLive.TRADES, WidgetLive.STRATEGY)) assertEquals(k, a[k], b[k])
    }

    @Test
    fun theDayStartsAtTheBrokersMidnightLikeTheD1Bar() {
        // 16 Nov 2026 22:30 UTC; the broker is UTC+2, so its day began at 22:00 UTC.
        val day = 86_400L
        val midnightUtc = 1_794_787_200L // 2026-11-16 00:00 UTC
        val now = (midnightUtc + 22 * 3600 + 1800) * 1000
        val bars = listOf(
            WidgetBar(midnightUtc + 21 * 3600 + 2700, 100.0, 100.0, 100.0, 100.0),
            WidgetBar(midnightUtc + 22 * 3600, 110.0, 110.0, 110.0, 110.0),
        )
        assertEquals(10.0, MarketsWidgetModel.dayChange(bars, 121.0, now, offsetS = 7200)!!, 1e-9)
        // Without the offset the day is the UTC one, which began with the 100 bar's day.
        assertEquals(1, MarketsWidgetModel.todayBars(bars, now, 7200).size)
        assertEquals(2, MarketsWidgetModel.todayBars(bars, now, 0).size)
        assertEquals(0L, midnightUtc % day)
    }

    @Test
    fun newerTicksAreLaidOverTheState() {
        val state = CoreState(quotes = mapOf("XAUUSD" to CoreTick("XAUUSD", 10L, 3900.0, 3900.3)))
        val out = WidgetLive.withTicks(state, listOf(CoreTick("XAUUSD", 20L, 3901.0, 3901.3), CoreTick("BTCUSD", 5L, 60_000.0, 60_010.0)))
        assertEquals(3901.0, out.quotes.getValue("XAUUSD").bid, 0.0)
        assertEquals(60_000.0, out.quotes.getValue("BTCUSD").bid, 0.0)
        // An older tick never replaces a newer quote.
        assertEquals(3900.0, WidgetLive.withTicks(state, listOf(CoreTick("XAUUSD", 5L, 1.0, 1.1))).quotes.getValue("XAUUSD").bid, 0.0)
    }

    @Test
    fun freshLineIsHonestAboutWhoWroteTheNumbers() {
        val utc = java.util.TimeZone.getTimeZone("UTC")
        val at = 14 * 3_600_000L + 5 * 60_000L
        assertEquals("", WidgetWords.freshLine(at, at + 60_000L, live = true, zone = utc))
        assertEquals("Updated 14:05", WidgetWords.freshLine(at, at + 60_000L, live = false, zone = utc))
        assertEquals("Stale · updated 3 min ago", WidgetWords.freshLine(at, at + 3 * 60_000L, live = true, zone = utc))
        assertEquals("", WidgetWords.freshLine(0L, at, live = false, zone = utc))
    }
}
