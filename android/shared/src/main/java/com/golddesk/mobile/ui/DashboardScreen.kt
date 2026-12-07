package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import com.golddesk.mobile.data.BrandSymbols
import com.golddesk.mobile.BuildConfig
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.provider.Settings
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.golddesk.mobile.engine.BatterySaver

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.DeskApi
import com.golddesk.mobile.data.Order
import com.golddesk.mobile.data.Position
import com.golddesk.mobile.data.Status
import com.golddesk.mobile.data.SymbolState
import java.util.Locale

typealias DeskAction = suspend (DeskApi) -> Any

@Composable
fun DashboardScreen(
    status: Status?,
    connectionError: String?,
    contentPadding: PaddingValues,
    onTrade: (String) -> Unit,
    onSettings: () -> Unit,
    /** Non-null only when a bridge is configured, which is what alerts need. */
    onAlerts: (() -> Unit)? = null,
    /** Streamed bid/ask by symbol; empty when no bridge is configured. */
    livePrices: Map<String, Pair<Double, Double>> = emptyMap(),
    onAction: (label: String, DeskAction) -> Unit,
    onGuardedAction: (label: String, DeskAction) -> Unit,
) {
    var panicOpen by remember { mutableStateOf(false) }
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    var saverOn by remember { mutableStateOf(BatterySaver.isOn(context)) }
    DisposableEffect(lifecycleOwner) {
        val obs = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_RESUME) saverOn = BatterySaver.isOn(context) }
        lifecycleOwner.lifecycle.addObserver(obs)
        onDispose { lifecycleOwner.lifecycle.removeObserver(obs) }
    }

    if (panicOpen) {
        AlertDialog(
            onDismissRequest = { panicOpen = false },
            title = { Text("Panic: lock and flatten everything?") },
            text = {
                Text(
                    "Locks new entries on every symbol and closes every open position " +
                        "and pending order at market. This cannot be undone."
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        panicOpen = false
                        onGuardedAction("Panic") { it.panic() }
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = LossRed),
                ) { Text("Flatten all") }
            },
            dismissButton = { TextButton({ panicOpen = false }) { Text("Cancel") } },
        )
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(
            top = contentPadding.calculateTopPadding() + 12.dp,
            bottom = contentPadding.calculateBottomPadding() + 24.dp,
            start = 16.dp,
            end = 16.dp,
        ),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Header(
                status = status,
                connectionError = connectionError,
                onSettings = onSettings,
            )
        }

        if (saverOn) {
            item { BatterySaverCard(onOpen = { openBatterySettings(context) }) }
        }

        if (status == null) {
            item {
                Text(
                    connectionError ?: "Connecting to desk…",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(vertical = 24.dp),
                )
            }
            return@LazyColumn
        }

        val markets = BrandSymbols.markets(status.symbols.keys)
        val symbols = status.symbols.values.filter { markets.allows(it.symbol) }.sortedBy { it.symbol }
        items(symbols, key = { it.symbol }) { state ->
            SymbolCard(
                state = state,
                livePrice = livePrices[state.symbol],
                onTrade = { onTrade(state.symbol) },
                onAction = onAction,
                onGuardedAction = onGuardedAction,
            )
        }

        if (onAlerts != null) {
            item {
                OutlinedButton(
                    onClick = onAlerts,
                    modifier = Modifier.fillMaxWidth(),
                ) { Text("Price alerts") }
            }
        }

        item {
            Spacer(Modifier.height(8.dp))
            Button(
                onClick = { panicOpen = true },
                colors = ButtonDefaults.buttonColors(containerColor = LossRed, contentColor = Color.White),
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Panic: lock and close everything", fontWeight = FontWeight.Bold) }
        }
    }
}

/** Same notice look as the non-negotiables pending card: amber text on a faint amber surface. */
@Composable
private fun BatterySaverCard(onOpen: () -> Unit) {
    Surface(color = WarnAmber.copy(alpha = 0.12f), shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(BatterySaver.WORDS, style = MaterialTheme.typography.bodyMedium, color = WarnAmber)
            TextButton(onClick = onOpen) { Text("Battery settings") }
        }
    }
}

private fun openBatterySettings(context: Context) {
    try {
        context.startActivity(Intent(Settings.ACTION_BATTERY_SAVER_SETTINGS))
    } catch (_: ActivityNotFoundException) {
        runCatching { context.startActivity(Intent(Settings.ACTION_SETTINGS)) }
    }
}

@Composable
private fun Header(status: Status?, connectionError: String?, onSettings: () -> Unit) {
    // The account block is identical across symbols on one account, so read
    // it from whichever symbol is currently connected.
    val account = status?.symbols?.values?.firstOrNull { it.connected }?.account
        ?: status?.symbols?.values?.firstOrNull()?.account
    val currency = account?.currency.orEmpty()
    val stale = connectionError != null

    Card(
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(16.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(BuildConfig.BRAND_NAME, style = MaterialTheme.typography.titleMedium)
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Dot(if (stale) WarnAmber else ProfitGreen)
                        Spacer(Modifier.width(6.dp))
                        Text(
                            if (stale) "reconnecting — last snapshot shown" else "live",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                IconButton(onClick = onSettings) {
                    Icon(Icons.Default.Settings, contentDescription = "Settings")
                }
            }
            if (account != null) {
                Spacer(Modifier.height(12.dp))
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Stat("Equity", money(account.equity, currency))
                    Stat("Balance", money(account.balance, currency))
                    Stat(
                        "Today",
                        money(account.dailyRealizedPnl, currency, signed = true),
                        color = pnlColor(account.dailyRealizedPnl),
                    )
                }
            }
        }
    }
}

@Composable
private fun SymbolCard(
    state: SymbolState,
    livePrice: Pair<Double, Double>? = null,
    onTrade: () -> Unit,
    onAction: (String, DeskAction) -> Unit,
    onGuardedAction: (String, DeskAction) -> Unit,
) {
    val symbol = state.symbol
    // Streamed price when available, else the desk snapshot.
    val bid = livePrice?.first ?: state.bid
    val ask = livePrice?.second ?: state.ask
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(symbol, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                Spacer(Modifier.width(8.dp))
                Dot(if (state.connected) ProfitGreen else LossRed)
                Spacer(Modifier.weight(1f))
                Column(horizontalAlignment = Alignment.End) {
                    Text(
                        "${price(bid, symbol)} / ${price(ask, symbol)}",
                        style = MaterialTheme.typography.titleMedium,
                    )
                    Text(
                        if (livePrice != null) "spread ${price(ask - bid, symbol)} · live"
                        else "spread ${price(state.spread, symbol)}",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }

            state.error?.let {
                Text(it, color = LossRed, style = MaterialTheme.typography.bodySmall)
            }

            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Chip(if (state.autoEntriesPaused) "auto paused" else "auto on", state.autoEntriesPaused)
                Chip(if (state.newEntriesLocked) "entries locked" else "entries open", state.newEntriesLocked)
                Chip("ml ${state.mlMode}", false)
            }

            if (state.positions.isNotEmpty()) {
                Text("Positions", style = MaterialTheme.typography.labelLarge)
                state.positions.forEach { PositionRow(it, symbol, state.account?.currency.orEmpty(), onAction) }
            }
            if (state.orders.isNotEmpty()) {
                Text("Pending", style = MaterialTheme.typography.labelLarge)
                state.orders.forEach { OrderRow(it, symbol, onAction) }
            }
            if (state.positions.isEmpty() && state.orders.isEmpty()) {
                Text(
                    "Flat",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                Button(onClick = onTrade, enabled = state.connected, modifier = Modifier.weight(1f)) {
                    Text("Trade")
                }
                if (state.autoEntriesPaused) {
                    FilledTonalButton(onClick = { onAction("Resume $symbol") { it.resumeAuto(symbol) } }) {
                        Text("Resume auto")
                    }
                } else {
                    FilledTonalButton(onClick = { onAction("Pause $symbol") { it.pauseAuto(symbol) } }) {
                        Text("Pause auto")
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                if (state.newEntriesLocked) {
                    OutlinedButton(
                        onClick = { onAction("Unlock $symbol") { it.unlock(symbol) } },
                        modifier = Modifier.weight(1f),
                    ) { Text("Unlock entries") }
                } else {
                    OutlinedButton(
                        onClick = { onAction("Lock $symbol") { it.lock(symbol) } },
                        modifier = Modifier.weight(1f),
                    ) { Text("Lock entries") }
                }
                OutlinedButton(
                    onClick = { onGuardedAction("Flatten $symbol") { it.flatten(symbol) } },
                    enabled = state.positions.isNotEmpty() || state.orders.isNotEmpty(),
                    colors = ButtonDefaults.outlinedButtonColors(contentColor = LossRed),
                    modifier = Modifier.weight(1f),
                ) { Text("Flatten") }
            }
        }
    }
}

@Composable
private fun PositionRow(p: Position, symbol: String, currency: String, onAction: (String, DeskAction) -> Unit) {
    var editing by remember { mutableStateOf(false) }
    var sl by remember(p.stopLoss) { mutableStateOf(p.stopLoss.takeIf { it > 0 }?.toString().orEmpty()) }
    var tp by remember(p.takeProfit) { mutableStateOf(p.takeProfit.takeIf { it > 0 }?.toString().orEmpty()) }

    Column(
        Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surfaceVariant, MaterialTheme.shapes.small)
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                p.side,
                fontWeight = FontWeight.Bold,
                color = if (p.side == "BUY") ProfitGreen else LossRed,
            )
            Spacer(Modifier.width(8.dp))
            Text("${fmt(p.volume, 2)} @ ${price(p.entryPrice, symbol)}")
            Spacer(Modifier.weight(1f))
            Text(
                money(p.profit, currency, signed = true),
                fontWeight = FontWeight.Bold,
                color = pnlColor(p.profit),
            )
        }
        Row {
            Text(
                "Stop ${p.stopLoss.takeIf { it > 0 }?.let { price(it, symbol) } ?: "none"}  ·  " +
                    "Target ${p.takeProfit.takeIf { it > 0 }?.let { price(it, symbol) } ?: "none"}" +
                    (p.rValue?.let { "  ·  ${fmt(it, 2)}R" } ?: ""),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            TextButton({ onAction("Close #${p.ticket}") { it.close(symbol, p.ticket) } }) { Text("Close") }
            TextButton({ onAction("Half #${p.ticket}") { it.partial(symbol, p.ticket, 0.5) } }) { Text("Close half") }
            TextButton({ onAction("Breakeven #${p.ticket}") { it.breakeven(symbol, p.ticket) } }) { Text("Breakeven") }
            TextButton({ editing = !editing }) { Text("Move stop") }
        }
        if (editing) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(sl, { sl = it }, label = { Text("Stop") }, singleLine = true, modifier = Modifier.weight(1f))
                OutlinedTextField(tp, { tp = it }, label = { Text("Target") }, singleLine = true, modifier = Modifier.weight(1f))
            }
            Button(
                onClick = {
                    editing = false
                    onAction("Protect #${p.ticket}") {
                        it.protection(symbol, p.ticket, sl.toDoubleOrNull(), tp.toDoubleOrNull())
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Apply") }
        }
    }
}

@Composable
private fun OrderRow(o: Order, symbol: String, onAction: (String, DeskAction) -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surfaceVariant, MaterialTheme.shapes.small)
            .padding(horizontal = 12.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(o.side, fontWeight = FontWeight.Bold, color = if (o.side == "BUY") ProfitGreen else LossRed)
        Spacer(Modifier.width(8.dp))
        Text("${fmt(o.volume, 2)} limit @ ${price(o.price, symbol)}")
        Spacer(Modifier.weight(1f))
        TextButton({ onAction("Cancel #${o.ticket}") { it.cancel(symbol, o.ticket) } }) { Text("Cancel") }
    }
}

@Composable
private fun Stat(label: String, value: String, color: Color = MaterialTheme.colorScheme.onSurface) {
    Column {
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.titleMedium, color = color, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun Chip(text: String, alert: Boolean) {
    Text(
        text,
        style = MaterialTheme.typography.labelSmall,
        color = if (alert) WarnAmber else MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier
            .background(MaterialTheme.colorScheme.surfaceVariant, MaterialTheme.shapes.extraSmall)
            .padding(horizontal = 8.dp, vertical = 3.dp),
    )
}

@Composable
private fun Dot(color: Color) {
    Box(
        Modifier
            .size(8.dp)
            .background(color, CircleShape)
    )
}

@Composable
private fun pnlColor(value: Double?): Color = when {
    value == null -> MaterialTheme.colorScheme.onSurface
    value > 0 -> ProfitGreen
    value < 0 -> LossRed
    else -> MaterialTheme.colorScheme.onSurface
}

internal fun fmt(value: Double, decimals: Int): String =
    String.format(Locale.UK, "%,.${decimals}f", value)

/** Gold quotes to cents; BTC to the whole dollar, which is how the broker shows it. */
internal fun price(value: Double, symbol: String): String =
    fmt(value, if (symbol == "BTCUSD") 0 else 2)

internal fun money(value: Double?, currency: String, signed: Boolean = false): String {
    if (value == null) return "—"
    return Money.format(value, currency, signed = signed)
}
