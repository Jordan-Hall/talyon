package com.golddesk.mobile.orderflow.sources

import com.golddesk.mobile.hub.HubJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * dxLink against a small synthetic fixture modelled on the message shapes in
 * dxFeed's published AsyncAPI document. No recorded or paid data is used.
 */
class DxLinkTest {
    private val sym = "/GCZ26:XCEC"

    private fun obj(s: String) = HubJson.parseToJsonElement(s).jsonObject

    @Test fun outgoingMessagesHaveTheDocumentedShapes() {
        val setup = obj(DxLink.setup())
        assertEquals("SETUP", setup["type"]!!.jsonPrimitive.content)
        assertEquals("0", setup["channel"]!!.jsonPrimitive.content)
        assertEquals("60", setup["keepaliveTimeout"]!!.jsonPrimitive.content)
        assertTrue(setup["version"]!!.jsonPrimitive.content.isNotBlank())

        assertEquals("""{"type":"AUTH","channel":0,"token":"t#1"}""", DxLink.auth("t#1"))
        assertEquals("""{"type":"KEEPALIVE","channel":0}""", DxLink.keepalive())

        val req = obj(DxLink.channelRequest())
        assertEquals("CHANNEL_REQUEST", req["type"]!!.jsonPrimitive.content)
        assertEquals("FEED", req["service"]!!.jsonPrimitive.content)
        assertEquals("AUTO", req["parameters"]!!.jsonObject["contract"]!!.jsonPrimitive.content)

        val fs = obj(DxLink.feedSetup())
        assertEquals("COMPACT", fs["acceptDataFormat"]!!.jsonPrimitive.content)
        val orderFields = fs["acceptEventFields"]!!.jsonObject["Order"]!!.jsonArray.map { it.jsonPrimitive.content }
        assertEquals(DxLink.ORDER_FIELDS, orderFields)
        assertTrue("aggressorSide" in fs["acceptEventFields"]!!.jsonObject["TimeAndSale"]!!.jsonArray.map { it.jsonPrimitive.content })

        val sub = obj(DxLink.subscribe(sym, "glbx"))
        assertEquals("FEED_SUBSCRIPTION", sub["type"]!!.jsonPrimitive.content)
        val add = sub["add"]!!.jsonArray.map { it.jsonObject }
        assertEquals(listOf("Quote", "TimeAndSale", "Order"), add.map { it["type"]!!.jsonPrimitive.content })
        assertTrue(add.all { it["symbol"]!!.jsonPrimitive.content == sym })
        assertEquals("glbx", add[2]["source"]!!.jsonPrimitive.content)
        assertNull(add[0]["source"])

        val again = DxLink.resubscribeOrders(sym, "GLBX").map(::obj)
        assertTrue(again[0].containsKey("remove"))
        assertTrue(again[1].containsKey("add"))
    }

    @Test fun readsTheHandshake() {
        val d = DxLinkDecoder()
        assertEquals(DxIn.Setup(60), d.decode("""{"type":"SETUP","channel":0,"keepaliveTimeout":60,"acceptKeepaliveTimeout":60,"version":"0.1-123-123"}"""))
        assertEquals(DxIn.AuthState(false), d.decode("""{"type":"AUTH_STATE","channel":0,"state":"UNAUTHORIZED"}"""))
        assertEquals(DxIn.AuthState(true), d.decode("""{"type":"AUTH_STATE","channel":0,"state":"AUTHORIZED"}"""))
        assertEquals(DxIn.ChannelOpened(1), d.decode("""{"type":"CHANNEL_OPENED","channel":1,"service":"FEED","parameters":{"contract":"AUTO"}}"""))
        assertEquals(DxIn.Error("TIMEOUT", "The timeout has been reached."), d.decode("""{"type":"ERROR","channel":0,"error":"TIMEOUT","message":"The timeout has been reached."}"""))
        assertEquals(DxIn.Keepalive, d.decode("""{"type":"KEEPALIVE","channel":0}"""))
        assertEquals(DxIn.Other("unreadable"), d.decode("not json"))
    }

    @Test fun compactDataFollowsTheServersFieldOrder() {
        val d = DxLinkDecoder()
        // The server announces its own order; COMPACT values follow it, not ours.
        d.decode(
            """{"type":"FEED_CONFIG","channel":1,"aggregationPeriod":0,"dataFormat":"COMPACT","eventFields":{
               "Order":["eventType","eventSymbol","index","eventFlags","orderSide","price","size","source","time"],
               "Quote":["eventType","eventSymbol","bidPrice","askPrice","bidSize","askSize"]}}""",
        )
        val m = d.decode(
            """{"type":"FEED_DATA","channel":1,"data":[
               "Quote",["Quote","$sym",2650.3,2650.4,12,9],
               "Order",["Order","$sym",11,4,"BUY",2650.3,12,"glbx",1790000000000,
                        "Order","$sym",12,8,"SELL",2650.4,"NaN","glbx",1790000000001]]}""",
        ) as DxIn.FeedData
        assertEquals(3, m.events.size)
        assertEquals(DxEvent.Quote(sym, 2650.3, 2650.4), m.events[0])
        val o1 = m.events[1] as DxEvent.Order
        assertEquals(11L, o1.index); assertEquals(4, o1.flags); assertEquals("BUY", o1.side)
        assertEquals(2650.3, o1.price, 0.0); assertEquals(12.0, o1.size, 0.0); assertEquals("glbx", o1.source)
        val o2 = m.events[2] as DxEvent.Order
        assertTrue(o2.size.isNaN())
        assertEquals(DxLink.SNAPSHOT_END, o2.flags)
    }

    @Test fun fullDataAndTheEventsSpelling() {
        val d = DxLinkDecoder()
        val m = d.decode(
            """{"type":"FEED_DATA","channel":1,"events":[
               {"eventType":"TimeAndSale","eventSymbol":"$sym","eventFlags":0,"time":1790000000123,"price":2650.4,"size":3,
                "bidPrice":2650.3,"askPrice":2650.4,"aggressorSide":"BUY","validTick":true,"spreadLeg":false,"type":"NEW"},
               {"eventType":"Candle","eventSymbol":"$sym"}]}""",
        ) as DxIn.FeedData
        assertEquals(1, m.events.size)
        val ts = m.events[0] as DxEvent.TimeAndSale
        assertEquals("BUY", ts.aggressor); assertEquals(true, ts.validTick); assertEquals(1790000000123L, ts.time)
        assertEquals(GoldMsg.Trade(5, 26504, 3, true, 1790000000123L), DxConvert.trade(ts, 5))
    }

    @Test fun aggressorMapping() {
        assertEquals(true, DxConvert.aggressor("BUY", 1.0, Double.NaN, Double.NaN))
        assertEquals(false, DxConvert.aggressor("SELL", 1.0, Double.NaN, Double.NaN))
        assertEquals(true, DxConvert.aggressor("1", 1.0, Double.NaN, Double.NaN))
        assertEquals(false, DxConvert.aggressor("2", 1.0, Double.NaN, Double.NaN))
        // Undefined: decided by where it printed against the quote.
        assertEquals(true, DxConvert.aggressor("UNDEFINED", 2650.4, 2650.3, 2650.4))
        assertEquals(false, DxConvert.aggressor("UNDEFINED", 2650.3, 2650.3, 2650.4))
        assertNull(DxConvert.aggressor("UNDEFINED", 2650.35, 2650.3, 2650.4))
        assertNull(DxConvert.aggressor(null, 2650.4, Double.NaN, Double.NaN))
    }

    @Test fun tradesThatAreNotPlainTradesAreSkipped() {
        fun ts(type: String? = "NEW", valid: Boolean? = true, leg: Boolean? = false, flags: Int = 0, side: String = "SELL") =
            DxEvent.TimeAndSale(sym, flags, 1L, 2650.1, 2.0, 2650.1, 2650.2, side, valid, leg, type)
        assertEquals(GoldMsg.Trade(9, 26501, 2, false, 1), DxConvert.trade(ts(), 9))
        assertNull(DxConvert.trade(ts(type = "CORRECTION"), 9))
        assertNull(DxConvert.trade(ts(type = "CANCEL"), 9))
        assertNull(DxConvert.trade(ts(valid = false), 9))
        assertNull(DxConvert.trade(ts(leg = true), 9))
        assertNull(DxConvert.trade(ts(flags = DxLink.REMOVE_EVENT), 9))
    }

    @Test fun pricesRoundToTenthsNeverTruncate() {
        assertEquals(26501L, DxConvert.tenths(2650.1))
        assertEquals(26500L, DxConvert.tenths(2649.99999))
        assertNull(DxConvert.tenths(Double.NaN))
        assertNull(DxConvert.tenths(0.0))
        assertNull(DxConvert.contracts(Double.NaN))
        assertEquals(3L, DxConvert.contracts(3.0))
    }

    private fun order(index: Long, side: String?, price: Double, size: Double, flags: Int = 0) =
        DxEvent.Order(sym, flags, index, 0L, "glbx", side, price, size)

    @Test fun ordersSumIntoASnapshotThenDiffs() {
        val b = DxOrderBook()
        assertNull(b.apply(order(1, "BUY", 2650.0, 3.0, DxLink.SNAPSHOT_BEGIN), 1))
        assertNull(b.apply(order(2, "BUY", 2650.0, 2.0), 1))
        assertNull(b.apply(order(3, "BUY", 2649.9, 1.0), 1))
        val snap = b.apply(order(4, "SELL", 2650.1, 4.0, DxLink.SNAPSHOT_END), 1)
        assertEquals(
            GoldMsg.Snapshot(1, listOf(GoldLevel(26500, 5), GoldLevel(26499, 1)), listOf(GoldLevel(26501, 4))),
            snap,
        )
        // Order 1 moves down a tick: off 2650.0, onto 2649.9.
        assertEquals(
            GoldMsg.Diff(2, listOf(GoldLevel(26499, 4), GoldLevel(26500, 2)), emptyList()),
            b.apply(order(1, "BUY", 2649.9, 3.0), 2),
        )
        // Removed by flag: the level empties.
        assertEquals(
            GoldMsg.Diff(3, listOf(GoldLevel(26500, 0)), emptyList()),
            b.apply(order(2, null, Double.NaN, Double.NaN, DxLink.REMOVE_EVENT), 3),
        )
        // Removed by a size of zero.
        assertEquals(
            GoldMsg.Diff(4, emptyList(), listOf(GoldLevel(26501, 0))),
            b.apply(order(4, "SELL", 2650.1, 0.0), 4),
        )
    }

    @Test fun aTransactionIsOneDiff() {
        val b = DxOrderBook()
        b.apply(order(1, "BUY", 2650.0, 3.0, DxLink.SNAPSHOT_BEGIN or DxLink.SNAPSHOT_END), 1)
        assertNull(b.apply(order(5, "BUY", 2649.8, 1.0, DxLink.TX_PENDING), 2))
        assertNull(b.apply(order(1, "BUY", 2650.0, 2.0, DxLink.TX_PENDING), 2))
        assertEquals(
            GoldMsg.Diff(2, listOf(GoldLevel(26498, 1), GoldLevel(26500, 2)), listOf(GoldLevel(26502, 6))),
            b.apply(order(6, "SELL", 2650.2, 6.0), 2),
        )
    }

    @Test fun anEmptySnapshotAndNoSnapshotAtAll() {
        val empty = DxOrderBook()
        assertEquals(
            GoldMsg.Snapshot(1, emptyList(), emptyList()),
            empty.apply(order(0, null, Double.NaN, Double.NaN, DxLink.SNAPSHOT_BEGIN or DxLink.SNAPSHOT_END or DxLink.REMOVE_EVENT), 1),
        )
        // A server that never marks a snapshot: the first change sends the book whole.
        val none = DxOrderBook()
        assertEquals(GoldMsg.Snapshot(1, listOf(GoldLevel(26500, 3)), emptyList()), none.apply(order(1, "BUY", 2650.0, 3.0), 1))
        assertEquals(GoldMsg.Diff(2, listOf(GoldLevel(26500, 4)), emptyList()), none.apply(order(2, "BUY", 2650.0, 1.0), 2))
        // After a reset the next change is a snapshot again.
        none.reset()
        assertTrue(none.apply(order(3, "SELL", 2650.1, 1.0), 3) is GoldMsg.Snapshot)
    }

    @Test fun engineMessagesHaveTheEnginesShape() {
        val s = obj(GoldMsg.engineJson(GoldMsg.Snapshot(7, listOf(GoldLevel(26500, 5)), listOf(GoldLevel(26501, 4))))!!)
        assertEquals("0", s["venue"]!!.jsonPrimitive.content)
        assertEquals("7", s["t"]!!.jsonPrimitive.content)
        assertEquals(JsonArray(listOf(JsonArray(listOf(JsonPrimitive(26500), JsonPrimitive(5))))), s["snapshot"]!!.jsonObject["bids"])
        val d = obj(GoldMsg.engineJson(GoldMsg.Diff(8, emptyList(), listOf(GoldLevel(26501, 0))))!!)
        assertEquals("0", (d["diff"] as JsonObject)["asks"]!!.jsonArray[0].jsonArray[1].jsonPrimitive.content)
        val t = obj(GoldMsg.engineJson(GoldMsg.Trade(9, 26501, 2, false, 3))!!)["trade"]!!.jsonObject
        assertEquals("sell", t["side"]!!.jsonPrimitive.content)
        assertEquals("3", t["vt"]!!.jsonPrimitive.content)
        assertEquals("""{"venue":0,"t":10,"reset":true}""", GoldMsg.engineJson(GoldMsg.Reset(10)))
        assertNull(GoldMsg.engineJson(GoldMsg.Quote(1, 1.0, 2.0)))
    }

    @Test fun credentialsNeverPrintTheirValues() {
        val c = GoldCredentials(GoldProvider.DXFEED, mapOf("endpoint" to "wss://x", "token" to "very-secret"))
        assertFalse(c.toString().contains("very-secret"))
        assertEquals("glbx", c["order_source"]) // the default
        assertNull(c.missing())
        assertEquals("token", GoldCredentials(GoldProvider.DXFEED, mapOf("endpoint" to "wss://x")).missing()?.key)
    }
}
