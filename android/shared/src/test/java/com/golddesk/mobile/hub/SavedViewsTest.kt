package com.golddesk.mobile.hub

import com.golddesk.mobile.chart.ScaleMode
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SavedViewsTest {
    private fun obj(s: String) = HubJson.parseToJsonElement(s).jsonObject
    private val chart = SavedChart("XAUUSD.r", "M15", false, ScaleMode.LOG, "ema:21,ema:100,bb:20", "adx:14,rsi:14", setOf("supertrend", "tpo"), "OFF")
    private val empty = JsonObject(emptyMap())

    @Test fun aViewComesBackAsItWasSaved() {
        val saved = SavedViews.save(obj("""{"watchlist":["X"],"drawings":{"XAUUSD":[{"id":"a"}]}}"""), null, " Gold ", chart, 5)!!
        val view = SavedViews.list(saved).single()
        assertEquals("Gold", view.name)
        assertEquals(view.id, SavedViews.active(saved))
        assertEquals(chart.copy(symbol = "XAUUSD"), SavedViews.chart(saved, view.id))
        assertEquals(1, SavedViews.drawings(saved, view.id).size)
        assertNotNull(saved["watchlist"])
        val gone = SavedViews.delete(saved, view.id)
        assertTrue(SavedViews.list(gone).isEmpty())
        assertNull(SavedViews.active(gone))
        assertNull(SavedViews.open(gone, view.id))
    }

    @Test fun whatOnlyOtherAppsShowStays() {
        val web = obj("""{"views":[{"id":"w","name":"Web","symbol":"xauusd","timeframe":"h1","style":"heikin_ashi","x":1,"overlays":{"ema20":false,"levels":false}}],"desktop_windows":{"w":[]}}""")
        assertEquals("H1", SavedViews.chart(web, "w")!!.timeframe)
        assertEquals("", SavedViews.chart(web, "w")!!.indicators)
        val o = SavedViews.save(web, "w", "Web", chart, 5)!!["views"]!!.jsonArray[0].jsonObject
        assertEquals("\"heikin_ashi\"", o["style"].toString())
        assertEquals("1", o["x"].toString())
        assertEquals("false", o["overlays"]!!.jsonObject["levels"].toString())
        assertEquals("true", o["overlays"]!!.jsonObject["supertrend"].toString())
        assertEquals("\"rsi\"", o["oscPane"].toString())
        assertNull(SavedViews.save(web, "gone", "n", chart, 5))
    }

    @Test fun anotherAppSavingOverAViewWins() {
        val saved = SavedViews.save(empty, null, "Gold", chart, 5)!!
        val id = SavedViews.list(saved).single().id
        val over = JsonObject(saved + ("views" to obj("""{"v":[{"id":"$id","name":"Gold","symbol":"XAUUSD","timeframe":"H4","updatedMs":9,"overlays":{"vwap":true}}]}""")["v"]!!))
        assertEquals("ema:20,vwap:1", SavedViews.chart(over, id)!!.indicators)
    }

    @Test fun studiesGoBothWays() {
        val saved = SavedViews.save(empty, null, "Gold", chart.copy(studies = setOf("supertrend", "tpo", "mfi")), 5)!!
        assertEquals("""["adx","mfi"]""", saved["views"]!!.jsonArray[0].jsonObject["studies"].toString())
        val web = obj("""{"views":[{"id":"w","name":"W","symbol":"XAUUSD","oscPane":"rsi","studies":["keltner","stoch","tpo","a,b"]}]}""")
        val back = SavedViews.chart(web, "w")!!
        assertEquals(setOf("keltner"), back.studies)
        assertEquals("rsi:14,stoch:14", back.subCharts)
    }

    @Test fun drawingsComeBackOnceAndMovedOnesStayMoved() {
        val saved = obj("""{"views":[{"id":"w","name":"W","symbol":"XAUUSD","drawings":[{"id":"a","c":"old"},{"id":"b"}]}],"drawings":{"XAUUSD":[{"id":"a","c":"new"}]}}""")
        val once = SavedViews.open(saved, "w")!!
        assertEquals("""{"XAUUSD":[{"id":"a","c":"new"},{"id":"b"}]}""", once["drawings"].toString())
        assertEquals(once, SavedViews.open(once, "w"))
    }

    @Test fun damagedViewsAreLeftOutAndTheLimitHolds() {
        assertTrue(SavedViews.list(obj("""{"views":[1,{"id":"x"},{"id":2,"name":"n"}]}""")).isEmpty())
        assertTrue(SavedViews.list(obj("""{"views":{}}""")).isEmpty())
        var saved = empty
        repeat(SavedViews.MAX) { saved = SavedViews.save(saved, null, "n", chart, 5)!! }
        assertNull(SavedViews.save(saved, null, "n", chart, 5))
        assertNull(SavedViews.save(empty, null, " ", chart, 5))
        val (all, left) = SavedViews.adopt(saved, SavedViews.save(empty, null, "Mine", chart, 5)!!)
        assertEquals(saved, all)
        assertEquals(1, SavedViews.list(left).size)
    }

    @Test fun signedOutViewsStayOnThePhoneUntilAdded() = runBlocking<Unit> {
        var kept = ""
        var user: Long? = null
        val server = MockWebServer()
        server.start()
        try {
            val auth = HubAuth(MemoryTokenStore(), { error("no refresh") }, now = { 1000000L })
            auth.accept(tokens("a1"), "tmt")
            val store = SavedViewsStore(HubClient(server.url("/").toString(), auth), { user }, { kept }, { kept = it })
            store.edit { SavedViews.save(it, null, "Mine", chart, 5) }
            assertEquals(0, server.requestCount)
            assertEquals(1, SavedViews.list(store.load()).size)

            user = 1
            fun answer(version: Int) = MockResponse().setBody("""{"workspace":{"version":$version,"workspace":{"views":[{"id":"w","name":"W"}]}}}""")
            server.enqueue(answer(3))
            server.enqueue(MockResponse().setResponseCode(409).setBody("""{"error":"newer"}"""))
            server.enqueue(answer(4))
            server.enqueue(answer(5))
            assertEquals(listOf("W", "Mine"), SavedViews.list(store.adopt()!!).map { it.name })
            assertTrue(SavedViews.list(store.local()).isEmpty())
            repeat(3) { server.takeRequest() }
            assertTrue(server.takeRequest().body.readUtf8().startsWith("{\"base_version\":4,"))
        } finally {
            server.shutdown()
        }
    }

    @Test fun accessTokensAreListedMadeAndDeleted() = runBlocking<Unit> {
        val server = MockWebServer()
        server.start()
        try {
            val auth = HubAuth(MemoryTokenStore(), { error("no refresh") }, now = { 1000000L })
            auth.accept(tokens("a1"), "tmt")
            val client = HubClient(server.url("/").toString(), auth)
            server.enqueue(MockResponse().setBody("""{"token":"made-once","id":5}"""))
            server.enqueue(MockResponse().setBody("""{"tokens":[{"id":5,"name":"Helper","scopes":["read","views"],"created_ms":1,"expires_ms":2,"last_used_ms":null}],"max_days":365}"""))
            server.enqueue(MockResponse().setBody("{}"))
            assertEquals("made-once", client.createAccessToken("pw", "Helper", listOf("views"), 90))
            assertEquals("""{"password":"pw","name":"Helper","scopes":["views"],"days":90}""", server.takeRequest().body.readUtf8())
            assertEquals(HubAccessToken(5, "Helper", listOf("read", "views"), 2, null), client.accessTokens().single())
            server.takeRequest()
            client.deleteAccessToken(5)
            val delete = server.takeRequest()
            assertEquals("DELETE /v1/me/access-tokens/5", "${delete.method} ${delete.path}")
        } finally {
            server.shutdown()
        }
    }
}
