package com.golddesk.mobile.ui

import com.golddesk.mobile.hub.JournalEntry

/**
 * One closed trade on History: a trade from the MT5 account (with its journal
 * entry once the hub has it), a synced entry the phone no longer holds, or a
 * trade logged by hand in the journal.
 */
data class LedgerRow(val kind: Kind, val trade: Trade?, val entry: JournalEntry?) {
    enum class Kind {
        /** From the engine's deals for this account; [entry] is its synced journal entry, when there is one. */
        ACCOUNT,
        /** Synced to the hub from an MT5 account, with no trade on this phone for it (a date-range or reinstall gap). */
        SYNCED,
        /** Logged by hand in the journal: MT5 does not have it. */
        LOGGED,
    }

    /** Unique across kinds: a journal id may equal a position id. */
    val key: String get() = if (kind == Kind.ACCOUNT) "t:${trade!!.positionId}" else "h:${entry!!.id}"
    val closeMs: Long get() = trade?.let { it.closeTime * 1000 } ?: entry?.closedMs ?: entry?.openedMs ?: 0L
    val openMs: Long get() = trade?.let { it.openTime * 1000 } ?: entry?.openedMs ?: 0L
    /** Net of costs. A synced entry's profit is already net (sync sends profit + swap + commission). */
    val net: Double get() = trade?.net ?: entry?.profit ?: 0.0
    val symbol: String get() = trade?.symbol ?: entry?.symbol.orEmpty()
    val side: String get() = trade?.side ?: entry?.side ?: "buy"
    val lots: Double get() = trade?.volume ?: entry?.lots ?: 0.0
    val account: Long? get() = entry?.account
    val ticket: Long? get() = trade?.positionId ?: entry?.ticket
    /** "tp", "sl" or "": only an account trade knows how the broker closed it. */
    val closeReason: String get() = trade?.closeReason.orEmpty()
    /** The first written line of the member's notes, for the row. */
    val note: String get() = entry?.notes.orEmpty().lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() }.orEmpty()
    val tags: List<String> get() = entry?.tags.orEmpty()
    /** The MT5 facts can't be changed; only a trade logged by hand can. */
    val locked: Boolean get() = ClosedTradeLedger.locked(this)
    /** Whether it moved this MT5 account's balance: a trade logged by hand never did. */
    val onAccount: Boolean get() = kind != Kind.LOGGED
}

/** A day of [LedgerRow]s, newest first, and the day's net. */
data class LedgerDay(val day: Long, val rows: List<LedgerRow>, val net: Double)

/**
 * History and the journal as one list. MT5 is the source of truth: a trade
 * from the account is matched to its hub entry by account and ticket (the MT5
 * position id, which is what [com.golddesk.mobile.hub.JournalSync] sends as
 * the ticket and what the hub keys an entry by), and its facts always come
 * from the account. A trade is never listed twice.
 */
object ClosedTradeLedger {
    /** The source filter's value for trades logged by hand. Distinct from [TradeOrigin.MANUAL] (an order placed by hand at MT5). */
    const val LOGGED = "Logged"

    fun matches(t: Trade, login: Long?, e: JournalEntry): Boolean =
        !e.manual && login != null && login > 0 && e.account == login && e.ticket == t.positionId

    /**
     * The rows closed in [fromMs, toMs), newest first.
     *
     * [trades] are the engine's trades for [login]; [entries] the hub's. [account]
     * narrows the list to one MT5 account (null is every account): the engine's
     * trades only show for their own login, and a trade logged by hand with no
     * account shows under any. Synced entries match against every engine trade,
     * not only those in the window, so an entry is never shown beside its trade.
     * Open entries (no close time) are left out: this is the closed trades list.
     */
    fun merge(trades: List<Trade>, login: Long?, entries: List<JournalEntry>, fromMs: Long, toMs: Long, account: Long? = login): List<LedgerRow> {
        val synced = entries.distinctBy { it.id }.filter { !it.manual }
        val byTicket = if (login != null && login > 0) synced.filter { it.account == login && it.ticket != null }.associateBy { it.ticket!! } else emptyMap()
        val engineShown = login != null && login > 0 && (account == null || account == login)
        val engineTickets = trades.map { it.positionId }.toSet()
        fun inWindow(ms: Long?) = ms != null && ms >= fromMs && ms < toMs
        val rows = ArrayList<LedgerRow>()
        if (engineShown) {
            for (t in trades.distinctBy { it.positionId }) {
                if (inWindow(t.closeTime * 1000)) rows += LedgerRow(LedgerRow.Kind.ACCOUNT, t, byTicket[t.positionId])
            }
        }
        for (e in synced) {
            val mine = login != null && login > 0 && e.account == login && e.ticket != null && e.ticket in engineTickets
            if (mine) continue
            if (account != null && e.account != account) continue
            if (inWindow(e.closedMs)) rows += LedgerRow(LedgerRow.Kind.SYNCED, null, e)
        }
        for (e in entries.distinctBy { it.id }.filter { it.manual }) {
            if (account != null && e.account != null && e.account != account) continue
            if (inWindow(e.closedMs)) rows += LedgerRow(LedgerRow.Kind.LOGGED, null, e)
        }
        return rows.sortedWith(compareByDescending<LedgerRow> { it.closeMs }.thenBy { it.key })
    }

    /** Only a trade logged by hand in the journal is editable or deletable; anything from an MT5 account is locked. */
    fun locked(row: LedgerRow): Boolean = row.kind != LedgerRow.Kind.LOGGED || row.entry?.manual != true

    /** Whether the numbers of a journal entry may be changed: the hub refuses it for a synced one too. */
    fun editable(entry: JournalEntry?): Boolean = entry?.manual == true

    /**
     * Where a row came from: [TradeOrigin]'s four, or [LOGGED]. An account
     * trade reads its opening comment; a synced one reads the origin the
     * phone sent (a channel's name, "auto", "manual"), so it needs no engine.
     */
    fun source(row: LedgerRow, channels: List<ChannelRef>): String = when {
        row.kind == LedgerRow.Kind.LOGGED -> LOGGED
        row.trade != null -> TradeOrigin.sourceOf(row.trade.openComment, channels)
        else -> {
            val e = row.entry!!
            when (e.origin.trim().lowercase()) {
                "auto" -> TradeOrigin.AUTO
                "manual" -> TradeOrigin.MANUAL
                "" -> TradeOrigin.sourceOf(e.openComment.ifBlank { e.comment }, channels)
                else -> TradeOrigin.SIGNALS
            }
        }
    }

    /** The channel's name for a signal row, when known. */
    fun channel(row: LedgerRow, channels: List<ChannelRef>): String? = when {
        row.trade != null -> TradeOrigin.channelOf(row.trade.openComment, channels)?.name
        row.kind == LedgerRow.Kind.SYNCED -> row.entry?.origin.orEmpty().trim().takeIf { it.isNotEmpty() && it.lowercase() != "auto" && it.lowercase() != "manual" }
            ?: TradeOrigin.channelOf(row.entry?.openComment.orEmpty(), channels)?.name
        else -> null
    }

    /** The period's net, trades logged by hand included. Only meaningful when every row is in one currency: see [totals]. */
    fun total(rows: List<LedgerRow>): Double = rows.sumOf { it.net }

    /**
     * The period's net per currency. Money in different currencies is never
     * added together; a row whose currency is not known ("") is its own group.
     */
    fun totals(rows: List<LedgerRow>, currencyOf: (LedgerRow) -> String): Map<String, Double> =
        rows.groupBy { currencyOf(it).trim().uppercase(java.util.Locale.ROOT) }
            .mapValues { (_, r) -> r.sumOf { it.net } }
            .toSortedMap()

    /** The one known currency every row is in, or null when there are several or it is not known. */
    fun singleCurrency(totals: Map<String, Double>): String? = totals.keys.singleOrNull()?.takeIf { it.isNotEmpty() }

    /** "▲ +£12.40", or one figure per currency: "▲ +£12.40 · ▼ −$2.00". */
    fun totalWords(totals: Map<String, Double>): String =
        if (totals.isEmpty()) com.golddesk.mobile.data.Money.words(0.0, "")
        else totals.entries.joinToString(" · ") { (ccy, net) -> com.golddesk.mobile.data.Money.words(net, ccy) }

    /** The net of trades that moved this MT5 account's balance. */
    fun accountTotal(rows: List<LedgerRow>): Double = rows.filter { it.onAccount }.sumOf { it.net }

    /**
     * The account's settled equity: cash balance plus any broker credit/bonus,
     * excluding live floating P&L from open positions so closed-trade returns
     * do not shift on every open tick. Falls back to [balance] when equity is
     * unavailable.
     */
    fun settledEquity(balance: Double, equity: Double, openFloating: Double): Double =
        if (equity > 0.0) equity - openFloating else balance

    /**
     * Percentage return of [rows] over the period's opening equity (balance
     * plus broker credit via [equity]). Uses [allPeriodRows] to reconstruct
     * opening equity before this period's closed trades so active source,
     * channel, or market filters still divide by the real starting equity.
     * Returns null when any shown row is logged by hand, belongs to another
     * account, or opening equity is not positive.
     */
    fun periodReturnPct(
        rows: List<LedgerRow>,
        allPeriodRows: List<LedgerRow>,
        balance: Double,
        equity: Double,
        openFloating: Double,
        login: Long? = null,
    ): Double? {
        if (rows.any { !it.onAccount || (login != null && login > 0L && it.account != null && it.account != login) }) {
            return null
        }
        val settled = settledEquity(balance, equity, openFloating)
        val accountRows = if (login != null && login > 0L) {
            allPeriodRows.filter { it.onAccount && (it.account == null || it.account == login) }
        } else {
            allPeriodRows.filter { it.onAccount }
        }
        val opening = settled - accountTotal(accountRows)
        if (!opening.isFinite() || opening <= 0.0) return null
        return total(rows) / opening * 100.0
    }

    /**
     * The account's balance after each row that touched it, walking back from
     * [balance] now; keyed by [LedgerRow.key]. Trades logged by hand get none.
     * [rows] newest first.
     */
    fun balancesAfter(rows: List<LedgerRow>, balance: Double): Map<String, Double> {
        val out = HashMap<String, Double>()
        var running = balance
        for (r in rows) if (r.onAccount) { out[r.key] = running; running -= r.net }
        return out
    }

    /** The broker day number since 1970 a row closed on, in the server's offset. */
    fun dayOf(row: LedgerRow, offsetSeconds: Long): Long = Math.floorDiv(Math.floorDiv(row.closeMs, 1000L) + offsetSeconds, 86_400L)

    /** The rows by the day they closed, newest day first, each with its net. */
    fun days(rows: List<LedgerRow>, offsetSeconds: Long): List<LedgerDay> =
        rows.sortedWith(compareByDescending<LedgerRow> { it.closeMs }.thenBy { it.key })
            .groupBy { dayOf(it, offsetSeconds) }
            .map { (day, r) -> LedgerDay(day, r, r.sumOf { it.net }) }
            .sortedByDescending { it.day }

    /** Rows with no note yet. */
    fun withoutNote(rows: List<LedgerRow>): Int = rows.count { it.note.isEmpty() }

    /**
     * How many hub entries closed since [sinceMs] have no notes: Home's line
     * under Trades. From the hub alone, so Home never waits on broker history.
     */
    fun entriesWithoutNote(entries: List<JournalEntry>, sinceMs: Long): Int =
        entries.distinctBy { it.id }.count { (it.closedMs ?: -1) >= sinceMs && it.notes.isBlank() }

    /** Tags used in [rows], most used first. */
    fun tags(rows: List<LedgerRow>): List<String> =
        rows.flatMap { it.tags.map { t -> t.trim() } }.filter { it.isNotEmpty() }
            .groupingBy { it.lowercase() }.eachCount().entries
            .sortedWith(compareByDescending<Map.Entry<String, Int>> { it.value }.thenBy { it.key })
            .map { e -> rows.flatMap { it.tags }.first { it.trim().lowercase() == e.key }.trim() }

    /** Rows carrying [tag], ignoring case; a blank tag keeps them all. */
    fun withTag(rows: List<LedgerRow>, tag: String): List<LedgerRow> =
        if (tag.isBlank()) rows else rows.filter { r -> r.tags.any { it.trim().equals(tag.trim(), ignoreCase = true) } }

    /** The words under the locked facts. */
    fun lockLine(login: Long?): String =
        if (login != null && login > 0) "From MT5 account $login. These can't be changed." else "From your MT5 account. These can't be changed."

    /** A journal entry drawn as a trade on History: its numbers, no deals, net in profit. */
    fun asTrade(e: JournalEntry): Trade = Trade(
        positionId = e.ticket ?: 0L, symbol = e.symbol, side = e.side, openTime = e.openedMs / 1000,
        closeTime = (e.closedMs ?: e.openedMs) / 1000, entry = e.openPrice ?: 0.0, exit = e.closePrice ?: 0.0,
        volume = e.lots, profit = e.profit ?: 0.0, swap = 0.0, commission = 0.0, deals = emptyList(), openComment = e.openComment,
    )

    const val LOGGED_LINE = "Logged by hand. MT5 doesn't have this trade, so you can edit or delete it."
}
