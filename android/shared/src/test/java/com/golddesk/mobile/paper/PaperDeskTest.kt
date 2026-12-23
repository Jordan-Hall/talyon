package com.golddesk.mobile.paper

import com.golddesk.mobile.data.AccountInUse
import com.golddesk.mobile.data.BrokerResult
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.hub.HubAuth
import com.golddesk.mobile.hub.HubClient
import com.golddesk.mobile.hub.MemoryTokenStore
import com.golddesk.mobile.hub.tokens
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class PaperDeskTest {
    private val b = Bench()
    @Before fun onPaper() { AccountInUse.switchTo("paper-phone:1") }
    @After fun back() { AccountInUse.switchTo(AccountInUse.MT5) }

    private fun send(c: JsonObject, id: String = java.util.UUID.randomUUID().toString(), on: Bench = b): BrokerResult = runBlocking { on.client.mutate(c, id) }
    private fun code(work: suspend () -> Any?): String = (runCatching { runBlocking { work() } }.exceptionOrNull() as? CoreError)?.error ?: "nothing thrown"
    private fun acted(op: JsonObject, ticket: Long, symbol: String, direction: String, volume: Double, entry: Double, sl: Double = 0.0, tp: Double = 0.0, login: Long = 1, id: String = "t"): JsonObject = buildJsonObject {
        put("mutation_id", id); put("ticket", ticket); put("operation", op)
        put("account", buildJsonObject { put("login", login); put("server", "Paper on this phone") })
        put("expected", buildJsonObject { put("symbol", symbol); put("direction", direction); put("volume", volume); put("entry", entry); put("sl", sl); put("tp", tp) })
    }

    @Test fun aTradeNeedsNoStopAndShowsAsOnAnyAccount() = runBlocking {
        val r = send(market()); assertTrue(r.error, r.ok)
        val s = b.client.state(); val p = s.positions.single()
        assertEquals(r.position, p.ticket); assertEquals(0.0, p.sl, 0.0); assertEquals(0.0, p.tp, 0.0)
        assertEquals("the order's mark is never shown", "", p.comment)
        assertEquals(1L, s.login); assertEquals("Paper on this phone", s.server); assertEquals("demo", s.accountMode)
        assertNotNull(s.specs["XAUUSD"]); assertNotNull(s.quotes["XAUUSD"])
    }

    @Test fun waitingOrdersArePlacedMovedAndCancelled() = runBlocking {
        for ((kind, price) in listOf("buy_limit" to 3990.0, "buy_stop" to 4010.0, "sell_limit" to 4010.0, "sell_stop" to 3990.0)) assertTrue(kind, send(pending(kind, price)).ok)
        val s = b.client.state()
        assertEquals(setOf("buy_limit", "buy_stop", "sell_limit", "sell_stop"), s.orders.map { it.kind }.toSet())
        val o = s.orders.first { it.kind == "buy_limit" }
        assertTrue(send(change("modify_order", o.ticket, mapOf("price" to 3985.0, "sl" to 3980.0, "tp" to 0.0))).ok)
        assertEquals(3985.0 to 3980.0, b.client.state().orders.first { it.ticket == o.ticket }.let { it.price to it.sl })
        assertTrue(send(change("cancel_order", o.ticket)).ok)
        assertFalse("already gone", send(change("cancel_order", o.ticket)).ok)
        assertEquals(3, b.client.state().orders.size)
    }

    @Test fun aLimitTheMarketCrossedIsNotTurnedIntoAStop() {
        val r = send(pending("buy_limit", 4010.0))
        assertFalse(r.ok); assertTrue(r.error, "buy stop now" in r.error); assertTrue(b.book.done.isEmpty())
    }

    @Test fun whatPaperCannotHoldIsSaid() {
        assertFalse(send(pending("buy_stop_limit", 4010.0)).ok)
        val timed = send(JsonObject(pending("buy_limit", 3990.0) + ("expiry" to kotlinx.serialization.json.JsonPrimitive(1_900_000_000L))))
        assertTrue(timed.error, "end time" in timed.error)
        val none = send(market(symbol = "BTCUSD")); assertTrue(none.error, "no live price for BTCUSD" in none.error)
        assertTrue(b.book.done.isEmpty())
    }

    @Test fun aStopOnTheWrongSideIsRefused() {
        val r = send(market(sl = 4010.0)); assertFalse(r.ok); assertTrue(b.book.account().positions.isEmpty())
    }

    @Test fun theSameOrderIsNeverPlacedTwice() {
        val first = send(market(), "same"); val again = send(market(), "same")
        assertEquals(first, again); assertEquals(listOf("place"), b.book.done)
        // Nor after the app was closed and opened.
        val later = runBlocking { CoreClient("http://127.0.0.1:1", desk = b.desk()).mutate(market(), "same") }
        assertEquals(first, later); assertEquals(1, b.book.account().positions.size)
        val other = send(market(volume = 0.2), "same"); assertFalse(other.ok); assertEquals(1, b.book.account().positions.size)
    }

    @Test fun aLostAnswerIsLookedUpAndNotSentAgain() {
        b.book.after = { throw java.io.IOException("lost") }
        val r = send(market(), "lost"); assertTrue(r.ok); assertEquals(b.book.account().positions.single().id, r.position)
        val w = send(pending("buy_limit", 3990.0), "lost2"); assertTrue(w.ok); assertEquals(PaperDesk.ORDERS + b.book.account().orders.single().id, w.order)
        assertTrue(send(change("close_position", r.position!!, mapOf("volume" to 0.04)), "lost3").ok)
        assertEquals(0.06, b.book.account().positions.single().volume, 1e-9)
        assertTrue(send(change("close_position", r.position!!), "lost4").ok)
        assertEquals(listOf("place", "place", "close", "close"), b.book.done)
    }

    @Test fun anOrderThatNeverArrivedIsInDoubtFirstAndThenSaidNotToHave() {
        b.book.before = { throw java.io.IOException("no way out") }
        assertEquals("uncertain", code { b.client.mutate(market(), "x") })
        b.book.before = {}
        assertEquals("still in doubt, and not sent again", "uncertain", code { b.client.mutate(market(), "x") })
        b.later = PaperDesk.SETTLED_MS + 1_000
        val r = send(market(), "x"); assertFalse(r.ok); assertTrue(r.error, "never reached" in r.error)
        assertTrue(b.book.done.isEmpty())
    }

    @Test fun anAccountThatDoesNotAnswerGetsNothing() {
        b.book.beforeRead = { throw java.io.IOException("down") }
        val r = send(market()); assertFalse(r.ok); assertTrue(r.error, "nothing was sent" in r.error); assertTrue(b.book.done.isEmpty())
    }

    @Test fun partCloseCloseAndTheHistoryAgree() = runBlocking {
        val id = send(market(volume = 0.03)).position!!
        b.book.quotes = listOf(gold(4010.0))
        assertTrue(send(change("close_position", id, mapOf("volume" to 0.01))).ok)
        assertEquals(0.02, b.client.state().positions.single().volume, 1e-9)
        assertFalse("less than the smallest size would be left", send(change("close_position", id, mapOf("volume" to 0.015))).ok)
        assertFalse(send(change("close_position", id, mapOf("volume" to 0.5))).ok)
        assertTrue(send(change("close_position", id)).ok)
        val deals = b.client.deals(0, Long.MAX_VALUE / 2)
        assertEquals(1, deals.count { it.entry == "in" }); assertEquals(2, deals.count { it.entry == "out" })
        assertEquals("one trade, in parts", 1, deals.map { it.positionId }.toSet().size)
        assertEquals(b.book.account().balance - 10_000.0, deals.sumOf { it.net }, 0.01)
    }

    @Test fun tradesListActionsGoToThisAccountAsItWasSeen() = runBlocking {
        val id = send(market()).position!!; val entry = b.book.account().positions.single().entryPrice
        b.book.quotes = listOf(gold(4020.0))
        fun op(a: String, vararg n: Pair<String, Double>) = buildJsonObject { put("action", a); n.forEach { (k, v) -> put(k, v) } }
        assertEquals(AccountInUse.REFUSED, code { b.client.manageTrade(acted(op("close"), id, "XAUUSD", "buy", 0.1, entry, login = 2)) })
        assertEquals("the trade is not as it was seen", "review_required", code { b.client.manageTrade(acted(op("close"), id, "XAUUSD", "buy", 0.2, entry)) })
        assertTrue(b.client.manageTrade(acted(op("breakeven", "price" to entry), id, "XAUUSD", "buy", 0.1, entry, id = "be")).ok)
        assertEquals(entry, b.book.account().positions.single().sl, 1e-9)
        assertTrue(b.client.manageTrade(acted(op("partial", "volume" to 0.05), id, "XAUUSD", "buy", 0.1, entry, sl = entry, id = "half")).ok)
        // Asked again it is the same half, not another one.
        assertTrue(b.client.manageTrade(acted(op("partial", "volume" to 0.05), id, "XAUUSD", "buy", 0.1, entry, sl = entry, id = "half")).ok)
        assertEquals(0.05, b.book.account().positions.single().volume, 1e-9)
        assertTrue(b.client.manageTrade(acted(op("close"), id, "XAUUSD", "buy", 0.05, entry, sl = entry, id = "c")).ok)
        assertTrue(b.book.account().positions.isEmpty())
    }

    @Test fun whatIsNotOnPaperIsRefusedAndNeverPassedOn() {
        val engine = MockWebServer().apply { start() }
        try {
            val withEngine = Bench(engine = CoreClient(engine.url("/").toString()), names = listOf("XAUUSD.r"))
            for ((method, path) in listOf("POST" to "/arm", "POST" to "/signals/take", "PUT" to "/settings", "POST" to "/positions/1/trail", "DELETE" to "/rulebook/x", "POST" to "/execution/preview", "GET" to "/journal"))
                assertEquals("$method $path", "not_on_paper", code { withEngine.desk.answer(method, path, "{}") })
            assertEquals(0, engine.requestCount)
            // What only reads is asked under the broker's name and given back under this account's.
            engine.enqueue(MockResponse().setBody("""[{"id":"a","symbol":"XAUUSD.r"}]"""))
            assertEquals("""[{"id":"a","symbol":"XAUUSD"}]""", runBlocking { withEngine.desk.answer("GET", "/drawings?symbol=XAUUSD", null) })
            assertEquals("/drawings?symbol=XAUUSD.r", engine.takeRequest().path)
        } finally { engine.shutdown() }
    }

    @Test fun linesAreKeptOnThePhoneWithNoEngine() = runBlocking {
        val made = b.desk.answer("POST", "/drawings", """{"symbol":"XAUUSD","kind":"line"}""")
        assertTrue("\"id\"" in made)
        assertEquals("[$made]", b.desk.answer("GET", "/drawings?symbol=XAUUSD", null))
        assertEquals("[]", b.desk.answer("GET", "/drawings?symbol=BTCUSD", null))
    }

    @Test fun aRuleThatSaysSoClosesATradeAndSaysIt() = runBlocking {
        send(market())
        b.sources.mt5 = { listOf(rule("losses_day", "max", 0, action = "\"close_trades\"", then = """[{"after":null,"same_day":true,"action":"stop_for_day"}]""")) }
        val said = b.desk.events().first { it.type == "warning" }
        assertTrue("$said", "Closed XAUUSD on Paper 10k" in said.toString()); assertTrue(b.book.account().positions.isEmpty())
    }

    @Test fun closingRulesThatCannotBeReadAreSaidOnce() = runBlocking {
        send(market()); var reads = 0
        b.sources.mt5 = { reads++; throw com.golddesk.mobile.hub.RuleSync.Unreadable("down") }
        val said = mutableListOf<String>()
        b.desk.events().first { e -> if (e.type == "warning") said += e.data.toString(); reads >= 4 }
        assertEquals("$said", 1, said.size); assertTrue(said.single(), "can't be read" in said.single() && "Paper 10k" in said.single())
        assertEquals("nothing is closed on a guess", 1, b.book.account().positions.size)
        // Read again in between, it is said anew.
        b.sources.mt5 = { reads++; if (reads < 8) emptyList() else throw com.golddesk.mobile.hub.RuleSync.Unreadable("down") }
        assertTrue("can't be read" in b.desk.events().first { it.type == "warning" }.data.toString()); assertTrue(reads >= 8)
    }

    @Test fun theHubsNoIsANoAndItsSilenceIsNot() = runBlocking {
        val hub = MockWebServer().apply { start() }
        try {
            val book = HubPaperBook(HubClient(hub.url("/").toString(), HubAuth(MemoryTokenStore(), { error("no refresh") }).apply { accept(tokens("a1"), "tmt") }), 12)
            assertEquals("paper-hub:12", book.key)
            hub.enqueue(MockResponse().setBody("""{"ok":true,"result":{"order_id":5,"price":3990.0}}"""))
            assertEquals(PaperMade(5, true, 3990.0), book.place("XAUUSD", true, 0.1, 0.0, 0.0, 3990.0, "~x", "order-0001"))
            val sent = hub.takeRequest(); val body = sent.body.readUtf8()
            assertTrue(sent.path!!, sent.path!!.startsWith("/v1/paper/accounts/12/")); assertTrue(body, "\"client_mutation_id\":\"order-0001\"" in body && "\"price\":3990.0" in body && "\"sl\":0.0" in body)
            hub.enqueue(MockResponse().setResponseCode(422).setBody("""{"error":"Not enough margin."}"""))
            assertTrue(runCatching { book.place("XAUUSD", true, 0.1, 0.0, 0.0, null, "", "a b") }.exceptionOrNull() is PaperRefused)
            hub.takeRequest().body.readUtf8().let { assertFalse("price" in it); assertTrue("one the hub takes, the same each time: $it", Regex("\"client_mutation_id\":\"p-[0-9a-f]{32}\"").containsMatchIn(it)) }
            hub.enqueue(MockResponse().setResponseCode(401).setBody("""{"error":"signed out"}"""))
            val out = runCatching { book.cancelOrder(5) }.exceptionOrNull(); assertTrue("$out", out != null && out !is PaperRefused)
            while (hub.takeRequest(200, java.util.concurrent.TimeUnit.MILLISECONDS) != null) Unit
            hub.enqueue(MockResponse().setResponseCode(500).setBody("""{"error":"busy"}"""))
            val lost = runCatching { book.cancelOrder(5) }.exceptionOrNull(); assertTrue("$lost", lost != null && lost !is PaperRefused)
            assertEquals("DELETE /v1/paper/accounts/12/orders/5", hub.takeRequest().let { "${it.method} ${it.path}" })
            hub.enqueue(MockResponse().setBody("""{"ok":true}""")); book.editOrder(5, 3991.0, 0.0, 0.0)
            assertEquals("PATCH", hub.takeRequest().method)
        } finally { hub.shutdown() }
    }

    @Test fun marksAndNames() {
        assertEquals("mine", Tag.off("mine ${Tag.of("a")}")); assertEquals("a ~b", Tag.off("a ~b"))
        assertEquals("XAUUSD", PaperSymbols.match("GOLD.r", listOf("BTCUSD", "XAUUSD")))
        assertEquals("XAUUSD.r", PaperSymbols.match("XAUUSD", listOf("XAUUSD.r", "XAUEUR")))
        assertNull(PaperSymbols.match("EURUSD", listOf("XAUUSD", "GBPUSD")))
    }
}
