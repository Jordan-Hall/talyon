package com.golddesk.mobile.data

import org.junit.Assert.*
import org.junit.Test

class BrandSymbolsTest {
    private val tmt = listOf("XAUUSD", "BTCUSD", "DXY")
    // A slice of Vantage's list: the index is USDX, beside equities that share its letters.
    private val vantage = listOf("AUDUSD", "BTCUSD", "DXCM", "EURUSD", "USDX", "XAUUSD", "XAUUSD.r", "DX.test")

    @Test fun vantageDollarIndexIsUsdx() {
        assertEquals("USDX", BrandSymbols.resolve("DXY", vantage))
        assertEquals("XAUUSD", BrandSymbols.resolve("XAUUSD", vantage))
    }

    @Test fun exactNamesBeatSuffixedOnes() {
        assertEquals("DXY", BrandSymbols.resolve("DXY", listOf("DXY.cash", "DXY")))
        assertEquals("USDX", BrandSymbols.resolve("DXY", listOf("DXY.cash", "USDX")))
        assertEquals("DXY.cash", BrandSymbols.resolve("DXY", listOf("EURUSD", "DXY.cash")))
    }

    @Test fun eachAliasIsTried() {
        for (name in listOf("DX", "USDIDX", "usdindex", "DXY_m", "USDX+", "DXYm")) {
            assertEquals(name, BrandSymbols.resolve("DXY", listOf("EURUSD", name)))
        }
        assertEquals("XAUUSDm", BrandSymbols.resolve("XAUUSD", listOf("XAUUSDm", "EURUSDm")))
        assertEquals("GOLD", BrandSymbols.resolve("XAUUSD", listOf("GOLD", "SILVER")))
    }

    @Test fun aBarePrefixIsNotAMatch() {
        assertNull(BrandSymbols.resolve("DXY", listOf("DXCM", "DXYZ", "USDXX", "DXM")))
        assertNull(BrandSymbols.resolve("DXY", emptyList()))
    }

    @Test fun restrictedMarketsOfferOnlyTheBrandsThreeUnderTheirOwnNames() {
        val m = BrandSymbols.markets(vantage, tmt)
        assertTrue(m.restricted)
        assertEquals(listOf("XAUUSD", "BTCUSD", "USDX"), m.symbols)
        assertEquals("DXY", m.label("USDX"))
        assertEquals("XAUUSD", m.label("XAUUSD"))
        assertEquals("USDX", m.broker("DXY"))
        assertFalse(m.allows("EURUSD"))
        assertFalse(m.allows("DXCM"))
        assertEquals(listOf("XAUUSD", "BTCUSD", "USDX"), m.offer(listOf("USDX", "EURUSD", "BTCUSD", "XAUUSD", "XAUUSD.r")))
    }

    @Test fun aMarketTheBrokerDoesNotListIsNotOffered() {
        val m = BrandSymbols.markets(listOf("XAUUSD", "EURUSD"), tmt)
        assertEquals(listOf("XAUUSD"), m.symbols)
        assertNull(m.broker("DXY"))
    }

    @Test fun anEmptyAllowListChangesNothing() {
        val m = BrandSymbols.markets(vantage, emptyList())
        assertFalse(m.restricted)
        assertEquals(vantage, m.offer(vantage))
        assertEquals("USDX", m.label("USDX"))
        assertTrue(m.allows("EURUSD"))
        assertEquals(emptyList<String>(), m.symbols)
        assertEquals(vantage, Markets.ALL.offer(vantage))
    }

    @Test fun parseReadsTheFlavourField() {
        assertEquals(tmt, BrandSymbols.parse(" XAUUSD, BTCUSD ,DXY,,DXY"))
        assertEquals(emptyList<String>(), BrandSymbols.parse(""))
    }

    @Test fun watchingAChartMarketNeverAddsAMarketToTrade() {
        val everywhere = Strategy(id = "a", enabled = true)
        val goldOnly = Strategy(id = "b", enabled = true, symbols = listOf("XAUUSD"))
        val s = CoreSettings(symbols = listOf("XAUUSD", "BTCUSD"), strategies = listOf(everywhere, goldOnly))
        val next = BrandSymbols.watched(s, BrandSymbols.markets(vantage, tmt))!!
        assertEquals(listOf("XAUUSD", "BTCUSD", "USDX"), next.symbols)
        assertEquals(listOf("XAUUSD", "BTCUSD"), next.strategies[0].symbols)
        assertEquals(listOf("XAUUSD"), next.strategies[1].symbols)
        assertNull(BrandSymbols.watched(next, BrandSymbols.markets(vantage, tmt)))
    }

    @Test fun anUnrestrictedBuildLeavesTheWatchlistAlone() {
        assertNull(BrandSymbols.watched(CoreSettings(), BrandSymbols.markets(vantage, emptyList())))
    }

    @Test fun indexCfdsMayBeChosenButAreNeverWatchedByDefault() {
        val broker = vantage + listOf("US500", "NAS100.r", "GER40")
        val m = BrandSymbols.markets(broker, tmt)
        assertEquals(listOf("XAUUSD", "BTCUSD", "USDX"), m.symbols)
        assertEquals(listOf("US500", "NAS100.r", "GER40"), m.optional)
        assertEquals(listOf("XAUUSD", "BTCUSD", "USDX", "US500", "NAS100.r", "GER40"), m.choosable)
        assertTrue(m.allows("US500"))
        assertEquals("SP500", m.label("US500"))
        assertEquals("NAS100.r", m.broker("NAS100"))
        // choosing one never adds it to the watched markets
        val watched = BrandSymbols.watched(CoreSettings(symbols = listOf("XAUUSD")), m)!!
        assertEquals(listOf("XAUUSD", "BTCUSD", "USDX"), watched.symbols)
        // a broker without indices offers none
        assertTrue(BrandSymbols.markets(vantage, tmt).optional.isEmpty())
        assertEquals(mapOf("GER40" to "GER30"), BrandSymbols.indices(listOf("GER30"), emptyList()))
    }
}
