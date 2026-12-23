package com.golddesk.mobile.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.BrokerResult
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreCommands
import com.golddesk.mobile.data.SendState
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.paper.PaperDesk
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import com.golddesk.mobile.data.DefaultMarkets

@Composable
fun PaperTradingScreen(
    hub: HubSession?,
    hubSignedIn: Boolean,
    contentPadding: PaddingValues,
    onSignIn: () -> Unit,
    onInfo: (String) -> Unit,
    /** Opens the Accounts sheet: a new paper account, or this one's page to edit, reset or remove it. */
    onAccounts: (Long?) -> Unit = {},
    /** Says which paper account is in use, for the header. */
    onAccount: (String) -> Unit = {},
    /** This account's own desk, where every order goes and the trader's rules are checked; null when it can't be reached. */
    deskOf: (PaperAccountUi, onPhone: Boolean) -> CoreClient? = { _, _ -> null },
    /** Makes it the account in use and opens the chart. */
    onChart: (PaperAccountUi, onPhone: Boolean) -> Unit = { _, _ -> },
) {
    val context = LocalContext.current
    val paper = remember(context, hub, hubSignedIn) { PaperAccounts(context, hub, hubSignedIn) }
    val isAnon = paper.onPhone
    val scope = rememberCoroutineScope()
    var accounts by remember { mutableStateOf<List<PaperAccountUi>>(emptyList()) }
    var symbols by remember { mutableStateOf<List<PaperSymbolUi>>(emptyList()) }
    var selectedId by remember { mutableLongStateOf(0L) }
    var loading by remember { mutableStateOf(true) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    var rulesOf by remember { mutableStateOf<PaperAccountUi?>(null) }

    var orderSym by remember { mutableStateOf(DefaultMarkets.FIRST) }
    // Sized in lots unless a risk is chosen, and no stop or target unless one is typed.
    var riskPct by remember { mutableStateOf<Double?>(null) }
    var lots by remember { mutableStateOf("0.10") }
    var slDist by remember { mutableStateOf("") }
    var tpDist by remember { mutableStateOf("") }

    fun reload(silent: Boolean = false) {
        scope.launch {
            if (!silent) {
                loading = true
                error = null
            }
            runCatching {
                val (accts, syms) = paper.load(symbols)
                accounts = accts
                symbols = syms
                paper.inUse(accts)?.let { selectedId = it.id }
            }.onFailure { if (!silent) error = it.message ?: "Could not load paper accounts." }
            if (!silent) loading = false
        }
    }

    // Again at once when the Accounts sheet changed something.
    LaunchedEffect(hub, hubSignedIn, PaperChanges.count) {
        reload(silent = false)
        while (isActive) {
            com.golddesk.mobile.engine.visibleDelay(2_500L)
            reload(silent = true)
        }
    }

    val active = accounts.firstOrNull { it.id == selectedId } ?: accounts.firstOrNull()
    LaunchedEffect(active?.name) { active?.let { onAccount(it.name) } }
    val quote = PaperLogic.liveQuote(orderSym, symbols)
    fun send(done: String, work: suspend (CoreClient) -> BrokerResult) {
        val client = active?.let { deskOf(it, isAnon) }
        if (busy || client == null) { if (client == null) error = "This paper account can't be reached right now."; return }
        busy = true; error = null
        scope.launch {
            val state = try { SendState.of(work(client)) } catch (e: CancellationException) { throw e } catch (e: Exception) { SendState.of(e) } finally { busy = false }
            if (state is SendState.Confirmed) onInfo(done) else error = state.words(paper = true)
            reload(silent = true)
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(contentPadding)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("Paper Practice Desk", style = MaterialTheme.typography.headlineSmall)
        Text(
            if (isAnon) {
                "Built-in Anonymous Demo · Real live prices · Zero sign-up or broker required."
            } else {
                "Cloud-synced multi-account practice & PropGuard desk with 24/7 server-side SL/TP."
            },
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        if (isAnon) {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        "Anonymous Demo Mode (Saved on this phone)",
                        style = MaterialTheme.typography.titleSmall,
                    )
                    Text(
                        "Practise privately with zero email or broker KYC. Sign in whenever you're ready to sync 24/7 cloud SL/TP across devices.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    OutlinedButton(onClick = onSignIn) { Text("Sign in to Sync 24/7 Cloud (Optional)") }
                }
            }
        }

        error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }

        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            OutlinedButton(onClick = { onAccounts(null) }) { Text("+ New paper account") }
            if (active != null) Button(onClick = { onChart(active, isAnon) }) { Text("Trade on the chart") }
            if (active != null) OutlinedButton(onClick = { rulesOf = active }) { Text("Its own rules") }
            if (active != null) OutlinedButton(onClick = { onAccounts(active.id) }) { Text("Edit, reset or remove") }
        }
        rulesOf?.let { a -> PaperRulesSheet(a.name, remember(a.id) { deskOf(a, isAnon) }, onInfo) { rulesOf = null } }

        if (accounts.isNotEmpty()) {
            Row(
                modifier = Modifier.horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                accounts.forEach { a ->
                    FilterChip(
                        selected = a.id == active?.id,
                        onClick = {
                            selectedId = a.id
                            paper.selected = a.id
                        },
                        label = { Text("${a.name} (${a.currency} ${"%.0f".format(a.equity)} · 1:${a.leverage})") },
                    )
                }
            }
        }

        if (loading) {
            Text("Loading paper practice accounts…")
        } else if (active != null) {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("${active.name} · 1:${active.leverage} · ${PaperWords.status(active)}", style = MaterialTheme.typography.titleMedium)
                    Text(
                        "Equity: ${active.currency} ${"%.2f".format(active.equity)} · Balance: ${"%.2f".format(active.balance)} · Return: ${"%.2f".format(active.profitPct)}%",
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    Text(
                        "Used Margin: ${active.currency} ${"%.2f".format(active.marginUsed)} · Free Margin: ${active.currency} ${"%.2f".format(active.freeMargin)}" +
                            if (active.marginLevelPct > 0.0) " · Level: ${"%.0f".format(active.marginLevelPct)}%" else "",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        "Lost today ${PaperWords.used(active.dailyDdPct, active.dailyDdLimitPct)} · Below its highest ${PaperWords.used(active.maxDdPct, active.maxDdLimitPct)}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }

            if (active.unpriced > 0) {
                Text(
                    "An open position has no live price right now. Equity leaves it out and no limit is judged until its market is open.",
                    style = MaterialTheme.typography.bodySmall,
                )
            }

            // Order Ticket
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    val srcLabel = when {
                        quote == null -> "No live price"
                        quote.note.isNotBlank() -> quote.note
                        quote.source == "live_broker_feed" -> "Live broker price"
                        else -> "Live market price"
                    }
                    Text("ATM Order Ticket · $orderSym", style = MaterialTheme.typography.titleSmall)
                    Text(if (quote != null) "Bid ${PaperLogic.px(quote.bid)} / Ask ${PaperLogic.px(quote.ask)} · $srcLabel" else "$orderSym has no live price right now.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Row(
                        modifier = Modifier.horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        val chipSyms = (listOf(orderSym) + symbols.map { it.symbol }).distinct()
                        chipSyms.forEach { sym ->
                            FilterChip(selected = orderSym == sym, onClick = { orderSym = sym }, label = { Text(sym) })
                        }
                    }
                    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf(null to "Lots", 0.25 to "Risk 0.25%", 0.5 to "Risk 0.5%", 1.0 to "Risk 1%").forEach { (p, lbl) ->
                            FilterChip(selected = riskPct == p, onClick = { riskPct = p }, label = { Text(lbl) })
                        }
                    }
                    if (riskPct == null) OutlinedTextField(lots, { lots = it }, label = { Text("Lots") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(slDist, { slDist = it }, label = { Text("Stop distance") }, placeholder = { Text("None") }, modifier = Modifier.weight(1f), singleLine = true)
                        OutlinedTextField(tpDist, { tpDist = it }, label = { Text("Target distance") }, placeholder = { Text("None") }, modifier = Modifier.weight(1f), singleLine = true)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        fun place(side: String) {
                            val q = quote ?: return
                            val order = runCatching { PaperLogic.order(side == "buy", if (side == "buy") q.ask else q.bid, slDist, tpDist, riskPct, lots) }
                                .getOrElse { error = it.message; return }
                            error = null
                            // Sized here the way the account sizes it, so the rules are checked on the size that goes.
                            val volume = if (order.riskPct <= 0) order.volume else PaperLogic.lotsForRisk(
                                active.markets.firstOrNull { it.symbol == q.symbol }?.perUnit ?: 0.0, active.equity, order.riskPct, if (side == "buy") q.ask else q.bid, order.sl)
                            if (volume < 0.01) { error = "That stop is too far away for this risk on this balance."; return }
                            send("Opened ${side.uppercase()} ${q.symbol} paper position.") { it.placeByHand(CoreCommands.market(q.symbol, side == "buy", volume, order.sl, order.tp, "paper desk")) }
                        }
                        Button(enabled = !busy && quote != null && active.status != "breached", onClick = { place("buy") }, modifier = Modifier.weight(1f)) { Text("▲ Buy") }
                        OutlinedButton(enabled = !busy && quote != null && active.status != "breached", onClick = { place("sell") }, modifier = Modifier.weight(1f)) { Text("▼ Sell") }
                    }
                }
            }

            if (active.orders.isNotEmpty()) Text("Waiting orders (${active.orders.size})", style = MaterialTheme.typography.titleMedium)
            active.orders.forEach { w ->
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("${if (w.buy) "▲" else "▼"} ${w.symbol} ${w.kind.replace('_', ' ')} ${"%.2f".format(w.volume)} lots at ${PaperLogic.px(w.price)}", style = MaterialTheme.typography.titleSmall)
                        Text("Stop ${PaperLogic.level(w.sl)} · Target ${PaperLogic.level(w.tp)}", style = MaterialTheme.typography.bodySmall)
                        OutlinedButton(enabled = !busy, onClick = { send("Order cancelled.") { it.mutate(CoreCommands.cancel(PaperDesk.ORDERS + w.id)) } }) { Text("Cancel order") }
                    }
                }
            }

            // Open Positions
            Text("Open Positions (${active.positions.size})", style = MaterialTheme.typography.titleMedium)
            active.positions.forEach { pos ->
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("${pos.symbol} ${pos.side.replaceFirstChar { it.uppercase() }} ${"%.2f".format(pos.volume)} lots @ ${PaperLogic.px(pos.entryPrice)}", style = MaterialTheme.typography.titleSmall)
                        Text(
                            "Stop ${PaperLogic.level(pos.sl)} · Target ${PaperLogic.level(pos.tp)} · Margin ${"%.2f".format(pos.marginUsed)} · ${pos.floatingPnl?.let { "Floating %.2f".format(it) } ?: "No live price"}",
                            style = MaterialTheme.typography.bodySmall,
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedButton(enabled = !busy, onClick = {
                                val now = PaperLogic.liveQuote(pos.symbol, symbols)?.let { if (pos.side.equals("buy", true)) it.bid - pos.entryPrice else pos.entryPrice - it.ask }
                                if (now == null || now <= 0) error = "This trade is not in profit, so its stop can't go to breakeven yet."
                                else send("Moved the ${pos.symbol} stop to breakeven.") { it.mutate(CoreCommands.modifyPosition(pos.id, pos.entryPrice, pos.tp)) }
                            }) { Text("BE") }
                            OutlinedButton(enabled = !busy, onClick = {
                                val half = kotlin.math.floor(pos.volume * 50 + 1e-6) / 100
                                if (half < 0.01) error = "This trade is too small to split." else send("Closed ${"%.2f".format(half)} lots of ${pos.symbol}.") { it.mutate(CoreCommands.close(pos.id, half)) }
                            }) { Text("50%") }
                            Button(enabled = !busy, onClick = {
                                send("Closed ${pos.symbol}.") { it.mutate(CoreCommands.close(pos.id)) }
                            }) { Text("Close") }
                        }
                    }
                }
            }

            if (active.recentTrades.isNotEmpty()) {
                Text("Recent Closed Paper Trades (${active.recentTrades.size})", style = MaterialTheme.typography.titleMedium)
                active.recentTrades.take(10).forEach { tr ->
                    Card(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(10.dp)) {
                            Text("${tr.symbol} ${tr.side.replaceFirstChar { it.uppercase() }} ${"%.2f".format(tr.volume)} lots · ${if (tr.pnl >= 0) "+" else ""}${"%.2f".format(tr.pnl)}${if (tr.rMultiple != 0.0) " (${"%.2f".format(tr.rMultiple)}R)" else ""}", style = MaterialTheme.typography.bodyMedium)
                            Text("${PaperLogic.px(tr.entryPrice)} → ${PaperLogic.px(tr.exitPrice)} · ${tr.reason}", style = MaterialTheme.typography.labelSmall)
                        }
                    }
                }
            }
        }
    }
}
