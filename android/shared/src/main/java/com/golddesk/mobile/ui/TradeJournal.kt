@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.JournalDealRow
import com.golddesk.mobile.chart.SignalRef
import com.golddesk.mobile.chart.TradeReview
import com.golddesk.mobile.chart.signalTimeFor
import com.golddesk.mobile.hub.Community
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.hub.JournalAccount
import com.golddesk.mobile.hub.JournalCursor
import com.golddesk.mobile.hub.JournalEntry
import com.golddesk.mobile.hub.JournalGroup
import com.golddesk.mobile.hub.JournalNotes
import com.golddesk.mobile.hub.JournalSummary
import com.golddesk.mobile.hub.ManualTrade
import com.golddesk.mobile.hub.Person
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

@Composable
internal fun SummaryView(s: JournalSummary, onSetBalance: (() -> Unit)?) {
    val ccy = CommunityWords.currency(s)
    Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
        if (s.trades == 0) Hint(CommunityWords.homeLine(s))
        // The one number that matters here, in the sans.
        Column {
            Text("Net result", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(CommunityWords.net(s), style = MaterialTheme.typography.displaySmall, color = moneyColour(s.net))
            Hint(CommunityWords.record(s) + if (s.open > 0) " · ${s.open} open" else "")
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.m)) {
            StatTile("Win rate", CommunityWords.winRate(s.winRate), Modifier.weight(1f), caption = "wins over wins and losses")
            StatTile("Closed trades", s.trades.toString(), Modifier.weight(1f))
            StatTile("Profit factor", CommunityWords.profitFactor(s.profitFactor), Modifier.weight(1f))
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.m)) {
            StatTile("Average win", s.averageWin?.let { moneyWords(it, ccy) } ?: "—", Modifier.weight(1f), valueColor = s.averageWin?.let { moneyColour(it) } ?: androidx.compose.ui.graphics.Color.Unspecified)
            StatTile("Average loss", s.averageLoss?.let { moneyWords(it, ccy) } ?: "—", Modifier.weight(1f), valueColor = s.averageLoss?.let { moneyColour(it) } ?: androidx.compose.ui.graphics.Color.Unspecified)
            StatTile("Average R", CommunityWords.rMultiple(s.averageR), Modifier.weight(1f), caption = if (s.rTrades > 0) "over ${s.rTrades} with a stop" else "needs a stop")
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.m)) {
            StatTile("Best", s.best?.let { moneyWords(it, ccy) } ?: "—", Modifier.weight(1f), valueColor = s.best?.let { moneyColour(it) } ?: androidx.compose.ui.graphics.Color.Unspecified)
            StatTile("Worst", s.worst?.let { moneyWords(it, ccy) } ?: "—", Modifier.weight(1f), valueColor = s.worst?.let { moneyColour(it) } ?: androidx.compose.ui.graphics.Color.Unspecified)
            StatTile("Mindset", CommunityWords.mindset(s.mindset.before), Modifier.weight(1f), caption = "before, on average")
        }
        SectionTitle("Balance")
        val start = s.startingBalance
        if (start != null && s.balance != null) {
            Hint("From ${Money.format(start, ccy)} to ${Money.format(s.balance, ccy)}, trade by trade as they closed.")
        } else {
            Hint("No starting balance set, so the curve starts from zero. Set one for each account and it starts from there.")
            if (onSetBalance != null) OutlinedButton(onClick = onSetBalance, modifier = Modifier.heightIn(min = MinTap)) { Text("Set a starting balance") }
        }
        if (s.equity.size >= 2) EquityCurve(start ?: 0.0, s.equity.map { it.balance })
        else Hint("The curve draws once two trades have closed.")
        Breakdown("By setup", s.bySetup, ccy, "Name a setup on a trade's page and its record shows here.")
        Breakdown("By tag", s.byTag, ccy, "Tag trades (London, A+) on their page to compare them here.")
        Breakdown("By day", s.byDay, ccy, "Each day you closed a trade shows here.")
    }
}

/** The balance after each closed trade, from the starting balance. A neutral line: colour is for direction and actions. */
@Composable
private fun EquityCurve(start: Double, balances: List<Double>) {
    val line = MaterialTheme.colorScheme.onSurface
    val base = MaterialTheme.colorScheme.outline
    val points = listOf(start) + balances
    val lo = points.min()
    val hi = points.max()
    Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        Canvas(Modifier.fillMaxWidth().height(140.dp).clip(RoundedCornerShape(Radius.panel))) {
            val span = (hi - lo).takeIf { it > 0 } ?: 1.0
            fun y(v: Double) = (size.height - ((v - lo) / span * size.height)).toFloat()
            val step = size.width / (points.size - 1).coerceAtLeast(1)
            drawLine(base, Offset(0f, y(start)), Offset(size.width, y(start)), strokeWidth = 1.dp.toPx())
            val path = Path()
            points.forEachIndexed { i, v -> if (i == 0) path.moveTo(0f, y(v)) else path.lineTo(i * step, y(v)) }
            drawPath(path, line, style = Stroke(width = 2.dp.toPx()))
        }
        Row(Modifier.fillMaxWidth()) {
            Text("Low ${plainMoney(lo)}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
            Text("High ${plainMoney(hi)}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun Breakdown(title: String, rows: List<JournalGroup>, ccy: String, empty: String) {
    SectionTitle(title)
    if (rows.isEmpty()) { Hint(empty); return }
    for (g in rows) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        Column(Modifier.weight(1f)) {
            Text(g.label.ifBlank { "No name" }, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Hint("${g.trades} ${if (g.trades == 1) "trade" else "trades"} · win rate ${CommunityWords.winRate(g.winRate)}")
        }
        Text(moneyWords(g.net, ccy), style = MaterialTheme.typography.titleSmall, color = moneyColour(g.net))
    }
}


// ---- an entry --------------------------------------------------------------------------

private val RESULTS = listOf("" to "From P/L", "win" to "Win", "loss" to "Loss", "breakeven" to "Breakeven")

@Composable
private fun MindsetPicker(label: String, value: Int?, onChange: (Int?) -> Unit) {
    Text(label, style = MaterialTheme.typography.labelLarge)
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        FilterChip(selected = value == null, onClick = { onChange(null) }, label = { Text("Not rated") }, modifier = Modifier.heightIn(min = MinTap))
        for (n in 1..5) FilterChip(selected = value == n, onClick = { onChange(n) }, label = { Text("$n") }, modifier = Modifier.heightIn(min = MinTap))
    }
    Hint("1 is rattled, 5 is calm and clear.")
}

/** The member's words about a trade, as a form. Used on an entry's page and on Log a trade. */
private class NotesForm(e: JournalEntry?) {
    var setup by mutableStateOf(e?.setup.orEmpty())
    // Blank means "from the P/L": only a result the member chose is kept as theirs.
    var result by mutableStateOf(e?.takeIf { it.resultSet }?.result.orEmpty())
    var before by mutableStateOf(e?.mindsetBefore)
    var after by mutableStateOf(e?.mindsetAfter)
    var emotions by mutableStateOf(e?.emotions.orEmpty().joinToString(", "))
    var notes by mutableStateOf(e?.notes.orEmpty())
    var tags by mutableStateOf(e?.tags.orEmpty().joinToString(", "))

    fun value() = JournalNotes(setup.take(60), result, before, after, CommunityWords.words(emotions, 10), notes.take(8000), CommunityWords.words(tags, 20))
}

@Composable
private fun NotesFields(f: NotesForm) {
    OutlinedTextField(f.notes, { f.notes = it.take(8000) }, label = { Text("Notes") }, minLines = 4, modifier = Modifier.fillMaxWidth())
    OutlinedTextField(f.setup, { f.setup = it.take(60) }, label = { Text("Setup") }, supportingText = { Text("The pattern you traded, like Breakout") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    Text("Result", style = MaterialTheme.typography.labelLarge)
    Segmented(RESULTS, f.result, { f.result = it })
    // Mindset, feelings and tags are behind More options; they open on their
    // own when the trade already has any of them, so nothing written is hidden.
    var more by remember(f) { mutableStateOf(f.before != null || f.after != null || f.emotions.isNotBlank() || f.tags.isNotBlank()) }
    TextButton(onClick = { more = !more }, modifier = Modifier.heightIn(min = MinTap)) { Text(if (more) "Fewer options" else "More options") }
    if (more) {
        MindsetPicker("Mindset before", f.before) { f.before = it }
        MindsetPicker("Mindset after", f.after) { f.after = it }
        OutlinedTextField(f.emotions, { f.emotions = it }, label = { Text("How you felt") }, supportingText = { Text("Separate with commas: calm, rushed") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(f.tags, { f.tags = it }, label = { Text("Tags") }, supportingText = { Text("Separate with commas: London, A+") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    }
}

/** A trade's numbers as a form, for a trade logged by hand. */
private class NumbersForm(e: JournalEntry?) {
    private fun n(v: Double?) = v?.let { if (it == Math.floor(it) && kotlin.math.abs(it) < 1e12) it.toLong().toString() else it.toString() }.orEmpty()
    var symbol by mutableStateOf(e?.symbol.orEmpty())
    var side by mutableStateOf(e?.side ?: "buy")
    var account by mutableStateOf(e?.account?.toString().orEmpty())
    var lots by mutableStateOf(e?.lots?.takeIf { it > 0 }?.let { n(it) }.orEmpty())
    var open by mutableStateOf(n(e?.openPrice))
    var close by mutableStateOf(n(e?.closePrice))
    var stop by mutableStateOf(n(e?.stopLoss))
    var target by mutableStateOf(n(e?.takeProfit))
    var profit by mutableStateOf(n(e?.profit))
    var opened by mutableStateOf(STAMP.format(Date(e?.openedMs ?: System.currentTimeMillis())))
    var closed by mutableStateOf(e?.closedMs?.let { STAMP.format(Date(it)) }.orEmpty())

    /** The trade, or a sentence saying what to fix. */
    fun value(): Result<ManualTrade> = runCatching {
        require(symbol.isNotBlank()) { "Enter the market, like XAUUSD" }
        val openedMs = parseStamp(opened) ?: throw IllegalArgumentException("Enter when it opened as dd/mm/yyyy hh:mm")
        val closedMs = if (closed.isBlank()) null else parseStamp(closed) ?: throw IllegalArgumentException("Enter when it closed as dd/mm/yyyy hh:mm, or leave it empty while it is open")
        fun num(text: String, what: String): Double? = if (text.isBlank()) null else CommunityWords.number(text) ?: throw IllegalArgumentException("$what is not a number")
        ManualTrade(
            symbol = symbol.trim(), side = side, openedMs = openedMs,
            account = if (account.isBlank()) null else account.trim().toLongOrNull()?.takeIf { it > 0 } ?: throw IllegalArgumentException("The account is the MT5 login number"),
            lots = num(lots, "Lots"), openPrice = num(open, "The open price"), closePrice = num(close, "The close price"),
            stopLoss = num(stop, "The stop"), takeProfit = num(target, "The target"), closedMs = closedMs, profit = num(profit, "The result in money"),
        )
    }

    companion object {
        val STAMP = SimpleDateFormat("dd/MM/yyyy HH:mm", Locale.UK)
        fun parseStamp(text: String): Long? = runCatching { STAMP.apply { isLenient = false }.parse(text.trim())?.time }.getOrNull()
    }
}

@Composable
private fun NumbersFields(f: NumbersForm) {
    OutlinedTextField(f.symbol, { f.symbol = it.uppercase() }, label = { Text("Market") }, supportingText = { Text("The broker's symbol, like XAUUSD") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    Segmented(listOf("buy" to "${Glyph.UP} Buy", "sell" to "${Glyph.DOWN} Sell"), f.side, { f.side = it })
    val decimal = KeyboardOptions(keyboardType = KeyboardType.Decimal)
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        OutlinedTextField(f.lots, { f.lots = it }, label = { Text("Lots") }, singleLine = true, keyboardOptions = decimal, modifier = Modifier.weight(1f))
        OutlinedTextField(f.account, { f.account = it.filter(Char::isDigit) }, label = { Text("MT5 account") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), modifier = Modifier.weight(1f))
    }
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        OutlinedTextField(f.open, { f.open = it }, label = { Text("Open price") }, singleLine = true, keyboardOptions = decimal, modifier = Modifier.weight(1f))
        OutlinedTextField(f.close, { f.close = it }, label = { Text("Close price") }, singleLine = true, keyboardOptions = decimal, modifier = Modifier.weight(1f))
    }
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        OutlinedTextField(f.stop, { f.stop = it }, label = { Text("Stop") }, singleLine = true, keyboardOptions = decimal, modifier = Modifier.weight(1f))
        OutlinedTextField(f.target, { f.target = it }, label = { Text("Target") }, singleLine = true, keyboardOptions = decimal, modifier = Modifier.weight(1f))
    }
    OutlinedTextField(f.profit, { f.profit = it }, label = { Text("Result in money") }, supportingText = { Text("Net of costs; a loss starts with a minus") }, singleLine = true, keyboardOptions = decimal, modifier = Modifier.fillMaxWidth())
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        OutlinedTextField(f.opened, { f.opened = it }, label = { Text("Opened") }, supportingText = { Text("dd/mm/yyyy hh:mm") }, singleLine = true, modifier = Modifier.weight(1f))
        OutlinedTextField(f.closed, { f.closed = it }, label = { Text("Closed") }, supportingText = { Text("Empty while open") }, singleLine = true, modifier = Modifier.weight(1f))
    }
}

@Composable
internal fun LogTrade(api: Community, padding: PaddingValues, onInfo: (String) -> Unit, onSaved: (JournalEntry) -> Unit) {
    val scope = rememberCoroutineScope()
    val numbers = remember { NumbersForm(null) }
    val notes = remember { NotesForm(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    CommunityPage(padding) {
        item { PageHead("Log a trade", "A trade from another account or platform. Trades on this phone's accounts arrive on their own.") }
        item { Column(verticalArrangement = Arrangement.spacedBy(Space.s)) { NumbersFields(numbers) } }
        item { Column(verticalArrangement = Arrangement.spacedBy(Space.s)) { NotesFields(notes) } }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                error?.let { FailedLine(it) }
                Button(
                    enabled = !busy,
                    onClick = {
                        val t = numbers.value()
                        val trade = t.getOrNull()
                        if (trade == null) {
                            error = t.exceptionOrNull()?.message
                        } else {
                            busy = true
                            scope.launch {
                                var saved: JournalEntry? = null
                                val ok = attempt({ error = it }) { saved = api.logTrade(trade, notes.value()) }
                                busy = false
                                saved?.takeIf { ok }?.let { onInfo("Trade logged"); onSaved(it) }
                            }
                        }
                    },
                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                ) { Text(if (busy) "Logging…" else "Log this trade") }
            }
        }
    }
}

/**
 * One closed trade's page, opened from History. A trade from an MT5 account
 * shows its facts locked (MT5 is the source of truth, so they never change
 * here), then the member's notes. A trade logged by hand has its numbers
 * editable and can be deleted. [accountFacts] draws an account trade's facts
 * from the engine, with its own Review on chart; without it they come from
 * the journal entry. [resolve] finds or makes the journal entry of a trade
 * the hub does not have yet, so notes can be written on it.
 */
@Composable
internal fun TradeDetailPage(
    api: Community, row: LedgerRow, login: Long?, padding: PaddingValues, onInfo: (String) -> Unit, reviewBars: ReviewBarLoader,
    accountFacts: (@Composable () -> Unit)?, resolve: suspend () -> Long?, onChanged: () -> Unit, onDeleted: () -> Unit,
) {
    var id by remember(row.key) { mutableStateOf(row.entry?.id) }
    var resolveError by remember(row.key) { mutableStateOf<String?>(null) }
    var resolveRound by remember(row.key) { mutableIntStateOf(0) }
    LaunchedEffect(row.key, resolveRound) {
        if (id != null) return@LaunchedEffect
        try {
            id = resolve()
            if (id == null) resolveError = "The journal does not have this trade yet. Try again in a moment."
        } catch (c: CancellationException) {
            throw c
        } catch (e: Exception) {
            resolveError = hubError(e)
        }
    }
    var reviewing by remember(row.key) { mutableStateOf<TradeReview?>(null) }
    reviewing?.let { r ->
        TradeReviewDialog(r, "Review ${r.symbol}", reviewDigits(r.entry), reviewBars, onClose = { reviewing = null })
    }
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val (loaded, loadError, reload) = rememberLoad(id) { id?.let { api.entry(it) } }
    var entry by remember(loaded) { mutableStateOf(loaded) }
    val notes = remember(loaded) { NotesForm(loaded) }
    val numbers = remember(loaded) { NumbersForm(loaded) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    // The signal behind a synced trade, found from its opening comment
    // (channel and message id) among the signals the hub sent me. Quiet on failure.
    var signalTime by remember(id) { mutableStateOf<Long?>(null) }
    val openComment = loaded?.openComment.orEmpty()
    LaunchedEffect(id, openComment) {
        val e = loaded ?: return@LaunchedEffect
        if (e.manual || openComment.isBlank() || accountFacts != null) return@LaunchedEffect
        signalTime = try {
            signalTimeFor(openComment, e.openedMs / 1000, api.recentSignals().map { SignalRef(it.channel, it.messageId, it.receivedMs) })
        } catch (c: CancellationException) {
            throw c
        } catch (_: Exception) {
            null
        }
    }
    var failedShot by remember { mutableStateOf<android.net.Uri?>(null) }
    var uploading by remember { mutableStateOf(false) }
    var viewing by remember { mutableStateOf<String?>(null) }
    fun upload(uri: android.net.Uri) {
        val entryId = id ?: return
        scope.launch {
            uploading = true
            val ok = attempt({ error = it }) {
                val bytes = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) { readScreenshot(context, uri) }
                val img = api.addImage(entryId, bytes, "image/jpeg")
                entry = entry?.let { it.copy(images = it.images + img) }
            }
            uploading = false
            failedShot = if (ok) null else uri
            if (ok) onInfo("Screenshot added")
        }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) upload(uri)
    }
    viewing?.let { url ->
        AlertDialog(
            onDismissRequest = { viewing = null },
            confirmButton = { TextButton(onClick = { viewing = null }, modifier = Modifier.heightIn(min = MinTap)) { Text("Close") } },
            text = { HubImage(api, url, "Screenshot", Modifier.fillMaxWidth().height(420.dp), crop = false) },
        )
    }
    if (confirmDelete) DestructiveConfirmSheet(
        title = "Delete this trade?",
        body = "It leaves your journal and its screenshots go with it. This cannot be undone.",
        confirm = "Delete this trade",
        onConfirm = {
            confirmDelete = false
            val entryId = id
            if (entryId != null) scope.launch { if (attempt({ error = it }) { api.deleteEntry(entryId) }) { onInfo("Trade deleted"); onDeleted() } }
        },
        onDismiss = { confirmDelete = false },
    )
    CommunityPage(padding) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                if (row.kind == LedgerRow.Kind.LOGGED) {
                    PageHead(entry?.let { CommunityWords.entryLine(it) } ?: row.symbol, ClosedTradeLedger.LOGGED_LINE)
                } else {
                    // The facts from the account, locked.
                    Panel {
                        if (accountFacts != null) {
                            accountFacts()
                        } else {
                            val e = entry ?: row.entry
                            if (e != null) {
                                Text(CommunityWords.entryLine(e), style = MaterialTheme.typography.titleMedium)
                                e.profit?.let { Text(moneyWords(it, ""), style = MaterialTheme.typography.headlineSmall, color = moneyColour(it)) }
                                // The trade on the chart at the time, replayed candle by candle.
                                // With the deals the phone synced, every part close shows at its own time.
                                val review = remember(e, signalTime) {
                                    val rows = e.deals.map { JournalDealRow(it.timeMs, it.volume, it.price, it.type, it.comment) }
                                    (if (rows.isNotEmpty()) TradeReview.fromJournalDeals(e.symbol, e.side, rows, e.stopLoss, e.takeProfit, e.profit, signalTime) else null)
                                        ?: TradeReview.fromJournal(e.symbol, e.side, e.openedMs, e.closedMs, e.openPrice, e.closePrice, e.stopLoss, e.takeProfit, e.profit, signalTime)
                                }
                                if (review != null) OutlinedButton(onClick = { reviewing = review }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("▶ Review on chart") }
                                KeyValue("Opened", dayTime(e.openedMs))
                                e.closedMs?.let { KeyValue("Closed", dayTime(it)) }
                                e.openPrice?.let { KeyValue("Entry", it.toString()) }
                                e.closePrice?.let { KeyValue("Exit", it.toString()) }
                                e.lots.takeIf { it > 0 }?.let { KeyValue("Size", String.format(Locale.UK, "%.2f lots", it)) }
                                e.stopLoss?.let { KeyValue("Stop", it.toString()) }
                                e.takeProfit?.let { KeyValue("Target", it.toString()) }
                                e.ticket?.let { KeyValue("Position", "#$it") }
                                if (e.openComment.isNotBlank()) KeyValue("Opened by", e.openComment)
                                e.deals.count { it.type == "partial" }.takeIf { it > 0 }?.let { KeyValue("Part closes", it.toString()) }
                            }
                        }
                    }
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                        androidx.compose.material3.Icon(Icons.Filled.Lock, contentDescription = null, modifier = Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                        Text(ClosedTradeLedger.lockLine(row.account ?: login), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                if (id == null) {
                    resolveError?.let { FailedLine(it) { resolveError = null; resolveRound++ } } ?: LoadingLine("your notes")
                } else if (entry == null) {
                    Loaded(entry, loadError, "your notes", reload) { }
                }
            }
        }
        val e = entry
        if (e != null) {
            if (e.manual) item { Column(verticalArrangement = Arrangement.spacedBy(Space.s)) { SectionTitle("The trade"); NumbersFields(numbers) } }
            item {
                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    // Under the line is the member's own: notes, tags, screenshots.
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        androidx.compose.material3.HorizontalDivider(Modifier.weight(1f))
                        Text("Your notes", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                        androidx.compose.material3.HorizontalDivider(Modifier.weight(1f))
                    }
                    NotesFields(notes)
                }
            }
            item {
                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    SectionTitle("Screenshots")
                    if (e.images.isEmpty()) Hint("Add up to 6 chart screenshots. Each is shrunk to fit before it is sent.")
                    for (img in e.images) Row(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalAlignment = Alignment.CenterVertically) {
                        HubImage(
                            api, img.url, "Screenshot, tap to view",
                            Modifier.size(96.dp).clip(RoundedCornerShape(Radius.panel)).clickable { viewing = img.url },
                        )
                        TextButton(onClick = {
                            scope.launch {
                                if (attempt({ error = it }) { api.removeImage(img.id) }) {
                                    entry = entry?.let { it.copy(images = it.images.filter { x -> x.id != img.id }) }
                                    onInfo("Screenshot removed")
                                }
                            }
                        }, modifier = Modifier.heightIn(min = MinTap)) { Text("Remove") }
                    }
                    if (uploading) Hint("Adding the screenshot…")
                    failedShot?.let { retry ->
                        if (!uploading) OutlinedButton(onClick = { error = null; upload(retry) }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Retry the screenshot") }
                    }
                    if (e.images.size < 6) OutlinedButton(
                        enabled = !uploading,
                        onClick = { picker.launch(androidx.activity.result.PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) },
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                    ) { Text("Add a screenshot") }
                }
            }
            item {
                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    error?.let { FailedLine(it) }
                    Button(
                        enabled = !busy,
                        onClick = {
                            val nums = if (e.manual) numbers.value() else null
                            if (nums != null && nums.isFailure) {
                                error = nums.exceptionOrNull()?.message
                            } else {
                                busy = true
                                scope.launch {
                                    val ok = attempt({ error = it }) { entry = api.saveNotes(e, notes.value(), nums?.getOrNull()) }
                                    busy = false
                                    if (ok) { error = null; onInfo("Saved"); onChanged() }
                                }
                            }
                        },
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                    ) { Text(if (busy) "Saving…" else "Save") }
                    if (e.manual) ActionButton("Delete this trade…", Modifier.fillMaxWidth(), danger = true) { confirmDelete = true }
                    else Hint("A trade from your account cannot be deleted: the next sync would bring it back. Clear its notes instead.")
                }
            }
        }
    }
}

// ---- balances, sharing -------------------------------------------------------------------

@Composable
internal fun Balances(hub: HubSession, api: Community, padding: PaddingValues, onInfo: (String) -> Unit, onChanged: () -> Unit) {
    val scope = rememberCoroutineScope()
    var round by remember { mutableIntStateOf(0) }
    val (saved, error, reload) = rememberLoad(round) { api.accounts() }
    val (mine) = rememberLoad(Unit) { runCatching { hub.client.accounts().map { it.login } }.getOrDefault(emptyList()) }
    var editing by remember { mutableStateOf<Long?>(null) }
    var adding by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    val editingAccount = editing
    if (editingAccount != null || adding) BalanceDialog(
        account = editingAccount,
        current = saved?.firstOrNull { it.account == editingAccount },
        onDismiss = { editing = null; adding = false },
        onSave = { account, amount, ccy ->
            editing = null; adding = false
            scope.launch {
                if (attempt({ failure = it }) { api.setBalance(account, amount, ccy) }) { failure = null; onInfo("Starting balance saved for #$account"); round++; onChanged() }
            }
        },
    )
    CommunityPage(padding) {
        item { PageHead("Account balances", "Each MT5 account's starting balance. The journal's balance curve starts from it.") }
        item { (failure ?: error)?.let { FailedLine(it, if (error != null) reload else null) } }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                val list = saved
                if (list == null && error == null) LoadingLine("your balances")
                val logins = (list.orEmpty().map { it.account } + mine.orEmpty()).distinct().sorted()
                if (list != null && logins.isEmpty()) Hint("No accounts yet. Add a starting balance by account number, or connect an MT5 account in the app.")
                for (login in logins) {
                    val b = list?.firstOrNull { it.account == login }
                    Panel {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                            Column(Modifier.weight(1f)) {
                                Text("#$login", style = MaterialTheme.typography.titleMedium)
                                Hint(b?.let { "Starts at ${Money.format(it.startingBalance, it.currency)}" } ?: "No starting balance set")
                            }
                            OutlinedButton(onClick = { editing = login }, modifier = Modifier.heightIn(min = MinTap)) { Text(if (b == null) "Set…" else "Change…") }
                        }
                        if (b != null) TextButton(onClick = {
                            scope.launch { if (attempt({ failure = it }) { api.removeBalance(login) }) { onInfo("Starting balance removed for #$login"); round++; onChanged() } }
                        }, modifier = Modifier.heightIn(min = MinTap)) { Text("Remove the starting balance") }
                    }
                }
                OutlinedButton(onClick = { adding = true }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Add another account") }
            }
        }
    }
}

@Composable
private fun BalanceDialog(account: Long?, current: JournalAccount?, onDismiss: () -> Unit, onSave: (Long, Double, String) -> Unit) {
    var login by remember { mutableStateOf(account?.toString().orEmpty()) }
    var amount by remember { mutableStateOf(current?.startingBalance?.let { plainMoney(it).replace(",", "") }.orEmpty()) }
    var ccy by remember { mutableStateOf(current?.currency.orEmpty()) }
    val parsedLogin = login.toLongOrNull()?.takeIf { it > 0 }
    val parsedAmount = CommunityWords.number(amount)?.takeIf { it >= 0 }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (account != null) "Starting balance for #$account" else "Starting balance") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                if (account == null) OutlinedTextField(login, { login = it.filter(Char::isDigit) }, label = { Text("MT5 account number") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), modifier = Modifier.fillMaxWidth())
                OutlinedTextField(amount, { amount = it }, label = { Text("Starting balance") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth())
                OutlinedTextField(ccy, { ccy = it.uppercase().take(3) }, label = { Text("Currency") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            }
        },
        confirmButton = {
            TextButton(enabled = parsedLogin != null && parsedAmount != null && ccy.length == 3, onClick = { onSave(parsedLogin!!, parsedAmount!!, ccy) }) { Text("Save balance") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

@Composable
internal fun Sharing(hub: HubSession, api: Community, padding: PaddingValues, traders: Boolean, onInfo: (String) -> Unit, onRead: (Person) -> Unit) {
    val scope = rememberCoroutineScope()
    var round by remember { mutableIntStateOf(0) }
    val (shares, error, reload) = rememberLoad(round) { api.shares() }
    // There is no member search for members: the people offered are the brand's traders and chart providers.
    val (people) = rememberLoad(traders) {
        val fromTraders = if (traders) runCatching { api.traders().map { Person(it.id, it.name) } }.getOrDefault(emptyList()) else emptyList()
        val fromProviders = runCatching { hub.client.providers().map { Person(it.id, it.name) } }.getOrDefault(emptyList())
        (fromTraders + fromProviders).distinctBy { it.id }
    }
    var failure by remember { mutableStateOf<String?>(null) }
    var stopping by remember { mutableStateOf<Person?>(null) }
    stopping?.let { p ->
        AlertDialog(
            onDismissRequest = { stopping = null },
            title = { Text("Stop sharing with ${p.name}?") },
            text = { Text("They can no longer read your journal. You can share it again later.") },
            confirmButton = {
                TextButton(onClick = {
                    stopping = null
                    scope.launch { if (attempt({ failure = it }) { api.unshare(p.id) }) { onInfo("${p.name} can no longer read your journal"); round++ } }
                }) { Text("Stop sharing") }
            },
            dismissButton = { TextButton(onClick = { stopping = null }) { Text("Keep sharing") } },
        )
    }
    CommunityPage(padding) {
        item { PageHead("Sharing", "Let a coach or trader at ${com.golddesk.mobile.BuildConfig.BRAND_NAME} read your journal. They cannot change it, and you can stop at any time.") }
        item { (failure ?: error)?.let { FailedLine(it, if (error != null) reload else null) } }
        item {
            Loaded(shares, error, "who you share with", reload) { s ->
                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    SectionTitle("Reading your journal")
                    if (s.sharedWith.isEmpty()) Hint("Nobody. Your journal is private to you.")
                    for (p in s.sharedWith) Panel {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(p.name.ifBlank { "Member #${p.id}" }, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                            TextButton(onClick = { stopping = p }, modifier = Modifier.heightIn(min = MinTap)) { Text("Stop sharing…") }
                        }
                    }
                    SectionTitle("Share with")
                    val offered = people.orEmpty().filter { c -> s.sharedWith.none { it.id == c.id } }
                    if (people != null && offered.isEmpty()) Hint("No traders or chart providers to share with yet.")
                    for (p in offered) Panel {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(p.name.ifBlank { "Member #${p.id}" }, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                            OutlinedButton(onClick = {
                                scope.launch { if (attempt({ failure = it }) { api.share(p.id) }) { onInfo("${p.name} can now read your journal"); round++ } }
                            }, modifier = Modifier.heightIn(min = MinTap)) { Text("Share") }
                        }
                    }
                    SectionTitle("Shared with you")
                    if (s.sharedToMe.isEmpty()) Hint("When someone shares their journal with you, it shows here to read.")
                    for (p in s.sharedToMe) LinkRow(p.name.ifBlank { "Member #${p.id}" }, "Read their journal", { onRead(p) })
                }
            }
        }
    }
}

@Composable
internal fun SharedJournalPage(api: Community, owner: Person, padding: PaddingValues) {
    val (data, error, reload) = rememberLoad(owner.id) { api.sharedJournal(owner.id, localTzMinutes()) }
    CommunityPage(padding) {
        item { PageHead("${owner.name.ifBlank { "Member" }}'s journal", "Shared with you to read. Only they can change it.") }
        item { Loaded(data, error, "their journal", reload) { d -> SummaryView(d.summary, onSetBalance = null) } }
        val entries = data?.entries.orEmpty()
        if (data != null) item { SectionTitle("Trades") }
        if (data != null && entries.isEmpty()) item { Hint("No trades in this journal yet.") }
        items(entries, key = { it.id }) { e ->
            Panel {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    Column(Modifier.weight(1f)) {
                        Text(CommunityWords.entryLine(e), style = MaterialTheme.typography.titleSmall)
                        Hint(listOfNotNull(dayTime(e.closedMs ?: e.openedMs), e.setup.ifBlank { null }).joinToString(" · "))
                    }
                    Column(horizontalAlignment = Alignment.End) {
                        e.profit?.let { Text(moneyWords(it, ""), style = MaterialTheme.typography.titleSmall, color = moneyColour(it)) }
                        Text(CommunityWords.result(e.result), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                if (e.notes.isNotBlank()) Text(e.notes, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}
