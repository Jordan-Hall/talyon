package com.golddesk.mobile.hub

import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreError
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class RuleSyncTest {
    private val hour = 3_600_000L
    private val now = 1_800_000_000_000L
    private val old = now - 48 * hour

    private fun rule(id: String, value: Number, since: Long = old) = Json.parseToJsonElement(
        """{"id":"$id","note":"","when":{"event":"entry","who":"all","symbols":[],"days":[],"hours":null},"limit":{"metric":"trades_day","op":"max","value":$value,"window":"day"},"action":"refuse","since_ms":$since}""",
    ).jsonObject
    private fun waiting(id: String, to: JsonObject?, effective: Long) =
        JsonObject(mapOf("id" to JsonPrimitive(id), "to" to (to ?: JsonNull), "requested_ms" to JsonPrimitive(effective - 24 * hour), "effective_ms" to JsonPrimitive(effective)))
    private fun side(vararg r: JsonObject, pending: List<JsonObject> = emptyList()) = RuleBookSide(r.toList(), pending)
    private fun ids(rules: List<JsonObject>) = rules.map(RuleSync::id)

    @Test fun removedElsewhereIsRemovedHereAndNotSentBack() {
        val p = RuleSync.plan(side(rule("a", 3), rule("b", 2)), listOf(rule("b", 2)), emptyList(), RuleBase(listOf(rule("a", 3), rule("b", 2))), now)
        assertEquals(listOf(RuleOp.Remove("a")), p.ops)
        assertEquals(listOf("b"), ids(p.rules))
        assertTrue(!p.push)
    }

    @Test fun changedElsewhereGoesThroughTheEnginesOwnChange() {
        val p = RuleSync.plan(side(rule("a", 3)), listOf(rule("a", 5)), emptyList(), RuleBase(listOf(rule("a", 3))), now)
        assertEquals("5", ((p.ops.single() as RuleOp.Change).rule["limit"] as JsonObject)["value"].toString())
        assertTrue(!p.push)
    }

    @Test fun whatTheEngineAlreadyHoldsBackIsNotAskedAgain() {
        // Asked twice, its 24 hours would start over at every sync and never end.
        val here = side(rule("a", 3), pending = listOf(waiting("a", null, now + 3 * hour)))
        val p = RuleSync.plan(here, emptyList(), emptyList(), RuleBase(listOf(rule("a", 3)), mapOf("a" to RuleSync.REMOVED)), now)
        assertEquals(emptyList<RuleOp>(), p.ops)
        assertEquals(emptyList<String>(), ids(p.rules))
        assertTrue(!p.push)
    }

    @Test fun removedHereIsSentAndNotPutBack() {
        val p = RuleSync.plan(side(), listOf(rule("a", 3)), emptyList(), RuleBase(listOf(rule("a", 3))), now)
        assertEquals(emptyList<RuleOp>(), p.ops)
        assertTrue(p.push && p.rules.isEmpty())
    }

    @Test fun addedOnEitherSideReachesTheOther() {
        val p = RuleSync.plan(side(rule("a", 3), rule("mine", 1)), listOf(rule("a", 3), rule("web", 9)), emptyList(), RuleBase(listOf(rule("a", 3))), now)
        assertEquals(listOf(RuleOp.Add(rule("web", 9))), p.ops)
        assertEquals(setOf("a", "mine", "web"), ids(p.rules).toSet())
        assertTrue(p.push)
    }

    @Test fun withNothingRememberedNoRuleIsEverRemoved() {
        val p = RuleSync.plan(side(rule("a", 3)), listOf(rule("b", 2)), emptyList(), null, now)
        assertEquals(listOf(RuleOp.Add(rule("b", 2))), p.ops)
        assertEquals(setOf("a", "b"), ids(p.rules).toSet())
        assertNull(RuleBase.parse("{broken"))
        assertNull(RuleBase.parse("""{"rules":[1]}"""))
    }

    @Test fun aHubThatHasNothingSavedTakesNothingAway() {
        val p = RuleSync.plan(side(rule("a", 3)), null, emptyList(), RuleBase(listOf(rule("a", 3))), now)
        assertTrue(p.ops.isEmpty() && p.push && ids(p.rules) == listOf("a"))
    }

    @Test fun whenItBeganAndHowItIsWrittenAreNotAChange() {
        val short = Json.parseToJsonElement("""{"action":"refuse","id":"a","limit":{"value":3.0,"window":"day","op":"max","metric":"trades_day"},"when":{"event":"entry"}}""").jsonObject
        val p = RuleSync.plan(side(rule("a", 3, since = now)), listOf(short), emptyList(), RuleBase(listOf(rule("a", 3))), now)
        assertTrue(p.ops.isEmpty() && !p.push)
        // The saved copy keeps its own start: with this phone's later one it could be taken off at once on the web.
        assertEquals(listOf(short), p.rules)
        assertNotEquals(RuleSync.said(rule("a", 3)), RuleSync.said(rule("a", 4)))
    }

    @Test fun aWaitOnTheWebRunsHereToo() {
        val c = waiting("a", null, now + 10 * hour)
        val p = RuleSync.plan(side(rule("a", 3)), listOf(rule("a", 3)), listOf(c), RuleBase(listOf(rule("a", 3))), now)
        assertEquals(listOf(RuleOp.TakeOver(c, RuleOp.Remove("a"))), p.ops)
        assertEquals(JsonArray(listOf(c)), p.pending)
        assertTrue(!p.push)
    }

    @Test fun aWaitOnTheWebIsNeverCutShortHere() {
        // The engine has had this rule for an hour, so it would take it off at once.
        val here = side(rule("a", 3, since = now - hour))
        val there = listOf(rule("a", 3)); val base = RuleBase(there)
        // It goes over with its own dates, and an engine that can't take those is asked nothing.
        val c = waiting("a", null, now + 10 * hour)
        assertEquals(listOf(RuleOp.TakeOver(c, null)), RuleSync.plan(here, there, listOf(c), base, now).ops)
        // Over on the web, its dates prove it.
        val over = waiting("a", null, now - 1)
        assertEquals(listOf(RuleOp.TakeOver(over, RuleOp.Remove("a"))), RuleSync.plan(here, there, listOf(over), base, now).ops)
    }

    @Test fun aWaitWithNoUsableStartGoesTheOrdinaryWay() {
        val there = listOf(rule("a", 3)); val base = RuleBase(there)
        for (start in listOf(null, 0L, now + 1)) {
            val c = JsonObject(waiting("a", null, now + 10 * hour) - "requested_ms" + (start?.let { mapOf("requested_ms" to JsonPrimitive(it)) } ?: emptyMap()))
            assertEquals(listOf(RuleOp.Remove("a")), RuleSync.plan(side(rule("a", 3)), there, listOf(c), base, now).ops)
            assertTrue(RuleSync.plan(side(rule("a", 3, since = now - hour)), there, listOf(c), base, now).ops.isEmpty())
        }
    }

    @Test fun aWaitThatEndsLaterHereIsBroughtForwardOnce() {
        val there = listOf(rule("a", 3)); val base = RuleBase(there, mapOf("a" to RuleSync.REMOVED))
        val c = waiting("a", null, now + 3 * hour)
        fun ops(end: Long, since: Long = old) = RuleSync.plan(side(rule("a", 3, since), pending = listOf(waiting("a", null, end))), there, listOf(c), base, now).ops
        // An older engine would start the 24 hours again, so there it stays as it is.
        assertEquals(listOf(RuleOp.TakeOver(c, null)), ops(now + 20 * hour))
        assertTrue(ops(now + 3 * hour).isEmpty())
        assertTrue(ops(now + hour).isEmpty())
        // The engine never ends it sooner than a day after the rule began: asked every minute, it would change nothing.
        assertTrue(ops(now + 23 * hour, since = now - hour).isEmpty())
    }

    @Test fun aWaitServedElsewhereIsNotServedTwice() {
        val base = RuleBase(listOf(rule("a", 3)))
        val served = rule("a", 5, since = now - 2 * hour)
        val op = RuleSync.plan(side(rule("a", 3)), listOf(served), emptyList(), base, now).ops.single() as RuleOp.TakeOver
        assertEquals((now - 26 * hour).toString(), op.change["requested_ms"].toString())
        assertEquals((now - 2 * hour).toString(), op.change["effective_ms"].toString())
        assertEquals(setOf("id", "to", "requested_ms", "effective_ms"), op.change.keys)
        assertEquals(RuleOp.Change("a", served), op.otherwise)
        // The same start there: edited in its free day, which is the engine's own to judge.
        assertEquals(listOf(RuleOp.Change("a", rule("a", 5))), RuleSync.plan(side(rule("a", 3)), listOf(rule("a", 5)), emptyList(), base, now).ops)
        // Gone with no wait ever seen: nothing proves one was served.
        assertEquals(listOf(RuleOp.Remove("a")), RuleSync.plan(side(rule("a", 3)), emptyList(), emptyList(), base, now).ops)
    }

    @Test fun aChangeCalledOffOnTheWebIsCalledOffHere() {
        val here = side(rule("a", 3), pending = listOf(waiting("a", null, now + 3 * hour)))
        val asked = RuleBase(listOf(rule("a", 3)), mapOf("a" to RuleSync.REMOVED))
        assertEquals(listOf(RuleOp.Cancel("a")), RuleSync.plan(here, listOf(rule("a", 3)), emptyList(), asked, now).ops)
        // One the trader asked for on this phone is theirs, and stays.
        assertTrue(RuleSync.plan(here, listOf(rule("a", 3)), emptyList(), RuleBase(listOf(rule("a", 3))), now).ops.isEmpty())
    }

    @Test fun aChangeCalledOffHereIsCalledOffOnTheWeb() {
        val asked = RuleBase(listOf(rule("a", 3)), mapOf("a" to RuleSync.REMOVED))
        val p = RuleSync.plan(side(rule("a", 3)), listOf(rule("a", 3)), listOf(waiting("a", null, now + 3 * hour)), asked, now)
        assertTrue(p.ops.isEmpty() && p.push)
        assertEquals(JsonArray(emptyList()), p.pending)
        assertEquals(listOf("a"), ids(p.rules))
        // The same when the web has already carried it out.
        val done = RuleSync.plan(side(rule("a", 3)), emptyList(), emptyList(), asked, now)
        assertTrue(done.ops.isEmpty() && done.push && ids(done.rules) == listOf("a"))
    }

    @Test fun changedOnBothSidesKeepsTheRule() {
        val base = RuleBase(listOf(rule("a", 3)))
        assertEquals(listOf(RuleOp.Add(rule("a", 5))), RuleSync.plan(side(), listOf(rule("a", 5)), emptyList(), base, now).ops)
        val p = RuleSync.plan(side(rule("a", 4)), emptyList(), emptyList(), base, now)
        assertTrue(p.ops.isEmpty() && p.push && ids(p.rules) == listOf("a"))
    }

    @Test fun aBrokenBookIsAnErrorNotAnEmptyOne() {
        for (raw in listOf(null, JsonNull, JsonPrimitive("x"), JsonObject(emptyMap()), JsonArray(listOf(rule("a", 3), JsonPrimitive(1))), JsonArray(listOf(JsonObject(mapOf("id" to JsonPrimitive("a")))))))
            assertThrows(RuleSync.Unreadable::class.java) { RuleSync.rules(raw, "here") }
        assertThrows(RuleSync.Unreadable::class.java) { RuleSync.engineBook(JsonObject(mapOf("pending" to JsonArray(emptyList())))) }
        assertNull(RuleSync.changes(JsonPrimitive("later")))
    }

    // ---- a whole pass, against an engine that keeps the 24 hours ----

    private val engine = Engine()
    private val server = MockWebServer().apply { dispatcher = engine; start() }
    private val core = CoreClient(server.url("/").toString())
    @After fun stop() = server.shutdown()

    private inner class Engine : Dispatcher() {
        var rules = mutableListOf<JsonObject>()
        var pending = mutableListOf<JsonObject>()
        var settings = JsonObject(mapOf("lots" to JsonPrimitive(1)))
        var bookAnswer: MockResponse? = null
        var refuse = false
        /** From before it could take over what another device started. */
        var older = false
        val writes = mutableListOf<String>()
        private fun book() = JsonObject(mapOf("rules" to JsonArray(rules.map { JsonObject(mapOf("rule" to it, "text" to JsonPrimitive("t"))) }), "pending" to JsonArray(pending)))
        private fun ask(id: String, to: JsonObject?) {
            val at = rules.indexOfFirst { RuleSync.id(it) == id }
            pending.removeAll { RuleSync.id(it) == id }
            if (now - rules[at]["since_ms"].toString().toLong() < 24 * hour) { if (to == null) rules.removeAt(at) else rules[at] = to }
            else pending += waiting(id, to, now + 24 * hour)
        }
        override fun dispatch(request: RecordedRequest): MockResponse {
            val body = request.body.readUtf8(); val path = request.path!!; val id = path.substringAfterLast('/')
            fun sent(): JsonObject = Json.parseToJsonElement(body).jsonObject
            if (request.method != "GET") writes += "${request.method} $path"
            if (path.startsWith("/rulebook") && request.method != "GET" && refuse) return MockResponse().setResponseCode(400).setBody("""{"error":"invalid","detail":"no"}""")
            if (older && path.startsWith("/rulebook/synced/")) return MockResponse().setResponseCode(404)
            when {
                path == "/rulebook/synced/rules" -> rules += sent()
                path == "/rulebook/synced/changes" -> {
                    // As rulebook.rs adopt_change does it.
                    val c = sent(); val at = rules.indexOfFirst { RuleSync.id(it) == RuleSync.id(c) }; val to = c["to"] as? JsonObject
                    val asked = maxOf(c["requested_ms"].toString().toLong(), rules[at]["since_ms"].toString().toLong())
                    val end = maxOf(c["effective_ms"].toString().toLong(), asked + 24 * hour)
                    pending.removeAll { RuleSync.id(it) == RuleSync.id(c) }
                    if (end > now) pending += waiting(RuleSync.id(c), to, end)
                    else if (to == null) rules.removeAt(at) else rules[at] = JsonObject(to + ("since_ms" to JsonPrimitive(end)))
                }
                path == "/settings" && request.method == "PUT" -> settings = JsonObject(sent() - RuleSync.PENDING_KEY)
                path == "/settings" -> Unit
                path == "/rulebook" -> return bookAnswer ?: MockResponse().setBody(book().toString())
                path == "/rulebook/rules" -> rules += JsonObject(sent() + ("since_ms" to JsonPrimitive(now)))
                path.startsWith("/rulebook/rules/") -> ask(id, if (request.method == "DELETE") null else sent())
                path.startsWith("/rulebook/pending/") -> pending.removeAll { RuleSync.id(it) == id }
            }
            return MockResponse().setBody(if (path.startsWith("/rulebook")) book().toString() else settings.toString())
        }
    }
    private class Memory(override var version: Long = 0, override var settingsHash: String? = null, override var rules: RuleBase? = null) : AccountConfigPass.Memory {
        override fun settingsDone(version: Long, hash: String) { this.version = version; settingsHash = hash }
        override fun rulesDone(base: RuleBase) { rules = base }
    }
    private fun saved(version: Long, rules: JsonElement?, settings: JsonObject = engine.settings) =
        AccountConfigSnapshot(accountId = 1, version = version, settings = settings, rulebook = rules as? JsonArray)
    private var pushed: Pair<JsonObject, JsonArray>? = null
    private fun run(remote: AccountConfigSnapshot, kept: Memory) = runBlocking {
        AccountConfigPass.run(core, remote, kept, false, now) { base, s, r -> pushed = s to r; AccountConfigPutResult.Saved(remote.copy(version = base + 1, settings = s, rulebook = r)) }
    }

    @Test fun aRuleTakenOffOnTheWebWaitsItsDayHereAndDoesNotComeBack() {
        engine.rules += rule("a", 3)
        val kept = Memory(1, AccountConfigSync.fingerprint(engine.settings, JsonArray(emptyList())), RuleBase(listOf(rule("a", 3))))
        run(saved(2, JsonArray(emptyList())), kept)
        assertEquals(listOf("a"), engine.rules.map(RuleSync::id))
        assertEquals(1, engine.pending.size)
        // The next minute asks nothing more, and never sends the rule back to the web.
        engine.writes.clear()
        run(saved(2, JsonArray(emptyList())), kept)
        assertTrue(engine.writes.isEmpty())
        assertNull(pushed)
        // Its day over, the two are the same.
        engine.rules.clear(); engine.pending.clear()
        run(saved(2, JsonArray(emptyList())), kept)
        assertTrue(engine.writes.isEmpty() && pushed == null)
    }

    @Test fun aRuleLoosenedOnTheWebWaitsItsDayHereAndIsNotUndoneThere() {
        engine.rules += rule("a", 3)
        val kept = Memory(1, AccountConfigSync.fingerprint(engine.settings, JsonArray(emptyList())), RuleBase(listOf(rule("a", 3))))
        val web = saved(2, JsonArray(listOf(rule("a", 5))))
        run(web, kept); assertEquals(1, engine.pending.size)
        engine.writes.clear()
        repeat(3) { run(web, kept) }
        assertTrue(engine.writes.isEmpty()); assertNull(pushed)
        assertEquals("3", (engine.rules.single()["limit"] as JsonObject)["value"].toString())
        // Its day over here too.
        engine.rules[0] = rule("a", 5, now); engine.pending.clear()
        run(web, kept)
        assertTrue(engine.writes.isEmpty() && pushed == null)
    }

    @Test fun aRemovalCalledOffOnThisPhonePutsTheRuleBackOnTheWeb() {
        engine.rules += rule("a", 3)
        val kept = Memory(1, AccountConfigSync.fingerprint(engine.settings, JsonArray(emptyList())), RuleBase(listOf(rule("a", 3))))
        val web = saved(2, JsonArray(emptyList()))
        run(web, kept); assertNull(pushed)
        engine.pending.clear()
        run(web, kept)
        assertEquals(listOf("a"), pushed!!.second.map { RuleSync.id(it.jsonObject) })
    }

    @Test fun theWaitingListIsCarriedThroughASettingsPush() {
        engine.rules += rule("a", 3, since = now - hour)
        val c = waiting("a", null, now + 9 * hour)
        val kept = Memory(4, "another hash", RuleBase(listOf(rule("a", 3))))
        run(saved(4, JsonArray(listOf(rule("a", 3))), JsonObject(engine.settings + (RuleSync.PENDING_KEY to JsonArray(listOf(c))))), kept)
        assertEquals(JsonArray(listOf(c)), pushed!!.first[RuleSync.PENDING_KEY])
        assertEquals(1, pushed!!.second.size)
        // A list this app can't read goes back as it came.
        kept.settingsHash = "changed again"
        run(saved(5, JsonArray(listOf(rule("a", 3))), JsonObject(engine.settings + (RuleSync.PENDING_KEY to JsonPrimitive("later")))), kept)
        assertEquals(JsonPrimitive("later"), pushed!!.first[RuleSync.PENDING_KEY])
    }

    @Test fun aReadThatFailsChangesNothingOnEitherSide() {
        engine.rules += rule("a", 3)
        val kept = Memory(1, "h", RuleBase(listOf(rule("a", 3))))
        fun nothingDone() { assertTrue(engine.writes.isEmpty()); assertNull(pushed); assertEquals(1L, kept.version) }
        assertThrows(RuleSync.Unreadable::class.java) { run(saved(2, null), kept) }; nothingDone()
        assertThrows(RuleSync.Unreadable::class.java) { run(saved(2, JsonArray(listOf(JsonPrimitive("?")))), kept) }; nothingDone()
        engine.bookAnswer = MockResponse().setResponseCode(503).setBody("{}")
        assertThrows(CoreError::class.java) { run(saved(2, JsonArray(emptyList())), kept) }; nothingDone()
        engine.bookAnswer = MockResponse().setBody("""{"now_ms":1}""")
        assertThrows(RuleSync.Unreadable::class.java) { run(saved(2, JsonArray(emptyList())), kept) }; nothingDone()
    }

    @Test fun aRuleTheEngineRefusesIsNotLostFromTheSavedSetup() {
        engine.refuse = true
        val kept = Memory(1, AccountConfigSync.fingerprint(engine.settings, JsonArray(emptyList())), RuleBase(emptyList()))
        val remote = saved(2, JsonArray(listOf(rule("web", 3))))
        assertThrows(CoreError::class.java) { run(remote, kept) }
        assertNull(pushed)
        assertEquals(emptyList<JsonObject>(), kept.rules!!.rules)
        engine.refuse = false
        run(remote, kept)
        assertEquals(listOf("web"), engine.rules.map(RuleSync::id))
        assertNull(pushed)
    }

    private fun ready(vararg rules: JsonObject) = Memory(1, AccountConfigSync.fingerprint(engine.settings, JsonArray(emptyList())), RuleBase(rules.toList()))
    private fun withWait(c: JsonObject) = JsonObject(engine.settings + (RuleSync.PENDING_KEY to JsonArray(listOf(c))))

    @Test fun aRuleFromTheWebKeepsItsAge() {
        run(saved(2, JsonArray(listOf(rule("web", 3)))), ready())
        assertEquals(listOf("POST /rulebook/synced/rules"), engine.writes.filter { "/rulebook" in it })
        assertEquals(old.toString(), engine.rules.single()["since_ms"].toString())
    }

    @Test fun anOlderEngineIsAskedInTheOrdinaryWay() {
        engine.older = true
        run(saved(2, JsonArray(listOf(rule("web", 3)))), ready())
        assertEquals("POST /rulebook/rules", engine.writes.last())
        assertEquals(listOf("web"), engine.rules.map(RuleSync::id))
        // A change with a day served on the web still waits its day there.
        engine.rules = mutableListOf(rule("a", 3)); engine.writes.clear()
        run(saved(2, JsonArray(listOf(rule("a", 5, since = now - hour)))), ready(rule("a", 3)))
        assertEquals("PUT /rulebook/rules/a", engine.writes.last())
        assertEquals(1, engine.pending.size)
        // And a wait on a rule under a day old is not asked for, because it would be done at once.
        engine.rules = mutableListOf(rule("a", 3, since = now - hour)); engine.pending.clear(); engine.writes.clear()
        run(saved(2, JsonArray(listOf(rule("a", 3))), withWait(waiting("a", null, now + 9 * hour))), ready(rule("a", 3)))
        assertEquals(1, engine.rules.size)
        assertTrue(engine.pending.isEmpty() && engine.writes.none { it.startsWith("DELETE") })
    }

    @Test fun aWaitOnTheWebEndsHereAtTheSameMoment() {
        engine.rules += rule("a", 3)
        val kept = ready(rule("a", 3)); val c = waiting("a", null, now + 9 * hour)
        val web = saved(2, JsonArray(listOf(rule("a", 3))), withWait(c))
        run(web, kept)
        assertEquals((now + 9 * hour).toString(), engine.pending.single()["effective_ms"].toString())
        engine.writes.clear()
        repeat(2) { run(web, kept) }
        assertTrue(engine.writes.none { it.contains("/rulebook") })
        assertNull(pushed)
    }

    @Test fun aChangeServedOnTheWebIsInForceHereAtOnce() {
        engine.rules += rule("a", 3)
        val kept = ready(rule("a", 3)); val web = saved(2, JsonArray(listOf(rule("a", 5, since = now - hour))))
        run(web, kept)
        assertEquals("5", (engine.rules.single()["limit"] as JsonObject)["value"].toString())
        assertTrue(engine.pending.isEmpty())
        engine.writes.clear()
        run(web, kept)
        assertTrue(engine.writes.isEmpty() && pushed == null)
    }

    @Test fun rememberedAsItWasKept() {
        val b = RuleBase(listOf(rule("a", 3)), mapOf("a" to RuleSync.REMOVED))
        assertEquals(b, RuleBase.parse(b.json().toString()))
        assertEquals(1, b.json()["rules"]!!.jsonArray.size)
    }
}
