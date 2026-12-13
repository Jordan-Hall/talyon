package com.golddesk.mobile.orderflow.sources

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.double
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class RithmicIntegrationTest {

    private fun loadConformanceFixture(): String {
        val f = listOf(
            File("fixtures/rithmic_conformance.json"),
            File("../fixtures/rithmic_conformance.json"),
            File("../../fixtures/rithmic_conformance.json"),
            File("../../../fixtures/rithmic_conformance.json"),
        ).firstOrNull { it.isFile }
            ?: error("Could not find fixtures/rithmic_conformance.json from ${File(".").absolutePath}")
        return f.readText()
    }

    @Test
    fun matchesSharedCrossClientConformanceFixtures() {
        val root = Json.parseToJsonElement(loadConformanceFixture()).jsonObject
        val cases = root["cases"]!!.jsonArray
        assertTrue(cases.isNotEmpty())

        for (caseEl in cases) {
            val c = caseEl.jsonObject
            val name = c["name"]!!.jsonPrimitive.content
            val decimals = c["decimals"]!!.jsonPrimitive.int
            val events = c["events"]!!.jsonArray
            val expected = c["expected"]!!.jsonArray
            assertEquals("event/expected count for $name", events.size, expected.size)

            val normalizer = RithmicNormalizer(priceDecimals = decimals)
            for (i in events.indices) {
                val ev = events[i].jsonObject
                val exp = expected[i].jsonObject
                val event = parseEvent(ev)
                val res = normalizer.process(event)

                assertEquals("$name[$i] resnapshot", exp["resnapshot"]!!.jsonPrimitive.content.toBoolean(), res.resnapshotRequired)
                val expRejected = exp["rejected"]?.let { if (it.toString() == "null") null else it.jsonPrimitive.content }
                assertEquals("$name[$i] rejected", expRejected, res.rejected)
                exp["unknown_aggressor"]?.let {
                    assertEquals("$name[$i] unknown_aggressor", it.jsonPrimitive.int, res.unknownAggressorTrades)
                }
                exp["corrections_or_cancels"]?.let {
                    assertEquals("$name[$i] corrections_or_cancels", it.jsonPrimitive.int, res.correctionsOrCancels)
                }

                val expMsgs = exp["messages"]!!.jsonArray
                assertEquals("$name[$i] message count", expMsgs.size, res.messages.size)
                for (j in expMsgs.indices) {
                    val em = expMsgs[j].jsonObject
                    val actual = res.messages[j]
                    when (val kind = em["type"]!!.jsonPrimitive.content) {
                        "snapshot" -> {
                            val snap = actual as GoldMsg.Snapshot
                            assertEquals(em["t"]!!.jsonPrimitive.long, snap.t)
                            assertEquals(parseGoldLevels(em["bids"]!!.jsonArray), snap.bids)
                            assertEquals(parseGoldLevels(em["asks"]!!.jsonArray), snap.asks)
                        }
                        "diff" -> {
                            val diff = actual as GoldMsg.Diff
                            assertEquals(em["t"]!!.jsonPrimitive.long, diff.t)
                            assertEquals(parseGoldLevels(em["bids"]!!.jsonArray), diff.bids)
                            assertEquals(parseGoldLevels(em["asks"]!!.jsonArray), diff.asks)
                        }
                        "trade" -> {
                            val tr = actual as GoldMsg.Trade
                            assertEquals(em["t"]!!.jsonPrimitive.long, tr.t)
                            assertEquals(em["vt"]!!.jsonPrimitive.long, tr.vt)
                            assertEquals(em["price"]!!.jsonPrimitive.long, tr.price)
                            assertEquals(em["qty"]!!.jsonPrimitive.long, tr.qty)
                            assertEquals(em["buy"]!!.jsonPrimitive.content.toBoolean(), tr.buy)
                        }
                        "quote" -> {
                            val q = actual as GoldMsg.Quote
                            assertEquals(em["t"]!!.jsonPrimitive.long, q.t)
                            assertEquals(em["bid"]!!.jsonPrimitive.double, q.bid, 1e-9)
                            assertEquals(em["ask"]!!.jsonPrimitive.double, q.ask, 1e-9)
                        }
                        "reset" -> {
                            val r = actual as GoldMsg.Reset
                            assertEquals(em["t"]!!.jsonPrimitive.long, r.t)
                        }
                        else -> error("unknown expected message type $kind")
                    }
                }
            }
        }
    }

    @Test
    fun futuresBasisKeepsFuturesAndCfdPricesSeparate() {
        val b = FuturesBasis.compute(futuresBid = 2662.0, futuresAsk = 2662.4, cfdBid = 2650.0, cfdAsk = 2650.4)
        assertNotNull(b)
        assertEquals(2662.2, b!!.futuresMid, 1e-9)
        assertEquals(2650.2, b.cfdMid, 1e-9)
        assertEquals(12.0, b.basis, 1e-9)
        assertNull(FuturesBasis.compute(2663.0, 2662.0, 2650.0, 2650.4))
    }

    @Test
    fun strategyFeedGuardFailsClosedWhenDisabledDisconnectedStaleOrMismatched() {
        val gc = GoldContract("GC", 2026, 12)
        val quote = GoldMsg.Quote(t = 10_000L, bid = 2650.0, ask = 2650.2)
        val enabled = ExternalFeedToggles(chartDataEnabled = true, strategySignalsEnabled = true)

        // Chart data on, strategy signals off -> blocked
        val off = StrategyFeedGuard.evaluate(
            toggles = ExternalFeedToggles(chartDataEnabled = true, strategySignalsEnabled = false),
            status = GoldStatus.Live("GCZ6"),
            hasLiveSnapshot = true,
            declaredSymbol = "XAUUSD",
            contract = gc,
            quote = quote,
            lastReceiveMs = 10_000L,
            nowMs = 11_000L,
        )
        assertTrue(off is StrategyFeedDecision.Block)

        // Live, fresh, matching symbol -> allowed
        val ok = StrategyFeedGuard.evaluate(
            toggles = enabled,
            status = GoldStatus.Live("GCZ6"),
            hasLiveSnapshot = true,
            declaredSymbol = "XAUUSD",
            contract = gc,
            quote = quote,
            lastReceiveMs = 10_000L,
            nowMs = 15_000L,
        )
        assertTrue(ok is StrategyFeedDecision.Allow)

        // Stale feed -> blocked
        val stale = StrategyFeedGuard.evaluate(
            toggles = enabled,
            status = GoldStatus.Live("GCZ6"),
            hasLiveSnapshot = true,
            declaredSymbol = "XAUUSD",
            contract = gc,
            quote = quote,
            lastReceiveMs = 10_000L,
            nowMs = 25_001L,
        )
        assertTrue(stale is StrategyFeedDecision.Block)

        // Missing snapshot -> blocked
        val noSnap = StrategyFeedGuard.evaluate(
            toggles = enabled,
            status = GoldStatus.Live("GCZ6"),
            hasLiveSnapshot = false,
            declaredSymbol = "XAUUSD",
            contract = gc,
            quote = quote,
            lastReceiveMs = 10_000L,
            nowMs = 11_000L,
        )
        assertTrue(noSnap is StrategyFeedDecision.Block)

        // Mismatched symbol -> blocked
        val wrongSym = StrategyFeedGuard.evaluate(
            toggles = enabled,
            status = GoldStatus.Live("GCZ6"),
            hasLiveSnapshot = true,
            declaredSymbol = "NAS100",
            contract = gc,
            quote = quote,
            lastReceiveMs = 10_000L,
            nowMs = 11_000L,
        )
        assertTrue(wrongSym is StrategyFeedDecision.Block)

        // Rithmic stays unavailable pending vendor approval and never leaks secrets in toString
        assertFalse(GoldProvider.RITHMIC.usable)
        val creds = GoldCredentials(GoldProvider.RITHMIC, mapOf("password" to "super-secret-value"))
        assertFalse(creds.toString().contains("super-secret-value"))
    }

    private fun parseEvent(ev: kotlinx.serialization.json.JsonObject): RithmicEvent {
        val seq = ev["seq"]!!.jsonPrimitive.long
        val recv = ev["recv_ms"]!!.jsonPrimitive.long
        val vt = ev["vt_ms"]!!.jsonPrimitive.long
        return when (val kind = ev["kind"]!!.jsonPrimitive.content) {
            "snapshot" -> RithmicEvent.Snapshot(seq, recv, vt, parseRawLevels(ev["bids"]!!.jsonArray), parseRawLevels(ev["asks"]!!.jsonArray))
            "diff" -> RithmicEvent.Diff(seq, recv, vt, parseRawLevels(ev["bids"]!!.jsonArray), parseRawLevels(ev["asks"]!!.jsonArray))
            "trade" -> RithmicEvent.Trade(
                seq, recv, vt,
                ev["price"]!!.jsonPrimitive.double,
                ev["qty"]!!.jsonPrimitive.long,
                when (ev["aggressor"]!!.jsonPrimitive.content) {
                    "buy" -> RithmicAggressor.BUY
                    "sell" -> RithmicAggressor.SELL
                    else -> RithmicAggressor.UNKNOWN
                },
            )
            "trade_correction" -> RithmicEvent.TradeCorrection(seq, recv, vt, ev["price"]!!.jsonPrimitive.double, ev["qty"]!!.jsonPrimitive.long)
            "trade_cancel" -> RithmicEvent.TradeCancel(seq, recv, vt, ev["price"]!!.jsonPrimitive.double, ev["qty"]!!.jsonPrimitive.long)
            "quote" -> RithmicEvent.Quote(seq, recv, vt, ev["bid"]!!.jsonPrimitive.double, ev["ask"]!!.jsonPrimitive.double)
            "reset" -> RithmicEvent.Reset(seq, recv, vt)
            else -> error("unknown fixture event kind $kind")
        }
    }

    private fun parseRawLevels(arr: kotlinx.serialization.json.JsonArray): List<RithmicLevel> =
        arr.map { pair ->
            val p = pair.jsonArray
            RithmicLevel(p[0].jsonPrimitive.double, p[1].jsonPrimitive.long)
        }

    private fun parseGoldLevels(arr: kotlinx.serialization.json.JsonArray): List<GoldLevel> =
        arr.map { pair ->
            val p = pair.jsonArray
            GoldLevel(p[0].jsonPrimitive.long, p[1].jsonPrimitive.long)
        }
}
