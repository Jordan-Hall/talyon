package com.golddesk.mobile.orderflow.sources

import com.golddesk.mobile.orderflow.OfMeta
import com.golddesk.mobile.orderflow.OfVenue
import com.golddesk.mobile.orderflow.OrderFlowAlign
import com.golddesk.mobile.orderflow.OrderFlowWords
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDate

/** The same hand-worked dates as gd-orderflow's markets.rs. */
class CmeMarketTest {
    private fun d(s: String) = LocalDate.parse(s)
    private fun check(root: String, now: String, want: String, roll: String) {
        val m = CmeMarket.byRoot(root)!!
        val c = m.active(if (m.micro == root) GoldRoot.MGC else GoldRoot.GC, d(now))
        assertEquals("$root from $now", want to d(roll), c.engineSymbol to m.rollDate(c))
    }

    @Test fun frontsOn30November2026() {
        for (r in listOf("ES", "NQ", "YM", "MES")) check(r, "2026-11-30", "${r}Z6", "2026-12-14")
        for (r in listOf("6E", "6B", "6A")) check(r, "2026-11-30", "${r}Z6", "2026-12-07")
        check("CL", "2026-11-30", "CLF7", "2026-12-14")
        check("SI", "2026-11-30", "SIH7", "2027-02-19")
        assertEquals("GCG7", CmeMarket.GOLD.active(GoldRoot.GC, d("2026-11-30")).engineSymbol)
    }

    @Test fun rollsThrough2027CountExchangeHolidays() {
        check("ES", "2026-12-14", "ESH7", "2027-03-15"); check("ES", "2027-03-15", "ESM7", "2027-06-14"); check("ES", "2027-06-14", "ESU7", "2027-09-13")
        check("6E", "2026-12-07", "6EH7", "2027-03-08"); check("6E", "2027-03-08", "6EM7", "2027-06-07"); check("6E", "2027-06-07", "6EU7", "2027-09-03")
        check("CL", "2026-12-14", "CLG7", "2027-01-12"); check("CL", "2027-01-12", "CLH7", "2027-02-12")
        check("CL", "2027-02-12", "CLJ7", "2027-03-15"); check("CL", "2027-03-15", "CLK7", "2027-04-13")
    }

    @Test fun everyDayHasALiveContract() {
        for (m in CmeMarket.ALL) for (i in 0L until 2_000L) {
            val now = d("2026-01-01").plusDays(i)
            val c = m.active(GoldRoot.GC, now)
            assertTrue("$m $now", m.rollDate(c).isAfter(now) && m.next(c) != c)
        }
    }

    @Test fun dxFeedSymbolsNameTheExchange() {
        for ((m, want) in listOf(CmeMarket.US500 to "/ESZ26:XCME", CmeMarket.US30 to "/YMZ26:XCBT", CmeMarket.USOIL to "/CLF27:XNYM", CmeMarket.SILVER to "/SIH27:XCEC", CmeMarket.EURUSD to "/6EZ26:XCME")) {
            assertEquals(want, m.active(GoldRoot.GC, d("2026-11-30")).dxFeedSymbol)
        }
        assertEquals("/MYMZ26:XCBT", CmeMarket.US30.active(GoldRoot.MGC, d("2026-11-30")).dxFeedSymbol)
    }

    @Test fun brokerNamesReachTheRightMarketAndOnlyThat() {
        for ((s, want) in listOf("XAUUSD.r" to "GC", "XAUUSDm" to "GC", "gold.i" to "GC", "XAUUSDpro" to "GC", "NAS100.r" to "NQ", "US500.cash" to "ES", "SP500.r" to "ES",
            "DJ30" to "YM", "XTIUSD" to "CL", "CL-OIL" to "CL", "USOUSD" to "CL", "EURUSD+" to "6E", "GBPUSDc" to "6B", "XAGUSD" to "SI")) {
            assertEquals(s, want, CmeMarket.forChart(s)?.root)
        }
        for (s in listOf("", "UKOIL", "XBRUSD", "GER40", "USDJPY", "USDCAD", "US300", "GOLDMAN", "XAUEUR", "EURUSDT", "BTCUSD")) assertNull(s, CmeMarket.forChart(s))
    }

    @Test fun pricesKeepTheMarketsDecimals() {
        assertEquals(108_765L, DatabentoProtocol.units(1_087_650_000L, 5))
        assertEquals(44_123L, DatabentoProtocol.units(44_123_000_000_000L, 0))
        assertEquals(602_525L, DxConvert.units(6025.25, 2))
        assertEquals(31_415L, DxConvert.units(31.415, 3))
    }

    @Test fun wordsNameTheMarket() {
        assertEquals("CME euro futures order flow, aligned to your chart by −0.00215", OrderFlowAlign.marketLabel(CmeMarket.EURUSD, -0.00215))
        assertEquals("CBOT Dow Jones futures order flow, aligned to your chart by +41.0", OrderFlowAlign.marketLabel(CmeMarket.US30, 41.0))
        assertEquals("COMEX gold futures order flow, aligned to spot by −\$3.00", OrderFlowAlign.marketLabel(CmeMarket.GOLD, -3.0))
        val meta = OfMeta("ESZ6", "CME S&P 500 futures order flow", 2, 0, 1, 1000, 60_000, listOf(OfVenue(0, "CME")))
        assertEquals("contracts", OrderFlowWords.unit(meta))
        assertEquals("CME", OrderFlowWords.venueLabel(meta, 0))
        assertEquals(GoldRoute.OWN.words, CmeMarket.GOLD.ownWords)
    }

    private class Quiet(private vararg val msgs: GoldMsg) : GoldSource {
        override val provider = GoldProvider.DXFEED
        override val status = MutableStateFlow<GoldStatus>(GoldStatus.Idle)
        override fun connect(credentials: GoldCredentials, contract: GoldContract): Flow<GoldMsg> = flow { for (m in msgs) emit(m); kotlinx.coroutines.awaitCancellation() }
        override fun resnapshot() {}
        override fun disconnect() {}
    }

    @Test fun theConnectionTestNamesTheExchange() = runBlocking<Unit> {
        val creds = GoldCredentials(GoldProvider.DXFEED, mapOf("endpoint" to "wss://x", "token" to "t"))
        val c = CmeMarket.EURUSD.active(GoldRoot.GC, d("2026-11-30"))
        val none = GoldConnectionTest.run(Quiet(), creds, c, timeoutMs = 100).words
        assertTrue(none, none.contains("no euro prices") && none.contains("may not include CME (providers may bill each exchange separately)"))
        val noDepth = GoldConnectionTest.run(Quiet(GoldMsg.Quote(1, 1.08765, 1.0877)), creds, c, timeoutMs = 100).words
        assertTrue(noDepth, noDepth.contains("1.08765") && noDepth.contains("CME depth"))
    }

    @Test fun onlyGoldUsesTheGoldPreset() {
        val creds = GoldCredentials(GoldProvider.DXFEED, emptyMap())
        fun config(m: CmeMarket) = GoldOrderFlowRunner(Quiet(), creds, m.active(GoldRoot.GC, d("2026-11-30")), CoroutineScope(Dispatchers.Unconfined)).configJson
        assertEquals("""{"preset":"cme","symbol":"ESZ6"}""", config(CmeMarket.US500))
        assertEquals("""{"preset":"comex_gold","symbol":"GCG7"}""", config(CmeMarket.GOLD))
    }

    @Test fun quietAndBusyTuneTheEngineDetectorsAndNormalLeavesThem() {
        val creds = GoldCredentials(GoldProvider.DXFEED, emptyMap())
        fun config(level: com.golddesk.mobile.orderflow.MarkLevel) = GoldOrderFlowRunner(Quiet(), creds, CmeMarket.US500.active(GoldRoot.GC, d("2026-11-30")), CoroutineScope(Dispatchers.Unconfined), sensitivityPct = level.sensitivityPct).configJson
        assertEquals("""{"preset":"cme","symbol":"ESZ6","sensitivity_pct":150}""", config(com.golddesk.mobile.orderflow.MarkLevel.QUIET))
        assertEquals("""{"preset":"cme","symbol":"ESZ6"}""", config(com.golddesk.mobile.orderflow.MarkLevel.NORMAL))
        assertEquals("""{"preset":"cme","symbol":"ESZ6","sensitivity_pct":70}""", config(com.golddesk.mobile.orderflow.MarkLevel.BUSY))
    }
}
