package com.golddesk.mobile.orderflow

import com.golddesk.mobile.hub.HubJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OrderFlowLinkTest {
    private val sent = mutableListOf<String>()
    private val socket: (String) -> Boolean = { sent += it; true }

    private fun subscribed(i: Int): Pair<String, List<Int>> {
        val o = HubJson.parseToJsonElement(sent[i]) as JsonObject
        assertEquals("orderflow_subscribe", (o["type"] as JsonPrimitive).content)
        return (o["sym"] as JsonPrimitive).content to (o["venues"] as JsonArray).map { (it as JsonPrimitive).content.toInt() }
    }

    @Test
    fun subscribesOnlyWithASocketAndAWish() {
        val link = OrderFlowLink()
        link.want(OrderFlowWant("BTCUSD", listOf(0, 1, 2)))
        assertTrue(sent.isEmpty())
        link.attach(socket)
        assertEquals(1, sent.size)
        assertEquals("BTCUSD" to listOf(0, 1, 2), subscribed(0))
        // the same wish again sends nothing
        link.want(OrderFlowWant("BTCUSD", listOf(0, 1, 2)))
        assertEquals(1, sent.size)
    }

    @Test
    fun aReconnectSubscribesAgain() {
        val link = OrderFlowLink()
        link.attach(socket)
        assertTrue(sent.isEmpty())
        link.want(OrderFlowWant("BTCUSD", listOf(0)))
        assertEquals(1, sent.size)
        link.detach()
        link.attach(socket)
        assertEquals(2, sent.size)
        assertEquals("BTCUSD" to listOf(0), subscribed(1))
    }

    @Test
    fun changingExchangesResubscribesAndLettingGoUnsubscribes() {
        val link = OrderFlowLink()
        link.attach(socket)
        link.want(OrderFlowWant("BTCUSD", listOf(0, 1, 2)))
        link.want(OrderFlowWant("BTCUSD", listOf(1)))
        assertEquals(OrderFlowMessages.UNSUBSCRIBE, sent[1])
        assertEquals("BTCUSD" to listOf(1), subscribed(2))
        link.want(null)
        assertEquals(OrderFlowMessages.UNSUBSCRIBE, sent[3])
        assertEquals(4, sent.size)
        // nothing more to let go of
        link.want(null)
        assertEquals(4, sent.size)
    }

    @Test
    fun framesForAnotherMarketOrNoWishAreDropped() {
        val link = OrderFlowLink()
        val meta = OfMeta("BTCUSD", "Exchange data", 2, 8, 10_000, 1000, 60_000, emptyList())
        link.onFrame("", meta)
        assertEquals(null, link.store.info.value.meta)
        link.want(OrderFlowWant("BTCUSD", listOf(0, 1, 2)))
        link.onFrame("", OfMeta("ETHUSD", "Exchange data", 2, 8, 10_000, 1000, 60_000, emptyList()))
        assertEquals(null, link.store.info.value.meta)
        link.onFrame("", meta)
        assertEquals("Exchange data", link.store.info.value.meta?.source)
        link.onFrame("", OfRefused("BTCUSD", "off"))
        assertEquals("off", link.store.info.value.refused)
    }

    @Test
    fun losingTheSocketSaysTheDataIsNotLive() {
        val link = OrderFlowLink()
        link.want(OrderFlowWant("BTCUSD", listOf(0)))
        link.attach(socket)
        link.onFrame("", OfMeta("BTCUSD", "Exchange data", 2, 8, 10_000, 1000, 60_000, emptyList()))
        link.onFrame("", OfBacklogEnd("BTCUSD"))
        assertTrue(link.store.info.value.live)
        link.detach()
        assertFalse(link.store.info.value.live)
        assertTrue(link.store.info.value.disconnected)
    }

    @Test
    fun theReactNativeAppsRequestIsSentAsItIsAndGetsEveryFrameAsText() {
        val link = OrderFlowLink()
        val texts = mutableListOf<String>()
        link.onRawFrame = { texts += it }
        val request = """{"type":"orderflow_subscribe","sym":"BTCUSD","venues":[0],"kinds":["heat","tape"],"back_s":600}"""
        link.want(OrderFlowWant.fromRequest(request))
        link.attach(socket)
        val o = HubJson.parseToJsonElement(sent.single()) as JsonObject
        assertEquals(HubJson.parseToJsonElement(request), o)
        // an unknown kind still reaches the app as text
        link.onFrame("""{"type":"orderflow","v":1,"sym":"BTCUSD","k":"later"}""", null)
        assertEquals(1, texts.size)
        link.want(null)
        link.onFrame("dropped", null)
        assertEquals(1, texts.size)
        assertEquals(OrderFlowMessages.UNSUBSCRIBE, sent.last())
    }

    @Test(expected = IllegalArgumentException::class)
    fun onlyASubscriptionCanBeSentForTheApp() {
        OrderFlowWant.fromRequest("""{"type":"signal","sym":"BTCUSD"}""")
    }

    @Test
    fun aSendThatFailsIsTriedAgainOnTheNextSocket() {
        val link = OrderFlowLink()
        link.want(OrderFlowWant("BTCUSD", listOf(0)))
        link.attach { false }
        link.detach()
        link.attach(socket)
        assertEquals(1, sent.size)
        assertEquals("BTCUSD" to listOf(0), subscribed(0))
    }
}
