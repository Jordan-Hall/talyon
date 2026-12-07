package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MarketCatalogTest {

    @Test
    fun classifiesSymbolsAcrossAssetClassesIncludingBrokerSuffixes() {
        assertEquals(MarketCategory.METALS, MarketCatalog.categoryOf("XAUUSD"))
        assertEquals(MarketCategory.METALS, MarketCatalog.categoryOf("XAUUSDm"))
        assertEquals(MarketCategory.METALS, MarketCatalog.categoryOf("XAGUSD.pro"))
        assertEquals(MarketCategory.FOREX, MarketCatalog.categoryOf("EURUSD"))
        assertEquals(MarketCategory.FOREX, MarketCatalog.categoryOf("GBPJPY.raw"))
        assertEquals(MarketCategory.FOREX, MarketCatalog.categoryOf("AUDNZDm"))
        assertEquals(MarketCategory.INDICES, MarketCatalog.categoryOf("NAS100.cash"))
        assertEquals(MarketCategory.INDICES, MarketCatalog.categoryOf("US30"))
        assertEquals(MarketCategory.INDICES, MarketCatalog.categoryOf("GER40"))
        assertEquals(MarketCategory.CRYPTO, MarketCatalog.categoryOf("BTCUSD"))
        assertEquals(MarketCategory.CRYPTO, MarketCatalog.categoryOf("ETHUSD.pro"))
        assertEquals(MarketCategory.ENERGY, MarketCatalog.categoryOf("USOIL"))
        assertEquals(MarketCategory.ENERGY, MarketCatalog.categoryOf("XTIUSD"))
    }

    @Test
    fun buildsFriendlyDescriptionsForAnyPair() {
        assertEquals("Gold vs US Dollar", MarketCatalog.descriptionOf("XAUUSD"))
        assertEquals("British Pound vs Japanese Yen", MarketCatalog.descriptionOf("GBPJPY.pro"))
        assertEquals("Australian Dollar vs New Zealand Dollar", MarketCatalog.descriptionOf("AUDNZDm"))
        assertEquals("Nasdaq 100 Index", MarketCatalog.descriptionOf("USTEC"))
        assertEquals("WTI Crude Oil", MarketCatalog.descriptionOf("USOIL"))
        assertEquals("Bitcoin vs US Dollar", MarketCatalog.descriptionOf("BTCUSD"))
    }

    @Test
    fun splitsPricesIntoMt5BigFigureAndPipDigits() {
        val gold = MarketCatalog.formatPriceParts(3640.29, 2)
        assertEquals("3640.", gold.prefix)
        assertEquals("29", gold.bigPips)
        assertEquals("", gold.pipette)

        val eurusd = MarketCatalog.formatPriceParts(1.08425, 5)
        assertEquals("1.08", eurusd.prefix)
        assertEquals("42", eurusd.bigPips)
        assertEquals("5", eurusd.pipette)

        val jpy = MarketCatalog.formatPriceParts(154.325, 3)
        assertEquals("154.", jpy.prefix)
        assertEquals("32", jpy.bigPips)
        assertEquals("5", jpy.pipette)
    }

    @Test
    fun calculatesSpreadInPipsCleanly() {
        val goldSpec = CoreSpec(symbol = "XAUUSD", digits = 2, point = 0.01)
        assertEquals("2.2p", MarketCatalog.formatSpread(3640.29, 3640.51, goldSpec))

        val fxSpec = CoreSpec(symbol = "EURUSD", digits = 5, point = 0.00001)
        assertEquals("0.8p", MarketCatalog.formatSpread(1.08420, 1.08428, fxSpec))
    }

    @Test
    fun autoAddTradedPromotesNewMt5PositionAndOrderPairsIntoWatchlist() {
        val defaults = listOf("XAUUSD", "BTCUSD")
        val initial = MyMarkets.Edits(removed = setOf("EURUSD"))
        val positions = listOf(CorePosition(ticket = 1L, symbol = "GBPJPY", side = "buy", volume = 0.1, priceOpen = 195.0, sl = 194.0, tp = 197.0, profit = 12.0))
        val orders = listOf(CoreOrder(ticket = 2L, symbol = "EURUSD", kind = "buy_limit", volume = 0.1, price = 1.08, sl = 1.075, tp = 1.09))

        val next = MarketCatalog.autoAddTraded(initial, defaults, positions, orders)
        assertNotNull(next)
        val merged = MyMarkets.list(defaults, next!!)
        assertTrue("GBPJPY" in merged)
        assertTrue("EURUSD" in merged)

        // Running again when already present returns null (no-op).
        assertNull(MarketCatalog.autoAddTraded(next, defaults, positions, orders))
    }

    @Test
    fun searchCatalogFiltersByCategoryAndFriendlyDescription() {
        val catalog = listOf("XAUUSD", "EURUSD", "GBPJPY", "NAS100", "BTCUSD", "USOIL")
        assertEquals(listOf("GBPJPY"), MarketCatalog.searchCatalog(catalog, "Japanese Yen"))
        assertEquals(listOf("EURUSD", "GBPJPY"), MarketCatalog.searchCatalog(catalog, "", MarketCategory.FOREX))
        assertEquals(listOf("NAS100"), MarketCatalog.searchCatalog(catalog, "nasdaq", MarketCategory.INDICES))
    }

    @Test
    fun starterPacksResolveForexAndIndicesAcrossBrokerAliasesAndSuffixes() {
        val broker = listOf("XAUUSD.pro", "EURUSDm", "GBPUSDm", "USDJPYm", "GBPJPYm", "USTEC.cash", "US500.cash", "DE40", "WS30", "FTSE100")
        assertEquals(listOf("EURUSDm", "GBPUSDm", "USDJPYm", "GBPJPYm"), MarketCatalog.starterPack(MarketCategory.FOREX, broker))
        assertEquals(listOf("USTEC.cash", "US500.cash", "DE40", "WS30"), MarketCatalog.starterPack(MarketCategory.INDICES, broker))
        assertEquals(listOf("XAUUSD.pro"), MarketCatalog.starterPack(MarketCategory.METALS, broker))
    }
}
