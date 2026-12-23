package com.golddesk.mobile.paper

import com.golddesk.mobile.data.AccountInUse
import com.golddesk.mobile.data.CalendarReading
import com.golddesk.mobile.data.CalendarView
import com.golddesk.mobile.data.CoreDeal
import com.golddesk.mobile.hub.RuleSync
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** The trader's own rules on a paper account: kept, or refused in words. Never passed over. */
class PaperRulesTest {
    private val b = Bench()
    @Before fun onPaper() { AccountInUse.switchTo("paper-phone:1") }
    @After fun back() { AccountInUse.switchTo(AccountInUse.MT5) }

    private fun rules(vararg r: JsonObject) { b.sources.mt5 = { r.toList() } }
    private fun send(c: JsonObject) = runBlocking { b.client.placeByHand(c) }
    private fun no(c: JsonObject, vararg words: String) { val r = send(c); assertFalse("it was let through", r.ok); for (w in words) assertTrue(r.error, w in r.error) }

    @Test fun aStopIsAskedForOnlyWhenARuleDoes() {
        assertTrue(send(market()).ok)
        rules(NEEDS_STOP)
        no(market(), "has no stop"); no(pending("buy_limit", 3990.0), "has no stop")
        assertTrue(send(market(sl = 3990.0)).ok); assertTrue(send(pending("buy_limit", 3990.0, sl = 3980.0)).ok)
        assertEquals("no target is ever asked for", 0.0, b.book.account().positions.first().tp, 0.0)
    }

    @Test fun theAccountsOwnRulesHoldToo() {
        b.book.own = { listOf(NEEDS_STOP) }; rules(rule("lots", "max", 0.05))
        no(market(volume = 0.01), "has no stop"); no(market(sl = 3990.0), "0.1 lots; your limit is 0.05")
        assertTrue(send(market(volume = 0.05, sl = 3990.0)).ok)
    }

    @Test fun aRuleThatCannotBeReadRefusesEverything() {
        rules(rule("moon_phase", "max", 1)); no(market(sl = 3990.0), "can't check on a paper account")
        rules(JsonObject(NEEDS_STOP + ("when" to rule("lots", "max", 1, event = "full_moon").getValue("when")))); no(market(sl = 3990.0), "can't check")
        rules(rule("trades_day", "max", 3, then = """[{"after":{"metric":"lots","value":1},"action":"refuse"}]""")); no(market(), "can't check")
        b.sources.mt5 = { throw RuleSync.Unreadable("Your rules could not be read.") }; no(market(), "could not be read", "Nothing was sent")
        b.sources.mt5 = { null }; b.book.own = { throw java.io.IOException("down") }; no(market(), "did not load")
        assertTrue(b.book.done.isEmpty())
    }

    @Test fun mt5RulesAreKeptForWhenItsEngineIsSilentAndRefuseWhenNeverRead() = runBlocking {
        val keep = MemoryKeep(); var who: String? = "5@Demo"; var read: () -> List<JsonObject>? = { null }
        val m = Mt5Rules(keep, { who }) { read() }
        assertTrue(runCatching { m.rules() }.exceptionOrNull() is RuleUnread)
        read = { listOf(NEEDS_STOP) }; assertEquals(listOf(NEEDS_STOP), m.rules())
        read = { throw java.io.IOException("down") }; assertEquals(listOf(NEEDS_STOP), m.rules())
        who = "6@Demo"; assertTrue("another account's rules are not these", runCatching { m.rules() }.exceptionOrNull() is RuleUnread)
        who = null; assertNull("no MT5 account, so none of its rules", m.rules())
    }

    @Test fun whatCannotBeMeasuredIsSaidAndRefused() {
        rules(rule("minutes_to_news", "min", 15)); no(market(), "can't be checked", "news calendar")
        b.sources.news = { CalendarView(ok = true) }; assertTrue(send(market()).ok)
        b.sources.news = { CalendarView(ok = true, events = listOf(CalendarReading("CPI", "USD", "high", System.currentTimeMillis() / 1000.0 + 300))) }; no(market(), "big news is 5 min away")
        b.book.quotes = listOf(gold(note = "Mid price, no spread")); rules(rule("spread_pips", "max", 30)); no(market(), "without a spread")
        rules(rule("with_trend", "is", 4)); no(market(), "trend cannot be read")
    }

    @Test fun theTrendIsFollowed() {
        rules(rule("with_trend", "is", 4)); b.sources.closes = List(100) { 100.0 + it }
        assertTrue(send(market("buy")).ok); no(market("sell"), "against the H4 trend")
        assertEquals(false, PaperRules.trendUp(List(100) { 100.0 - it })); assertNull(PaperRules.trendUp(List(59) { 1.0 }))
    }

    @Test fun riskIsMeasuredFromTheStop() {
        rules(rule("risk_pct", "max", 0.5))
        assertTrue(send(market(sl = 3996.0)).ok) // 4.2 away on 0.1 lots: 42 of 10,000.
        no(market(sl = 3990.0), "risks 1.02%")
        rules(rule("open_risk_pct", "max", 2)); send(market(volume = 0.01)).let { assertFalse("one with no stop can lose it all", !it.ok && "open trades" !in it.error) }
    }

    @Test fun tradesADayCountWaitingOrders() {
        rules(rule("trades_day", "max", 2))
        assertTrue(send(market()).ok); assertTrue(send(pending("buy_limit", 3990.0)).ok); no(market(), "trade 3 today; your limit is 2")
    }

    @Test fun aRuleThatStopsTheDayKeepsItStopped() {
        send(market()); b.book.quotes = listOf(gold(3990.0)); val id = b.book.account().positions.single().id
        runBlocking { b.client.mutate(change("close_position", id), "c") }
        rules(rule("losses_day", "max", 1, action = "\"stop_for_day\"")); no(market(), "Trading stops until tomorrow")
        rules(NEEDS_STOP); no(market(sl = 3980.0), "Trading stops until tomorrow")
        b.later = 25 * 3_600_000L; assertTrue("a new day", send(market(sl = 3980.0)).ok)
    }

    @Test fun oneThatCouldNotBeMeasuredHoldsNothingBackLater() {
        rules(rule("minutes_to_news", "min", 15, action = "\"stop_for_day\"")); no(market(), "can't be checked")
        rules(); assertTrue(send(market()).ok)
    }

    @Test fun movingAStopAnswersToTheRulesToo() {
        send(market(sl = 3990.0)); val id = b.book.account().positions.single().id
        rules(rule("stop_further", "is", 1, "stop_change"), rule("stop_removed", "is", 1, "stop_change"))
        fun move(sl: Double) = runBlocking { b.client.mutate(change("modify_position", id, mapOf("sl" to sl, "tp" to 0.0)), "m$sl") }
        assertTrue("moved further" in move(3980.0).error); assertTrue("taken off" in move(0.0).error); assertTrue(move(3995.0).ok)
        assertEquals(3995.0, b.book.account().positions.single().sl, 0.0)
    }

    @Test fun aWaitingOrderCannotBeMovedRoundARule() {
        rules(NEEDS_STOP, rule("trades_day", "max", 1)); send(pending("buy_limit", 3990.0, sl = 3980.0))
        val ticket = PaperDesk.ORDERS + b.book.account().orders.single().id
        fun move(sl: Double) = runBlocking { b.client.mutate(change("modify_order", ticket, mapOf("price" to 3985.0, "sl" to sl, "tp" to 0.0)), "o$sl") }
        assertTrue("no stop" in move(0.0).error)
        assertTrue("moving it is not another trade", move(3975.0).ok)
    }

    @Test fun theTicketSaysWhereEachRuleStandsAndChangesNothing() = runBlocking {
        rules(NEEDS_STOP, rule("trades_day", "max", 3))
        val look = b.book.read(); val before = b.keep.held.toMap()
        val lines = b.rules.status(RuleOrder("XAUUSD", true, 0.1, 4000.2, 0.0, 0.0), look, emptyList(), null)
        assertEquals(listOf(true, false), lines.map { it.blocking }); assertTrue(lines[0].toString(), "would refuse" in lines[0].toString())
        assertEquals(before, b.keep.held.toMap())
        rules(rule("moon_phase", "max", 1)); assertTrue(b.rules.status(RuleOrder("XAUUSD", true, 0.1, 4000.2, 0.0, 0.0), look, emptyList(), null).single().blocking)
    }

    @Test fun aDayIsCountedFromTheAccountsOwnList() {
        val now = 1_800_000_000_000L; val noon = now / 1000
        fun d(id: Long, trade: Long, entry: String, money: Double, at: Long, symbol: String = "XAUUSD") = CoreDeal(id, id, trade, symbol, "buy", entry, 0.1, 4000.0, money, time = at)
        val list = listOf(d(1, 1, "in", 0.0, noon - 900), d(2, 1, "out", -5.0, noon - 800), d(3, 2, "in", 0.0, noon - 700, "BTCUSD"), d(4, 2, "out", -3.0, noon - 600, "BTCUSD"),
            d(5, 3, "in", 0.0, noon - 500), d(6, 3, "out", 4.0, noon - 400), d(7, 9, "in", 0.0, noon - 200_000), d(8, 9, "out", -9.0, noon - 190_000))
        val c = DayCounts.of(list, setOf(3), "XAUUSD", now)
        assertEquals(DayCounts(3, 2, 2, 2, 0, (noon - 600) * 1000, (noon - 800) * 1000), c)
        assertEquals("a finished winner ends the run", 0, DayCounts.of(list, emptySet(), "XAUUSD", now).lossStreak)
    }

    @Test fun newsIsMatchedToTheMarket() {
        assertEquals(setOf("USD"), PaperRules.currencies("XAUUSD.r")); assertEquals(setOf("GBP", "JPY"), PaperRules.currencies("GBPJPY"))
        assertEquals(setOf("EUR", "USD"), PaperRules.currencies("GER40")); assertNull("unknown, so all news counts", PaperRules.currencies("ABC"))
    }
}
