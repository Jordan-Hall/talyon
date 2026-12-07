package com.golddesk.mobile.hub

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import okhttp3.OkHttpClient
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.util.concurrent.TimeUnit

class HubStreamTest {
    private val server = MockWebServer()

    @Before fun up() = server.start()
    @After fun down() = server.shutdown()

    private fun frame(name: String) = fixture(name).replace(Regex("\\s*\\n\\s*"), " ")

    private fun socket(vararg frames: String, close: Boolean = true) = MockResponse().withWebSocketUpgrade(object : WebSocketListener() {
        override fun onOpen(webSocket: WebSocket, response: Response) {
            frames.forEach { webSocket.send(it) }
            if (close) webSocket.close(1000, null)
        }
    })

    @Test
    fun framesAreReadAsTheHubSendsThem() {
        assertEquals(HubFrame.Hello(0, 25), HubFrame.parse(fixture("stream_hello.json")))
        val call = HubFrame.parse(fixture("signal_call.json")) as HubFrame.Signal
        assertEquals("call", call.event.kind)
        assertEquals("XAUUSD", call.event.call!!.symbol)
        assertEquals(listOf(4400.0, 4410.0), call.event.call!!.targets)
        assertEquals(4380.0, call.event.call!!.stop!!, 0.0)
        val mgmt = HubFrame.parse(fixture("signal_management.json")) as HubFrame.Signal
        assertEquals(1001L, mgmt.event.replyTo)
        assertEquals("set_stop", mgmt.event.actions.single()["type"].toString().trim('"'))
        assertEquals(HubFrame.Ping(0), HubFrame.parse("""{"type":"ping","last_id":0}"""))
        assertEquals(HubFrame.Reauth, HubFrame.parse("""{"type":"reauth"}"""))
        assertEquals(HubFrame.Other("later"), HubFrame.parse("""{"type":"later"}"""))
        assertNull(HubFrame.parse("not json"))
        assertEquals(
            HubFrame.LiveCall(3, "Gold weekly", 1_790_600_000_000, 15),
            HubFrame.parse("""{"type":"live_call","session_id":3,"title":"Gold weekly","starts_ms":1790600000000,"lead_min":15}"""),
        )
        assertEquals(HubFrame.Other("live_call"), HubFrame.parse("""{"type":"live_call","title":"no id"}"""))
    }

    @Test
    fun aFirstConnectAsksForNoBacklogAndStartsFromTheHello() {
        val r = ResumePoint(null)
        assertEquals("", r.query())
        r.onHello(812)
        assertEquals("?since=812", r.query())
        assertFalse(r.accept(812))
        assertTrue(r.accept(813))
        // A later hello never moves an established point.
        r.onHello(5)
        assertEquals(813L, r.lastId)
    }

    @Test
    fun theResumePointOnlyMovesForward() {
        val r = ResumePoint(40)
        assertTrue(r.accept(41))
        assertFalse(r.accept(41))
        assertFalse(r.accept(12))
        assertEquals("?since=41", r.query())
    }

    @Test
    fun backoffDoublesTo15Seconds() {
        assertEquals(listOf(1_000L, 2_000L, 4_000L, 8_000L, 15_000L, 15_000L, 15_000L, 15_000L), (0..7).map(Backoff::delayMs))
    }

    @Test
    fun streamsResumesAfterReauthAndNeverLowersOnAPing() = runBlocking {
        // First socket: hello, the call, a ping that knows nothing (0), then
        // reauth. Second: after the refresh, resumed from the call's id.
        server.enqueue(socket(frame("stream_hello.json"), frame("signal_call.json"), """{"type":"ping","last_id":0}""", """{"type":"reauth"}"""))
        server.enqueue(socket("""{"type":"hello","latest_id":2,"heartbeat_secs":25}""", frame("signal_call.json"), frame("signal_management.json"), close = false))

        val refreshes = mutableListOf<String>()
        val auth = HubAuth(MemoryTokenStore(stored("r0")), { r -> refreshes += r; tokens("a${refreshes.size}") })
        val client = HubClient(server.url("/").toString(), auth)
        val resume = ResumePoint(null)
        val got = mutableListOf<Long>()
        val saved = mutableListOf<Long>()
        val done = CompletableDeferred<Unit>()
        val stream = HubStream(
            client, auth, resume,
            onSignal = { got += it.id; if (it.id == 2L) done.complete(Unit) },
            onResume = { saved += it },
            http = OkHttpClient.Builder().readTimeout(0, TimeUnit.MILLISECONDS).build(),
            sleep = {},
        )
        val job = launch { stream.run() }
        withTimeout(10_000) { done.await() }
        job.cancel()

        // The repeated call on the second socket is dropped as a duplicate.
        assertEquals(listOf(1L, 2L), got)
        assertEquals(2L, resume.lastId)
        // Seeded from the hello (0), then each signal; the ping's 0 changed nothing.
        assertEquals(listOf(0L, 1L, 1L, 2L), saved)
        val first = server.takeRequest()
        assertEquals("/v1/stream", first.path)
        assertEquals("Bearer a1", first.getHeader("Authorization"))
        val second = server.takeRequest()
        assertEquals("/v1/stream?since=1", second.path)
        assertEquals("Bearer a2", second.getHeader("Authorization"))
        assertEquals(listOf("r0", "r-a1"), refreshes)
    }

    @Test
    fun theStreamStopsWhenTheSessionHasEnded() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(null), { tokens("never") })
        val statuses = mutableListOf<StreamStatus>()
        HubStream(HubClient(server.url("/").toString(), auth), auth, ResumePoint(null), onSignal = {}, onStatus = { statuses += it }, sleep = {}).run()
        assertEquals(listOf(StreamStatus.Stopped), statuses)
        assertEquals(0, server.requestCount)
    }
}
