package com.golddesk.mobile.ui

import android.content.Context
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
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.hub.HubSession
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import com.golddesk.mobile.data.DefaultMarkets

@Composable
fun PaperTradingScreen(
    hub: HubSession?,
    hubSignedIn: Boolean,
    contentPadding: PaddingValues,
    onSignIn: () -> Unit,
    onInfo: (String) -> Unit,
) {
    val context = LocalContext.current
    val anonStore = remember(context) {
        AnonymousPaperStore(context.getSharedPreferences("gd_anon_paper_v1", Context.MODE_PRIVATE))
    }
    val isAnon = !hubSignedIn || hub == null
    val scope = rememberCoroutineScope()
    var accounts by remember { mutableStateOf<List<PaperAccountUi>>(emptyList()) }
    var symbols by remember { mutableStateOf<List<PaperSymbolUi>>(emptyList()) }
    var selectedId by remember { mutableLongStateOf(0L) }
    var loading by remember { mutableStateOf(true) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    var showCreate by remember { mutableStateOf(false) }
    var newName by remember { mutableStateOf("100k Prop Practice") }
    var newBalance by remember { mutableStateOf("100000") }
    var newLeverage by remember { mutableStateOf("100") }
    var newDailyDd by remember { mutableStateOf("5") }
    var newMaxDd by remember { mutableStateOf("10") }

    var showEdit by remember { mutableStateOf(false) }
    var editBalance by remember { mutableStateOf("") }
    var editLeverage by remember { mutableStateOf("100") }
    var editDailyDd by remember { mutableStateOf("5") }
    var editMaxDd by remember { mutableStateOf("10") }

    var orderSym by remember { mutableStateOf(DefaultMarkets.FIRST) }
    var riskPct by remember { mutableDoubleStateOf(0.5) }
    var slDist by remember { mutableStateOf("8.0") }
    var tpDist by remember { mutableStateOf("16.0") }

    fun reload(silent: Boolean = false) {
        scope.launch {
            if (!silent) {
                loading = true
                error = null
            }
            runCatching {
                if (isAnon) {
                    val liveQuotes = hub?.client?.let { c ->
                        runCatching { PaperLogic.parsePublicQuotes(c.publicMarketQuotesJson()) }.getOrNull()
                    }?: symbols
                    symbols = liveQuotes
                    val localAccts = anonStore.list(liveQuotes)
                    accounts = localAccts
                    if (localAccts.isNotEmpty() && localAccts.none { it.id == selectedId }) {
                        selectedId = localAccts.first().id
                    }
                } else {
                    val (accts, syms) = PaperLogic.parseList(hub!!.client.paperAccountsJson())
                    accounts = accts
                    symbols = syms
                    if (accts.isNotEmpty() && accts.none { it.id == selectedId }) {
                        selectedId = accts.first().id
                    }
                    if (accts.isEmpty()) showCreate = true
                }
            }.onFailure { if (!silent) error = it.message ?: "Could not load paper accounts." }
            if (!silent) loading = false
        }
    }

    LaunchedEffect(hub, hubSignedIn) {
        reload(silent = false)
        while (isActive) {
            com.golddesk.mobile.engine.visibleDelay(2_500L)
            reload(silent = true)
        }
    }

    val active = accounts.firstOrNull { it.id == selectedId } ?: accounts.firstOrNull()
    val quote = PaperLogic.liveQuote(orderSym, symbols)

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
            Button(onClick = {
                showEdit = false
                showCreate = !showCreate
            }) {
                Text(if (showCreate) "Hide New" else "+ New Account")
            }
            if (active != null) {
                OutlinedButton(
                    enabled = !busy,
                    onClick = {
                        showCreate = false
                        if (!showEdit) {
                            editBalance = "%.2f".format(active.balance)
                            editLeverage = active.leverage.toString()
                            editDailyDd = "%.1f".format(active.dailyDdLimitPct)
                            editMaxDd = "%.1f".format(active.maxDdLimitPct)
                        }
                        showEdit = !showEdit
                    },
                ) { Text(if (showEdit) "Close Edit" else "Balance & Leverage") }
                OutlinedButton(
                    enabled = !busy,
                    onClick = {
                        scope.launch {
                            busy = true
                            runCatching {
                                accounts = if (isAnon) {
                                    anonStore.reset(active.id, symbols)
                                } else {
                                    PaperLogic.parseList(hub!!.client.resetPaperAccount(active.id)).first
                                }
                                onInfo("Paper account reset.")
                            }.onFailure { error = it.message }
                            busy = false
                        }
                    },
                ) { Text("Reset") }
            }
        }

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
                            showEdit = false
                        },
                        label = { Text("${a.name} (${a.currency} ${"%.0f".format(a.equity)} · 1:${a.leverage})") },
                    )
                }
            }
        }

        if (showCreate) {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("New Paper Practice Account", style = MaterialTheme.typography.titleMedium)
                    OutlinedTextField(newName, { newName = it }, label = { Text("Account Name") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(newBalance, { newBalance = it }, label = { Text("Balance ($)") }, modifier = Modifier.weight(1f), singleLine = true)
                        OutlinedTextField(newLeverage, { newLeverage = it }, label = { Text("Leverage (1:N)") }, modifier = Modifier.weight(1f), singleLine = true)
                    }
                    Row(
                        modifier = Modifier.horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        listOf(10, 30, 50, 100, 200, 500, 1000).forEach { lev ->
                            FilterChip(
                                selected = newLeverage.toIntOrNull() == lev,
                                onClick = { newLeverage = lev.toString() },
                                label = { Text("1:$lev") },
                            )
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(newDailyDd, { newDailyDd = it }, label = { Text("Daily DD %") }, modifier = Modifier.weight(1f), singleLine = true)
                        OutlinedTextField(newMaxDd, { newMaxDd = it }, label = { Text("Max DD %") }, modifier = Modifier.weight(1f), singleLine = true)
                    }
                    Button(
                        enabled = !busy,
                        onClick = {
                            scope.launch {
                                busy = true
                                error = null
                                runCatching {
                                    val lev = (newLeverage.toIntOrNull() ?: 100).coerceIn(1, 2000)
                                    val bal = newBalance.toDoubleOrNull() ?: 10_000.0
                                    val dDd = newDailyDd.toDoubleOrNull() ?: 5.0
                                    val mDd = newMaxDd.toDoubleOrNull() ?: 10.0
                                    val accts = if (isAnon) {
                                        anonStore.create(newName.ifBlank { "Anonymous Practice" }, bal, lev, dDd, mDd, symbols)
                                    } else {
                                        val raw = hub!!.client.createPaperAccount(
                                            buildJsonObject {
                                                put("name", newName.ifBlank { "Paper Practice" })
                                                put("currency", "USD")
                                                put("starting_balance", bal)
                                                put("leverage", lev)
                                                put("daily_dd_limit_pct", dDd)
                                                put("max_dd_limit_pct", mDd)
                                                put("profit_target_pct", 8.0)
                                            },
                                        )
                                        PaperLogic.parseList(raw).first
                                    }
                                    accounts = accts
                                    accts.lastOrNull()?.let { selectedId = it.id }
                                    showCreate = false
                                    onInfo("Paper practice account created (1:$lev leverage)!")
                                }.onFailure { error = it.message }
                                busy = false
                            }
                        },
                    ) { Text(if (busy) "Creating…" else "Create Account") }
                }
            }
        }

        if (showEdit && active != null) {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Edit Balance & Leverage · ${active.name}", style = MaterialTheme.typography.titleMedium)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(editBalance, { editBalance = it }, label = { Text("Balance (${active.currency})") }, modifier = Modifier.weight(1f), singleLine = true)
                        OutlinedTextField(editLeverage, { editLeverage = it }, label = { Text("Leverage (1:N)") }, modifier = Modifier.weight(1f), singleLine = true)
                    }
                    Row(
                        modifier = Modifier.horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        listOf(10, 30, 50, 100, 200, 500, 1000).forEach { lev ->
                            FilterChip(
                                selected = editLeverage.toIntOrNull() == lev,
                                onClick = { editLeverage = lev.toString() },
                                label = { Text("1:$lev") },
                            )
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(editDailyDd, { editDailyDd = it }, label = { Text("Daily DD %") }, modifier = Modifier.weight(1f), singleLine = true)
                        OutlinedTextField(editMaxDd, { editMaxDd = it }, label = { Text("Max DD %") }, modifier = Modifier.weight(1f), singleLine = true)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            enabled = !busy,
                            onClick = {
                                val bal = editBalance.toDoubleOrNull()
                                val lev = editLeverage.toIntOrNull()
                                if (bal == null || bal < 100.0 || bal > 10_000_000.0) {
                                    error = "Balance must be between 100 and 10,000,000."
                                    return@Button
                                }
                                if (lev == null || lev < 1 || lev > 2000) {
                                    error = "Leverage must be between 1 and 2000."
                                    return@Button
                                }
                                scope.launch {
                                    busy = true
                                    error = null
                                    runCatching {
                                        val dDd = (editDailyDd.toDoubleOrNull() ?: active.dailyDdLimitPct).coerceAtLeast(0.0)
                                        val mDd = (editMaxDd.toDoubleOrNull() ?: active.maxDdLimitPct).coerceAtLeast(0.0)
                                        val accts = if (isAnon) {
                                            anonStore.update(active.id, bal, lev, dDd, mDd, symbols)
                                        } else {
                                            val raw = hub!!.client.updatePaperAccount(
                                                active.id,
                                                buildJsonObject {
                                                    put("balance", bal)
                                                    put("leverage", lev)
                                                    put("daily_dd_limit_pct", dDd)
                                                    put("max_dd_limit_pct", mDd)
                                                },
                                            )
                                            PaperLogic.parseList(raw).first
                                        }
                                        accounts = accts
                                        showEdit = false
                                        onInfo("Updated to ${active.currency} ${"%.2f".format(bal)} at 1:$lev leverage.")
                                    }.onFailure { error = it.message }
                                    busy = false
                                }
                            },
                        ) { Text(if (busy) "Saving…" else "Save Settings") }
                        OutlinedButton(enabled = !busy, onClick = { showEdit = false }) { Text("Cancel") }
                    }
                }
            }
        }

        if (loading) {
            Text("Loading paper practice accounts…")
        } else if (active != null) {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("${active.name} · 1:${active.leverage} · ${active.status.replaceFirstChar { it.uppercase() }}", style = MaterialTheme.typography.titleMedium)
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
                        "Daily DD: ${"%.2f".format(active.dailyDdPct)}% / ${"%.1f".format(active.dailyDdLimitPct)}% · Max DD: ${"%.2f".format(active.maxDdPct)}% / ${"%.1f".format(active.maxDdLimitPct)}%",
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
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf(0.25 to "0.25%", 0.5 to "0.5%", 1.0 to "1.0%").forEach { (p, lbl) ->
                            FilterChip(selected = riskPct == p, onClick = { riskPct = p }, label = { Text(lbl) })
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(slDist, { slDist = it }, label = { Text("SL Dist") }, modifier = Modifier.weight(1f), singleLine = true)
                        OutlinedTextField(tpDist, { tpDist = it }, label = { Text("TP Dist") }, modifier = Modifier.weight(1f), singleLine = true)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        fun place(side: String) {
                            val q = quote ?: return
                            val sD = slDist.toDoubleOrNull()?.takeIf { it > 0.0 }
                            val tD = tpDist.toDoubleOrNull()?.takeIf { it > 0.0 }
                            if (sD == null || tD == null) {
                                error = "Enter a stop and target distance."
                                return
                            }
                            val entry = if (side == "buy") q.ask else q.bid
                            val sl = if (side == "buy") entry - sD else entry + sD
                            val tp = if (side == "buy") entry + tD else entry - tD
                            scope.launch {
                                busy = true
                                runCatching {
                                    accounts = if (isAnon) {
                                        anonStore.placeOrder(active.id, q.symbol, side, riskPct, sl, tp, symbols)
                                    } else {
                                        val raw = hub!!.client.placePaperOrder(
                                            active.id,
                                            buildJsonObject {
                                                put("symbol", q.symbol)
                                                put("side", side)
                                                put("risk_pct", riskPct)
                                                put("sl", sl)
                                                put("tp", tp)
                                            },
                                        )
                                        PaperLogic.parseList(raw).first
                                    }
                                    onInfo("Opened ${side.uppercase()} ${q.symbol} paper position.")
                                }.onFailure { error = it.message }
                                busy = false
                            }
                        }
                        Button(enabled = !busy && quote != null && active.status != "breached", onClick = { place("buy") }, modifier = Modifier.weight(1f)) { Text("Buy") }
                        OutlinedButton(enabled = !busy && quote != null && active.status != "breached", onClick = { place("sell") }, modifier = Modifier.weight(1f)) { Text("Sell") }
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
                            "SL ${PaperLogic.px(pos.sl)} · TP ${PaperLogic.px(pos.tp)} · Margin ${"%.2f".format(pos.marginUsed)} · ${pos.floatingPnl?.let { "Floating %.2f".format(it) } ?: "No live price"}",
                            style = MaterialTheme.typography.bodySmall,
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedButton(enabled = !busy, onClick = {
                                scope.launch {
                                    busy = true
                                    runCatching {
                                        accounts = if (isAnon) {
                                            anonStore.moveToBe(active.id, pos.id, symbols)
                                        } else {
                                            PaperLogic.parseList(hub!!.client.modifyPaperPosition(active.id, pos.id, buildJsonObject { put("move_to_be", true) })).first
                                        }
                                        onInfo("Moved #${pos.id} to Breakeven.")
                                    }.onFailure { error = it.message }
                                    busy = false
                                }
                            }) { Text("BE") }
                            OutlinedButton(enabled = !busy, onClick = {
                                scope.launch {
                                    busy = true
                                    runCatching {
                                        accounts = if (isAnon) {
                                            anonStore.closePosition(active.id, pos.id, 50.0, "Partial 50%", symbols)
                                        } else {
                                            PaperLogic.parseList(hub!!.client.closePaperPosition(active.id, pos.id, buildJsonObject { put("close_pct", 50.0); put("reason", "Partial 50%") })).first
                                        }
                                        onInfo("Closed 50% of #${pos.id}.")
                                    }.onFailure { error = it.message }
                                    busy = false
                                }
                            }) { Text("50%") }
                            Button(enabled = !busy, onClick = {
                                scope.launch {
                                    busy = true
                                    runCatching {
                                        accounts = if (isAnon) {
                                            anonStore.closePosition(active.id, pos.id, 100.0, "Manual close", symbols)
                                        } else {
                                            PaperLogic.parseList(hub!!.client.closePaperPosition(active.id, pos.id, buildJsonObject { put("close_pct", 100.0); put("reason", "Manual close") })).first
                                        }
                                        onInfo("Closed #${pos.id}.")
                                    }.onFailure { error = it.message }
                                    busy = false
                                }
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
                            Text("${tr.symbol} ${tr.side.replaceFirstChar { it.uppercase() }} ${"%.2f".format(tr.volume)} lots · ${if (tr.pnl >= 0) "+" else ""}${"%.2f".format(tr.pnl)} (${"%.2f".format(tr.rMultiple)}R)", style = MaterialTheme.typography.bodyMedium)
                            Text("${PaperLogic.px(tr.entryPrice)} → ${PaperLogic.px(tr.exitPrice)} · ${tr.reason}", style = MaterialTheme.typography.labelSmall)
                        }
                    }
                }
            }
        }
    }
}
