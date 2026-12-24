package com.golddesk.mobile.data

import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** [CoreClient.adoptSetups] against an engine whose settings change under it. */
class AdoptSetupsTest {
    private val server = MockWebServer()
    @After fun done() = server.shutdown()

    private fun obj(s: String) = Json.parseToJsonElement(s).jsonObject
    private val old = obj("""{"breakeven_at_pips": 30.0}""")
    private val new = obj("""{"breakeven_at_pips": 20.0}""")

    private class Ledger(start: Map<Long, AppliedSetup>) : SetupLedger {
        val applied = start.toMutableMap()
        override fun applied(engine: String, id: Long) = applied[id]
        override fun remember(engine: String, id: Long, applied: AppliedSetup) { this.applied[id] = applied }
        override fun dismissed(engine: String, id: Long): String? = null
        override fun dismiss(engine: String, id: Long, hash: String) {}
    }

    private fun doc(vararg channels: String) = """{"signal_channels":[${channels.joinToString(",")}]}"""
    private fun ok(body: String) = MockResponse().setHeader("content-type", "application/json").setBody(body)

    /** 19 Sep again: a write from a copy read earlier put back a mode the owner had just changed. */
    @Test fun eachChannelIsWrittenOverTheSettingsAsTheyAreThen() = runBlocking {
        server.start()
        // Read once for the readers: nothing to put right.
        server.enqueue(ok(doc("""{"id":-7,"name":"A","mode":"auto"}""", """{"id":-8,"name":"B","mode":"auto"}""")))
        // First read: both channels still on the old setup, both on Auto.
        server.enqueue(ok(doc("""{"id":-7,"name":"A","mode":"auto","breakeven_at_pips":30.0}""", """{"id":-8,"name":"B","mode":"auto","breakeven_at_pips":30.0}""")))
        server.enqueue(ok(doc()))
        // Second read: -7 took the new setup, and the owner has since set -8 to Off.
        server.enqueue(ok(doc("""{"id":-7,"name":"A","mode":"auto","breakeven_at_pips":20.0}""", """{"id":-8,"name":"B","mode":"off","breakeven_at_pips":30.0}""")))
        server.enqueue(ok(doc()))
        val ledger = Ledger(mapOf(-7L to AppliedSetup(SetupAdoption.hash(old), old), -8L to AppliedSetup(SetupAdoption.hash(old), old)))
        val client = CoreClient("http://127.0.0.1:${server.port}", "t")

        val offers = client.adoptSetups(linkedMapOf(-7L to new, -8L to new), ledger)

        assertTrue(offers.isEmpty())
        assertEquals("GET", server.takeRequest().method)
        assertEquals("GET", server.takeRequest().method)
        val first = channels(server.takeRequest().body.readUtf8())
        assertEquals("20.0", first.getValue(-7)["breakeven_at_pips"]!!.jsonPrimitive.content)
        assertEquals("GET", server.takeRequest().method)
        val second = channels(server.takeRequest().body.readUtf8())
        assertEquals("off", second.getValue(-8)["mode"]!!.jsonPrimitive.content)
        assertEquals("20.0", second.getValue(-8)["breakeven_at_pips"]!!.jsonPrimitive.content)
        assertEquals(SetupAdoption.hash(new), ledger.applied.getValue(-8).hash)
        assertEquals("phone", client.engineKey)
    }

    /** 22 Dec: phones set up before readers moved to the hub had none, so every followed call was refused. */
    @Test fun aChannelWithoutItsReaderGetsItAndKeepsEverythingElse() = runBlocking {
        server.start()
        val before = doc("""{"id":-7,"name":"MARTIN â€” HUB","mode":"auto","sources":["premium"],"breakeven_at_pips":45.0,"dialect":{"aliases":[],"reject_any":["hit âœ…","was a"],"watch_only":false}}""", """{"id":-9,"name":"Mine","mode":"off"}""")
        server.enqueue(ok(before)); server.enqueue(ok(doc())); server.enqueue(ok(before))
        val client = CoreClient("http://127.0.0.1:${server.port}", "t")

        client.adoptSetups(mapOf(-7L to obj("""{"dialect":{"reader":"smc_split"}}""")), Ledger(emptyMap()))

        server.takeRequest()
        val put = server.takeRequest()
        assertEquals("PUT", put.method)
        val sent = channels(put.body.readUtf8())
        val c = sent.getValue(-7)
        assertEquals(obj("""{"id":-7,"name":"MARTIN — HUB","mode":"auto","sources":["premium"],"breakeven_at_pips":45.0,"dialect":{"aliases":[],"reject_any":["hit ✅","was a"],"watch_only":false,"reader":"smc_split"}}"""), c)
        assertEquals(obj("""{"id":-9,"name":"Mine","mode":"off"}"""), sent.getValue(-9))
    }

    @Test fun aChannelReadRightIsNotWritten() {
        val rec = mapOf(-7L to obj("""{"dialect":{"reader":"smc_split"}}"""))
        assertEquals(null, SetupAdoption.reading(obj(doc("""{"id":-7,"name":"A — ✅ café","dialect":{"reader":"smc_split"}}""")), rec))
        assertEquals(null, SetupAdoption.reading(obj(doc("""{"id":-7,"name":"A"}""")), mapOf(-7L to obj("{}"))))
        assertEquals("TOM’S 💯 😎", SetupAdoption.ungarble("TOMâ€™S ðŸ’¯ ðŸ˜Ž"))
    }

    private fun channels(body: String): Map<Long, JsonObject> =
        Json.parseToJsonElement(body).jsonObject["signal_channels"]!!.jsonArray.associate { it.jsonObject["id"]!!.jsonPrimitive.content.toLong() to it.jsonObject }
}
