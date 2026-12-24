package com.golddesk.mobile.paper

import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.hub.HubAuth
import com.golddesk.mobile.hub.HubClient
import com.golddesk.mobile.hub.MemoryTokenStore
import com.golddesk.mobile.hub.RuleBookSide
import com.golddesk.mobile.hub.RuleOp
import com.golddesk.mobile.hub.RuleSync
import com.golddesk.mobile.hub.tokens
import com.golddesk.mobile.ui.AnonymousPaperStore
import com.golddesk.mobile.ui.PaperForm
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** A paper account's own rules, changed on the phone by the same waiting rules as an MT5 account's. */
class PaperOwnRulesTest {
    @org.junit.Before fun onPaper() { com.golddesk.mobile.data.AccountInUse.switchTo("paper-phone:1") }
    @org.junit.After fun back() { com.golddesk.mobile.data.AccountInUse.switchTo(com.golddesk.mobile.data.AccountInUse.MT5) }
    private val hour = 3_600_000L
    private val now = 1_800_000_000_000L
    private val empty = RuleBookSide(emptyList(), emptyList())
    private fun limit(v: Number, id: String = "", since: Long? = null) = JsonObject(rule("trades_day", "max", v, id = id) + (since?.let { mapOf("since_ms" to JsonPrimitive(it)) } ?: emptyMap()))
    private fun value(r: JsonObject) = (r["limit"] as JsonObject)["value"].toString()
    private fun refused(work: () -> Unit): String = (runCatching(work).exceptionOrNull() as? PaperRefused)?.message ?: "nothing refused"

    @Test fun freeForADayAndThenItWaitsADay() {
        val a = RuleBookEdit.apply(empty, RuleOp.Add(limit(3)), now)
        val id = RuleSync.id(a.rules.single()); assertTrue(id, Regex("r[0-9a-f]{6}").matches(id)); assertEquals(now, RuleBookEdit.since(a.rules.single()))
        // In its free day: at once, and the day is not started again.
        val b = RuleBookEdit.apply(a, RuleOp.Change(id, limit(4)), now + 23 * hour)
        assertEquals("4", value(b.rules.single())); assertEquals(now, RuleBookEdit.since(b.rules.single())); assertTrue(b.pending.isEmpty())
        assertTrue(RuleBookEdit.apply(b, RuleOp.Remove(id), now + 23 * hour).rules.isEmpty())
        // After it: the rule stays as it is until a day has gone by.
        val c = RuleBookEdit.apply(b, RuleOp.Change(id, limit(9)), now + 24 * hour)
        assertEquals("4", value(c.rules.single())); assertEquals(now + 48 * hour, RuleBookEdit.long(c.pending.single(), "effective_ms"))
        assertEquals("4", value(RuleSync.settled(c, now + 48 * hour - 1).rules.single()))
        RuleSync.settled(c, now + 48 * hour).rules.single().let { assertEquals("9", value(it)); assertEquals(now + 48 * hour, RuleBookEdit.since(it)) }
        // A later wish replaces the one waiting, and calling it off leaves the rule.
        val d = RuleBookEdit.apply(c, RuleOp.Remove(id), now + 30 * hour)
        assertEquals(now + 54 * hour, RuleBookEdit.long(d.pending.single(), "effective_ms")); assertTrue(d.pending.single()["to"] !is JsonObject)
        assertTrue(RuleBookEdit.apply(d, RuleOp.Cancel(id), now + 31 * hour).let { it.pending.isEmpty() && it.rules.size == 1 })
        assertEquals(RuleBookEdit.NO_RULE, refused { RuleBookEdit.apply(d, RuleOp.Remove("other"), now) })
        assertTrue("already" in refused { RuleBookEdit.apply(d, RuleOp.Add(limit(1, id)), now) })
    }

    @Test fun whatCannotBeARuleIsSaidInWords() {
        assertNull(RuleBookEdit.problem(limit(3))); assertNull(RuleBookEdit.problem(NEEDS_STOP)); assertNull(RuleBookEdit.problem(rule("day_pnl_pct", "min", -3)))
        fun no(r: JsonObject, vararg words: String) = RuleBookEdit.problem(r).let { p -> assertNotNull("$r", p); for (w in words) assertTrue(p, w in p!!) }
        no(limit(101), "between 0 and 100"); no(rule("trades_day", "min", 3), "not compared"); no(rule("trades_day", "max", 3, event = "holding"), "moment")
        no(rule("moon_phase", "max", 3), "could not be read"); no(rule("with_trend", "is", 2), "1, 4 or 24"); no(rule("add_to_loser", "is", 0), "must be 1")
        no(rule("trades_day", "max", 3, action = "\"close_trades\""), "being held"); no(rule("losses_day", "max", 2, action = "{\"pause_minutes\":2000}"), "1,440")
        no(rule("trades_day", "max", 3, then = """[{"after":null,"action":"close_trades"}]"""), "Only a rule about losses")
        val more = """{"metric":"losses_day","op":"max","value":1,"window":"day"}"""
        assertNull(RuleBookEdit.problem(rule("losses_day", "max", 2, action = "{\"pause_minutes\":30}", then = """[{"after":$more,"same_day":true,"action":"stop_for_day"},{"after":null,"action":"close_trades"}]""")))
        no(rule("losses_day", "max", 2, action = "\"stop_for_day\"", then = """[{"after":$more,"action":{"pause_minutes":5}}]"""), "already stopped")
        no(JsonObject(limit(3) + ("note" to JsonPrimitive("x".repeat(201)))), "200")
    }

    @Test fun onThePhoneTheyAreKeptCheckedAndShown() = runBlocking {
        val b = Bench(); val c = b.client
        val added = c.addRule(JsonObject(NEEDS_STOP - "id"))
        assertEquals("Every trade must carry a stop".lowercase().takeLast(4), added.rules.single().text.lowercase().takeLast(4))
        assertTrue(added.rules.single().freeUntilMs > added.nowMs)
        assertFalse("a stop is asked for now", c.mutate(market(), "order-0001").ok); assertTrue(c.mutate(market(sl = 3990.0), "order-0002").ok)
        // The MT5 account's hold here too, and are not among the ones changed here.
        b.sources.mt5 = { listOf(rule("trades_day", "max", 50, id = "mt5")) }
        assertEquals(1, c.ownRulebook().rules.size); assertEquals(2, c.rulebook().rules.size)
        val id = added.rules.single().id
        b.later = 25 * hour
        val waits = c.removeRule(id); assertEquals(id, waits.pending.single().id); assertNull(waits.pending.single().to); assertEquals(1, waits.rules.size)
        assertTrue(c.cancelRuleChange(id).pending.isEmpty())
        c.removeRule(id); b.later = 50 * hour
        assertTrue(c.ownRulebook().rules.isEmpty())
        val said = runCatching { c.addRule(limit(500)) }.exceptionOrNull() as CoreError
        assertEquals(400, said.code); assertTrue(said.detail, "between" in said.detail)
        assertEquals("no_engine", (runCatching { c.readRulebook("no more than 3 trades") }.exceptionOrNull() as CoreError).error)
    }

    @Test fun aRuleThisAppCannotReadCanStillBeTakenOff() = runBlocking {
        val b = Bench()
        b.book.store.editRules(1) { """{"rules":[${rule("moon_phase", "max", 1, id = "m")}],"pending":[]}""" }
        assertTrue("can't read" in b.client.ownRulebook().rules.single().text)
        assertFalse(b.client.mutate(market(), "order-0001").ok)
        b.later = 0; b.client.removeRule("m"); b.later = 25 * hour
        assertTrue(b.client.ownRulebook().rules.isEmpty()); assertTrue(b.client.mutate(market(), "order-0002").ok)
    }

    @Test fun rulesKeptBrokenAreNotNoRulesAndGoWithTheAccount() = runBlocking {
        val b = Bench()
        b.book.store.editRules(1) { "{broken" }
        assertEquals("rules_unread", (runCatching { b.client.ownRulebook() }.exceptionOrNull() as CoreError).error)
        assertFalse(b.client.mutate(market(), "order-0001").ok); assertTrue(b.book.account().positions.isEmpty())
        val store = AnonymousPaperStore(MemoryPrefs()); val q = listOf(gold())
        store.create(PaperForm(name = "Two"), q); store.editRules(1) { "x" }; assertEquals("x", store.rules(1))
        store.remove(1, q); assertNull(store.rules(1))
    }

    // ---- on the hub ----

    private class Hub : Dispatcher() {
        var version = 4L
        var config: JsonObject? = JsonObject(mapOf("lots" to JsonPrimitive(2)))
        var rules = JsonArray(emptyList())
        var unread = 0
        /** Before the nth write is looked at. */
        var onPut: (Int) -> MockResponse? = { null }
        var afterPut: (Int) -> MockResponse? = { null }
        var puts = 0
        val bodies = mutableListOf<JsonObject>()
        private fun now() = """{"version":$version,"settings":$config,"rulebook":$rules}"""
        override fun dispatch(request: RecordedRequest): MockResponse {
            if (request.path != "/v1/paper/accounts/12/config") return MockResponse().setResponseCode(404).setBody("""{"error":"not_found"}""")
            if (request.method == "GET") return if (unread != 0) MockResponse().setResponseCode(unread).setBody("""{"error":"The rules could not be read."}""") else MockResponse().setBody("""{"config":${now()},"defaults":{}}""")
            puts++; val b = Json.parseToJsonElement(request.body.readUtf8()).jsonObject; bodies += b
            onPut(puts)?.let { return it }
            if (b["base_version"].toString().toLong() != version) return MockResponse().setResponseCode(409).setBody("""{"error":"version_conflict","current":${now()}}""")
            version++; config = b["settings"]!!.jsonObject; rules = b["rulebook"]!!.jsonArray
            return afterPut(puts) ?: MockResponse().setBody("""{"config":${now()}}""")
        }
    }
    private fun onHub(work: suspend (Hub, HubPaperBook) -> Unit) {
        val hub = Hub(); val server = MockWebServer().apply { dispatcher = hub; start() }
        try { runBlocking { work(hub, HubPaperBook(HubClient(server.url("/").toString(), HubAuth(MemoryTokenStore(), { error("no refresh") }).apply { accept(tokens("a1"), "tmt") }), 12)) } } finally { server.shutdown() }
    }
    private val busy get() = MockResponse().setResponseCode(502).setBody("""{"error":"busy"}""")

    @Test fun onTheHubTheRestOfTheSetupGoesBackAsItCame() = onHub { hub, book ->
        val side = book.changeRules(RuleOp.Add(limit(3, "a")), now)
        assertEquals(side.rules, book.rulebook(now).rules)
        assertEquals("2", hub.config!!["lots"].toString()); assertEquals("4", hub.bodies.single()["base_version"].toString())
        assertEquals(setOf("base_version", "settings", "rulebook"), hub.bodies.single().keys)
        book.changeRules(RuleOp.Remove("a"), now + 25 * hour)
        assertEquals(1, (hub.config!![RuleSync.PENDING_KEY] as JsonArray).size); assertEquals(1, hub.rules.size)
        assertTrue(book.rulebook(now + 50 * hour).rules.isEmpty())
    }

    /** The hub puts the usual settings under what is saved, so none are copied into a new account. */
    @Test fun theFirstRuleOfANewAccountSavesOnlyTheRules() = onHub { hub, book ->
        hub.version = 0; hub.config = JsonObject(emptyMap())
        assertEquals(1, book.changeRules(RuleOp.Add(limit(3, "a")), now).rules.size)
        assertEquals("0", hub.bodies.single()["base_version"].toString())
        assertEquals(setOf(RuleSync.PENDING_KEY), hub.config!!.keys); assertEquals(1, book.rulebook(now).rules.size)
    }

    @Test fun whatAnotherDeviceSavedMeanwhileIsKept() = onHub { hub, book ->
        hub.onPut = { n -> if (n == 1) { hub.version++; hub.rules = JsonArray(listOf(limit(7, "web", now))) }; null }
        assertEquals(listOf("web", "a"), book.changeRules(RuleOp.Add(limit(3, "a")), now).rules.map(RuleSync::id))
        assertEquals(2, hub.puts)
        hub.onPut = { hub.version++; null }
        assertTrue("so nothing was saved" in runCatching { book.changeRules(RuleOp.Remove("a"), now) }.exceptionOrNull()!!.message!!); assertEquals(5, hub.puts)
    }

    @Test fun aLostAnswerIsLookedUpAndNotWrittenTwice() = onHub { hub, book ->
        hub.afterPut = { busy }
        assertEquals(1, book.changeRules(RuleOp.Add(limit(3, "a")), now).rules.size); assertEquals(1, hub.puts)
        hub.afterPut = { null }; hub.onPut = { busy }
        val e = runCatching { book.changeRules(RuleOp.Add(limit(4, "b")), now) }.exceptionOrNull()
        assertTrue("$e", e !is PaperRefused && "not confirmed" in e!!.message!!); assertEquals(2, hub.puts); assertEquals(1, hub.rules.size)
    }

    @Test fun aSetupTheHubCannotReadIsNeverNoRules() = onHub { hub, book ->
        for (code in listOf(400, 500)) {
            hub.unread = code
            assertNotNull(runCatching { book.rulebook(now) }.exceptionOrNull())
            val b = Bench(); val rules = PaperRules(book, b.sources, b.keep)
            assertTrue(runCatching { rules.raw() }.exceptionOrNull() is RuleUnread)
            assertNotNull(runCatching { book.changeRules(RuleOp.Add(limit(3, "a")), now) }.exceptionOrNull())
        }
        assertEquals(0, hub.puts)
    }
}
