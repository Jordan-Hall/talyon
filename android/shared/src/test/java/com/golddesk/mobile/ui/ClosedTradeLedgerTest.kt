package com.golddesk.mobile.ui

import com.golddesk.mobile.hub.JournalEntry
import com.golddesk.mobile.hub.JournalSync
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class ClosedTradeLedgerTest {
    private val login = 10_000_001L
    private val day = 1_789_257_600L // a UTC midnight, in seconds

    private fun trade(pos: Long, close: Long, net: Double, comment: String = "mobile") =
        Trade(pos, "XAUUSD", "buy", close - 600, close, 2650.0, 2655.0, 0.02, net, 0.0, 0.0, emptyList(), openComment = comment)

    private fun synced(id: Long, ticket: Long, closeSec: Long?, profit: Double, account: Long = login, notes: String = "", origin: String = "manual", tags: List<String> = emptyList()) =
        JournalEntry(id = id, source = "trade", account = account, ticket = ticket, symbol = "XAUUSD", side = "buy", lots = 0.02,
            openedMs = ((closeSec ?: day) - 600) * 1000, closedMs = closeSec?.times(1000), profit = profit, notes = notes, origin = origin, tags = tags)

    private fun logged(id: Long, closeSec: Long?, profit: Double?, account: Long? = null, notes: String = "") =
        JournalEntry(id = id, source = "manual", account = account, symbol = "EURUSD", side = "sell", lots = 0.1,
            openedMs = ((closeSec ?: day) - 600) * 1000, closedMs = closeSec?.times(1000), profit = profit, notes = notes)

    private val from = day * 1000
    private val to = (day + 86_400) * 1000

    /** Owner, 29 Nov: a USD account's result was wrong because money in different currencies was added together. */
    @Test
    fun totalsAreKeptPerCurrencyAndNeverAddedAcrossCurrencies() {
        val other = 10_000_003L
        val rows = ClosedTradeLedger.merge(
            listOf(trade(900_010, day + 3_600, 12.4)), login,
            listOf(synced(51, 900_011, day + 7_200, -3.1, account = other), synced(52, 900_012, day + 7_300, 1.1, account = other)),
            from, to, account = null,
        )
        assertEquals(3, rows.size)
        val currencyOf: (LedgerRow) -> String = { r -> if (r.account == other) "usd" else "GBP" }
        val totals = ClosedTradeLedger.totals(rows, currencyOf)
        assertEquals(setOf("GBP", "USD"), totals.keys)
        assertEquals(12.4, totals.getValue("GBP"), 1e-9)
        assertEquals(-2.0, totals.getValue("USD"), 1e-9)
        assertEquals("▲ +£12.40 · ▼ −$2.00", ClosedTradeLedger.totalWords(totals))
        assertNull(ClosedTradeLedger.singleCurrency(totals))
        // One currency: one figure, with its currency.
        val one = ClosedTradeLedger.totals(rows.filter { it.account != other }, currencyOf)
        assertEquals("GBP", ClosedTradeLedger.singleCurrency(one))
        assertEquals("▲ +£12.40", ClosedTradeLedger.totalWords(one))
        // A currency that is not known is its own group, and is never folded into a known one.
        val unknown = ClosedTradeLedger.totals(rows) { r -> if (r.account == other) "" else "GBP" }
        assertEquals(setOf("", "GBP"), unknown.keys)
        assertNull(ClosedTradeLedger.singleCurrency(unknown))
        assertEquals("0.00", ClosedTradeLedger.totalWords(emptyMap()))
    }

    @Test
    fun anAccountTradeAndItsSyncedEntryAreOneRowWithTheAccountsFacts() {
        val t = trade(900_003, day + 3_600, 7.2)
        // The hub's copy says something else: MT5 wins.
        val e = synced(41, 900_003, day + 3_600, 99.0, notes = "Waited for the retest\nsecond line")
        val rows = ClosedTradeLedger.merge(listOf(t), login, listOf(e, e), from, to)
        assertEquals(1, rows.size)
        val r = rows.single()
        assertEquals(LedgerRow.Kind.ACCOUNT, r.kind)
        assertSame(t, r.trade)
        assertEquals(41L, r.entry?.id)
        assertEquals(7.2, r.net, 1e-9)
        assertEquals("Waited for the retest", r.note)
        assertEquals("t:900003", r.key)
    }

    @Test
    fun theMatchKeyIsAccountAndTicketAsJournalSyncSendsIt() {
        val t = trade(900_003, day + 3_600, 7.2)
        assertEquals(t.positionId, JournalSync.toSync(t, emptyList())!!.ticket)
        assertTrue(ClosedTradeLedger.matches(t, login, synced(1, 900_003, day, 0.0)))
        // Same ticket on another account, a manual entry, or no login: no match.
        assertFalse(ClosedTradeLedger.matches(t, login, synced(2, 900_003, day, 0.0, account = 7_700_421)))
        assertFalse(ClosedTradeLedger.matches(t, login, logged(3, day, 0.0, account = login).copy(ticket = 900_003)))
        assertFalse(ClosedTradeLedger.matches(t, null, synced(4, 900_003, day, 0.0)))
    }

    @Test
    fun aSyncedEntryWithNoLocalTradeShowsOnceFromTheHub() {
        val t = trade(900_003, day + 3_600, 7.2)
        val gap = synced(42, 900_010, day + 7_200, -3.5, origin = "Source VIP")
        val rows = ClosedTradeLedger.merge(listOf(t), login, listOf(gap, gap, synced(41, 900_003, day + 3_600, 7.2)), from, to)
        assertEquals(listOf("h:42", "t:900003"), rows.map { it.key })
        val hubOnly = rows.first()
        assertEquals(LedgerRow.Kind.SYNCED, hubOnly.kind)
        assertNull(hubOnly.trade)
        assertEquals(-3.5, hubOnly.net, 1e-9)
        assertEquals(TradeOrigin.SIGNALS, ClosedTradeLedger.source(hubOnly, emptyList()))
        assertEquals("Source VIP", ClosedTradeLedger.channel(hubOnly, emptyList()))
    }

    @Test
    fun anEntryWhoseTradeIsOutsideTheWindowIsNotShownOnItsOwn() {
        // The trade closed yesterday; its entry must not leak into today as hub-only.
        val old = trade(900_001, day - 3_600, 5.0)
        val e = synced(40, 900_001, day + 10, 5.0) // a clock that disagrees by a little
        val rows = ClosedTradeLedger.merge(listOf(old), login, listOf(e), from, to)
        assertTrue(rows.isEmpty())
    }

    @Test
    fun tradesLoggedByHandAreListedAndCountInThePeriodResultButNotTheBalance() {
        val t = trade(900_003, day + 3_600, 10.0)
        val hand = logged(50, day + 5_000, -4.0)
        val open = logged(51, null, null)
        val elsewhere = logged(52, day + 6_000, 1.0, account = 7_700_421)
        val rows = ClosedTradeLedger.merge(listOf(t), login, listOf(hand, open, elsewhere), from, to)
        assertEquals(listOf("h:50", "t:900003"), rows.map { it.key })
        assertEquals(LedgerRow.Kind.LOGGED, rows.first().kind)
        assertEquals(ClosedTradeLedger.LOGGED, ClosedTradeLedger.source(rows.first(), emptyList()))
        assertEquals(6.0, ClosedTradeLedger.total(rows), 1e-9)
        assertEquals(10.0, ClosedTradeLedger.accountTotal(rows), 1e-9)
        val after = ClosedTradeLedger.balancesAfter(rows, 1_000.0)
        assertEquals(1_000.0, after["t:900003"]!!, 1e-9)
        assertNull(after["h:50"])
        // Every account: the one logged against another account shows too.
        assertEquals(3, ClosedTradeLedger.merge(listOf(t), login, listOf(hand, elsewhere), from, to, account = null).size)
    }

    @Test
    fun withoutTheEngineTheHubEntriesShowAlone() {
        val rows = ClosedTradeLedger.merge(emptyList(), null, listOf(synced(42, 900_010, day + 7_200, -3.5), logged(50, day + 5_000, 2.0)), from, to, account = null)
        assertEquals(listOf(LedgerRow.Kind.SYNCED, LedgerRow.Kind.LOGGED), rows.map { it.kind })
        assertEquals(-1.5, ClosedTradeLedger.total(rows), 1e-9)
    }

    @Test
    fun onlyATradeLoggedByHandIsEditable() {
        val t = trade(900_003, day + 3_600, 7.2)
        val rows = ClosedTradeLedger.merge(listOf(t), login, listOf(synced(41, 900_003, day + 3_600, 7.2), synced(42, 5, day + 60, 1.0), logged(50, day + 120, 1.0)), from, to)
        val byKind = rows.associateBy { it.kind }
        assertTrue(byKind.getValue(LedgerRow.Kind.ACCOUNT).locked)
        assertTrue(byKind.getValue(LedgerRow.Kind.SYNCED).locked)
        assertFalse(byKind.getValue(LedgerRow.Kind.LOGGED).locked)
        // A trade with no entry at all is locked too.
        assertTrue(LedgerRow(LedgerRow.Kind.ACCOUNT, t, null).locked)
        // A synced entry on an account that is not this phone's stays locked.
        assertTrue(LedgerRow(LedgerRow.Kind.SYNCED, null, synced(43, 7, day, 0.0, account = 7_700_421)).locked)
        assertFalse(ClosedTradeLedger.editable(synced(41, 900_003, day, 0.0)))
        assertTrue(ClosedTradeLedger.editable(logged(50, day, 0.0)))
        assertFalse(ClosedTradeLedger.editable(null))
        assertEquals("From MT5 account 10000001. These can't be changed.", ClosedTradeLedger.lockLine(login))
    }

    @Test
    fun keysNeverCollideBetweenAPositionAndAJournalId() {
        val t = trade(42, day + 3_600, 1.0)
        val rows = ClosedTradeLedger.merge(listOf(t), login, listOf(synced(42, 999, day + 60, 1.0), logged(43, day + 120, 1.0)), from, to)
        assertEquals(rows.size, rows.map { it.key }.toSet().size)
    }

    @Test
    fun daysGroupByTheServerDayWithEachDaysTotal() {
        val offset = 3 * 3600L
        val rows = ClosedTradeLedger.merge(
            listOf(trade(1, day + 3_600, 2.0), trade(2, day + 7_200, -1.0), trade(3, day + 86_000, 4.0)),
            login, listOf(logged(50, day + 7_300, 0.5)), from, to + 86_400_000,
        )
        val days = ClosedTradeLedger.days(rows, offset)
        assertEquals(2, days.size)
        assertEquals(4.0, days[0].net, 1e-9) // 23:53 UTC is the next day at UTC+3
        assertEquals(1.5, days[1].net, 1e-9)
        assertEquals(3, days[1].rows.size)
    }

    @Test
    fun notesAndTags() {
        val rows = ClosedTradeLedger.merge(
            listOf(trade(1, day + 3_600, 2.0), trade(2, day + 7_200, -1.0)), login,
            listOf(synced(10, 1, day + 3_600, 2.0, notes = "  \nGood entry", tags = listOf("london", "A+")), synced(11, 2, day + 7_200, -1.0, tags = listOf("London"))),
            from, to,
        )
        assertEquals(1, ClosedTradeLedger.withoutNote(rows))
        assertEquals("Good entry", rows.first { it.ticket == 1L }.note)
        assertEquals(listOf("London", "A+"), ClosedTradeLedger.tags(rows))
        assertEquals(2, ClosedTradeLedger.withTag(rows, "LONDON").size)
        assertEquals(2, ClosedTradeLedger.entriesWithoutNote(listOf(synced(20, 1, day, 0.0), logged(21, day, 0.0), synced(22, 2, day, 0.0, notes = "x"), synced(23, 3, day - 86_400, 0.0)), day * 1000))
    }

    @Test
    fun entryAsTrade() {
        val t = ClosedTradeLedger.asTrade(logged(30, day + 3_600, -2.5))
        assertEquals("EURUSD", t.symbol)
        assertEquals("sell", t.side)
        assertEquals(day + 3_600, t.closeTime)
        assertEquals(day + 3_000, t.openTime)
        assertEquals(0.1, t.volume, 1e-9)
        assertEquals(-2.5, t.net, 1e-9)
        assertEquals(0.0, t.entry, 1e-9)
        val open = ClosedTradeLedger.asTrade(logged(31, null, null))
        assertEquals(open.openTime, open.closeTime)
        assertEquals(0.0, open.net, 1e-9)
    }

    @Test
    fun periodReturnIncludesAccountEquityAndCredit() {
        // Real case: cash balance $11.91 with $500 broker credit -> equity $511.91.
        // Today's closed trades total +$8.06. Opening equity was $503.85 (+1.60%),
        // not cash-only $3.85 (+209.35%).
        val rows = ClosedTradeLedger.merge(
            listOf(trade(1, day + 3_600, 4.14), trade(2, day + 7_200, -2.00), trade(3, day + 10_800, 5.92)),
            login, emptyList(), from, to,
        )
        val pct = ClosedTradeLedger.periodReturnPct(
            rows = rows, allPeriodRows = rows,
            balance = 11.91, equity = 511.91, openFloating = 0.0, login = login,
        )!!
        assertEquals(8.06 / 503.85 * 100.0, pct, 1e-6)
    }

    @Test
    fun periodReturnExcludesOpenFloatingFromOpeningBasis() {
        // Balance $11.91 + $500 credit + (-$3.00 open floating) -> equity $508.91.
        // Settled equity is still $511.91, opening equity $503.85.
        val rows = ClosedTradeLedger.merge(
            listOf(trade(1, day + 3_600, 8.06)),
            login, emptyList(), from, to,
        )
        val pct = ClosedTradeLedger.periodReturnPct(
            rows = rows, allPeriodRows = rows,
            balance = 11.91, equity = 508.91, openFloating = -3.00, login = login,
        )!!
        assertEquals(8.06 / 503.85 * 100.0, pct, 1e-6)
    }

    @Test
    fun periodReturnUsesUnfilteredPeriodForOpeningEquity() {
        // Account started at $100 settled equity, closed +$10 signals and -$2 manual -> $108 now.
        // Filtering to signals alone (+$10) must still divide by $100 (+10.00%), not $98.
        val all = ClosedTradeLedger.merge(
            listOf(trade(1, day + 3_600, 10.0, "FORUM 1"), trade(2, day + 7_200, -2.0, "mobile")),
            login, emptyList(), from, to,
        )
        val signalsOnly = all.filter { it.ticket == 1L }
        val pct = ClosedTradeLedger.periodReturnPct(
            rows = signalsOnly, allPeriodRows = all,
            balance = 108.0, equity = 108.0, openFloating = 0.0, login = login,
        )!!
        assertEquals(10.0, pct, 1e-6)
    }

    @Test
    fun periodReturnWorksWhenNegativeBalanceIsCoveredByCreditAndHidesForManualOrOtherAccount() {
        val t = ClosedTradeLedger.merge(listOf(trade(1, day + 3_600, 10.0)), login, emptyList(), from, to)
        val pct = ClosedTradeLedger.periodReturnPct(
            rows = t, allPeriodRows = t,
            balance = -10.0, equity = 190.0, openFloating = 0.0, login = login,
        )!!
        assertEquals(10.0 / 180.0 * 100.0, pct, 1e-6)

        val withLogged = ClosedTradeLedger.merge(listOf(trade(1, day + 3_600, 10.0)), login, listOf(logged(50, day + 5_000, 5.0)), from, to)
        assertNull(ClosedTradeLedger.periodReturnPct(withLogged, withLogged, 110.0, 110.0, 0.0, login))

        val otherAcc = ClosedTradeLedger.merge(emptyList(), login, listOf(synced(60, 99, day + 5_000, 5.0, account = 7_700_421)), from, to, account = null)
        assertNull(ClosedTradeLedger.periodReturnPct(otherAcc, otherAcc, 110.0, 110.0, 0.0, login))
    }
}
