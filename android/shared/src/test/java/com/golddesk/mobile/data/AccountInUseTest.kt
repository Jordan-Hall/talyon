package com.golddesk.mobile.data

import com.golddesk.mobile.paper.Bench
import com.golddesk.mobile.paper.Gate
import com.golddesk.mobile.paper.market
import com.golddesk.mobile.paper.pending
import com.golddesk.mobile.ui.AnonymousPaperStore
import com.golddesk.mobile.ui.PaperForm
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** An order drawn for one account can never reach another: checked at the moment it is sent. */
class AccountInUseTest {
    private val server = MockWebServer()
    private val seen = CopyOnWriteArrayList<String>()
    @Volatile private var onState: () -> Unit = {}
    @Volatile private var onOrder: () -> Unit = {}

    @Before fun up() {
        AccountInUse.switchTo(AccountInUse.MT5)
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                seen += "${request.method} ${request.path}"
                fun ok(body: String) = MockResponse().setHeader("content-type", "application/json").setBody(body)
                return if (request.path == "/state") { onState(); ok("""{"login":5,"server":"Broker-Demo","engine":{"transport_up":true}}""") } else { onOrder(); ok("""{"ok":true,"position":77}""") }
            }
        }
        server.start()
    }
    @After fun down() { server.shutdown(); AccountInUse.end(); assertTrue(AccountInUse.switchTo(AccountInUse.MT5)) }

    private fun mt5() = CoreClient(server.url("/").toString(), "", TradingAccount("a", "Live", mtLogin = 5, mtServer = "Broker-Demo"), byHandFor = AccountInUse.MT5)
    private fun refused(work: suspend () -> Unit) {
        val e = runCatching { runBlocking { work() } }.exceptionOrNull()
        assertTrue("$e", e is CoreError && e.error == AccountInUse.REFUSED)
    }
    private fun orders() = seen.filter { !it.startsWith("GET") }

    @Test fun mt5GetsItsOwnOrder() = runBlocking {
        assertTrue(mt5().placeByHand(market()).ok)
        assertEquals(listOf("POST /one-click"), orders())
    }

    @Test fun nothingReachesMt5WhileAPaperAccountIsInUse() {
        assertTrue(AccountInUse.switchTo("paper-phone:1"))
        val c = mt5()
        for (work in listOf<suspend () -> Unit>({ c.placeByHand(market()) }, { c.mutate(market(sl = 3990.0)) }, { c.oneClick(market()) }, { c.manageTrade(buildJsonObject { put("ticket", 1) }) },
            { c.ordersBatch("cancel_all_pending") }, { c.mergeTrades(listOf(1, 2)) }, { c.splitTrades(listOf(1, 2)) })) refused(work)
        assertEquals(emptyList<String>(), orders())
    }

    @Test fun switchingBetweenTheTapAndTheSendStopsTheOrder() {
        // The order was allowed when it was tapped. The account changes while the engine is still being asked who it is.
        onState = { assertTrue(AccountInUse.switchTo("paper-phone:1")) }
        refused { mt5().placeByHand(market(sl = 3990.0)) }
        assertEquals("it asked, and then sent nothing", listOf("GET /state"), seen.toList())
    }

    @Test fun nothingReachesAPaperAccountThatIsNotInUse() {
        val store = AnonymousPaperStore(com.golddesk.mobile.paper.MemoryPrefs())
        store.create(PaperForm(name = "Second"), emptyList())
        val one = Bench(store = store, id = 1); val two = Bench(store = store, id = 2)
        refused { one.client.placeByHand(market()) }
        assertTrue(AccountInUse.switchTo("paper-phone:2"))
        refused { one.client.placeByHand(market()) }
        refused { one.client.placeByHand(pending("buy_limit", 3990.0)) }
        refused { one.client.ordersBatch("emergency_flatten_and_disarm") }
        assertTrue(runBlocking { two.client.placeByHand(market()) }.ok)
        assertEquals(listOf(0, 1), store.list(one.book.quotes).map { it.positions.size })
        assertEquals(emptyList<String>(), one.book.done)
    }

    @Test fun aPaperOrderNeverTouchesTheEngine() = runBlocking {
        val b = Bench(engine = mt5()); AccountInUse.switchTo("paper-phone:1")
        assertTrue(b.client.placeByHand(market()).ok)
        val w = b.client.placeByHand(pending("buy_limit", 3990.0)); assertTrue(w.ok)
        b.client.ordersBatch("emergency_flatten_and_disarm")
        assertEquals(emptyList<String>(), seen.toList())
        assertEquals(listOf("place", "place", "cancelOrder", "close"), b.book.done)
    }

    @Test fun theAccountStaysWhileAnOrderIsOut() = runBlocking {
        val arrived = CompletableDeferred<Unit>(); val answer = CountDownLatch(1)
        onOrder = { arrived.complete(Unit); answer.await(10, TimeUnit.SECONDS) }
        val out = async(Dispatchers.IO) { mt5().placeByHand(market()) }
        arrived.await()
        assertFalse(AccountInUse.switchTo("paper-phone:1")); assertEquals(AccountInUse.MT5, AccountInUse.key)
        answer.countDown(); assertTrue(out.await().ok)
        assertTrue(AccountInUse.switchTo("paper-phone:1"))

        val b = Bench(); val gate = Gate(); b.book.before = { gate.pass() }
        val paper = async(Dispatchers.IO) { b.client.placeByHand(market()) }
        gate.reached.await()
        assertFalse(AccountInUse.switchTo(AccountInUse.MT5))
        gate.open.complete(Unit); assertTrue(paper.await().ok)
        assertTrue(AccountInUse.switchTo(AccountInUse.MT5))
    }

    @Test fun aRefusedOrFailedOrderLetsGoOfTheAccount() {
        onOrder = { error("down") }
        runCatching { runBlocking { mt5().placeByHand(market()) } }
        assertTrue(AccountInUse.switchTo("paper-phone:1"))
        refused { mt5().placeByHand(market()) }
        assertTrue(AccountInUse.switchTo("paper-phone:9"))
    }

    @Test fun onlyWhatAPersonSendsIsHeldToTheScreen() {
        for (p in listOf("/mutate", "/one-click", "/execution/trade-action", "/orders/batch", "/positions/5/trail", "/trade-groups", "/trade-groups/split")) assertTrue(p, AccountInUse.byHand("POST", p))
        for (p in listOf("/arm", "/positions/trail-preview", "/watch", "/drawings", "/signals/take")) assertFalse(p, AccountInUse.byHand("POST", p))
        assertFalse(AccountInUse.byHand("GET", "/orders/batch"))
        // The background has no screen: signals and strategies stay with MT5 whatever is on the chart.
        AccountInUse.switchTo("paper-phone:1")
        assertTrue(runBlocking { CoreClient(server.url("/").toString()).mutate(market()) }.ok)
    }

    @Test fun askingAgainFromAnotherAccountSaysNothingAboutTheOrder() {
        val e = CoreError(409, AccountInUse.REFUSED, "Nothing was sent.")
        assertTrue(SendState.of(e) is SendState.Refused)
        assertTrue(SendState.of(e, askedAgain = true) is SendState.Unknown)
        assertEquals("Done on your paper account", SendState.Confirmed(7, 1.0).words(paper = true))
        assertTrue("broker" !in SendState.Unknown("").words(paper = true) && "broker" !in SendState.Sending.words(paper = true))
    }
}
