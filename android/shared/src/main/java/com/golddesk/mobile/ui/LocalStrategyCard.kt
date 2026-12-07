package com.golddesk.mobile.ui

import com.golddesk.mobile.data.RunMode

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.LocalStrategies
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.data.StrategyBuilder
import com.golddesk.mobile.data.StrategyStats
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** What the owner sets on a preset: risk per trade and the hourly exit. */
internal data class StrategyOptions(val riskPct: Double, val h1Against: Boolean) {
    companion object {
        fun of(p: LocalStrategies.Preset, s: Strategy?): StrategyOptions = StrategyOptions(
            riskPct = s?.riskPct ?: 1.0,
            h1Against = LocalStrategies.h1AgainstOn(p, s),
        )
    }
}

/**
 * Home's strategies: the same compact rows as the Strategy lab (name, where,
 * status, open and today, one switch), each switch on through the real-money
 * sheet. Tapping a row opens the lab, where its settings are.
 */
@Composable
internal fun LocalStrategiesHomeCard(session: CoreSession, onError: (Throwable) -> Unit, onOpen: () -> Unit = {}) {
    val scope = rememberCoroutineScope()
    var strategies by remember(session) { mutableStateOf<List<Strategy>?>(null) }
    var stats by remember(session) { mutableStateOf<Map<String, StrategyStats>>(emptyMap()) }
    var busy by remember(session) { mutableStateOf(false) }
    var asking by remember(session) { mutableStateOf<StrategyLabWords.Row?>(null) }
    val context = androidx.compose.ui.platform.LocalContext.current
    // Read on every draw: the Strategy lab changes it while this card stays composed.
    val hidden = remember(context) { com.golddesk.mobile.data.Prefs(context) }.hiddenPresets
    LaunchedEffect(session) {
        try { strategies = session.client.settings().strategies } catch (e: CancellationException) { throw e } catch (_: Exception) { }
    }
    LaunchedEffect(session, session.state?.balance, session.state?.positions?.size) {
        try { stats = session.client.strategyStats().associateBy { it.id } } catch (e: CancellationException) { throw e } catch (_: Exception) { }
    }
    val list = strategies ?: return
    val armed = session.state?.engine?.armed == true
    val markets = rememberMarkets(session)
    fun set(row: StrategyLabWords.Row, mode: RunMode) {
        busy = true
        scope.launch {
            try {
                val fresh = session.client.settings()
                strategies = session.client.putSettingsPreservingChannels(StrategyBuilder.withMode(fresh, row.id, mode, session.state?.specs?.keys.orEmpty())).strategies
            } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(e) }
            busy = false
        }
    }
    asking?.let { row -> TurnOnSheet(StrategyLabWords.turnOn(row, armed), onConfirm = { asking = null; set(row, RunMode.AUTO) }, onDismiss = { asking = null }) }
    // Home shows what is on, plus the Talyon ones so they are one tap away.
    val rows = StrategyLabWords.rows(list, stats, hidden).filter { it.on || it.preset != null }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Strategies", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
        for (row in rows) StrategyRowCard(row, armed, session.state?.currency.orEmpty(), { marketName(markets.label(it)) }, busy,
            onMode = { mode -> if (mode == RunMode.AUTO) asking = row else set(row, mode) }, onOpen = onOpen)
    }
}
