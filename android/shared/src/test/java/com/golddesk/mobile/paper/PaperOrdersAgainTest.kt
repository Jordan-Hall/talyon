package com.golddesk.mobile.paper

import com.golddesk.mobile.data.AccountInUse
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.hub.RuleSync
import com.golddesk.mobile.ui.PaperLogic
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** A paper order whose answer was lost, a trade turned round, and how far back an account's trades go. */
class PaperOrdersAgainTest {
    private val b = Bench()
    private val lost = java.io.IOException("lost")
    @Before fun onPaper() { AccountInUse.switchTo("paper-phone:1") }
    @After fun back() { AccountInUse.switchTo(AccountInUse.MT5) }

    /** Straight to the desk: the client asks again by itself. */
    private fun send(c: JsonObject, id: String = "intent-0001"): String = runBlocking {
        try { b.desk.answer("POST", "/mutate", kotlinx.serialization.json.buildJsonObject { put("client_mutation_id", kotlinx.serialization.json.JsonPrimitive(id)); put("command", c) }.toString()) }
        catch (e: CoreError) { e.error }
    }
    private fun flip(ticket: Long): JsonObject = runBlocking { b.client.flipPosition(ticket) }
    private fun JsonObject.word(k: String) = this[k]?.jsonPrimitive?.content.orEmpty()

    @Test fun anOrderThatNeverArrivedGoesAgainUnderItsOwnNumber() {
        b.book.numbered = true; var fails = 1
        b.book.before = { if (fails-- > 0) throw lost }
        val r = send(market()); assertTrue(r, "\"ok\":true" in r)
        assertEquals(listOf("intent-0001", "intent-0001"), b.book.sent)
        assertEquals(1, b.book.account().positions.size)
    }

    @Test fun oneThatDidArriveIsNotPlacedAgain() {
        b.book.numbered = true; var fails = 1
        b.book.after = { if (fails-- > 0) throw lost }
        val r = send(market()); assertTrue(r, "\"ok\":true" in r)
        assertEquals("found by its mark", 1, b.book.sent.size); assertEquals(1, b.book.account().positions.size)
        // Asked about later, it is the same answer.
        assertEquals(r, send(market())); assertEquals(1, b.book.account().positions.size)
    }

    @Test fun anAccountThatDoesNotKnowOrdersByNumberIsNotAskedAgain() {
        b.book.before = { throw lost }
        assertEquals("uncertain", send(market())); assertEquals(1, b.book.sent.size)
    }

    @Test fun itIsAskedTwiceMoreAtMostAndNotAfterALongWait() {
        b.book.numbered = true; b.book.before = { throw lost }
        assertEquals("uncertain", send(market())); assertEquals(3, b.book.sent.size)
        b.waits = { b.later += PaperDesk.AGAIN_MS + 1_000 }
        assertEquals("uncertain", send(market(), "intent-0002")); assertEquals(4, b.book.sent.size)
    }

    @Test fun theDoubtCountsFromTheLastTimeItWasSent() {
        b.book.numbered = true; b.book.before = { throw lost }
        b.waits = { b.later += 10_000 }
        send(market())
        b.later += PaperDesk.SETTLED_MS - 5_000
        assertEquals("over a minute and a half since the first, not since the last", "uncertain", send(market()))
        b.later += 6_000
        assertTrue("never reached" in send(market())); assertEquals(3, b.book.sent.size)
    }

    @Test fun aLimitThePriceHasPassedIsNotSentAgain() {
        b.book.numbered = true; b.book.before = { throw lost }
        b.waits = { b.book.quotes = listOf(gold(3980.0)) }
        assertEquals("uncertain", send(pending("buy_limit", 3990.0))); assertEquals("it would be a stop now", 1, b.book.sent.size)
    }

    @Test fun aRuleBrokenMeanwhileStopsTheSecondTry() {
        b.book.numbered = true; b.book.before = { throw lost }
        b.waits = { b.sources.mt5 = { listOf(NEEDS_STOP) } }
        assertEquals("uncertain", send(market())); assertEquals(1, b.book.sent.size)
    }

    @Test fun reverseClosesThenOpensTheSameSizeTheOtherWayWithNoLevels() {
        send(market(volume = 0.3, sl = 3990.0, tp = 4020.0))
        val r = flip(b.book.account().positions.single().id)
        assertEquals("$r", "true", r.word("ok"))
        val p = b.book.account().positions.single()
        assertEquals("sell", p.side.lowercase()); assertEquals(0.3, p.volume, 1e-9); assertEquals(0.0, p.sl, 0.0); assertEquals(0.0, p.tp, 0.0)
        assertEquals(1, b.book.account().recentTrades.size)
    }

    @Test fun anUnansweredCloseOpensNothingEvenWhenTheTradeIsGone() {
        send(market()); val id = b.book.account().positions.single().id
        b.book.after = { throw lost }
        val r = flip(id)
        assertEquals("false", r.word("ok")); assertTrue("$r", "nothing was opened" in r.word("detail"))
        assertTrue(b.book.account().positions.isEmpty()); assertEquals(listOf("place", "close"), b.book.done)
    }

    @Test fun aRefusedCloseChangesNothing() {
        send(market()); val id = b.book.account().positions.single().id
        b.book.before = { throw PaperRefused("Closed for the weekend.") }
        assertTrue("Nothing was changed. Closed for the weekend." in flip(id).word("detail")); assertEquals(1, b.book.account().positions.size)
    }

    @Test fun aRuleAgainstTheOtherWayIsSaidBeforeAnythingCloses() {
        send(market(sl = 3990.0)); val id = b.book.account().positions.single().id
        b.sources.mt5 = { listOf(NEEDS_STOP) }
        val said = flip(id).word("detail")
        assertTrue(said, "Nothing was changed" in said); assertEquals(id, b.book.account().positions.single().id)
    }

    @Test fun theNewTradeNotOpenedIsSaidAndNotTriedTwice() {
        send(market()); val id = b.book.account().positions.single().id
        b.book.after = { b.book.before = { throw PaperRefused("Not enough margin.") } }
        val said = flip(id).word("detail")
        assertTrue(said, "The trade was closed. The other way was not opened: Not enough margin." == said); assertTrue(b.book.account().positions.isEmpty())
        assertTrue("no longer open" in flip(id).word("detail"))
    }

    @Test fun howFarBackTradesGoIsTheAccountsOwnWord() {
        val account = """{"accounts":[{"id":1,"balance":1,"starting_balance":1,"equity":1%s}],"symbols":[]}"""
        assertEquals(7L, PaperLogic.parseList(account.format(",\"trades_since_ms\":7")).first.single().tradesSinceMs)
        assertNull(PaperLogic.parseList(account.format("")).first.single().tradesSinceMs)
        repeat(2) { send(market(), "intent-1$it"); runBlocking { b.book.close(b.book.account().positions.single().id, 100.0, "x") } }
        val look = runBlocking { b.book.read() }; val now = System.currentTimeMillis()
        val limit = RuleOrder("XAUUSD", true, 0.1, 4000.2, 0.0, 0.0)
        b.sources.mt5 = { listOf(rule("trades_day", "max", 50)) }
        fun says(since: Long?, trades: Int): String? = runBlocking {
            val t = look.account.recentTrades.first()
            b.rules.entry(limit, look.copy(account = look.account.copy(tradesSinceMs = since, recentTrades = List(trades) { t })), emptyList(), null)
        }
        // A full list that says it goes back far enough does; a short one that says it doesn't, doesn't.
        assertNull(says(0, 200)); assertNull(says(null, 2))
        assertTrue(says(now + 1, 2)!!, "does not list all of today's trades" in says(now + 1, 2)!!)
        assertTrue("last 200 trades" in says(null, 200)!!)
    }

    @Test fun rulesThatCannotBeReadStopTheOrder() {
        b.book.own = { throw RuleSync.Unreadable("This paper account's own rules could not be read.") }
        val r = send(market()); assertTrue(r, "could not be read" in r && "\"ok\":false" in r); assertTrue(b.book.sent.isEmpty())
        assertFalse("ok\":true" in r)
    }
}
