package com.golddesk.mobile.hub

import com.golddesk.mobile.engine.EngineService
import com.golddesk.mobile.engine.PhoneEngine
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HubToEngineTest {
    private val server = MockWebServer()
    private val now = 1_790_000_000_000L
    private fun signal(atMs: Long) = HubSignal(id = 1, kind = "call", channelId = -1001, channel = "Pro Signals", messageId = 42, atMs = atMs, text = "XAUUSD BUY 4390")

    @After fun done() { EngineService.state.value = PhoneEngine(false, 0, ""); server.shutdown() }

    @Test fun withoutAnEngineTheHubAlertStays() = runBlocking {
        EngineService.state.value = PhoneEngine(false, 0, "")
        assertFalse(HubToEngine.deliver(signal(now), now))
    }

    @Test fun anOldMessageIsShownNeverActedOn() = runBlocking {
        server.start()
        EngineService.state.value = PhoneEngine(true, server.port, "t")
        assertFalse(HubToEngine.deliver(signal(now - 11 * 60_000), now))
        assertEquals(0, server.requestCount)
    }

    @Test fun aLateCloseStillReachesTheEngineMarkedLate() = runBlocking {
        server.start()
        EngineService.state.value = PhoneEngine(true, server.port, "t")
        HubToEngine.resetCache()
        val json = "application/json"
        server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"signal_channels":[{"id":-1001,"name":"Pro Signals","mode":"auto"}]}"""))
        repeat(2) { server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"outcome":"managed"}""")) }
        val close = signal(now - 17 * 60_000).copy(kind = "management", text = "Close trade")
        assertTrue(HubToEngine.deliver(close, now))
        server.takeRequest()
        assertTrue(server.takeRequest().body.readUtf8().contains("\"late\":true"))
        // On time: not marked.
        assertTrue(HubToEngine.deliver(close.copy(messageId = 43, atMs = now), now))
        assertFalse(server.takeRequest().body.readUtf8().contains("late"))
        // A day old, or an edit: history.
        assertFalse(HubToEngine.deliver(close.copy(atMs = now - 25 * 60 * 60_000), now))
        assertFalse(HubToEngine.deliver(close.copy(edited = true), now))
    }

    @Test fun aNewChannelIsAddedAsNotifyThenTheMessageGoesIn() = runBlocking {
        server.start()
        EngineService.state.value = PhoneEngine(true, server.port, "t")
        val json = "application/json"
        server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"signal_channels":[]}"""))
        server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"signal_channels":[{"id":-1001,"name":"Pro Signals","mode":"notify"}]}"""))
        server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"outcome":"queued"}"""))
        val source = com.golddesk.mobile.data.SignalSource("hub", "https://trusted", "brand", 42)
        assertTrue(HubToEngine.deliver(signal(now), now, source = source))
        assertEquals("/settings", server.takeRequest().path)
        val put = server.takeRequest()
        assertEquals("PUT", put.method)
        assertTrue(put.body.readUtf8().contains("\"mode\":\"notify\""))
        val inbound = server.takeRequest()
        assertEquals("/signals/inbound", inbound.path)
        val body = inbound.body.readUtf8()
        assertTrue(body.contains("\"message_id\":42"))
        assertTrue(body.contains("\"kind\":\"hub\""))
        assertTrue(body.contains("\"tenant_id\":\"brand\""))
        assertTrue(body.contains("\"member_id\":42"))
    }

    @Test fun aNewChannelTakesTheBrandsSetupButStartsOnNotify() = runBlocking {
        server.start()
        EngineService.state.value = PhoneEngine(true, server.port, "t")
        val json = "application/json"
        server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"signal_channels":[]}"""))
        server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"signal_channels":[]}"""))
        server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"outcome":"queued"}"""))
        val setup = kotlinx.serialization.json.buildJsonObject {
            put("max_layers", kotlinx.serialization.json.JsonPrimitive(3))
            put("mode", kotlinx.serialization.json.JsonPrimitive("auto"))
        }
        assertTrue(HubToEngine.deliver(signal(now), now, setup = { setup }))
        server.takeRequest()
        val put = server.takeRequest().body.readUtf8()
        assertTrue(put, put.contains("\"max_layers\":3"))
        assertTrue(put, put.contains("\"mode\":\"notify\""))
        assertFalse(put, put.contains("\"mode\":\"auto\""))
    }

    @Test fun aChannelWithoutItsReaderGetsItBeforeItsFirstMessageAndOnlyOnce() = runBlocking {
        server.start()
        EngineService.state.value = PhoneEngine(true, server.port, "t")
        val json = "application/json"
        HubToEngine.resetCache()
        val had = """{"signal_channels":[{"id":-1001,"name":"Pro Signals","mode":"auto","sources":["premium"],"dialect":{"watch_only":false}}]}"""
        // Already on the engine (one read), then the reader's read and write, then the message.
        repeat(3) { server.enqueue(MockResponse().setHeader("content-type", json).setBody(had)) }
        repeat(2) { server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"outcome":"placed"}""")) }
        val setup = kotlinx.serialization.json.Json.parseToJsonElement("""{"dialect":{"reader":"smc_split"}}""") as kotlinx.serialization.json.JsonObject
        assertTrue(HubToEngine.deliver(signal(now), now, setup = { setup }))
        assertEquals("GET", server.takeRequest().method)
        assertEquals("GET", server.takeRequest().method)
        val put = server.takeRequest()
        assertEquals("PUT", put.method)
        val body = put.body.readUtf8()
        assertTrue(body, body.contains("\"reader\":\"smc_split\""))
        assertTrue(body, body.contains("\"mode\":\"auto\""))
        assertEquals("/signals/inbound", server.takeRequest().path)
        assertTrue(HubToEngine.deliver(signal(now).copy(messageId = 43), now, setup = { setup }))
        assertEquals("/signals/inbound", server.takeRequest().path)
    }

    @Test fun aForumTopicGoesInAsPostedForTheEngineToFindItsChannel() = runBlocking {
        server.start()
        EngineService.state.value = PhoneEngine(true, server.port, "t")
        val json = "application/json"
        val key = -1000191000000001L
        server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"signal_channels":[{"id":$key,"name":"ONYX — SIGNAL FORUM","mode":"notify"}]}"""))
        server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"outcome":"queued"}"""))
        val s = HubJson.decodeFromString(HubSignal.serializer(), """{"type":"signal","id":9,"kind":"call","channel_id":$key,"channel":"ONYX — SIGNAL FORUM",
            "message_id":42,"reply_to":19,"at_ms":$now,"text":"XAUUSD BUY 4390","topic_id":19,"parent_channel_id":-1001000000001,"topic":"ONYX"}""")
        assertEquals(19L, s.topicId)
        assertTrue(HubToEngine.deliver(s, now))
        assertEquals("/settings", server.takeRequest().path)
        val body = server.takeRequest().body.readUtf8()
        assertTrue(body, body.contains("\"channel_id\":-1001000000001"))
        assertTrue(body, body.contains("\"topic_id\":19"))
        assertTrue(body, body.contains("\"topic\":\"ONYX\""))
        assertTrue(body, body.contains("\"reply_to\":19"))
    }

    @Test fun aSignalOutsideAForumGoesInAsBefore() = runBlocking {
        server.start()
        EngineService.state.value = PhoneEngine(true, server.port, "t")
        val json = "application/json"
        server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"signal_channels":[{"id":-1001,"name":"Pro Signals","mode":"notify"}]}"""))
        server.enqueue(MockResponse().setHeader("content-type", json).setBody("""{"outcome":"queued"}"""))
        assertTrue(HubToEngine.deliver(signal(now), now))
        server.takeRequest()
        val body = server.takeRequest().body.readUtf8()
        assertTrue(body, body.contains("\"channel_id\":-1001"))
        assertFalse(body, body.contains("topic"))
    }
}
