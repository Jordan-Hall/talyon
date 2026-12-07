package com.golddesk.mobile.ui

import com.golddesk.mobile.data.CoreLeg
import com.golddesk.mobile.data.CoreOrder
import com.golddesk.mobile.data.CorePending
import com.golddesk.mobile.data.CorePlan
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.SignalBasket
import com.golddesk.mobile.data.SignalRecord
import com.golddesk.mobile.data.SourceMessage
import com.golddesk.mobile.hub.HubCall
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SignalFeedTest {
    private fun rec(id: Long, messageId: Long, vararg result: Pair<String, Any>, replyTo: Long? = null, text: String = "", channel: String = "Gold VIP", channelId: Long = 7) =
        SignalRecord(id, receivedMs = 1_700_000_000_000 + id * 60_000,
            message = SourceMessage(channelId = channelId, channel = channel, messageId = messageId, replyTo = replyTo, text = text),
            result = JsonObject(result.associate { (k, v) -> k to if (v is Boolean) JsonPrimitive(v) else JsonPrimitive(v.toString()) }))

    @Test fun pricesAreGroupedAndLotsSaidAsTheEngineSaysThem() {
        assertEquals("4,061.20", SignalFeed.price(4061.2))
        assertEquals("98,250.5", SignalFeed.price(98250.5, 1))
        assertEquals("0.02 lots", SignalFeed.lots(0.02))
        assertEquals("1 lot", SignalFeed.lots(1.0))
        assertEquals("2 lots", SignalFeed.lots(2.0))
        assertEquals("0.10 lots", SignalFeed.lots(0.1))
    }

    @Test fun skipReasonsAreTheEnginesOwnInShortWords() {
        assertEquals("most trades at once reached", SignalFeed.skipReason("TooManyOpen"))
        assertEquals("the stop is on the wrong side of the entry", SignalFeed.skipReason("Refused(\"the stop is on the wrong side of the entry\")"))
        assertEquals("this channel does not follow vip's calls", SignalFeed.skipReason("Refused(\"this channel does not follow vip's calls\")"))
        assertEquals("you declined it", SignalFeed.skipReason("owner rejected"))
        assertEquals("same trade already open", SignalFeed.skipReason("duplicate_of_open_basket"))
        assertEquals("channel is off", SignalFeed.skipReason("ChannelOff"))
        assertEquals("the channel said not to take this call", SignalFeed.skipReason("the channel said not to take this call"))
        // No reason given: no reason made up.
        assertNull(SignalFeed.skipReason(""))
        assertNull(SignalFeed.skipReason(null))
        assertNull(SignalFeed.skipReason("Refused(\"\")"))
    }

    @Test fun aSkippedSignalSaysWhyOrSaysSkippedAlone() {
        assertEquals("Skipped: most trades at once reached", SignalFeed.status(rec(1, 10, "outcome" to "ignored", "reason" to "TooManyOpen")))
        assertEquals("Skipped", SignalFeed.status(rec(1, 10, "outcome" to "ignored")))
        assertEquals("Failed", SignalFeed.status(rec(1, 10, "outcome" to "failed", "reason" to "cannot persist signal: disk full")))
        assertEquals("Cancelled", SignalFeed.status(rec(1, 10, "outcome" to "withdrawn")))
    }

    @Test fun aCopiedSignalSaysWhatIsOnTheAccountFirst() {
        val placed = rec(1, 10, "outcome" to "placed", "id" to "b-7-10", "summary" to "Buy gold at 4061.20, 0.02 lots. Stop 4051.20, target 4071.20.")
        val basket = SignalBasket(id = "b-7-10", symbol = "XAUUSD", tickets = listOf(11, 12, 13))
        val positions = listOf(CorePosition(ticket = 11, volume = 0.01, priceOpen = 4060.0), CorePosition(ticket = 12, volume = 0.01, priceOpen = 4062.0))
        val orders = listOf(CoreOrder(ticket = 13, volume = 0.01, price = 4055.0))
        val fill = SignalFeed.fill(basket, positions, orders)!!
        assertEquals(0.02, fill.lots, 1e-9)
        assertEquals(listOf(4055.0), fill.resting)
        assertEquals("Copied 0.02 lots at 4,061.00", SignalFeed.status(placed, fill = fill))
        // Nothing filled yet: how far price is from the order.
        val resting = SignalFeed.fill(basket, emptyList(), orders)
        assertEquals("Waiting: price is 3.10 from entry", SignalFeed.status(placed, fill = resting, now = 4058.1))
        // The trade has closed: the engine's own summary of what it placed.
        assertEquals("Copied 0.02 lots at 4,061.20", SignalFeed.status(placed))
        val layers = rec(2, 11, "outcome" to "placed", "summary" to "Sell gold at 4180.00 to 4190.00 in 3 layers, 0.06 lots in all. Stop 4200.00.")
        assertEquals("Copied 0.06 lots at 4,180.00 to 4,190.00", SignalFeed.status(layers))
        assertEquals("Copied 1 lot at market", SignalFeed.status(rec(3, 12, "outcome" to "placed", "summary" to "Buy bitcoin at market, 1 lot.")))
        // Some of it refused: the summary's lots are the plan, not what went on.
        assertEquals("Copied", SignalFeed.status(rec(4, 13, "outcome" to "placed",
            "summary" to "Buy gold at 4061.20 to 4051.20 in 3 layers, 0.06 lots in all. 1 of the 3 orders did not go on: not enough margin.")))
        assertEquals("Sent, waiting for broker", SignalFeed.status(rec(5, 14, "outcome" to "placed", "summary" to "Buy gold at market, 0.02 lots.", "awaiting" to true)))
    }

    @Test fun aWaitingSignalSaysHowFarPriceIsFromEntry() {
        val plan = CorePlan(symbol = "XAUUSD", side = "buy", legs = listOf(CoreLeg(4061.2, 0.01), CoreLeg(4055.0, 0.01)), stop = 4045.0)
        val queued = rec(1, 10, "outcome" to "queued", "id" to "sig-7-10")
        val pending = CorePending(id = "sig-7-10", channelId = 7, messageId = 10, plan = plan)
        assertEquals("Waiting: price is 3.10 from entry", SignalFeed.status(queued, pending, now = 4064.3))
        assertEquals("Waiting: price is at entry", SignalFeed.status(queued, pending, now = 4061.2))
        assertEquals("Waiting for your answer", SignalFeed.status(queued, pending, now = 0.0))
        assertEquals("Waiting for your answer", SignalFeed.pendingStatus(CorePlan(legs = listOf(CoreLeg(0.0, 0.02))), 4064.3))
        assertEquals("No longer waiting", SignalFeed.status(queued, pending = null, now = 4064.3))
    }

    @Test fun followUpsFoldUnderTheirCallOldestFirst() {
        val call = listOf(rec(1, 100, "outcome" to "placed", "id" to "b-7-100", text = "BUY GOLD 4061"))
        val reply = listOf(rec(3, 102, "outcome" to "managed", "id" to "b-7-100", "what" to "Your stop moved to entry, 4061.20.", replyTo = 100, text = "Move SL to BE"))
        // No reply, but the engine applied it to this call's trade.
        val unreplied = listOf(rec(4, 103, "outcome" to "managed", "id" to "b-7-100", "what" to "Half closed at 4071.20", text = "Close half now\nwell done"))
        val chat = listOf(rec(5, 104, "outcome" to "ignored", "reason" to "NotASignal", replyTo = 100, text = "TP1 hit 🔥"))
        // A reply that is a trade of its own stays a card.
        val layer = listOf(rec(6, 105, "outcome" to "placed", "id" to "b-7-105", replyTo = 100))
        val other = listOf(rec(2, 101, "outcome" to "ignored", "reason" to "TooManyOpen", text = "SELL GOLD 4090"))
        val threads = SignalFeed.threads(listOf(layer, chat, unreplied, reply, other, call))
        assertEquals(listOf(105L, 101L, 100L), threads.map { it.revs.last().message.messageId })
        val updates = threads.last().updates
        assertEquals(listOf(102L, 103L, 104L), updates.map { it.last().message.messageId })
        assertEquals("Your stop moved to entry, 4061.20", SignalFeed.did(updates[0].last()))
        assertEquals("Close half now", SignalFeed.said(updates[1].last().message.text))
        assertEquals("Skipped: no trade in it", SignalFeed.did(updates[2].last()))
        assertTrue(threads[1].updates.isEmpty())
    }

    @Test fun aReplyToAReplyBelongsToTheCall() {
        val call = listOf(rec(1, 100, "outcome" to "placed", "id" to "b-7-100"))
        val first = listOf(rec(2, 101, "outcome" to "ignored", "reason" to "NotASignal", replyTo = 100))
        val second = listOf(rec(3, 102, "outcome" to "withdrawn", replyTo = 101))
        val threads = SignalFeed.threads(listOf(second, first, call))
        assertEquals(1, threads.size)
        assertEquals(listOf(101L, 102L), threads[0].updates.map { it.last().message.messageId })
        assertEquals("Cancelled", SignalFeed.did(threads[0].updates[1].last()))
    }

    @Test fun aLongFollowUpIsCutToOneLine() {
        val s = SignalFeed.said("   \n" + "Move stop loss to break even now and let the rest run to the second target please")
        assertTrue(s, s.length <= 60 && s.endsWith("…") && s.startsWith("Move stop loss"))
    }

    @Test fun sourceChipsStartWithAllAndNameEachChannelOnce() {
        assertEquals(listOf("All", "Gold VIP", "BTC Room"), SignalFeed.sourceChips(listOf("Gold VIP", " BTC Room", "", "Gold VIP", "All")))
    }

    @Test fun barLevelsDrawEveryLayerNeverAZone() {
        val plan = CorePlan(side = "sell", legs = listOf(CoreLeg(4180.0, 0.02), CoreLeg(4185.0, 0.02), CoreLeg(4190.0, 0.02)),
            stop = 4200.0, targets = listOf(4170.0, 4160.0), stopAssumed = true)
        val levels = SignalFeed.planLevels(plan)
        assertTrue(levels.none { it.kind == Rail.Kind.ZONE })
        assertEquals(3, levels.count { it.kind == Rail.Kind.ENTRY && it.detail == "waiting" })
        assertEquals("ours", levels.first { it.kind == Rail.Kind.STOP }.detail)
        assertEquals(listOf("TP1", "TP2"), levels.filter { it.kind == Rail.Kind.TARGET }.map { it.name })

        val b = SignalBasket(id = "b", tickets = listOf(1, 2), stop = 4061.2, targets = listOf(4080.0))
        val bl = SignalFeed.basketLevels(b, listOf(CorePosition(ticket = 1, priceOpen = 4061.2)), listOf(CoreOrder(ticket = 2, price = 4055.0)))
        assertEquals(listOf("filled", "waiting"), bl.filter { it.kind == Rail.Kind.ENTRY }.map { it.detail })
        assertEquals("target", bl.last().name)

        val market = SignalFeed.hubLevels(HubCall(symbol = "XAUUSD", side = "buy", entries = listOf(4061.0), market = true, stop = 4051.0))
        assertEquals(listOf(Rail.Kind.STOP), market.map { it.kind })
    }
}
