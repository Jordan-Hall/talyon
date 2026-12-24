package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Protections
import com.golddesk.mobile.data.QuickTradeDefaults
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Each Settings row says its value now in one short line, in the same words as the React Native app. */
class SettingsWordsTest {
    @Test fun thePagesAreNamedInOrder() {
        assertEquals(
            listOf("Account settings", "Trading settings", "Chart defaults", "Order flow data", "Notifications", "Appearance", "Updates", "AI and voice", "Offline voice", "Widgets", "About"),
            SettingsPage.entries.drop(1).map { it.title },
        )
    }

    @Test fun widgets() {
        assertEquals("Trading from the chart widget off · near alerts off", SettingsWords.widgets(false, 0.01, false))
        assertEquals("Trading from the chart widget on, 0.02 lots · near alerts on", SettingsWords.widgets(true, 0.02, true))
    }

    @Test fun account() {
        assertEquals("Signed in as Jordan · 2 MT5 accounts", SettingsWords.account("Jordan", 2))
        assertEquals("Not signed in · No MT5 account", SettingsWords.account(null, 0))
        assertEquals("Not signed in · 1 MT5 account", SettingsWords.account(" ", 1))
    }

    @Test fun trading() {
        assertEquals("1-click on · 0.01 lots", SettingsWords.trading(true, QuickTradeDefaults(), null))
        assertEquals("1-click off · Risk 0.5% a trade · Risk cap 5%",
            SettingsWords.trading(false, QuickTradeDefaults(mode = "percent"), Protections(accountRiskCapPct = 5.0)))
        assertEquals("1-click on · Risk 5 a trade · No risk cap",
            SettingsWords.trading(true, QuickTradeDefaults(mode = "cash"), Protections(accountRiskCapPct = 0.0)))
    }

    @Test fun chart() {
        assertEquals("Trade bar on top", SettingsWords.chart(true, "top"))
        assertEquals("Sell and Buy on the chart", SettingsWords.chart(true, "chart"))
        assertEquals("Trade bar at the bottom", SettingsWords.chart(true, "bottom"))
        assertEquals("Sell and Buy hidden", SettingsWords.chart(false, "bottom"))
    }

    @Test fun notifications() {
        assertEquals("Fills and closes on · News: high impact", SettingsWords.notifications(true, true, "high"))
        assertEquals("Fills and closes off · News off", SettingsWords.notifications(false, false, "all"))
        assertEquals("Fills and closes on · News: medium & high", SettingsWords.notifications(true, true, "medium_high"))
    }

    @Test fun appearanceUpdatesAndAbout() {
        assertEquals("Follows the phone · Green and red", SettingsWords.appearance("system", false))
        assertEquals("Dark · Colour-blind palette", SettingsWords.appearance("dark", true))
        assertEquals("Home · Chart · Trades", SettingsWords.tabs(listOf("home", "chart", "trades")))
        assertEquals("Version 1.0.33", SettingsWords.updates("1.0.33", null))
        assertEquals("Update ready · 1.0.34", SettingsWords.updates("1.0.33", "1.0.34"))
        assertEquals("Talyon 1.0.33", SettingsWords.about("Talyon", "1.0.33"))
    }

    @Test fun pushesSayHowTheyStandInOneLine() {
        assertEquals("Sign in first", SettingsWords.pushes(false, "anything"))
        assertEquals("Not set up", SettingsWords.pushes(true, "Not set up. Signals still arrive while the app's service runs."))
    }

    @Test fun noSummaryNamesAnAddress() {
        val lines = listOf(
            SettingsWords.account("a@b.com", 1), SettingsWords.trading(true, QuickTradeDefaults(), Protections()),
            SettingsWords.chart(true, "top"), SettingsWords.notifications(true, true, "high"),
            SettingsWords.appearance("light", false), SettingsWords.updates("1", null),
        )
        for (line in lines) {
            assertFalse(line, Regex("https?://|address|server|host|port|token", RegexOption.IGNORE_CASE).containsMatchIn(line))
            assertTrue(line, line.length <= 60)
        }
    }
    @Test
    fun theAddToChartSearchMatchesEveryWordTyped() {
        assertEquals(true, ChartAddWords.matches("EMA 200", ""))
        assertEquals(true, ChartAddWords.matches("EMA 200", "ema 2"))
        assertEquals(true, ChartAddWords.matches("Previous week levels high low", "week high"))
        assertEquals(false, ChartAddWords.matches("VWAP day", "week"))
        assertEquals("On the chart now · 3", ChartAddWords.onNow(3))
        assertEquals("On the chart now", ChartAddWords.onNow(0))
    }
    @Test
    fun bulkClosesOfferOnlyRealGroupsWithTheirCounts() {
        fun p(sym: String, side: String, net: Double) = com.golddesk.mobile.data.CorePosition(symbol = sym, side = side, profit = net)
        val groups = PositionsWords.closeGroups(listOf(p("XAUUSD", "buy", 5.0), p("XAUUSD", "sell", -2.0), p("BTCUSD", "buy", 1.0)))
        assertEquals(listOf("Close all (3)…", "Close buys (2)…", "Close sells (1)…", "Close all in profit (2)…", "Close losers (1)…", "Close BTCUSD (1)…", "Close XAUUSD (2)…"), groups.map { it.first })
        assertEquals(listOf("Close all (1)…", "Close all in profit (1)…"), PositionsWords.closeGroups(listOf(p("XAUUSD", "buy", 1.0))).map { it.first })
        assertTrue(PositionsWords.closeGroups(emptyList()).isEmpty())
    }
    @Test
    fun aChannelSaysHowRoughTheRideWas() {
        val r = com.golddesk.mobile.hub.HubChannelRecord(channelId = 1, won = 2, lost = 3, maxDrawdownR = 3.0, worstLosingRun = 3)
        assertEquals("worst fall 3.0R · 3 losses in a row at worst", channelRiskLine(r))
        assertEquals(null, channelRiskLine(r.copy(won = 0, lost = 0)))
        assertEquals(null, channelRiskLine(r.copy(maxDrawdownR = 0.0, worstLosingRun = 0)))
    }
}
