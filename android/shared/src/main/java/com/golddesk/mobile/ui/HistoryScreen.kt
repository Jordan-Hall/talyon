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

private fun fmtN(v: Double, digits: Int): String = String.format(Locale.UK, "%.${digits}f", v)

@Composable
private fun DetailRow(label: String, value: String, valueColor: androidx.compose.ui.graphics.Color? = null) {
    Row(Modifier.fillMaxWidth().padding(vertical = 2.dp)) {
        Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
        Text(value, style = MaterialTheme.typography.bodySmall, color = valueColor ?: MaterialTheme.colorScheme.onSurface)
    }
}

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
        if (known != null && login > 0 && deals.isNotEmpty()) com.golddesk.mobile.hub.JournalSyncer.offer(context, login, deals, refs)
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
                        append("${if (r.kind == LedgerRow.Kind.LOGGED) "" else t.positionId},${t.symbol},${t.side},${fmt.format(Date(t.openTime * 1000))},${fmt.format(Date(t.closeTime * 1000))},${t.entry},${t.exit},${t.volume},${t.profit},${t.swap},${t.commission},${t.net},${sourceName(r).replace(",", " ")}\n")
                    }
                }
                context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).apply { type = "text/csv"; putExtra(Intent.EXTRA_SUBJECT, "gold-desk trades"); putExtra(Intent.EXTRA_TEXT, csv) }, "Export trades"))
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
                    TradeFacts(t, marketName(markets.label(t.symbol)), digitsFor(t.symbol), serverZone, sourceName(v.row), onReview = if (session != null) ({ reviewing = t }) else null)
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

    // The closed trades are the screen. The period's result and the balance
    // sit in one slim strip, the tabs and filters in compact rows under it.
    Column(Modifier.fillMaxSize().padding(contentPadding)) {
        androidx.compose.material3.Surface(Modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.surface) {
            Row(Modifier.padding(horizontal = 16.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Result for this period", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                    Row(verticalAlignment = Alignment.Bottom) {
                        Text(if (mixedCurrencies) ClosedTradeLedger.totalWords(totals) else (if (total > 0.004) Glyph.UP + " " else if (total < -0.004) Glyph.DOWN + " " else "") + money(total),
                            style = if (mixedCurrencies) MaterialTheme.typography.titleMedium else MaterialTheme.typography.titleLarge, maxLines = 2,
                            color = if (mixedCurrencies || kotlin.math.abs(total) < 0.005) MaterialTheme.colorScheme.onSurface else if (total > 0) ProfitGreen else LossRed)
                        Text(
                            if (totalPct != null && !mixedCurrencies) "  " + signed(totalPct) + "%" else "",
                            style = MaterialTheme.typography.labelLarge, maxLines = 1,
                            color = if (kotlin.math.abs(total) < 0.005) MaterialTheme.colorScheme.onSurfaceVariant else if (total > 0) ProfitGreen else LossRed,
                            modifier = Modifier.padding(bottom = 2.dp),
                        )
                    }
                    Text(
                        // A trade closed at exactly nothing (a stop moved to entry) is
                        // neither won nor lost, so it is named rather than left for the
                        // reader to find as the gap between the counts.
                        "${rows.size} trades: $wins won, $losses lost" +
                            (rows.size - wins - losses).let { even -> if (even > 0) ", $even broke even" else "" } +
                            if (rows.isNotEmpty()) String.format(Locale.UK, " · %.0f%% won", wins * 100.0 / rows.size) else "",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                    )
                }
                // Show equity prominently when broker credit or open P&L makes
                // it differ from cash balance; otherwise balance alone.
                if (state != null) Column(horizontalAlignment = Alignment.End, modifier = Modifier.padding(start = 12.dp)) {
                    val hasEquityDiff = state.equity > 0.0 && kotlin.math.abs(state.equity - state.balance) >= 0.01
                    Text(if (hasEquityDiff) "Equity" else "Balance", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                    Text(com.golddesk.mobile.data.Money.format(if (hasEquityDiff) state.equity else state.balance, state.currency), style = MaterialTheme.typography.titleSmall, maxLines = 1)
                    if (hasEquityDiff) {
                        Text("Bal ${com.golddesk.mobile.data.Money.format(state.balance, state.currency)}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                    }
                }
            }
        }
        // Trades and Performance are tabs; under them the period is one
        // segmented row with the date button pinned at its end, and the source,
        // channel and market are one slim line of drop-downs. The three rows of
        // large chips that stood here took a third of the screen.
        HistoryTabs(
            labels = listOf("Trades", "Performance"),
            selected = if (showAnalytics) 1 else 0,
            onSelect = { showAnalytics = it == 1 },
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
        // Signals vs the auto strategy vs by hand, the channel when signals are
        // shown, then one instrument at a time. The channel and market lists
        // hide when the period holds only one: a filter with a single choice
        // is noise. "Manual trades" were placed by hand at the broker;
        // "Journal entries" were written into the journal and MT5 has no deal.
        fun sourceLabel(s: String) = when (s) {
            ClosedTradeLedger.LOGGED -> "Journal entries"
            TradeOrigin.MANUAL -> "Manual trades"
            else -> s
        }
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, top = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val sources = listOf("All", TradeOrigin.SIGNALS, TradeOrigin.AUTO, TradeOrigin.MANUAL) +
                listOfNotNull(TradeOrigin.OTHER.takeIf { hasOther || shownSource == it }, ClosedTradeLedger.LOGGED.takeIf { journal != null })
            FilterDropdown(
                label = "Source",
                value = sourceLabel(shownSource),
                options = sources.map { it to sourceLabel(it) },
                selected = shownSource,
                active = shownSource != "All",
                onSelect = { s -> source = s; prefs.historySource = s },
            )
            if (shownSource == TradeOrigin.SIGNALS && channels.size > 1) {
                FilterDropdown(
                    label = "Channel",
                    value = shownChannel.ifEmpty { "All" },
                    options = listOf("" to "Every channel") + channels.map { it to it },
                    selected = shownChannel,
                    active = shownChannel.isNotEmpty(),
                    onSelect = { ch -> channel = ch; prefs.historyChannel = ch },
                )
            }
            if (symbols.size > 1) {
                FilterDropdown(
                    label = "Market",
                    value = if (shown.isEmpty()) "All" else markets.label(shown),
                    options = listOf("" to "Every market") + symbols.map { it to markets.label(it) },
                    selected = shown,
                    active = shown.isNotEmpty(),
                    onSelect = { sym -> symbol = sym; prefs.historySymbol = sym },
                )
            }
        }
        // The member's tags, one at a time.
        if (tags.isNotEmpty()) {
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, top = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                for (x in tags) {
                    SmallChip(
                        label = "#$x",
                        selected = shownTag.equals(x, ignoreCase = true),
                        onClick = { tag = if (shownTag.equals(x, ignoreCase = true)) "" else x },
                    )
                }
            }
        }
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
                    onNote = if (journal != null) open else null,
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
                SectionTitle("Account ${state.login}")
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

/**
 * One closed trade in History: direction and size, when and at what prices,
 * the result with its sign, and how it closed in words beside the coloured
 * edge. A tap opens the full ticket under it, or the trade's page with the
 * journal. [market] is said only when the list holds more than one market.
 * [source] is where it came from. [note] is the first line of the member's
 * notes, under a gold rule; empty offers [onNote] as "Add a note"; null (no
 * journal) shows neither. [balanceAfter] is null for a trade off the account.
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
    onNote: (() -> Unit)? = null,
    onToggle: () -> Unit,
) {
    val fmt = remember(zone) { SimpleDateFormat("dd MMM HH:mm", Locale.UK).apply { timeZone = zone } }
    val dayFmt = remember(zone) { SimpleDateFormat("d MMM", Locale.UK).apply { timeZone = zone } }
    val timeFmt = remember(zone) { SimpleDateFormat("HH:mm", Locale.UK).apply { timeZone = zone } }
    // Green edge if a target closed it, red if a stop did, none if it
    // was closed by hand. The bar is the at-a-glance answer to "did
    // this hit TP or get stopped".
    val edge = when (t.closeReason) { "tp" -> ProfitGreen; "sl" -> LossRed; else -> Color.Transparent }
    Column(
        Modifier.fillMaxWidth()
            .clickable(onClick = onToggle)
            .padding(vertical = 5.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            // The close-reason bar.
            Box(Modifier.width(3.dp).height(34.dp).background(edge))
            Gap(8)
            Column(Modifier.weight(1f)) {
                // The symbol is only worth repeating when the list has
                // more than one in it.
                val head = buildString {
                    append(if (t.side == "buy") Glyph.UP else Glyph.DOWN).append(' ')
                    append(t.side.replaceFirstChar { c -> c.uppercase() })
                    if (market != null) append(" ").append(market)
                    append(' ').append(String.format(Locale.UK, "%.2f", t.volume))
                }
                Text(head, style = MaterialTheme.typography.titleSmall, color = if (t.side == "buy") ProfitGreen else LossRed)
                // Closed the same day it opened, which nearly all of
                // them are, so the date is not said twice.
                val open = Date(t.openTime * 1000)
                val close = Date(t.closeTime * 1000)
                val sameDay = dayFmt.format(open) == dayFmt.format(close)
                // The day heading above already says the date, so a
                // trade that opened and closed under it needs only
                // the clock. One that ran overnight still says when.
                val span = "Closed ${timeFmt.format(close)}, opened ${if (sameDay) timeFmt.format(open) else fmt.format(open)}"
                val detail = buildString {
                    append(span)
                    // A trade logged by hand may have no prices.
                    if (t.entry > 0 || t.exit > 0) {
                        append("  ·  ")
                        append(String.format(Locale.UK, "%.2f", t.entry))
                        append(" → ").append(String.format(Locale.UK, "%.2f", t.exit))
                    }
                    // Costs are nearly always zero on this account, so
                    // they are said only when they are not.
                    if (kotlin.math.abs(t.swap) >= 0.005) append("  ·  swap ").append(signed(t.swap))
                    if (kotlin.math.abs(t.commission) >= 0.005) append("  ·  commission ").append(signed(t.commission))
                    if (t.deals.size > 2) append("  ·  ").append(t.deals.size).append(" deals")
                    if (!source.isNullOrBlank()) append("  ·  ").append(source)
                }
                Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Column(horizontalAlignment = Alignment.End) {
                // Sign, arrow and colour; a trade that closed at nothing has none of them.
                Text(
                    (if (t.net > 0.004) Glyph.UP + " " else if (t.net < -0.004) Glyph.DOWN + " " else "") + signed(t.net),
                    style = MaterialTheme.typography.titleMedium,
                    color = if (kotlin.math.abs(t.net) < 0.005) MaterialTheme.colorScheme.onSurface else if (t.net > 0) ProfitGreen else LossRed,
                )
                // How it closed, in words: the edge bar alone was colour only.
                Text(
                    when (t.closeReason) { "tp" -> "✓ target"; "sl" -> "✕ stop"; else -> "closed" } + (balanceAfter?.let { " · " + String.format(Locale.UK, "%.2f", it) } ?: ""),
                    style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        // The member's note, one line under a gold rule; or the way to write one.
        val gold = MaterialTheme.colorScheme.primary
        if (!note.isNullOrEmpty()) {
            Row(Modifier.fillMaxWidth().padding(start = 11.dp, top = 4.dp).height(androidx.compose.foundation.layout.IntrinsicSize.Min), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.width(2.dp).fillMaxHeight().background(gold))
                androidx.compose.foundation.layout.Spacer(Modifier.width(8.dp))
                Text(note, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
            }
        } else if (note != null && onNote != null) {
            Text(
                "Add a note",
                style = MaterialTheme.typography.labelMedium, color = gold,
                modifier = Modifier.padding(start = 11.dp).clickable(onClickLabel = "Add a note to this trade", onClick = onNote).heightIn(min = MinTap).padding(vertical = 12.dp),
            )
        }
        if (expanded) {
            Column(Modifier.fillMaxWidth().padding(start = 11.dp, top = 6.dp, bottom = 2.dp)) {
                TradeTicket(t, digits, zone, onReview)
            }
        }
        HorizontalDivider(Modifier.padding(top = 7.dp), color = MaterialTheme.colorScheme.outline.copy(alpha = 0.25f))
    }
}

/**
 * The full ticket, the way MT5 lays it out. Only the lines we actually know
 * are shown; the broker does not give us the resting SL/TP after the fact,
 * so what closed it, and at what level, is what we show.
 */
@Composable
private fun TradeTicket(t: Trade, digits: Int, zone: TimeZone, onReview: (() -> Unit)?) {
    val fmt = remember(zone) { SimpleDateFormat("dd MMM HH:mm", Locale.UK).apply { timeZone = zone } }
    val edge = when (t.closeReason) { "tp" -> ProfitGreen; "sl" -> LossRed; else -> Color.Transparent }
    // The trade on the chart at the time, with a candle-by-candle replay.
    if (onReview != null) {
        androidx.compose.material3.OutlinedButton(
            onClick = onReview,
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).padding(bottom = 4.dp),
        ) { Text("▶ Review on chart") }
    }
    DetailRow("Ticket", "#${t.positionId}")
    DetailRow("Opened", fmt.format(Date(t.openTime * 1000)))
    DetailRow("Closed", fmt.format(Date(t.closeTime * 1000)))
    DetailRow("Entry → exit", "${fmtN(t.entry, digits)} → ${fmtN(t.exit, digits)}")
    DetailRow("Size", String.format(Locale.UK, "%.2f lots", t.volume))
    val closedBy = when (t.closeReason) {
        "tp" -> "✓ Target" + (t.closeLevel?.let { " at ${fmtN(it, digits)}" } ?: "")
        "sl" -> "✕ Stop" + (t.closeLevel?.let { " at ${fmtN(it, digits)}" } ?: "")
        else -> "By hand or other"
    }
    DetailRow("Closed by", closedBy, edge.takeIf { t.closeReason.isNotEmpty() })
    DetailRow("Profit", signed(t.profit), if (t.profit >= 0) ProfitGreen else LossRed)
    if (kotlin.math.abs(t.swap) >= 0.005) DetailRow("Swap", signed(t.swap))
    if (kotlin.math.abs(t.commission) >= 0.005) DetailRow("Commission", signed(t.commission))
    DetailRow("Net", signed(t.net), if (t.net >= 0) ProfitGreen else LossRed)
    if (t.openComment.isNotBlank()) DetailRow("Opened by", t.openComment)
    if (t.deals.size > 2) DetailRow("Deals", "${t.deals.size} (layered)")
}

/** An account trade's locked facts on its page: what, the result, where from, then the ticket. */
@Composable
private fun TradeFacts(t: Trade, market: String, digits: Int, zone: TimeZone, source: String, onReview: (() -> Unit)?) {
    Text(
        "${if (t.side == "buy") Glyph.UP else Glyph.DOWN} ${t.side.replaceFirstChar { it.uppercase() }} $market ${String.format(Locale.UK, "%.2f", t.volume)}",
        style = MaterialTheme.typography.titleMedium, color = if (t.side == "buy") ProfitGreen else LossRed,
    )
    Text(
        signed(t.net), style = MaterialTheme.typography.headlineSmall,
        color = if (kotlin.math.abs(t.net) < 0.005) MaterialTheme.colorScheme.onSurface else if (t.net > 0) ProfitGreen else LossRed,
    )
    Hint(source)
    TradeTicket(t, digits, zone, onReview)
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
