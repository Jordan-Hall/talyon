package com.golddesk.mobile.hub

import com.golddesk.mobile.data.CoreDeal
import com.golddesk.mobile.ui.ChannelRef
import com.golddesk.mobile.ui.aggregateTrades
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class JournalSyncTest {
    private val channels = listOf(ChannelRef(-100, "Source VIP"))

    private fun deal(pos: Long, entry: String, time: Long, price: Double, volume: Double, profit: Double = 0.0, comment: String = "", side: String = "buy") =
        CoreDeal(ticket = pos * 10 + time % 7, positionId = pos, symbol = "XAUUSD", side = side, entry = entry, volume = volume, price = price, profit = profit, commission = -0.35, time = time, comment = comment)

    private val deals = listOf(
        deal(900003, "in", 1_789_300_000, 2630.0, 0.2, comment = "Source VIP 4190"),
        deal(900003, "out", 1_789_310_000, 2640.0, 0.2, profit = 7.9, comment = "[tp 2640.00]", side = "sell"),
        deal(900004, "in", 1_789_320_000, 2650.0, 0.1, comment = "mobile"),
        deal(900004, "out", 1_789_330_000, 2645.0, 0.1, profit = -5.0, side = "sell"),
    )

    @Test
    fun aClosedPositionBecomesOneTradeKeyedByItsPositionWithMillisecondTimes() {
        val trades = aggregateTrades(deals).mapNotNull { JournalSync.toSync(it, channels) }.sortedBy { it.ticket }
        assertEquals(listOf(900003L, 900004L), trades.map { it.ticket })
        val first = trades[0]
        assertEquals(1_789_300_000_000L, first.openedMs)
        assertEquals(1_789_310_000_000L, first.closedMs)
        assertEquals("buy", first.side)
        assertEquals(0.2, first.lots, 1e-9)
        // Net of commission: 7.90 − 0.35 − 0.35.
        assertEquals(7.2, first.profit!!, 1e-9)
        assertEquals("Source VIP", first.origin)
        assertEquals("manual", trades[1].origin)
    }

    @Test
    fun aSecondRunWithNothingNewSendsNothingAndAChangedTradeGoesAgain() {
        val trades = aggregateTrades(deals).mapNotNull { JournalSync.toSync(it, channels) }
        val sent = trades.associate { it.ticket to JournalSync.fingerprint(it) }
        assertTrue(JournalSync.changed(trades, sent).isEmpty())
        // The stored form survives a round trip.
        assertEquals(sent, JournalSync.decodeSent(JournalSync.encodeSent(sent)))
        // The P/L moved: only that trade goes again, under the same ticket.
        val moved = trades.map { if (it.ticket == 900004L) it.copy(profit = -6.0) else it }
        assertEquals(listOf(900004L), JournalSync.changed(moved, sent).map { it.ticket })
        // The same ticket twice is sent once.
        assertEquals(1, JournalSync.changed(listOf(trades[0], trades[0]), emptyMap()).size)
    }

    @Test
    fun batchesHoldAtMostFiveHundredOldestFirst() {
        val many = (1..1203L).map { SyncTrade(ticket = it, symbol = "XAUUSD", side = "buy", lots = 0.01, openedMs = 1_000L * (2000 - it), closedMs = 1_000L * (3000 - it)) }
        val batches = JournalSync.batches(many)
        assertEquals(listOf(500, 500, 203), batches.map { it.size })
        assertEquals(1203L, batches[0][0].ticket)
        assertEquals(many.size, batches.flatten().map { it.ticket }.toSet().size)
        assertTrue(JournalSync.batches(emptyList()).isEmpty())
    }

    @Test
    fun commentsAreCleanedAndCutSoOneTradeCannotSpoilTheBatch() {
        assertEquals("abc", JournalSync.clean("‮a\u0007b‏c\n", 200))
        assertEquals(200, JournalSync.clean("x".repeat(500), 200).length)
        val odd = aggregateTrades(listOf(
            deal(7, "in", 10, 1.0, 1.0, comment = "‮" + "y".repeat(300)),
            deal(7, "out", 20, 2.0, 1.0),
        )).single()
        val t = JournalSync.toSync(odd, channels)!!
        assertEquals(200, t.comment.length)
        assertFalse(t.comment.contains('‮'))
        assertNull(JournalSync.toSync(odd.copy(positionId = 0), channels))
        assertNull(JournalSync.toSync(odd.copy(side = "balance"), channels))
    }

    // ---- over the wire --------------------------------------------------------------------

    private val server = MockWebServer()
    @Before fun up() = server.start()
    @After fun down() = server.shutdown()

    private fun community(): Community {
        val base = server.url("/").toString()
        val refresher = HubClient(base)
        val auth = HubAuth(MemoryTokenStore(), { refresher.refresh(it) })
        auth.accept(tokens("a1"), "tmt")
        return Community(HubClient(base, auth))
    }

    private fun json(body: String, code: Int = 200) = MockResponse().setResponseCode(code).setHeader("content-type", "application/json").setBody(body)

    @Test
    fun syncSendsTheAccountAndTheTradesAsTheHubTakesThem() = runBlocking {
        server.enqueue(json("""{"created":1,"updated":0,"unchanged":0,"entries":[{"ticket":900003,"id":41}]}"""))
        val trade = aggregateTrades(deals).mapNotNull { JournalSync.toSync(it, channels) }.first { it.ticket == 900003L }
        val result = community().sync(5001, listOf(trade))
        assertEquals(1, result.created)
        val req = server.takeRequest()
        assertEquals("POST", req.method)
        assertEquals("/v1/me/journal/sync", req.path)
        val body = HubJson.parseToJsonElement(req.body.readUtf8()).jsonObject
        assertEquals(setOf("account", "trades"), body.keys)
        assertEquals("5001", body["account"]!!.jsonPrimitive.content)
        val sent = body["trades"]!!.jsonArray.single().jsonObject
        assertEquals("900003", sent["ticket"]!!.jsonPrimitive.content)
        assertEquals("1789300000000", sent["opened_ms"]!!.jsonPrimitive.content)
        // Only fields the hub knows: it refuses any other.
        val known = setOf("ticket", "symbol", "side", "lots", "open_price", "close_price", "stop_loss", "take_profit", "opened_ms", "closed_ms", "profit", "comment", "origin", "deals", "open_comment")
        assertTrue(sent.keys.toString(), known.containsAll(sent.keys))
        assertEquals("Source VIP 4190", sent["open_comment"]!!.jsonPrimitive.content)
        val first = sent["deals"]!!.jsonArray.first().jsonObject
        assertEquals(setOf("time_ms", "volume", "price", "type", "comment"), first.keys)
        assertEquals("1789300000000", first["time_ms"]!!.jsonPrimitive.content)
    }

    @Test
    fun aPositionClosedInPartsSendsItsDealsAsInPartialAndOut() {
        val parts = aggregateTrades(listOf(
            deal(5, "in", 1_789_300_000, 2630.0, 0.3, comment = "Source VIP 4190"),
            deal(5, "out", 1_789_300_600, 2635.0, 0.1, comment = "", side = "sell"),
            deal(5, "out", 1_789_301_200, 2640.0, 0.2, comment = "[tp 2640.00]", side = "sell"),
            deal(5, "in", 12, 2630.0, 0.1),
        )).single()
        val t = JournalSync.toSync(parts, channels)!!
        assertEquals(listOf("in", "partial", "out"), t.deals!!.map { it.type })
        assertEquals(listOf(1_789_300_000_000L, 1_789_300_600_000L, 1_789_301_200_000L), t.deals!!.map { it.timeMs })
        assertEquals("[tp 2640.00]", t.deals!!.last().comment)
        assertEquals("Source VIP 4190", t.openComment)
        // New deals alone are a change worth sending again.
        val sent = mapOf(t.ticket to JournalSync.fingerprint(t))
        assertEquals(1, JournalSync.changed(listOf(t.copy(deals = t.deals!!.dropLast(1))), sent).size)
    }

    @Test
    fun aSyncedTradesEditSendsOnlyTheNotesAndClearsAMindsetWithNull() {
        val synced = JournalEntry(id = 41, source = "trade", account = 5001, ticket = 900003, symbol = "XAUUSD", mindsetBefore = 4)
        val notes = JournalNotes(setup = "Breakout ", result = "", mindsetBefore = null, mindsetAfter = 3, emotions = listOf("calm"), notes = "Waited.", tags = listOf("London"))
        val numbers = ManualTrade(symbol = "XAUUSD", side = "buy", openedMs = 1, profit = 99.0)
        val body = JournalBodies.patch(synced, notes, numbers)
        assertEquals(setOf("setup", "result", "mindset_before", "mindset_after", "emotions", "notes", "tags"), body.keys)
        assertEquals(JsonNull, body["mindset_before"])
        assertEquals("Breakout", body["setup"]!!.jsonPrimitive.content)
        // A manual entry takes its numbers too.
        val manual = JournalBodies.patch(synced.copy(source = "manual"), notes, numbers)
        assertEquals("99.0", manual["profit"]!!.jsonPrimitive.content)
        assertEquals(JsonNull, manual["close_price"])
    }

    @Test
    fun loggingATradeLeavesOutWhatIsBlank() {
        val body = JournalBodies.logTrade(
            ManualTrade(symbol = "xauusd", side = "sell", openedMs = 1_790_000_000_000, lots = 0.1),
            JournalNotes("", "", null, null, emptyList(), "", emptyList()),
        )
        assertEquals(setOf("symbol", "side", "opened_ms", "lots", "origin"), body.keys)
        assertEquals("XAUUSD", body["symbol"]!!.jsonPrimitive.content)
        assertEquals("manual", body["origin"]!!.jsonPrimitive.content)
    }

    @Test
    fun stopAndTargetComeFromTheCloseOrFromWhatTheOpenPositionHad() {
        val trades = aggregateTrades(deals).associateBy { it.positionId }
        // Closed at its target: the target is the close level; the stop is the one seen while open.
        val levels = mapOf(900003L to TradeLevels.Level(2620.0, 2641.0), 900004L to TradeLevels.Level(2655.0, 0.0))
        val tp = JournalSync.toSync(trades[900003]!!, channels, levels)!!
        assertEquals(2620.0, tp.stopLoss!!, 0.0)
        assertEquals(2640.0, tp.takeProfit!!, 0.0)
        val hand = JournalSync.toSync(trades[900004]!!, channels, levels)!!
        assertEquals(2655.0, hand.stopLoss!!, 0.0)
        assertNull("no target is not a target of 0", hand.takeProfit)
        val none = JournalSync.toSync(trades[900004]!!, channels)!!
        assertNull(none.stopLoss)
        // A stop seen later changes what is sent.
        assertFalse(JournalSync.fingerprint(none) == JournalSync.fingerprint(hand))
    }

    @Test
    fun syncSendsTheCurrencyWhenKnown() = runBlocking {
        server.enqueue(json("""{"created":0,"updated":0,"unchanged":0,"entries":[]}"""))
        community().sync(5001, emptyList(), "USD")
        val body = HubJson.parseToJsonElement(server.takeRequest().body.readUtf8()).jsonObject
        assertEquals(setOf("account", "trades", "currency"), body.keys)
        assertEquals("USD", body["currency"]!!.jsonPrimitive.content)
    }

    @Test
    fun theLevelsOfOpenPositionsAreKeptAndReadBack() {
        val known = TradeLevels.decode(null)
        val merged = TradeLevels.merge(known, listOf(
            com.golddesk.mobile.data.CorePosition(ticket = 7, sl = 4380.0, tp = 4410.0),
            com.golddesk.mobile.data.CorePosition(ticket = 8),
        ))!!
        assertEquals(setOf(7L), merged.keys)
        val back = TradeLevels.decode(TradeLevels.encode(merged))
        assertEquals(TradeLevels.Level(4380.0, 4410.0), back[7L])
        assertNull("unchanged", TradeLevels.merge(back, listOf(com.golddesk.mobile.data.CorePosition(ticket = 7, sl = 4380.0, tp = 4410.0))))
        val moved = TradeLevels.merge(back, listOf(com.golddesk.mobile.data.CorePosition(ticket = 7, sl = 4395.0, tp = 4410.0)))!!
        assertEquals(4395.0, moved[7L]!!.sl, 0.0)
    }

    @Test
    fun cancellingAnRsvpReadsTheEventAgainForItsCount() = runBlocking {
        server.enqueue(json("""{"rsvp":false}"""))
        server.enqueue(json("""{"event":{"id":9,"title":"UK tour","going":11,"capacity":40,"spots_left":29,"rsvp":false}}"""))
        val e = community().cancelRsvp(9)
        assertEquals(11, e.going)
        assertFalse(e.rsvp)
        assertEquals("DELETE", server.takeRequest().method)
        assertEquals("/v1/events/9", server.takeRequest().path)
    }
}
