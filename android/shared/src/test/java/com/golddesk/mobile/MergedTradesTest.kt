package com.golddesk.mobile

import com.golddesk.mobile.data.*
import com.golddesk.mobile.ui.*
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.*
import org.junit.Test

class MergedTradesTest {
    private val json = Json { ignoreUnknownKeys = true }
    private fun pos(t: Long, symbol: String = "XAUUSD", side: String = "buy", volume: Double = 0.04, sl: Double = 3990.0) =
        ManagedTrade.from(json.decodeFromString<CorePosition>(
            """{"ticket":$t,"symbol":"$symbol","side":"$side","volume":$volume,"price_open":4000,"sl":$sl,"tp":4020,"profit":1}"""))
    private val order = ManagedTrade.from(json.decodeFromString<CoreOrder>(
        """{"ticket":9,"symbol":"XAUUSD","kind":"buy_limit","volume":0.04,"price":3980,"sl":3970,"tp":4020}"""))
    private val spec = json.decodeFromString<CoreSpec>(
        """{"digits":2,"point":0.01,"tick_size":0.01,"tick_value":1,"volume_min":0.01,"volume_max":10,"volume_step":0.01}""")
    private val all = listOf(pos(1), pos(2), pos(3), pos(4, side = "sell"), pos(5, "BTCUSD"), order)
    private val group = tradeGroups(all, emptyList(), listOf(listOf(1, 2, 9))).single { it.id == "merged:1" }.trades
    private fun GroupAsk.tickets() = steps.map { it.trade.ticket }
    private fun GroupAsk.actions() = steps.map { it.operation["action"]!!.jsonPrimitive.content }
    private fun sent(steps: List<GroupStep>, answer: (Long) -> BrokerResult): Pair<List<Long>, GroupResult> {
        val seen = mutableListOf<Long>()
        val r = runBlocking { runGroup(steps) { seen += it.trade.ticket; answer(it.trade.ticket) } }
        return seen to r
    }
    private fun broker(ok: Boolean, error: String = "") = json.decodeFromString<BrokerResult>("""{"ok":$ok,"error":"$error"}""")

    @Test fun everyActionTouchesOnlyItsGroup() {
        val close = GroupPlans.close(group)
        assertEquals(listOf(1L, 2L, 9L), close.tickets())
        assertEquals(listOf("close", "close", "cancel"), close.actions())
        assertEquals(listOf(1L, 2L), GroupPlans.half(group, spec)!!.tickets())
        assertEquals(listOf(1L, 2L, 9L), GroupPlans.levels(group, 3995.0, null)!!.tickets())
        assertEquals(listOf(1L, 2L, 9L), sent(close.steps) { broker(true) }.first)
    }

    @Test fun aMixIsRefused() {
        assertNull(mergeProblem(listOf(pos(1), pos(2))))
        assertNotNull(mergeProblem(listOf(pos(1))))
        assertNotNull(mergeProblem(listOf(pos(1), pos(4, side = "sell"))))
        assertNotNull(mergeProblem(listOf(pos(1), pos(5, "BTCUSD"))))
    }

    @Test fun otherMarketsSidesAndClosedTicketsStayOut() {
        fun merged(vararg t: Long) = tradeGroups(all, emptyList(), listOf(t.toList())).filter { it.id.startsWith("merged:") }
        assertTrue(merged(1, 77).isEmpty())
        assertTrue(merged(1, 4, 5).isEmpty())
        assertEquals(listOf(1L, 2L), merged(1, 4, 2).single().trades.map { it.ticket })
    }

    @Test fun aMergeWinsOverTheChannelsBasket() {
        val basket = json.decodeFromString<SignalBasket>("""{"id":"b","symbol":"XAUUSD","side":"buy","tickets":[2,3]}""")
        val g = tradeGroups(all, listOf(basket), listOf(listOf(1, 2)))
        assertEquals(listOf(1L, 2L), g.single { it.id == "merged:1" }.trades.map { it.ticket })
        assertEquals(all.size, g.sumOf { it.trades.size })
    }

    @Test fun mergingAMergedTradeBringsItsGroup() {
        assertEquals(setOf(1L, 2L, 3L), mergeTickets(listOf(pos(1), pos(3)), listOf(listOf(1, 2)), all).toSet())
    }

    @Test fun aRefusalDoesNotStopTheRest() {
        val (seen, r) = sent(GroupPlans.close(group).steps) { if (it == 1L) broker(false, "market closed") else broker(true) }
        assertEquals(listOf(1L, 2L, 9L), seen)
        assertEquals(2, r.done)
        assertEquals(listOf("#1: market closed"), r.refused)
        val (_, e) = sent(GroupPlans.close(group).steps) { if (it == 1L) throw CoreError(409, "stale_state", "") else broker(true) }
        assertEquals(2, e.done)
    }

    @Test fun anUnknownAnswerStopsTheBatch() {
        for (failure in listOf(java.io.IOException("gone"), CoreError(409, "uncertain", ""), CoreError(500, "invalid", ""))) {
            val (seen, r) = sent(GroupPlans.close(group).steps) { if (it == 2L) throw failure else broker(true) }
            assertEquals(listOf(1L, 2L), seen)
            assertEquals(2L, r.unconfirmed)
        }
    }

    @Test fun levelsKeepTheOtherSideAndAddNoStop() {
        val step = GroupPlans.levels(listOf(pos(1), pos(2, sl = 0.0)), null, 4030.0)!!
        assertEquals(listOf(1L, 2L), step.tickets())
        // The one without a stop gets the target and stays without a stop.
        assertEquals(listOf(3990.0, 0.0), step.steps.map { it.operation["sl"]!!.jsonPrimitive.content.toDouble() })
        assertNull(GroupPlans.levels(listOf(pos(1)), null, null))
        assertNull(GroupPlans.half(listOf(pos(1, volume = 0.01)), spec))
    }

    @Test fun aStreamUpdateKeepsTheMergeAndAFreshReadClearsIt() {
        fun state(extra: String) = json.decodeFromString<CoreState>("""{"login":5,"server":"Demo"$extra}""")
        val held = state(""","trade_groups":[[1,2]]""")
        assertEquals(listOf(listOf(1L, 2L)), withHeld(state(""), held).tradeGroups)
        assertTrue(withHeld(state("").copy(login = 6), held).tradeGroups.isEmpty())
        assertTrue(state("").tradeGroups.isEmpty())
    }
}
