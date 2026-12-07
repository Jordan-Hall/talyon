package com.golddesk.mobile.widget

import android.app.Activity
import android.appwidget.AppWidgetManager
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.glance.appwidget.GlanceAppWidgetManager
import com.golddesk.mobile.ui.GoldDeskTheme
import kotlinx.coroutines.launch

/**
 * The set-up screen a launcher opens when the markets or chart widget is placed (and again
 * from the widget's settings). Markets: pick one to six. Chart: pick a market and a
 * timeframe. Nothing here can trade.
 */
class WidgetConfigureActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val widgetId = intent?.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
            ?: AppWidgetManager.INVALID_APPWIDGET_ID
        // Backing out leaves the widget unplaced, as launchers expect.
        setResult(Activity.RESULT_CANCELED, Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, widgetId))
        if (widgetId == AppWidgetManager.INVALID_APPWIDGET_ID) { finish(); return }
        val provider = AppWidgetManager.getInstance(this).getAppWidgetInfo(widgetId)?.provider?.className.orEmpty()
        val kind = when {
            provider.endsWith("ChartWidgetReceiver") -> "chart"
            provider.endsWith("TradingCoachWidgetReceiver") -> "coach"
            else -> "markets"
        }
        val snapshot = WidgetData.load(this)
        val choices = WidgetConfigWords.choices(snapshot, WidgetConfig.markets(this, widgetId).orEmpty() + listOfNotNull(WidgetConfig.chart(this, widgetId)?.symbol))
        setContent {
            GoldDeskTheme {
                Surface(modifier = Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    when (kind) {
                        "chart" -> ChartSetup(choices, WidgetConfig.chart(this, widgetId) ?: WidgetConfig.defaultChart(snapshot)) { c ->
                            WidgetConfig.setChart(this, widgetId, c)
                            done(widgetId, kind)
                        }
                        "coach" -> CoachSetup(WidgetConfig.coach(this, widgetId)) { c ->
                            WidgetConfig.setCoach(this, widgetId, c)
                            done(widgetId, kind)
                        }
                        else -> MarketsSetup(choices, WidgetConfig.markets(this, widgetId) ?: WidgetConfig.defaultMarkets(snapshot)) { list ->
                            WidgetConfig.setMarkets(this, widgetId, list)
                            done(widgetId, kind)
                        }
                    }
                }
            }
        }
    }

    private fun done(widgetId: Int, kind: String) {
        val app = applicationContext
        WidgetScope.launch {
            runCatching {
                val glanceId = GlanceAppWidgetManager(app).getGlanceIdBy(widgetId)
                // Only the widget's own class may draw into its id.
                when (kind) {
                    "chart" -> ChartWidget().update(app, glanceId)
                    "coach" -> TradingCoachWidget().update(app, glanceId)
                    else -> MarketsWidget().update(app, glanceId)
                }
            }
        }
        // Fetch the new market's candles now rather than at the next refresh.
        if (kind != "coach") WidgetRefreshWorker.now(app)
        setResult(Activity.RESULT_OK, Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, widgetId))
        finish()
    }
}

/** A market the set-up screen offers: its symbol and the name the watchlist gives it. */
data class MarketChoice(val symbol: String, val name: String)

object WidgetConfigWords {
    /** The watchlist's markets first, then the other quoted markets, then anything already chosen. */
    fun choices(s: WidgetSnapshot?, chosen: List<String>): List<MarketChoice> {
        val out = linkedMapOf<String, MarketChoice>()
        s?.watch.orEmpty().forEach { if (it.symbol.isNotBlank()) out.putIfAbsent(it.symbol, MarketChoice(it.symbol, it.label.ifBlank { it.symbol })) }
        s?.quotes?.keys.orEmpty().sorted().forEach { out.putIfAbsent(it, MarketChoice(it, it)) }
        chosen.filter { it.isNotBlank() }.forEach { out.putIfAbsent(it, MarketChoice(it, it)) }
        return out.values.toList()
    }

    /** A typed market, trimmed and in capitals; null when it is not a plausible symbol. */
    fun typed(text: String): String? {
        val t = text.trim().uppercase()
        return t.takeIf { it.isNotEmpty() && it.length <= 24 && it.all { c -> c.isLetterOrDigit() || c in "._-#" } }
    }
}

@Composable
private fun SetupFrame(title: String, line: String, saveEnabled: Boolean, onSave: () -> Unit, body: @Composable () -> Unit) {
    Column(modifier = Modifier.fillMaxSize().safeDrawingPadding().padding(16.dp)) {
        Text(title, style = MaterialTheme.typography.titleLarge)
        Text(line, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.height(12.dp))
        Column(modifier = Modifier.weight(1f)) { body() }
        Button(onClick = onSave, enabled = saveEnabled, modifier = Modifier.fillMaxWidth().height(52.dp)) { Text("Save widget") }
    }
}

@Composable
private fun AddMarket(onAdd: (String) -> Unit) {
    var text by remember { mutableStateOf("") }
    Row(verticalAlignment = Alignment.CenterVertically) {
        OutlinedTextField(text, { text = it }, label = { Text("Add a market, e.g. XAUUSD") }, singleLine = true, modifier = Modifier.weight(1f))
        TextButton(onClick = { WidgetConfigWords.typed(text)?.let { onAdd(it); text = "" } }, enabled = WidgetConfigWords.typed(text) != null) { Text("Add") }
    }
}

@Composable
private fun MarketsSetup(choices: List<MarketChoice>, initial: List<String>, onSave: (List<String>) -> Unit) {
    val all = remember { mutableStateListOf<MarketChoice>().apply { addAll(choices) } }
    val picked = remember { mutableStateListOf<String>().apply { addAll(initial.take(WidgetConfig.MAX_MARKETS)) } }
    SetupFrame(
        title = "Markets widget",
        line = "Choose up to ${WidgetConfig.MAX_MARKETS} markets, or pick a quick desk pack below. ${picked.size} chosen.",
        saveEnabled = picked.isNotEmpty(),
        onSave = { onSave(picked.toList()) },
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(bottom = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            listOf(
                "Gold & Indices" to listOf("XAUUSD", "US100", "GER40", "BTCUSD"),
                "FX Majors" to listOf("EURUSD", "GBPUSD", "USDJPY", "XAUUSD"),
                "Coach Pack" to listOf("XAUUSD", "BTCUSD", "NAS100", "GER40"),
            ).forEach { (label, pack) ->
                FilterChip(
                    selected = picked.toList() == pack,
                    onClick = {
                        picked.clear()
                        pack.forEach { sym ->
                            if (all.none { it.symbol == sym }) all.add(0, MarketChoice(sym, sym))
                            picked.add(sym)
                        }
                    },
                    label = { Text(label) },
                )
            }
        }
        AddMarket { sym ->
            if (all.none { it.symbol == sym }) all.add(0, MarketChoice(sym, sym))
            if (sym !in picked && picked.size < WidgetConfig.MAX_MARKETS) picked.add(sym)
        }
        if (all.isEmpty()) Text("Open the app once so your markets load, or add one above.", modifier = Modifier.padding(top = 12.dp))
        LazyColumn(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            items(all, key = { it.symbol }) { m ->
                val on = m.symbol in picked
                val canAdd = on || picked.size < WidgetConfig.MAX_MARKETS
                Row(
                    modifier = Modifier.fillMaxWidth().clickable(enabled = canAdd) { if (on) picked.remove(m.symbol) else picked.add(m.symbol) }.padding(vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(checked = on, onCheckedChange = null, enabled = canAdd)
                    Spacer(Modifier.padding(start = 8.dp))
                    Text(if (m.name == m.symbol) m.symbol else "${m.name} · ${m.symbol}")
                }
            }
        }
    }
}

@Composable
private fun ChartSetup(choices: List<MarketChoice>, initial: ChartConfig?, onSave: (ChartConfig) -> Unit) {
    val all = remember { mutableStateListOf<MarketChoice>().apply { addAll(choices) } }
    var symbol by remember { mutableStateOf(initial?.symbol ?: choices.firstOrNull()?.symbol.orEmpty()) }
    var tf by remember { mutableStateOf(initial?.tf ?: WidgetTimeframes.DEFAULT) }
    SetupFrame(
        title = "Chart widget",
        line = "Choose a market and a timeframe. Trading from this widget is off unless you turn it on in Settings > Widgets.",
        saveEnabled = symbol.isNotBlank(),
        onSave = { onSave(ChartConfig(symbol, tf)) },
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WidgetTimeframes.ALL.forEach { t -> FilterChip(selected = tf == t, onClick = { tf = t }, label = { Text(t) }) }
        }
        AddMarket { sym ->
            if (all.none { it.symbol == sym }) all.add(0, MarketChoice(sym, sym))
            symbol = sym
        }
        LazyColumn {
            items(all, key = { it.symbol }) { m ->
                Row(
                    modifier = Modifier.fillMaxWidth().clickable { symbol = m.symbol }.padding(vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    RadioButton(selected = symbol == m.symbol, onClick = null)
                    Spacer(Modifier.padding(start = 8.dp))
                    Text(if (m.name == m.symbol) m.symbol else "${m.name} · ${m.symbol}")
                }
            }
        }
    }
}

@Composable
private fun CoachSetup(initial: CoachWidgetConfig, onSave: (CoachWidgetConfig) -> Unit) {
    var topic by remember { mutableStateOf(initial.topic) }
    var showSession by remember { mutableStateOf(initial.showSession) }
    var showChecklist by remember { mutableStateOf(initial.showChecklist) }
    var showTip by remember { mutableStateOf(initial.showTip) }
    SetupFrame(
        title = "Sessions & Coach widget",
        line = "Choose what helps you most on your home screen: live UK sessions, discipline checks, and educational knowledge cards. Read-only.",
        saveEnabled = showSession || showChecklist || showTip,
        onSave = { onSave(CoachWidgetConfig(topic, showSession, showChecklist, showTip)) },
    ) {
        Text("Knowledge focus", style = MaterialTheme.typography.titleSmall)
        Spacer(Modifier.height(6.dp))
        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            CoachingTopic.entries.forEach { t ->
                FilterChip(selected = topic == t, onClick = { topic = t }, label = { Text(t.label) })
            }
        }
        Spacer(Modifier.height(14.dp))
        CoachToggleRow("Live session & countdown", "Asia, London, Overlap, NY & Rollover in UK time.", showSession) { showSession = it }
        CoachToggleRow("Discipline & risk check", "Alerts you on losing streaks, missing stops, or near daily limit.", showChecklist) { showChecklist = it }
        CoachToggleRow("Educational knowledge cards", "Rotating playbook, sizing & price-action lessons with tap-to-cycle.", showTip) { showTip = it }
        Spacer(Modifier.height(12.dp))
        Text(
            TradingCoachModel.DISCLAIMER + " — software tools never guarantee outcomes.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun CoachToggleRow(title: String, detail: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth().clickable { onChange(!checked) }.padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(checked = checked, onCheckedChange = onChange)
    }
}
