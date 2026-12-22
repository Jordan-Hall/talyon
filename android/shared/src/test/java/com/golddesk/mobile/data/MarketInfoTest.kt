package com.golddesk.mobile.data

import com.golddesk.mobile.hub.HubJson
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MarketInfoTest {
    private val apple = CompanyFacts(
        "AAPL", "Apple Inc.",
        last12 = CompanyPeriod("2026-09-26", 400e9, 100e9),
        years = listOf(CompanyPeriod("2025-09-27", 320e9, 80e9), CompanyPeriod("2026-09-26", 400e9, 100e9)),
        shares = 10e9,
    )

    @Test
    fun priceMeasuresComeFromTheReportsAndTheChartsPrice() {
        val v = CompanyValue(apple, 320.0)
        assertEquals(3.2e12, v.worth!!, 1.0)
        assertEquals(32.0, v.toProfit!!, 1e-9)
        assertEquals(8.0, v.toSales!!, 1e-9)
        assertEquals(0.25, v.margin!!, 1e-9)
        assertEquals(0.25, v.profitGrowth!!, 1e-9)
        // 32 to 16 at 25% a year: ln 2 / ln 1.25 = 3.1, so four years.
        assertTrue(v.reading().toString(), v.reading()[1].contains("about 4 years"))
        assertTrue(v.figures().any { it.name == "Price to profit (P/E)" && it.value == "32×" })
        assertTrue(CompanyValue(apple, 150.0).reading().single().contains("no higher than the long-run average"))
    }

    @Test
    fun aLossOrAMissingPriceNeverMakesUpANumber() {
        val loss = CompanyValue(apple.copy(last12 = CompanyPeriod("2026-09-26", 5e9, -1e9)), 10.0)
        assertNull(loss.toProfit)
        assertTrue(loss.reading().first().contains("losing money"))
        assertTrue(loss.figures().any { it.name == "Loss" && it.value == "$1bn" })
        val quiet = CompanyValue(apple, 0.0)
        assertNull(quiet.worth)
        assertTrue(quiet.reading().single().startsWith("Waiting for a price"))
        assertTrue(CompanyValue(apple.copy(shares = null), 10.0).reading().single().contains("share count"))
        // Two years apart is not a year's growth, nor is growth from a loss a percentage.
        assertNull(CompanyValue(apple.copy(years = listOf(CompanyPeriod("2024-09-27", 1.0, 1.0), CompanyPeriod("2026-09-26", 2.0, 2.0))), 1.0).salesGrowth)
        assertNull(CompanyValue(apple.copy(years = listOf(CompanyPeriod("2025-09-27", 1.0, -1.0), CompanyPeriod("2026-09-26", 2.0, 2.0))), 1.0).profitGrowth)
        assertTrue(CompanyValue(apple.copy(sharesChanged = true), 320.0).reading().last().contains("split"))
    }

    @Test
    fun moneyReadsPlainly() {
        assertEquals("$478.8bn", MarketInfoWords.money(478.834e9))
        assertEquals("$3.2tn", MarketInfoWords.money(3.2e12))
        assertEquals("$1tn", MarketInfoWords.money(999.9e9))
        assertEquals("$950m", MarketInfoWords.money(950e6))
        assertEquals("$12,000", MarketInfoWords.money(12_000.0))
        assertEquals("−4.5%", MarketInfoWords.signed(-0.045))
    }

    @Test
    fun readsTheHubsAnswerAndAlwaysOffersNews() {
        val i = HubJson.decodeFromString(MarketInfo.serializer(), """{"state":"ok","company":{"ticker":"ABC","name":"A&B Co","industry":"","last12":null,"years":[],"shares":null,"shares_changed":true,"cash":null,"debt":2.0,"announcements":[{"date":"2026-01-02","title":"Results announced","url":"https://www.sec.gov/x"}]}}""")
        assertTrue(i.company!!.sharesChanged)
        assertEquals("https://news.google.com/search?q=A%26B+Co+shares", MarketInfoWords.newsLinks(i.company, "x")[0].second)
        assertNull(HubJson.decodeFromString(MarketInfo.serializer(), """{"state":"not_a_company"}""").company)
        assertEquals(1, MarketInfoWords.newsLinks(null, "Gold").size)
    }
}
