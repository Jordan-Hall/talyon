package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class OrderFlowMathTest {
    @Test
    fun heatLevelsFollowTheLogScale() {
        // at or below lo: nothing drawn
        assertEquals(0, HeatColours.level(10, 10, 1000))
        assertEquals(0, HeatColours.level(0, 10, 1000))
        // at or above hi: the top of the ramp
        assertEquals(255, HeatColours.level(1000, 10, 1000))
        assertEquals(255, HeatColours.level(50_000, 10, 1000))
        // halfway in log terms is halfway up the ramp
        assertEquals(127, HeatColours.level(100, 10, 1000))
        // a broken scale draws nothing rather than everything
        assertEquals(0, HeatColours.level(100, 0, 0))
        assertEquals(0, HeatColours.level(100, 500, 500))
        // more size is never a lower level
        var last = 0
        for (q in 11L..1000L) { val l = HeatColours.level(q, 10, 1000); assertTrue(l >= last); last = l }
    }

    @Test
    fun theRampRunsFromClearThroughDarkBlueToYellow() {
        val lut = HeatColours.LUT
        assertEquals(256, lut.size)
        assertEquals(0, lut[0])
        fun a(c: Int) = c ushr 24
        fun r(c: Int) = (c shr 16) and 0xFF
        fun g(c: Int) = (c shr 8) and 0xFF
        fun b(c: Int) = c and 0xFF
        // the lowest drawn level is dark blue, the top is cividis yellow
        assertTrue(b(lut[1]) > r(lut[1]))
        assertEquals(0xFE, r(lut[255])); assertEquals(0xE8, g(lut[255])); assertEquals(0x38, b(lut[255]))
        // brighter and more solid as size grows: lightness never falls
        for (i in 2..255) {
            assertTrue(a(lut[i]) >= a(lut[i - 1]))
            assertTrue(r(lut[i]) + g(lut[i]) + b(lut[i]) >= r(lut[i - 1]) + g(lut[i - 1]) + b(lut[i - 1]) - 2)
        }
        // never red against green: green is never far above red and blue at the bright end
        assertTrue(r(lut[200]) >= g(lut[200]) - 10)
    }

    @Test
    fun theScaleFallsBackBeforeTheHubHasOne() {
        assertEquals(HeatScale(20, 500), HeatScale.effective(20, 500, 7, 99_999))
        // no scale in the frame: the phone's own, starting just under its 20th percentile
        assertEquals(HeatScale(149, 150_000), HeatScale.effective(0, 0, 150, 150_000))
        assertEquals(HeatScale(1, 2), HeatScale.effective(0, 0, 0, 0))
        // the user's fixed scale wins
        assertEquals(HeatScale(10, 2000), HeatScale.effective(20, 500, 7, 99_999, fixedLo = 10, fixedHi = 2000))
        // a fixed scale that makes no sense is ignored
        assertEquals(HeatScale(20, 500), HeatScale.effective(20, 500, 7, 99_999, fixedLo = 30, fixedHi = 30))
    }

    @Test
    fun theOffsetIsAnAverageOfRecentSamples() {
        val avg = OffsetAverager(window = 3, minSamples = 2)
        avg.add(100.0, 90.0)
        assertNull(avg.offset())
        avg.add(100.0, 80.0)
        assertEquals(15.0, avg.offset()!!, 1e-9)
        avg.add(100.0, 70.0)
        assertEquals(20.0, avg.offset()!!, 1e-9)
        // the oldest leaves the window
        avg.add(100.0, 60.0)
        assertEquals(30.0, avg.offset()!!, 1e-9)
        // nonsense is not a sample
        avg.add(0.0, 60.0); avg.add(Double.NaN, 60.0); avg.add(100.0, 0.0)
        assertEquals(30.0, avg.offset()!!, 1e-9)
        assertEquals(3, avg.count())
        avg.clear()
        assertNull(avg.offset())
    }

    @Test
    fun aLadderPriceBecomesTheBrokersPrice() {
        // $84,825.00 on the exchange, the broker $12.40 lower
        assertEquals(84_812.60, OrderFlowAlign.brokerPrice(8_482_500, 2, -12.40, 2), 1e-9)
        // rounded to the broker's digits
        assertEquals(84_828.5, OrderFlowAlign.brokerPrice(8_482_500, 2, 3.456, 1), 1e-9)
        assertEquals(84_825.0, OrderFlowAlign.brokerPrice(8_482_500, 2, 0.0, 2), 1e-9)
        assertEquals(84_830.275, OrderFlowAlign.mid(8_483_195, 8_482_860, 2)!!, 1e-9)
        assertNull(OrderFlowAlign.mid(0, 8_482_860, 2))
    }

    @Test
    fun theAlignmentLabelUsesARealMinusSign() {
        assertEquals("Aligned to your chart: −$12.40", OrderFlowAlign.label(-12.4))
        assertEquals("Aligned to your chart: +$1,234.50", OrderFlowAlign.label(1234.5))
        assertEquals("Aligned to your chart: $0.00", OrderFlowAlign.label(0.0))
        assertEquals("Aligned to your chart: $0.00", OrderFlowAlign.label(-0.004))
    }

    @Test
    fun onlyTheHubsCoinsAskForOrderFlow() {
        assertEquals("BTCUSD", OrderFlowSymbols.forChart("BTCUSD"))
        assertEquals("BTCUSD", OrderFlowSymbols.forChart("btcusd.r"))
        assertEquals("BTCUSD", OrderFlowSymbols.forChart("BTCUSDm"))
        assertEquals("BTCUSD", OrderFlowSymbols.forChart("XBTUSD"))
        assertEquals("ETHUSD", OrderFlowSymbols.forChart("ethusd.r"))
        assertEquals("SOLUSD", OrderFlowSymbols.forChart("SOLUSDm"))
        assertEquals("XRPUSD", OrderFlowSymbols.forChart("XRPUSD"))
        assertNull(OrderFlowSymbols.forChart("XAUUSD"))
        assertNull(OrderFlowSymbols.forChart("USDX"))
        assertNull(OrderFlowSymbols.forChart("LTCUSD"))
    }

    @Test
    fun eachCoinsSizesAreInItsOwnUnits() {
        val btc = OrderFlowPrefs.forCoin(CryptoCoin.BTC)
        assertEquals(OrderFlowPrefs(), btc) // Bitcoin's settings are as they were
        val eth = OrderFlowPrefs.forCoin(CryptoCoin.ETH)
        assertEquals(OrderFlowPrefs().largeLotCoins * 30, eth.largeLotCoins, 1e-9)
        assertEquals(listOf(0.5 * 45_000), OrderFlowPrefs.scaled(listOf(0.5), CryptoCoin.XRP))
        assertEquals(listOf(0.5), OrderFlowPrefs.scaled(listOf(0.5), null))
        assertEquals("SOL", CryptoCoin.bySym("SOLUSD")?.unit)
    }

    @Test
    fun sizesAndWords() {
        // one lot is lot / 10^qd coins: 0.0001 BTC
        assertEquals(0.0001, OrderFlowWords.coins(1, 10_000, 8), 1e-12)
        assertEquals(1.1169, OrderFlowWords.coins(11_169, 10_000, 8), 1e-12)
        assertEquals(20_000L, OrderFlowWords.lots(2.0, 10_000, 8))
        assertEquals(1L, OrderFlowWords.lots(0.0, 10_000, 8))
        assertEquals("▲ +1.25", OrderFlowWords.delta(1.25))
        assertEquals("▼ −0.40", OrderFlowWords.delta(-0.4))
        assertEquals("0", OrderFlowWords.delta(0.0))
        assertEquals(0, OrderFlowWords.priceDigits(100, 2))
        assertEquals(1, OrderFlowWords.priceDigits(10, 2))
        assertEquals(2, OrderFlowWords.priceDigits(1, 2))
        assertEquals("84,825", OrderFlowWords.price(8_482_500, 2, 0))
        assertEquals("● live", OrderFlowWords.venueState("live"))
        assertEquals("▲ paused, re-syncing", OrderFlowWords.venueState("stale"))
        // venues are numbered, never named
        val meta = OfMeta("BTCUSD", "Exchange data", 2, 8, 10_000, 1000, 60_000, listOf(OfVenue(0, "Exchange 1"), OfVenue(1, "SomeVendor")))
        assertEquals("Exchange 1", OrderFlowWords.venueLabel(meta, 0))
        assertEquals("Exchange 2", OrderFlowWords.venueLabel(meta, 1))
        assertEquals("Exchange 3", OrderFlowWords.venueLabel(null, 2))
    }

    @Test
    fun settingsKeepAtLeastOneExchange() {
        assertEquals(setOf(0, 1, 2), OrderFlowPrefs.decodeVenues(""))
        assertEquals(setOf(0, 2), OrderFlowPrefs.decodeVenues("2, 0, 7"))
        assertEquals("0,2", OrderFlowPrefs.encodeVenues(setOf(2, 0)))
        assertEquals(listOf(0, 1, 2), OrderFlowPrefs(venues = emptySet()).venueList())
    }
}
