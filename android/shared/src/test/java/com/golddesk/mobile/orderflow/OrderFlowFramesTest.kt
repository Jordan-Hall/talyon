package com.golddesk.mobile.orderflow

import com.golddesk.mobile.hub.HubFrame
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Lines from crates/talyon-orderflow/fixtures/btc-frames.jsonl, as the hub sends them. */
fun orderFlowFixture(): List<String> =
    requireNotNull(OrderFlowFramesTest::class.java.getResource("/orderflow/btc-frames.jsonl")) { "missing order-flow fixture" }
        .readText().lines().filter { it.isNotBlank() }

class OrderFlowFramesTest {
    private val frames = orderFlowFixture().map { requireNotNull(OrderFlowFrames.parse(it)) { "did not parse: ${it.take(120)}" } }

    @Test
    fun everyRecordedFrameIsRead() {
        val kinds = frames.groupingBy { it::class.simpleName }.eachCount()
        assertEquals(1, kinds["OfMeta"])
        assertEquals(1, kinds["OfBacklogEnd"])
        assertEquals(17, kinds["OfDom"])
        assertEquals(5, kinds["OfStatus"])
        assertEquals(5, kinds["OfTape"])
        assertEquals(4, kinds["OfHeat"])
        assertEquals(4, kinds["OfTrades"])
        assertEquals(5, kinds["OfBar"])
        assertEquals(5, kinds["OfMark"])
        assertTrue(frames.all { it.sym == "BTCUSD" })
    }

    @Test
    fun metaSaysWhatTheDataIsWithoutNamingAnExchange() {
        val meta = frames.first() as OfMeta
        assertEquals("Exchange data", meta.source)
        assertEquals(2, meta.pd)
        assertEquals(8, meta.qd)
        assertEquals(10_000L, meta.lot)
        assertEquals(1_000L, meta.heatMs)
        assertEquals(60_000L, meta.barMs)
        assertEquals(listOf(OfVenue(0, "Exchange 1"), OfVenue(1, "Exchange 2"), OfVenue(2, "Exchange 3")), meta.venues)
    }

    @Test
    fun heatTradesBarDomMarkAndTapeCarryTheirFields() {
        val heat = frames.filterIsInstance<OfHeat>().first()
        assertEquals(1_791_045_558_000L, heat.t)
        assertEquals(1_000L, heat.d)
        assertEquals(100L, heat.tick)
        assertEquals(8_472_500L, heat.p0)
        assertEquals(199, heat.q.size)
        assertEquals(listOf(7117, 0, 20549), heat.q.take(3))
        assertEquals(8_482_499L, heat.bb)
        assertEquals(8_482_500L, heat.ba)
        assertEquals(142_204L, heat.bd)
        assertEquals(129_831L, heat.ad)
        assertEquals(0L, heat.lo)
        assertEquals(0L, heat.hi)

        val trades = frames.filterIsInstance<OfTrades>().first()
        assertEquals(2, trades.rows.size)
        assertEquals(8_482_400L, trades.rows.price[0]); assertEquals(0L, trades.rows.buy[0]); assertEquals(1L, trades.rows.sell[0])
        assertEquals(8_482_500L, trades.rows.price[1]); assertEquals(3L, trades.rows.buy[1]); assertEquals(0L, trades.rows.sell[1])

        val final = frames.filterIsInstance<OfBar>().single { it.final }
        assertEquals(1_791_045_540_000L, final.t)
        assertEquals(8_482_500L, final.o); assertEquals(8_484_401L, final.h)
        assertEquals(8_482_095L, final.l); assertEquals(8_483_195L, final.c)
        assertEquals(11_169L, final.buy); assertEquals(10_482L, final.sell)
        assertEquals(687L, final.delta); assertEquals(687L, final.cvd)
        assertEquals(398L, final.n)
        assertEquals(17, final.rows.size)
        assertEquals(8_482_000L, final.rows.price[0]); assertEquals(2_394L, final.rows.sell[0])
        // the rows go up in price
        assertTrue((1 until final.rows.size).all { final.rows.price[it] > final.rows.price[it - 1] })

        val dom = frames.filterIsInstance<OfDom>().first { it.size > 0 }
        assertEquals(1_791_045_558_250L, dom.t)
        assertEquals(80, dom.size)
        assertEquals(8_486_400L, dom.price[0]); assertEquals(10L, dom.ask[0])
        assertEquals(8_478_500L, dom.price[79]); assertEquals(1_271L, dom.bid[79])
        // and the ladder comes down
        assertTrue((1 until dom.size).all { dom.price[it] < dom.price[it - 1] })

        val marks = frames.filterIsInstance<OfMark>()
        assertEquals(listOf("pulled", "pulled", "stop_run", "pulled", "stop_run"), marks.map { it.what })
        val run = marks[2]
        assertEquals(0, run.venue); assertEquals(-1, run.aggressor); assertNull(run.resting)
        assertEquals(8_482_095L, run.lo); assertEquals(8_483_195L, run.hi); assertEquals(14L, run.n)
        assertEquals("ask", marks[0].resting)

        val prints = frames.filterIsInstance<OfTape>().flatMap { it.prints }
        assertEquals(10, prints.size)
        assertEquals(OfPrint(1_791_045_558_250, 0, 1, 8_482_500, 3, 1, 1, 8_482_500, 8_482_500), prints.first())

        val status = frames.filterIsInstance<OfStatus>().last()
        assertEquals(listOf("live", "live", "live"), status.venues.map { it.state })
        assertEquals(1_205L, status.venues[2].basis)
    }

    @Test
    fun aFieldOfTheWrongTypeDropsTheFrame() {
        val ok = """{"type":"orderflow","v":1,"sym":"BTCUSD","k":"gap","dropped":5}"""
        assertEquals(OfGap("BTCUSD", 5), OrderFlowFrames.parse(ok))
        // a number sent as a string
        assertNull(OrderFlowFrames.parse("""{"type":"orderflow","v":1,"sym":"BTCUSD","k":"gap","dropped":"5"}"""))
        // a fraction where a whole number belongs
        assertNull(OrderFlowFrames.parse("""{"type":"orderflow","v":1,"sym":"BTCUSD","k":"heat","t":1,"d":1000,"tick":100,"p0":1,"q":[1.5],"bb":0,"ba":0,"bd":0,"ad":0,"lo":0,"hi":0}"""))
        // an array where a number belongs
        assertNull(OrderFlowFrames.parse("""{"type":"orderflow","v":1,"sym":"BTCUSD","k":"gap","dropped":[5]}"""))
        // a missing field
        assertNull(OrderFlowFrames.parse("""{"type":"orderflow","v":1,"sym":"BTCUSD","k":"trades","t":1,"d":1000,"r":[]}"""))
        // a short row
        assertNull(OrderFlowFrames.parse("""{"type":"orderflow","v":1,"sym":"BTCUSD","k":"trades","t":1,"d":1000,"tick":100,"r":[[1,2]]}"""))
        // a zero tick would divide by zero later
        assertNull(OrderFlowFrames.parse("""{"type":"orderflow","v":1,"sym":"BTCUSD","k":"trades","t":1,"d":1000,"tick":0,"r":[]}"""))
        assertNull(OrderFlowFrames.parse("not json"))
    }

    @Test
    fun unknownKindsAndVersionsAreIgnored() {
        assertNull(OrderFlowFrames.parse("""{"type":"orderflow","v":1,"sym":"BTCUSD","k":"footprint_v9"}"""))
        assertNull(OrderFlowFrames.parse("""{"type":"orderflow","v":2,"sym":"BTCUSD","k":"gap","dropped":1}"""))
        // the stream still hands it on as text, for a client that knows it
        val later = """{"type":"orderflow","v":1,"sym":"BTCUSD","k":"footprint_v9"}"""
        assertEquals(HubFrame.OrderFlow(later, null), HubFrame.parse(later))
    }

    @Test
    fun aBarWithNoTradeHasNoPrices() {
        val bar = OrderFlowFrames.parse("""{"type":"orderflow","v":1,"sym":"BTCUSD","k":"bar","t":0,"d":60000,"tick":100,"o":null,"h":null,"l":null,"c":null,"b":0,"s":0,"cvd":-4,"n":0,"f":0,"r":[]}""") as OfBar
        assertNull(bar.o); assertNull(bar.c)
        assertEquals(-4L, bar.cvd)
        assertFalse(bar.final)
    }

    @Test
    fun theStreamHandsOrderFlowOnAndARefusalToo() {
        val line = orderFlowFixture().first { "\"k\":\"heat\"" in it }
        val frame = HubFrame.parse(line)
        assertTrue(frame is HubFrame.OrderFlow)
        assertTrue((frame as HubFrame.OrderFlow).frame is OfHeat)
        val refused = """{"type":"orderflow_refused","sym":"BTCUSD","reason":"off"}"""
        assertEquals(HubFrame.OrderFlow(refused, OfRefused("BTCUSD", "off")), HubFrame.parse(refused))
        assertNotNull(OrderFlowFrames.parse("""{"type":"orderflow","v":1,"sym":"BTCUSD","k":"backlog_end"}"""))
    }

    @Test
    fun subscribingAsksForTheChartsKindsAndHistory() {
        val text = OrderFlowMessages.subscribe("BTCUSD", listOf(2, 0, 1, 1), OrderFlowFrames.CHART_KINDS, 900)
        val o = com.golddesk.mobile.hub.HubJson.parseToJsonElement(text) as kotlinx.serialization.json.JsonObject
        fun str(k: String) = (o[k] as kotlinx.serialization.json.JsonPrimitive).content
        assertEquals("orderflow_subscribe", str("type"))
        assertEquals("BTCUSD", str("sym"))
        assertEquals("900", str("back_s"))
        assertEquals(listOf("0", "1", "2"), (o["venues"] as kotlinx.serialization.json.JsonArray).map { (it as kotlinx.serialization.json.JsonPrimitive).content })
        assertEquals(listOf("heat", "trades", "bar", "dom", "mark", "status"), (o["kinds"] as kotlinx.serialization.json.JsonArray).map { (it as kotlinx.serialization.json.JsonPrimitive).content })
        assertEquals(setOf("type", "sym", "venues", "kinds", "back_s"), o.keys)
        // the hub sends at most an hour
        val long = com.golddesk.mobile.hub.HubJson.parseToJsonElement(OrderFlowMessages.subscribe("BTCUSD", listOf(0), listOf("heat"), 99_999)) as kotlinx.serialization.json.JsonObject
        assertEquals("3600", (long["back_s"] as kotlinx.serialization.json.JsonPrimitive).content)
        assertEquals("""{"type":"orderflow_unsubscribe"}""", OrderFlowMessages.unsubscribe())
    }
}
