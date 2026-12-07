package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MyMarketsTest {
    private val defaults = listOf("XAUUSD", "BTCUSD")
    private val broker = listOf("XAUUSD", "BTCUSD", "EURUSD", "GBPUSD", "USOUSD", "NAS100", "EURGBP")

    @Test fun withNoEditsTheListIsTodaysDefaults() {
        assertEquals(defaults, MyMarkets.list(defaults, MyMarkets.Edits()))
    }

    @Test fun anAddedMarketGoesAfterTheDefaultsOnce() {
        var e = MyMarkets.add(MyMarkets.Edits(), defaults, "EURUSD")
        e = MyMarkets.add(e, defaults, "EURUSD")
        e = MyMarkets.add(e, defaults, "NAS100")
        assertEquals(listOf("XAUUSD", "BTCUSD", "EURUSD", "NAS100"), MyMarkets.list(defaults, e))
        // Adding a default changes nothing.
        assertEquals(e, MyMarkets.add(e, defaults, "XAUUSD"))
    }

    @Test fun removingAndAddingBack() {
        var e = MyMarkets.add(MyMarkets.Edits(), defaults, "EURUSD")
        e = MyMarkets.remove(e, defaults, "BTCUSD")
        e = MyMarkets.remove(e, defaults, "EURUSD")
        assertEquals(listOf("XAUUSD"), MyMarkets.list(defaults, e))
        assertEquals(emptyList<String>(), e.added)
        e = MyMarkets.add(e, defaults, "BTCUSD")
        assertEquals("a default comes back in its place", defaults, MyMarkets.list(defaults, e))
        assertEquals(MyMarkets.Edits(), e)
    }

    @Test fun aDefaultTheAppAddsLaterStillShows() {
        val e = MyMarkets.remove(MyMarkets.add(MyMarkets.Edits(), defaults, "EURUSD"), defaults, "BTCUSD")
        assertEquals(listOf("XAUUSD", "DXY", "EURUSD"), MyMarkets.list(defaults + "DXY", e))
    }

    @Test fun theEditsSurviveARestart() {
        val e = MyMarkets.Edits(added = listOf("EURUSD", "NAS100"), removed = setOf("BTCUSD"))
        val back = MyMarkets.Edits.decode(e.encodeAdded(), e.encodeRemoved())
        assertEquals(e, back)
        assertEquals(MyMarkets.Edits(), MyMarkets.Edits.decode(null, null))
        assertEquals(MyMarkets.Edits(), MyMarkets.Edits.decode("", ""))
        assertEquals(MyMarkets.Edits(listOf("A", "B")), MyMarkets.Edits.decode(" A ,,B,A", null))
    }

    @Test fun eachAccountKeepsItsOwnList() {
        assertEquals("10000001@VantageInternational-Demo", MyMarkets.accountKey(10000001, "VantageInternational-Demo"))
        assertTrue(MyMarkets.accountKey(10000001, "A") != MyMarkets.accountKey(10000002, "A"))
        assertEquals("none", MyMarkets.accountKey(0, ""))
    }

    @Test fun searchFindsTheBrokersOtherMarketsByNameOrLabel() {
        val shown = listOf("XAUUSD", "BTCUSD")
        assertEquals(listOf("EURGBP", "EURUSD"), MyMarkets.search(broker, shown, "eur"))
        // Starting with it comes first.
        assertEquals(listOf("USOUSD", "EURUSD", "GBPUSD"), MyMarkets.search(broker, shown, "us").take(3))
        assertEquals(listOf("USOUSD"), MyMarkets.search(broker, shown, "oil", labelOf = { if (it == "USOUSD") "US Oil" else it }))
        assertTrue("never what is already shown", MyMarkets.search(broker, shown, "xau").isEmpty())
        assertEquals(broker.size - 2, MyMarkets.search(broker, shown, "").size)
        assertEquals(3, MyMarkets.search(broker, shown, "", limit = 3).size)
    }

    @Test fun aMarketInUseIsKeptWithAReason() {
        val list = listOf("XAUUSD", "BTCUSD", "EURUSD")
        val settings = CoreSettings(symbols = listOf("XAUUSD", "BTCUSD"), strategies = listOf(
            Strategy(id = "a", name = "Gold breakout", enabled = true, symbols = listOf("XAUUSD")),
            Strategy(id = "b", name = "Old idea", enabled = false, symbols = listOf("EURUSD")),
        ))
        assertNull(MyMarkets.whyKeep("EURUSD", list, emptyList(), emptyList(), settings))
        assertEquals("Your strategy Gold breakout is on for Gold. Turn it off first, then remove the market.",
            MyMarkets.whyKeep("XAUUSD", list, emptyList(), emptyList(), settings) { if (it == "XAUUSD") "Gold" else it })
        assertEquals("EURUSD has an open trade. Close it first, then remove the market.",
            MyMarkets.whyKeep("EURUSD", list, listOf(CorePosition(symbol = "EURUSD")), emptyList(), settings))
        assertEquals("EURUSD has a pending order. Cancel it first, then remove the market.",
            MyMarkets.whyKeep("EURUSD", list, emptyList(), listOf(CoreOrder(symbol = "EURUSD")), settings))
        assertEquals("Keep at least one market on your list.",
            MyMarkets.whyKeep("EURUSD", listOf("EURUSD"), emptyList(), emptyList(), null))
    }

    @Test fun aStrategyWithNoMarketsOfItsOwnKeepsEveryAccountMarket() {
        val settings = CoreSettings(symbols = listOf("XAUUSD", "BTCUSD"), strategies = listOf(Strategy(name = "All markets", enabled = true)))
        assertTrue(MyMarkets.whyKeep("BTCUSD", listOf("XAUUSD", "BTCUSD", "EURUSD"), emptyList(), emptyList(), settings)!!.contains("All markets"))
        assertNull(MyMarkets.whyKeep("EURUSD", listOf("XAUUSD", "BTCUSD", "EURUSD"), emptyList(), emptyList(), settings))
    }
}
