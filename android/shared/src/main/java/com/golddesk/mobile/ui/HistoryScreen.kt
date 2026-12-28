package com.golddesk.mobile.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import android.content.Intent
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.border
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material.icons.outlined.FilterList
import androidx.compose.material.icons.filled.Close
import androidx.compose.ui.platform.testTag
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.DateRangePicker
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.rememberDateRangePickerState
import kotlinx.coroutines.CancellationException
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.SignalRef
import com.golddesk.mobile.chart.TradeReview
import com.golddesk.mobile.chart.signalTimeFor
import com.golddesk.mobile.data.CoreDeal
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Prefs
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.fillMaxHeight
import com.golddesk.mobile.hub.Community
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.hub.JournalCursor
import com.golddesk.mobile.hub.JournalEntry
import com.golddesk.mobile.hub.Person
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone

/** One closed (or partly closed) position aggregated from its deals. */
data class Trade(
    val positionId: Long, val symbol: String, val side: String, val openTime: Long, val closeTime: Long,
    val entry: Double, val exit: Double, val volume: Double, val profit: Double, val swap: Double,
    val commission: Double, val deals: List<CoreDeal>,
    // How the broker says it closed, read from the closing deal's comment:
    // "tp" (target), "sl" (stop) or "" (manual/other). MT5 stamps the exit
    // deal as "[tp 82310.41]" or "[sl 80894.29]"; that is the source of truth,
    // not a guess from where the exit price landed.
    val closeReason: String = "",
    val closeLevel: Double? = null,
    // The opening comment — "AUTO m15_breakout_v1", a channel name, "mobile".
    val openComment: String = "",
) {
    val net: Double get() = profit + swap + commission
}

/** Group deals by position: entries give the open, exits the close and P&L. */
/** Midnight of the broker's server day containing `now`, in unix seconds. */
internal fun serverDayStart(now: Long, offsetSeconds: Long): Long =
    Math.floorDiv(now + offsetSeconds, 86_400L) * 86_400L - offsetSeconds

internal fun serverTimeZone(offsetSeconds: Long): TimeZone {
    val sign = if (offsetSeconds < 0) "-" else "+"
    val abs = kotlin.math.abs(offsetSeconds)
    return TimeZone.getTimeZone(String.format(Locale.UK, "GMT%s%02d:%02d", sign, abs / 3600, abs % 3600 / 60))
}

fun aggregateTrades(deals: List<CoreDeal>): List<Trade> =
    deals.groupBy { it.positionId }.values.mapNotNull { rows ->
        val ins = rows.filter { it.entry == "in" || it.entry == "in_out" }
        val outs = rows.filter { it.entry == "out" || it.entry == "in_out" }
        if (ins.isEmpty() || outs.isEmpty()) return@mapNotNull null
        val volOut = outs.sumOf { it.volume }.takeIf { it > 0 } ?: return@mapNotNull null
        // The close reason is stamped on the exit deals by the broker.
        val closeC = outs.map { it.comment.lowercase() }
        val reason = when {
            closeC.any { it.contains("[tp") || it.contains("take profit") } -> "tp"
            closeC.any { it.contains("[sl") || it.contains("stop loss") } -> "sl"
            else -> ""
        }
        val level = outs.firstNotNullOfOrNull { d ->
            Regex("""\[(?:sl|tp)\s+([0-9]+(?:\.[0-9]+)?)""").find(d.comment.lowercase())?.groupValues?.get(1)?.toDoubleOrNull()
        }
        Trade(
            positionId = rows.first().positionId,
            symbol = ins.first().symbol,
            side = ins.first().side,
            openTime = ins.minOf { it.time },
            closeTime = outs.maxOf { it.time },
            entry = ins.sumOf { it.price * it.volume } / ins.sumOf { it.volume },
            exit = outs.sumOf { it.price * it.volume } / volOut,
            volume = volOut,
            profit = rows.sumOf { it.profit },
            swap = rows.sumOf { it.swap },
            commission = rows.sumOf { it.commission },
            deals = rows.sortedBy { it.time },
            closeReason = reason,
            closeLevel = level,
            openComment = ins.firstOrNull { it.comment.isNotBlank() }?.comment.orEmpty(),
        )
    }.sortedByDescending { it.closeTime }

/** "3: opened once, closed in 2 parts". */
internal fun dealsWords(t: Trade): String {
    fun times(n: Int) = if (n == 1) "once" else "$n times"
    val opened = t.deals.count { it.entry == "in" || it.entry == "in_out" }
    val closed = t.deals.count { it.entry == "out" || it.entry == "in_out" }
    return "${t.deals.size}: opened ${times(opened)}, closed ${if (closed > 1) "in $closed parts" else "once"}"
}

private fun fmtN(v: Double, digits: Int): String = String.format(Locale.UK, "%.${digits}f", v)

/** The member's journal on the hub: given only while they are signed in and the brand offers it. */
class HistoryJournal(val hub: HubSession, val api: Community, val traders: Boolean)

/** What History shows: the closed trades, or one of the journal's pages over them. */
private sealed interface HistoryView {
    data object Main : HistoryView
    data class Detail(val row: LedgerRow) : HistoryView
    data object Log : HistoryView
    data object Balances : HistoryView
    data object Sharing : HistoryView
    data class Shared(val owner: Person) : HistoryView
}

/**
 * The hub's journal entries closed since [sinceMs], newest first. With an
 * account, its synced trades and every trade logged by hand; else everything.
 * Pages of 500, a few at most: History reads a year at the longest.
 */
private suspend fun loadJournal(api: Community, login: Long?, everyAccount: Boolean, sinceMs: Long): List<JournalEntry> {
    suspend fun pages(account: Long?, source: String?): List<JournalEntry> {
        val out = ArrayList<JournalEntry>()
        var before: JournalCursor? = null
        repeat(6) {
            val page = api.journal(account = account, source = source, before = before, limit = 500, by = "closed")
            out += page.entries
            before = page.next ?: return out
            if ((page.entries.lastOrNull()?.let { it.closedMs ?: it.openedMs } ?: 0L) < sinceMs) return out
        }
        return out
    }
    return if (login != null && login > 0 && !everyAccount) pages(login, "trade") + pages(null, "manual") else pages(null, null)
}

/**
 * The journal entry of a row, made when an account trade has none yet: the
 * trade goes to the hub the way the background sync sends it, then is found
 * by its ticket. Null when it cannot be (no account, or not there yet).
 */
private suspend fun resolveEntry(api: Community, row: LedgerRow, login: Long, refs: List<ChannelRef>): Long? {
    row.entry?.id?.let { return it }
    val t = row.trade ?: return null
    if (login <= 0) return null
    val sync = com.golddesk.mobile.hub.JournalSync.toSync(t, refs) ?: return null
    api.sync(login, listOf(sync))
    val page = api.journal(account = login, source = "trade", before = JournalCursor(t.closeTime * 1000 + 1, Long.MAX_VALUE), limit = 50, by = "closed")
    return page.entries.firstOrNull { it.ticket == t.positionId && !it.manual }?.id
}

/**
 * Closed trades, and the member's journal on them. MT5 is the source of
 * truth: a trade from the account shows the account's facts, matched to its
 * journal entry by account and ticket ([ClosedTradeLedger]), and only a trade
 * logged by hand can be changed. With no [journal] (signed out, or the brand
 * does not offer it) it is the account's history alone; with no [session] but
 * a journal, the journal's trades alone. [start] opens one of the journal's
 * pages once ("log", "balances", "sharing"); [onStarted] says it was used.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun HistoryScreen(
    session: CoreSession?, contentPadding: PaddingValues, onError: (Throwable) -> Unit, setMenu: (List<MenuAction>) -> Unit = {},
    journal: HistoryJournal? = null, start: String = "", onStarted: () -> Unit = {}, onSignIn: (() -> Unit)? = null, onInfo: (String) -> Unit = {},
) {
    val context = LocalContext.current
    val prefs = remember { Prefs(context) }
    val state = session?.state
    var expandedTrade by remember(session) { mutableStateOf("") }
    // Digits per symbol from the broker spec, defaulting to 2 (gold and BTC).
    fun digitsFor(sym: String): Int = state?.specs?.get(sym)?.digits ?: 2
    // Opens on today; whatever you pick is what you come back to.
    var range by remember { mutableStateOf(prefs.historyRange) }
    var customFrom by remember { mutableStateOf(prefs.historyFrom) }
    var customTo by remember { mutableStateOf(prefs.historyTo) }
    var picking by remember { mutableStateOf(false) }
    val historyAccount = "${state?.login}@${state?.server}"
    var deals by remember(session, historyAccount) { mutableStateOf<List<CoreDeal>>(emptyList()) }
    var loading by remember(session, historyAccount) { mutableStateOf(false) }
    // A failed read says so on the screen with a way to try again, rather than
    // leaving an empty list that looks like a quiet day.
    var failed by remember(session, historyAccount) { mutableStateOf(false) }
    var reload by remember { mutableStateOf(0) }
    // Days and clocks in broker server time, as MT5 shows them: its "today"
    // starts at the server's midnight (21:00 UTC on Vantage), not ours. With
    // no account, the phone's own clock.
    val phoneOffset = remember { TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000L }
    val offset = if (state != null) state.serverUtcOffsetSeconds ?: 0L else phoneOffset
    val serverZone = remember(offset) { serverTimeZone(offset) }
    val fmt = remember(serverZone) { SimpleDateFormat("dd MMM HH:mm", Locale.UK).apply { timeZone = serverZone } }
    val dayFmt = remember(serverZone) { SimpleDateFormat("d MMM", Locale.UK).apply { timeZone = serverZone } }
    // Keyed on the choice, never on the clock: `now` moves every recomposition,
    // and keying on it would refetch /deals on every account poll.
    var window by remember { mutableStateOf(0L to 0L) }
    LaunchedEffect(range, customFrom, customTo, state?.balance, offset, reload) {
        val now = System.currentTimeMillis() / 1000
        val today = serverDayStart(now, offset)
        val from = when (range) {
            "today" -> today
            "week" -> today - 6 * 86_400
            "month" -> today - 29 * 86_400
            // A picked date is that calendar day on the server's clock.
            "custom" -> customFrom - offset
            else -> today - 364 * 86_400
        }
        // A custom range ends at the close of the day you picked, not its midnight.
        val to = if (range == "custom") customTo - offset else now + 60
        if (range == "custom" && (customFrom <= 0L || to <= from)) return@LaunchedEffect
        window = from to to
    }
    LaunchedEffect(session, historyAccount, window) {
        val s = session ?: return@LaunchedEffect
        if (window.second == 0L) return@LaunchedEffect
        // A trade belongs to the day it closed, as in MT5, so its opening deal
        // may sit well before the window: look back for it.
        loading = true
        try { deals = s.client.deals(window.first - 30 * 86_400, window.second); failed = false }
        catch (e: CancellationException) { throw e }
        catch (e: Exception) { failed = true; onError(e) }
        finally { loading = false }
    }
    // The member's journal: their notes on the account's trades, trades they
    // logged by hand, and synced trades this phone no longer holds.
    val login = state?.login ?: 0L
    var everyAccount by remember { mutableStateOf(false) }
    var hubRound by remember { mutableStateOf(0) }
    var entries by remember(journal, login) { mutableStateOf<List<JournalEntry>>(emptyList()) }
    var hubLoading by remember(journal, login) { mutableStateOf(false) }
    var hubFailed by remember(journal, login) { mutableStateOf<String?>(null) }
    LaunchedEffect(journal, login, window.first, everyAccount, hubRound) {
        val j = journal
        if (j == null) { entries = emptyList(); return@LaunchedEffect }
        if (window.second == 0L) return@LaunchedEffect
        hubLoading = true
        try { entries = loadJournal(j.api, login.takeIf { it > 0 }, everyAccount, (window.first - 30 * 86_400) * 1000); hubFailed = null }
        catch (e: CancellationException) { throw e }
        catch (e: Exception) { hubFailed = hubError(e) }
        finally { hubLoading = false }
    }

    if (picking) {
        val pickerState = rememberDateRangePickerState(
            initialSelectedStartDateMillis = customFrom.takeIf { it > 0 }?.times(1000),
            initialSelectedEndDateMillis = customTo.takeIf { it > 0 }?.times(1000),
        )
        DatePickerDialog(
            onDismissRequest = { picking = false },
            confirmButton = {
                val start0 = pickerState.selectedStartDateMillis
                val end = pickerState.selectedEndDateMillis
                TextButton(
                    enabled = start0 != null,
                    onClick = {
                        val s0 = (start0 ?: 0L) / 1000
                        // One tapped day means that day, so run the end to its midnight.
                        val e0 = ((end ?: start0 ?: 0L) / 1000) + 86_400
                        customFrom = s0; customTo = e0
                        prefs.historyFrom = s0; prefs.historyTo = e0
                        range = "custom"; prefs.historyRange = "custom"
                        picking = false
                    },
                ) { Text("Show these dates") }
            },
            dismissButton = { TextButton(onClick = { picking = false }) { Text("Cancel") } },
        ) {
            DateRangePicker(state = pickerState, showModeToggle = false)
        }
    }
    val allTrades = remember(deals) { aggregateTrades(deals) }
    // One list: the account's trades with their notes, synced ones it no longer
    // holds, and trades logged by hand. Never one trade twice.
    val allRows = remember(allTrades, entries, window, login, everyAccount) {
        ClosedTradeLedger.merge(allTrades, login.takeIf { it > 0 }, entries, window.first * 1000, window.second * 1000,
            account = if (everyAccount || login <= 0) null else login)
    }
    // Only offer instruments actually traded in this period, and fall back to
    // all of them if the saved one is not among them: a filter that silently
    // matches nothing is indistinguishable from a broken screen.
    // A brand limited to a few markets filters by those alone; a deal on
    // anything else still counts under "All".
    val markets = rememberMarkets(session)
    val symbols = remember(allRows, markets) { markets.offer(allRows.map { it.symbol }.filter { it.isNotBlank() }.distinct().sorted()) }
    var symbol by remember { mutableStateOf(prefs.historySymbol) }
    val shown = if (symbol.isNotEmpty() && symbol in symbols) symbol else ""
    // Where a trade came from, read from its opening comment: a channel name is
    // a signal, "AUTO …" is the strategy, "mobile"/adopted is by hand. This is
    // what shows gold is signals-only while the auto strategy runs BTC.
    var source by remember { mutableStateOf(prefs.historySource) }
    // Logged by hand only means something with the journal.
    val shownSource = if (source == ClosedTradeLedger.LOGGED && journal == null) "All" else source
    // Only a comment that names a channel the desk knows is a signal. The
    // list comes from the engine; until it arrives (or if it cannot), channel
    // trades sit under Other rather than being guessed at.
    var known by remember(session) { mutableStateOf<List<ChannelRef>?>(null) }
    var channelsFailed by remember(session) { mutableStateOf(false) }
    var strategyNames by remember(session) { mutableStateOf<Map<String, String>>(emptyMap()) }
    LaunchedEffect(session) {
        val s = session ?: return@LaunchedEffect
        runCatching { s.client.settings().strategies.associate { it.id to it.name } }.onSuccess { strategyNames = it }
    }
    LaunchedEffect(session) {
        val s = session ?: return@LaunchedEffect
        known = runCatching { s.client.signals().channels.map { ChannelRef(it.id, it.name) } }.getOrElse { channelsFailed = true; emptyList() }
    }
    val refs = known.orEmpty()
    // Each refresh's closed trades go on to the member's hub journal, in the
    // background and only what changed; nothing here waits for it. Once the
    // channels are known, so each trade says which one it came from.
    LaunchedEffect(deals, known, login) {
        // A paper account's trades are practice: they never go into the journal as a broker's.
        if (session?.paper == null && known != null && login > 0 && deals.isNotEmpty()) com.golddesk.mobile.hub.JournalSyncer.offer(context, login, deals, refs)
    }
    val sourceOf = remember(refs) { { r: LedgerRow -> ClosedTradeLedger.source(r, refs) } }
    val channelOf = remember(refs) { { r: LedgerRow -> ClosedTradeLedger.channel(r, refs) } }
    // Which channel's signals, when the signals are what you are looking at.
    // As with instruments, only channels that traded in the period are offered.
    val channels = remember(allRows, refs) { allRows.filter { sourceOf(it) == TradeOrigin.SIGNALS }.mapNotNull(channelOf).distinct().sorted() }
    val hasOther = remember(allRows, refs) { allRows.any { sourceOf(it) == TradeOrigin.OTHER } }
    var channel by remember { mutableStateOf(prefs.historyChannel) }
    val shownChannel = if (shownSource == TradeOrigin.SIGNALS && channel in channels) channel else ""
    // The member's tags on these trades, most used first.
    val tags = remember(allRows, journal) { if (journal == null) emptyList() else ClosedTradeLedger.tags(allRows) }
    var tag by remember { mutableStateOf("") }
    val shownTag = tags.firstOrNull { it.equals(tag, ignoreCase = true) }.orEmpty()
    val rows = remember(allRows, shown, shownSource, shownChannel, shownTag, refs) {
        ClosedTradeLedger.withTag(allRows, shownTag)
            .filter { shown.isEmpty() || it.symbol == shown }
            .filter { shownSource == "All" || sourceOf(it) == shownSource }
            .filter { shownChannel.isEmpty() || channelOf(it) == shownChannel }
    }
    // Multi-day rows for multi-day analytics views (Monthly Calendar, Mon-Fri Hour-of-day
    // heatmap, and Weekday breakdown). Even when "Today" is selected at the top, `deals`
    // and `entries` already hold the past 30 days in memory — reuse them so Mon-Fri and
    // the full month populate instead of leaving 4 of 5 weekdays and 30 of 31 days blank.
    val multiDayAllRows = remember(allTrades, entries, window, range, login, everyAccount, allRows) {
        if (range != "today") allRows
        else ClosedTradeLedger.merge(
            allTrades, login.takeIf { it > 0 }, entries,
            (window.first - 30 * 86_400) * 1000, window.second * 1000,
            account = if (everyAccount || login <= 0) null else login,
        )
    }
    val multiDayRows = remember(multiDayAllRows, shown, shownSource, shownChannel, shownTag, refs, range, rows) {
        if (range != "today") rows
        else ClosedTradeLedger.withTag(multiDayAllRows, shownTag)
            .filter { shown.isEmpty() || it.symbol == shown }
            .filter { shownSource == "All" || sourceOf(it) == shownSource }
            .filter { shownChannel.isEmpty() || channelOf(it) == shownChannel }
    }
    // One day of the month's calendar, tapped: the list under it shows that day only.
    var pickedDay by remember(range, shown, shownSource, shownChannel, shownTag) { mutableStateOf<Long?>(null) }
    val sourceName = remember(refs, strategyNames) { { r: LedgerRow ->
        val openComment = (r.trade?.openComment ?: r.entry?.openComment).orEmpty().trim()
        channelOf(r) ?: strategyName(openComment, strategyNames)
            ?: if (openComment.startsWith("layer:", ignoreCase = true)) "Added layer (auto-scale)"
            else when (sourceOf(r)) {
                TradeOrigin.AUTO -> "Strategies"; TradeOrigin.MANUAL -> "Manual trades"; TradeOrigin.SIGNALS -> "Signals"
                ClosedTradeLedger.LOGGED -> "Journal entries"; else -> "Other"
            }
    } }
    val total = ClosedTradeLedger.total(rows)
    // Every figure names its currency, and accounts in different currencies are never added together.
    val accountCurrency = state?.currency.orEmpty()
    val currencyOf: (LedgerRow) -> String = { r ->
        r.account?.let { com.golddesk.mobile.hub.TradeLevels.currency(context, it) }?.ifBlank { null }
            ?: if (r.kind == LedgerRow.Kind.ACCOUNT || r.account == login) accountCurrency else ""
    }
    val totals = remember(rows, accountCurrency) { ClosedTradeLedger.totals(rows, currencyOf) }
    val oneCurrency = ClosedTradeLedger.singleCurrency(totals)
    val mixedCurrencies = totals.size > 1
    fun money(v: Double): String = if (oneCurrency != null) com.golddesk.mobile.data.Money.format(v, oneCurrency, signed = true) else signed(v)
    // What the account was worth before this period's trades, including any
    // broker credit/equity in the account (not cash balance alone), using the
    // unfiltered period trades so filters still divide by real opening equity.
    // Trades logged by hand or from another account never touched it, so with
    // any in the list there is no percentage.
    val openFloating = state?.positions?.sumOf { it.net } ?: 0.0
    val totalPct = state?.let {
        ClosedTradeLedger.periodReturnPct(rows, allRows, it.balance, it.equity, openFloating, it.login)
    }
    val wins = rows.count { it.net > 0 }
    val losses = rows.count { it.net < 0 }
    val grossWin = rows.filter { it.net > 0 }.sumOf { it.net }
    val grossLoss = -rows.filter { it.net < 0 }.sumOf { it.net }
    var bySource by remember { mutableStateOf(false) }
    var showAnalytics by remember { mutableStateOf(false) }

    // A journal page over the list: a trade's page, Log a trade, balances, sharing.
    var view by remember { mutableStateOf<HistoryView>(HistoryView.Main) }
    val shownView = if (journal == null) HistoryView.Main else view
    LaunchedEffect(start, journal) {
        if (start.isEmpty()) return@LaunchedEffect
        // Signed out, the page it named cannot open; it must not pop up after a later sign-in.
        if (journal == null) { if (onSignIn != null) onStarted(); return@LaunchedEffect }
        view = when (start) { "log" -> HistoryView.Log; "balances" -> HistoryView.Balances; "sharing" -> HistoryView.Sharing; else -> HistoryView.Main }
        onStarted()
    }
    BackHandler(enabled = shownView != HistoryView.Main) {
        view = if (view is HistoryView.Shared) HistoryView.Sharing else HistoryView.Main
    }
    LaunchedEffect(rows, shownView, journal, everyAccount, bySource, login) {
        if (shownView != HistoryView.Main) { setMenu(emptyList()); return@LaunchedEffect }
        setMenu(buildList {
            add(MenuAction("Choose dates") { picking = true })
            if (journal != null && login > 0) add(MenuAction("All accounts", checked = everyAccount) { everyAccount = !everyAccount })
            add(MenuAction("Results by source", checked = bySource) { bySource = !bySource })
            if (journal != null) {
                add(MenuAction("Log a trade") { view = HistoryView.Log })
                add(MenuAction("Starting balances") { view = HistoryView.Balances })
                add(MenuAction("Share with a mentor") { view = HistoryView.Sharing })
            }
            add(MenuAction("Export as CSV") {
                val csv = buildString {
                    append("position,symbol,side,open_time,close_time,entry,exit,volume,profit,swap,commission,net,source\n")
                    for (r in rows) {
                        val t = r.trade ?: ClosedTradeLedger.asTrade(r.entry!!)
                        append("${if (r.kind == LedgerRow.Kind.LOGGED) "" else t.positionId},${csvText(t.symbol)},${t.side},${fmt.format(Date(t.openTime * 1000))},${fmt.format(Date(t.closeTime * 1000))},${t.entry},${t.exit},${t.volume},${t.profit},${t.swap},${t.commission},${t.net},${csvText(sourceName(r))}\n")
                    }
                }
                context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).apply { type = "text/csv"; putExtra(Intent.EXTRA_SUBJECT, "Talyon trades"); putExtra(Intent.EXTRA_TEXT, csv) }, "Export trades"))
            })
        })
    }

    // The trade being reviewed on the chart, with the signal time once it is
    // found (the review opens at once and gains the signal mark when it lands).
    var reviewing by remember(session) { mutableStateOf<Trade?>(null) }
    var signalTime by remember(reviewing) { mutableStateOf<Long?>(null) }
    LaunchedEffect(reviewing) {
        val t = reviewing ?: return@LaunchedEffect
        val s = session ?: return@LaunchedEffect
        if (TradeOrigin.sourceOf(t.openComment, refs) != TradeOrigin.SIGNALS) return@LaunchedEffect
        signalTime = runCatching {
            val records = s.client.signalHistory().map { SignalRef(it.message.channel, it.message.messageId, it.receivedMs) }
            signalTimeFor(t.openComment, t.openTime, records)
        }.getOrNull()
    }
    reviewing?.let { t ->
        val s = session
        val review = remember(t, signalTime) { TradeReview.fromDeals(t.deals, signalTime)?.copy(currency = session?.state?.currency.orEmpty()) }
        if (review != null && s != null) TradeReviewDialog(
            review = review,
            title = "Review #${t.positionId}",
            digits = digitsFor(t.symbol),
            loadBars = engineReviewBars(s.client),
            onClose = { reviewing = null },
        )
    }

    val j = journal
    if (j != null && shownView != HistoryView.Main) {
        val bars = remember(session, j) { session?.client?.let(::engineReviewBars) ?: hubReviewBars(j.hub) }
        when (val v = shownView) {
            is HistoryView.Detail -> {
                val t = v.row.trade
                val facts: (@Composable () -> Unit)? = if (t == null) null else ({
                    TradeFacts(t, marketName(markets.label(t.symbol)), digitsFor(t.symbol), serverZone, sourceName(v.row), onReview = if (session != null) ({ reviewing = t }) else null,
                        balanceAfter = state?.let { ClosedTradeLedger.balancesAfter(allRows, it.balance)[v.row.key] })
                })
                TradeDetailPage(
                    j.api, v.row, login.takeIf { it > 0 }, contentPadding, onInfo, bars, facts,
                    resolve = { resolveEntry(j.api, v.row, login, refs) },
                    onChanged = { hubRound++ }, onDeleted = { hubRound++; view = HistoryView.Main },
                )
            }
            HistoryView.Log -> LogTrade(j.api, contentPadding, onInfo) { e -> hubRound++; view = HistoryView.Detail(LedgerRow(LedgerRow.Kind.LOGGED, null, e)) }
            HistoryView.Balances -> Balances(j.hub, j.api, contentPadding, onInfo) { hubRound++ }
            HistoryView.Sharing -> Sharing(j.hub, j.api, contentPadding, j.traders, onInfo) { view = HistoryView.Shared(it) }
            is HistoryView.Shared -> SharedJournalPage(j.api, v.owner, contentPadding)
            HistoryView.Main -> Unit
        }
        return
    }

    // The closed trades are the screen. What the period made is one card, the
    // period is one row, and everything that narrows the list is behind Filter.
    var filtering by remember { mutableStateOf(false) }
    fun sourceLabel(s: String) = when (s) {
        ClosedTradeLedger.LOGGED -> "Journal entries"
        TradeOrigin.MANUAL -> "Manual trades"
        else -> s
    }
    val active = buildList {
        if (shownSource != "All") add(sourceLabel(shownSource) to { source = "All"; prefs.historySource = "All" })
        if (shownChannel.isNotEmpty()) add(shownChannel to { channel = ""; prefs.historyChannel = "" })
        if (shown.isNotEmpty()) add(markets.label(shown) to { symbol = ""; prefs.historySymbol = "" })
        if (shownTag.isNotEmpty()) add("#$shownTag" to { tag = "" })
    }
    if (filtering) ModalBottomSheet(onDismissRequest = { filtering = false }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Filter trades", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                if (active.isNotEmpty()) TextButton(onClick = { active.forEach { it.second() } }, modifier = Modifier.heightIn(min = MinTap)) { Text("Clear all") }
            }
            SectionTitle("Where it came from")
            val sources = listOf("All", TradeOrigin.SIGNALS, TradeOrigin.AUTO, TradeOrigin.MANUAL) +
                listOfNotNull(TradeOrigin.OTHER.takeIf { hasOther || shownSource == it }, ClosedTradeLedger.LOGGED.takeIf { journal != null })
            FilterChoices(sources.map { it to sourceLabel(it) }, shownSource) { source = it; prefs.historySource = it }
            if (shownSource == TradeOrigin.SIGNALS && channels.size > 1) {
                SectionTitle("Channel")
                FilterChoices(listOf("" to "Every channel") + channels.map { it to it }, shownChannel) { channel = it; prefs.historyChannel = it }
            }
            if (symbols.size > 1) {
                SectionTitle("Market")
                FilterChoices(listOf("" to "Every market") + symbols.map { it to markets.label(it) }, shown) { symbol = it; prefs.historySymbol = it }
            }
            if (tags.isNotEmpty()) {
                SectionTitle("Your tags")
                FilterChoices(listOf("" to "Any") + tags.map { it to "#$it" }, shownTag) { tag = it }
            }
            androidx.compose.material3.Button(onClick = { filtering = false }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                Text(if (rows.size == 1) "Show 1 trade" else "Show ${rows.size} trades")
            }
        }
    }
    Column(Modifier.fillMaxSize().padding(contentPadding)) {
        HistoryResult(
            result = if (mixedCurrencies) ClosedTradeLedger.totalWords(totals) else (if (total > 0.004) Glyph.UP + " " else if (total < -0.004) Glyph.DOWN + " " else "") + money(total),
            sign = if (mixedCurrencies || kotlin.math.abs(total) < 0.005) 0 else if (total > 0) 1 else -1,
            percent = totalPct?.takeIf { !mixedCurrencies }?.let { signed(it) + "%" },
            // A trade closed at exactly nothing (a stop moved to entry) is neither
            // won nor lost, so it is named rather than left as a gap in the counts.
            counts = if (rows.isEmpty()) "No closed trades" else (if (rows.size == 1) "1 trade" else "${rows.size} trades") + ", $wins won, $losses lost" +
                (rows.size - wins - losses).let { even -> if (even > 0) ", $even even" else "" },
            // Equity when broker credit or an open trade makes it differ from the balance.
            account = state?.let { st ->
                val differs = st.equity > 0.0 && kotlin.math.abs(st.equity - st.balance) >= 0.01
                "Balance " + com.golddesk.mobile.data.Money.format(st.balance, st.currency) + if (differs) ", equity " + com.golddesk.mobile.data.Money.format(st.equity, st.currency) else ""
            },
        )
        val customSet = customFrom > 0 && customTo > customFrom
        val customLabel = if (!customSet) null else {
            val first = dayFmt.format(Date(customFrom * 1000))
            val last = dayFmt.format(Date((customTo - 86_400) * 1000))
            if (first == last) first else "$first – $last"
        }
        PeriodControl(
            options = listOf("today" to "Today", "week" to "Week", "month" to "Month", "year" to "Year"),
            selected = range,
            onSelect = { k -> range = k; prefs.historyRange = k },
            rangeLabel = customLabel,
            rangeSelected = range == "custom",
            onPickDates = { picking = true },
            modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp),
        )
        HistoryViewRow(showAnalytics, { showAnalytics = it }, active, onFilter = { filtering = true })
        if (showAnalytics) {
            LazyColumn(
                Modifier.fillMaxWidth().weight(1f),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 6.dp, bottom = 20.dp),
            ) {
                item(key = "journal_analytics") {
                    JournalAnalyticsPanel(
                        rows = rows,
                        multiDayRows = multiDayRows,
                        multiDayScopeLabel = if (range == "today") "Last 30 days" else null,
                        currency = oneCurrency ?: state?.currency.orEmpty(),
                        serverZone = serverZone,
                        onSelectRow = { r -> if (journal != null) view = HistoryView.Detail(r) },
                    )
                }
                if (session != null) {
                    item(key = "excursion_and_slippage") {
                        androidx.compose.foundation.layout.Spacer(Modifier.height(12.dp))
                        ExcursionAndSlippageSection(
                            session = session,
                            days = when (range) { "today" -> 1; "week" -> 7; "year" -> 365; else -> 30 },
                            onInfo = onInfo,
                            onError = onError,
                        )
                    }
                }
            }
            return@Column
        }
    LazyColumn(Modifier.fillMaxWidth().weight(1f), contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 4.dp, bottom = 16.dp)) {
        // Signed out: one quiet line, never a wall in front of the trades.
        if (journal == null && onSignIn != null) item(key = "signin") {
            Text(
                "Sign in to write notes on your trades",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary,
                modifier = Modifier.fillMaxWidth().clickable(onClickLabel = "Sign in", onClick = onSignIn).heightIn(min = MinTap).padding(vertical = 12.dp),
            )
        }
        if (loading || (hubLoading && rows.isEmpty())) item(key = "loading") {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                LinearProgressIndicator(Modifier.fillMaxWidth())
                Text(if (loading) "Loading closed trades… The first download can take a minute. Other screens still work meanwhile." else "Loading your journal…", style = MaterialTheme.typography.bodySmall)
            }
        }
        val busy = loading || hubLoading
        // A month reads best as a calendar: each day in the colour and depth of its result.
        val totals = ClosedTradeLedger.days(rows, offset).associate { it.day to it.net }
        if (!busy && rows.isNotEmpty() && (range == "month" || bySource)) {
            if (range == "month") item(key = "calendar") { MonthCalendar(totals, pickedDay) { day -> pickedDay = if (pickedDay == day) null else day } }
            item(key = "digest") { MonthDigest(rows.groupBy(sourceName).map { (k, v) -> k to v.sumOf { it.net } }.sortedByDescending { it.second }, totals) }
            pickedDay?.let { day ->
                item(key = "picked") {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text("Showing " + journalDay(day, "EEEE d MMMM"), style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                        androidx.compose.material3.TextButton(onClick = { pickedDay = null }) { Text("Whole month") }
                    }
                }
            }
        }
        item(key = "state") {
            if (channelsFailed && shownSource != "All") {
                Hint("The channel list did not load, so no trade can be matched to a channel: signal trades show under Other until it does.")
            }
            hubFailed?.let { msg ->
                Hint("Your journal did not load: $msg")
                androidx.compose.material3.OutlinedButton(onClick = { hubRound++ }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Try again") }
            }
            if (failed && !loading) {
                Hint("Could not load closed trades from the broker. Check the desk is connected, then try again.")
                androidx.compose.material3.OutlinedButton(
                    onClick = { reload++ },
                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                ) { Text("Try again") }
            } else if (rows.isEmpty() && !busy) Hint(
                if (shownSource != "All" || shown.isNotEmpty() || shownTag.isNotEmpty()) "No closed trades match these filters. Choose All to see every trade."
                else if (range == "today") "Closed trades show here once a position closes. Nothing closed today yet; try Week or Month."
                else "Closed trades show here once a position closes. Try a longer range."
            )
        }
        // The balance after each trade on the account, walking back from the
        // current balance over all period trades so filters do not skew it.
        val balances = if (state != null) ClosedTradeLedger.balancesAfter(allRows, state.balance) else emptyMap()
        // A day's trades belong together, under the day and its total, and the
        // date only needs saying once for all of them.
        val shownRows = if (pickedDay != null) rows.filter { ClosedTradeLedger.dayOf(it, offset) == pickedDay } else rows
        for (d in ClosedTradeLedger.days(shownRows, offset)) {
            item(key = "d:${d.day}") {
                Row(Modifier.fillMaxWidth().padding(top = 14.dp, bottom = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(journalDay(d.day, "EEE d MMM"), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary, modifier = Modifier.weight(1f))
                    Text(if (mixedCurrencies) ClosedTradeLedger.totalWords(ClosedTradeLedger.totals(d.rows, currencyOf)) else money(d.net), style = MaterialTheme.typography.labelMedium,
                        color = if (kotlin.math.abs(d.net) < 0.005) MaterialTheme.colorScheme.onSurfaceVariant else if (d.net > 0) ProfitGreen else LossRed)
                }
            }
            items(d.rows, key = { it.key }) { r ->
                val t = r.trade ?: ClosedTradeLedger.asTrade(r.entry!!)
                val open = { view = HistoryView.Detail(r) }
                HistoryTradeRow(
                    t,
                    balanceAfter = balances[r.key],
                    expanded = journal == null && r.key == expandedTrade,
                    market = if (shown.isEmpty()) marketName(markets.label(r.symbol)) else null,
                    zone = serverZone,
                    digits = digitsFor(r.symbol),
                    onReview = if (r.trade != null && session != null) ({ reviewing = r.trade }) else null,
                    source = sourceName(r),
                    note = if (journal != null) r.note else null,
                ) { if (journal != null) open() else expandedTrade = if (r.key == expandedTrade) "" else r.key }
            }
        }
        // The period's detail and the account's standing, after the trades:
        // they change slowly and are not what History is opened for, so they
        // never push the trades down.
        item(key = "period") {
            if (rows.isNotEmpty()) {
                SectionTitle("This period")
                if (mixedCurrencies) {
                    KeyValue("Won", "$wins trades")
                    KeyValue("Lost", "$losses trades")
                    Hint("These trades are in more than one currency, so they are not added together. Pick one account to see its totals.")
                } else {
                    KeyValue("Won", "${money(grossWin)} over $wins", ProfitGreen)
                    KeyValue("Lost", "${money(-grossLoss)} over $losses", LossRed)
                    KeyValue("Average trade", money(total / rows.size), if (total >= 0) ProfitGreen else LossRed)
                    if (grossLoss > 0) KeyValue("Profit factor", String.format(Locale.UK, "%.2f", grossWin / grossLoss))
                }
            }
            if (state != null) {
                SectionTitle("Account now")
                val c = state.currency
                KeyValue("Equity", com.golddesk.mobile.data.Money.format(state.equity, c))
                KeyValue("Margin used / free", "${com.golddesk.mobile.data.Money.format(state.margin, c)} / ${com.golddesk.mobile.data.Money.format(state.marginFree, c)}")
                KeyValue("Margin level", if (state.marginLevel > 0) String.format(Locale.UK, "%.0f%%", state.marginLevel) else "no positions")
                val floating = state.positions.sumOf { it.net }
                KeyValue("Open profit and loss", com.golddesk.mobile.data.Money.format(floating, c, signed = true), if (kotlin.math.abs(floating) < 0.005) MaterialTheme.colorScheme.onSurface else if (floating > 0) ProfitGreen else LossRed)
                state.dailyTarget?.let { t ->
                    if (t.startEquity > 0) KeyValue(
                        "Daily target",
                        if (t.hit) "reached: ${signed(t.gainPct)}%"
                        else "${signed(t.gainPct)}% of ${String.format(Locale.UK, "%.2f", t.targetPct)}%",
                        if (t.hit) ProfitGreen else MaterialTheme.colorScheme.onSurface,
                    )
                }
            }
        }
    }
    }
}

/** What the period made, how many trades it took, and what the account holds now. */
@Composable
@OptIn(ExperimentalLayoutApi::class)
internal fun HistoryResult(result: String, sign: Int, percent: String?, counts: String, account: String?) {
    val scheme = MaterialTheme.colorScheme
    val tone = if (sign == 0) scheme.onSurface else if (sign > 0) ProfitGreen else LossRed
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(top = 8.dp).testTag("history-result")) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(result, style = MaterialTheme.typography.headlineSmall, color = tone)
            percent?.let { Text(it, style = MaterialTheme.typography.titleMedium, color = tone, maxLines = 1) }
        }
        Text(counts, style = MaterialTheme.typography.bodyMedium, color = scheme.onSurface)
        account?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant) }
    }
}

/** Trades or Performance on the left, Filter on the right, and what the list is narrowed to under them, each with its own way off. */
@Composable
internal fun HistoryViewRow(performance: Boolean, onPerformance: (Boolean) -> Unit, active: List<Pair<String, () -> Unit>>, onFilter: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(end = 8.dp, top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        HistoryTabs(listOf("Trades", "Performance"), if (performance) 1 else 0, { onPerformance(it == 1) }, Modifier.weight(1f))
        TextButton(onClick = onFilter, modifier = Modifier.heightIn(min = MinTap)) {
            androidx.compose.material3.Icon(androidx.compose.material.icons.Icons.Outlined.FilterList, null, Modifier.size(20.dp))
            Text(if (active.isEmpty()) " Filter" else " Filter (${active.size})", maxLines = 1, softWrap = false)
        }
    }
    if (active.isNotEmpty()) Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for ((label, off) in active) androidx.compose.material3.InputChip(
            selected = true, onClick = off, label = { Text(label, maxLines = 1) },
            trailingIcon = { androidx.compose.material3.Icon(androidx.compose.material.icons.Icons.Filled.Close, "Remove this filter", Modifier.size(16.dp)) },
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun FilterChoices(options: List<Pair<String, String>>, selected: String, onSelect: (String) -> Unit) =
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for ((key, label) in options) SmallChip(label, key == selected) { onSelect(key) }
    }

/** How it closed, in words that need no colour. */
/** Text as one CSV cell: quoted when it holds a comma, a quote or a line break. */
internal fun csvText(s: String): String =
    if (s.any { it == ',' || it == '"' || it == '\n' || it == '\r' }) "\"" + s.replace("\"", "\"\"") + "\"" else s

private fun closedWords(t: Trade): String = when (t.closeReason) { "tp" -> "✓ Target"; "sl" -> "✕ Stop"; else -> "Closed" }

/**
 * One closed trade in History, always two lines: what it was and what it made,
 * then when, for how long, where it came from and how it closed. Everything
 * else is on its page, a tap away. [market] is said only when the list holds
 * more than one. [note] is the first line of the member's own notes.
 */
@Composable
internal fun HistoryTradeRow(
    t: Trade,
    balanceAfter: Double?,
    expanded: Boolean,
    market: String?,
    zone: TimeZone,
    digits: Int,
    onReview: (() -> Unit)? = null,
    source: String? = null,
    note: String? = null,
    onToggle: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    val clock = remember(zone) { SimpleDateFormat("HH:mm", Locale.UK).apply { timeZone = zone } }
    Column(Modifier.fillMaxWidth().clickable(onClickLabel = "Open this trade", onClick = onToggle)) {
        Column(Modifier.fillMaxWidth().heightIn(min = MinTap).padding(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(2.dp, Alignment.CenterVertically)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "${if (t.side == "buy") Glyph.UP + " Buy" else Glyph.DOWN + " Sell"}${market?.let { " $it" }.orEmpty()} ${com.golddesk.mobile.trading.TradeMath.format(t.volume)}",
                    style = MaterialTheme.typography.titleSmall, color = scheme.onSurface, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
                )
                Text(signed(t.net), style = MaterialTheme.typography.titleMedium, maxLines = 1, softWrap = false,
                    color = if (kotlin.math.abs(t.net) < 0.005) scheme.onSurface else if (t.net > 0) ProfitGreen else LossRed)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val held = heldFor(t.openTime, t.closeTime)
                Text(
                    listOfNotNull(clock.format(Date(t.closeTime * 1000)), held.takeIf { it.isNotEmpty() }?.let { "held $it" }, source?.takeIf { it.isNotBlank() }).joinToString(", "),
                    style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
                )
                Text(closedWords(t), style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1, softWrap = false)
            }
            // The member's own words, marked as theirs by the gold.
            if (!note.isNullOrEmpty()) Text("“$note”", style = MaterialTheme.typography.bodySmall, color = scheme.primary, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
        }
        if (expanded) Box(Modifier.padding(bottom = 8.dp)) { TradeTicket(t, digits, zone, onReview, balanceAfter) }
        HorizontalDivider(color = scheme.outline.copy(alpha = 0.25f))
    }
}

/**
 * Replay first, then the trade's facts in pairs. The broker does not give us
 * the resting stop and target after the fact, so what closed it, and at what
 * level, is what we show. Costs are said only when there were any.
 */
@Composable
private fun TradeTicket(t: Trade, digits: Int, zone: TimeZone, onReview: (() -> Unit)?, balanceAfter: Double? = null) {
    val fmt = remember(zone) { SimpleDateFormat("d MMM, HH:mm", Locale.UK).apply { timeZone = zone } }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (onReview != null) androidx.compose.material3.Button(onClick = onReview, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("▶ Replay this trade") }
        val at = t.closeLevel?.let { " at ${fmtN(it, digits)}" }.orEmpty()
        val facts = buildList {
            add("Entry" to if (t.entry > 0) fmtN(t.entry, digits) else "Not known")
            add("Exit" to if (t.exit > 0) fmtN(t.exit, digits) else "Not known")
            add("Opened" to fmt.format(Date(t.openTime * 1000)))
            add("Closed" to fmt.format(Date(t.closeTime * 1000)))
            add("Size" to com.golddesk.mobile.trading.TradeMath.format(t.volume) + " lots")
            add("Closed by" to if (t.closeReason.isEmpty()) "By hand or other" else closedWords(t) + at)
            val costs = kotlin.math.abs(t.swap) >= 0.005 || kotlin.math.abs(t.commission) >= 0.005
            if (costs) add("Before costs" to signed(t.profit))
            if (kotlin.math.abs(t.swap) >= 0.005) add("Swap" to signed(t.swap))
            if (kotlin.math.abs(t.commission) >= 0.005) add("Commission" to signed(t.commission))
            add("Net" to signed(t.net))
            balanceAfter?.let { add("Balance after" to String.format(Locale.UK, "%,.2f", it)) }
            add("Ticket" to "#${t.positionId}")
            if (t.openComment.isNotBlank()) add("Opened by" to t.openComment)
            if (t.deals.size > 2) add("Deals" to dealsWords(t))
        }
        for (pair in facts.chunked(2)) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            for ((label, value) in pair) Column(Modifier.weight(1f)) {
                Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(value, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface)
            }
            if (pair.size == 1) androidx.compose.foundation.layout.Spacer(Modifier.weight(1f))
        }
    }
}

/** An account trade's locked facts on its page: what it made, where it came from, then the replay and the ticket. */
@Composable
internal fun TradeFacts(t: Trade, market: String, digits: Int, zone: TimeZone, source: String, onReview: (() -> Unit)?, balanceAfter: Double? = null) {
    Text("${if (t.side == "buy") Glyph.UP + " Buy" else Glyph.DOWN + " Sell"} $market", style = MaterialTheme.typography.titleMedium)
    Text(
        signed(t.net), style = MaterialTheme.typography.headlineSmall,
        color = if (kotlin.math.abs(t.net) < 0.005) MaterialTheme.colorScheme.onSurface else if (t.net > 0) ProfitGreen else LossRed,
    )
    Hint(listOf(source, heldFor(t.openTime, t.closeTime).let { if (it.isEmpty()) "" else "held $it" }).filter { it.isNotBlank() }.joinToString(", "))
    TradeTicket(t, digits, zone, onReview, balanceAfter)
}

/** Each closed trade's net added to the broker day it closed on, keyed by that day's number since 1970. */
internal fun dayTotals(trades: List<Trade>, offsetSeconds: Long): Map<Long, Double> =
    trades.groupBy { Math.floorDiv(it.closeTime + offsetSeconds, 86_400L) }.mapValues { (_, t) -> t.sumOf { it.net } }

/** The period's net by where each trade came from, best first. */
internal fun sourceTotals(trades: List<Trade>, name: (Trade) -> String): List<Pair<String, Double>> =
    trades.groupBy(name).map { (k, v) -> k to v.sumOf { it.net } }.sortedByDescending { it.second }

/** The best and the worst day of [dayTotals] as (day, net); null until two days have trades. */
internal fun bestAndWorst(totals: Map<Long, Double>): Pair<Pair<Long, Double>, Pair<Long, Double>>? {
    if (totals.size < 2) return null
    val best = totals.maxByOrNull { it.value } ?: return null
    val worst = totals.minByOrNull { it.value } ?: return null
    return (best.key to best.value) to (worst.key to worst.value)
}

/** A broker-day number as words, "Wed 5" by default. */
internal fun journalDay(day: Long, pattern: String = "EEE d"): String =
    SimpleDateFormat(pattern, Locale.UK).apply { timeZone = TimeZone.getTimeZone("UTC") }.format(Date(day * 86_400_000L))

/** Under the calendar: the month split by source, then its best and worst day. */
@Composable
private fun MonthDigest(rows: List<Pair<String, Double>>, totals: Map<Long, Double>) {
    val scheme = MaterialTheme.colorScheme
    Column(Modifier.fillMaxWidth().padding(bottom = 6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (rows.size > 1 || rows.firstOrNull()?.first != "Other") androidx.compose.material3.Surface(
            Modifier.fillMaxWidth(), shape = androidx.compose.foundation.shape.RoundedCornerShape(Radius.section), color = scheme.surface,
            border = androidx.compose.foundation.BorderStroke(1.dp, scheme.outline),
        ) {
            Column(Modifier.padding(horizontal = Space.l, vertical = Space.m), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("By source", style = MaterialTheme.typography.titleSmall)
                for ((source, net) in rows) {
                    val tone = if (kotlin.math.abs(net) < 0.005) scheme.onSurfaceVariant else if (net > 0) ProfitGreen else LossRed
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.padding(end = 8.dp).size(8.dp).background(tone, androidx.compose.foundation.shape.CircleShape))
                        Text(source, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        Text(signed(net), style = MaterialTheme.typography.titleSmall, color = tone, maxLines = 1)
                    }
                }
            }
        }
        bestAndWorst(totals)?.let { (best, worst) ->
            Row(Modifier.fillMaxWidth()) {
                Text("Best day ${journalDay(best.first)} · ${signed(best.second)}", style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1, modifier = Modifier.weight(1f))
                Text("Worst ${journalDay(worst.first)} · ${signed(worst.second)}", style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1)
            }
        }
    }
}

/**
 * The month of the newest closed trade as a calendar, Monday first; deeper
 * colour is a bigger day. A day with trades is tapped to show only its trades.
 */
@Composable
private fun MonthCalendar(totals: Map<Long, Double>, picked: Long?, onPick: (Long) -> Unit) {
    val newest = totals.keys.maxOrNull() ?: return
    val cal = java.util.Calendar.getInstance(TimeZone.getTimeZone("UTC")).apply { timeInMillis = newest * 86_400_000L; set(java.util.Calendar.DAY_OF_MONTH, 1) }
    val first = cal.timeInMillis / 86_400_000L
    val days = cal.getActualMaximum(java.util.Calendar.DAY_OF_MONTH)
    val lead = ((cal.get(java.util.Calendar.DAY_OF_WEEK) + 5) % 7)
    val biggest = totals.values.maxOfOrNull { kotlin.math.abs(it) }?.takeIf { it > 0 } ?: 1.0
    val scheme = MaterialTheme.colorScheme
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(SimpleDateFormat("MMMM yyyy", Locale.UK).apply { timeZone = TimeZone.getTimeZone("UTC") }.format(Date(first * 86_400_000L)),
            style = MaterialTheme.typography.titleSmall)
        Row(Modifier.fillMaxWidth()) { for (d in listOf("M", "T", "W", "T", "F", "S", "S")) Text(d, Modifier.weight(1f), style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant, textAlign = androidx.compose.ui.text.style.TextAlign.Center) }
        val cells = lead + days
        for (week in 0 until (cells + 6) / 7) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            for (col in 0 until 7) {
                val n = week * 7 + col - lead
                val day = first + n
                val v = totals[day]
                val tone = when { v == null -> scheme.surfaceVariant; v >= 0 -> ProfitGreen; else -> LossRed }
                val alpha = if (v == null) 1f else (0.25f + 0.6f * (kotlin.math.abs(v) / biggest).toFloat()).coerceIn(0.25f, 0.85f)
                val cell = androidx.compose.foundation.shape.RoundedCornerShape(6.dp)
                val tap = if (v != null && n in 0 until days) Modifier.clip(cell).clickable(onClickLabel = "Show this day's trades") { onPick(day) } else Modifier
                val ring = if (day == picked && v != null) Modifier.border(2.dp, scheme.onSurface, cell) else Modifier
                Box(Modifier.weight(1f).aspectRatio(1f).then(tap).then(ring).background(if (n in 0 until days) tone.copy(alpha = if (v == null) 0.5f else alpha) else androidx.compose.ui.graphics.Color.Transparent,
                    androidx.compose.foundation.shape.RoundedCornerShape(6.dp)), contentAlignment = Alignment.Center) {
                    if (n in 0 until days) Text("${n + 1}", style = MaterialTheme.typography.labelSmall, color = if (v == null) scheme.onSurfaceVariant else scheme.onSurface)
                }
            }
        }
    }
}
