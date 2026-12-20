package com.golddesk.mobile.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import kotlinx.coroutines.CancellationException
import java.time.Instant
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.*
import java.util.Locale

@Composable
internal fun PerformancePanel(session: CoreSession, onError: (Throwable) -> Unit) {
    var report by remember(session) { mutableStateOf<PerformanceReport?>(null) }
    var loading by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    // Load as soon as the panel is shown, and keep it current, so results are
    // there without a button press. The button stays for a manual refresh.
    LaunchedEffect(session) {
        while (true) {
            loading = true
            try { report = session.client.performance() } catch (e: Exception) { onError(e) } finally { loading = false }
            com.golddesk.mobile.engine.visibleDelay(60_000)
        }
    }
    SectionTitle("Net performance · 30 days")
    Hint("Channel and strategy results from broker fills, including entry commissions and financing.")
    OutlinedButton(enabled = !loading, onClick = {
        loading = true
        scope.launch {
            try { report = session.client.performance() } catch (e: Exception) { onError(e) } finally { loading = false }
        }
    }) { Text(if (loading) "Reading fills…" else "Refresh broker results") }
    report?.let { r ->
        if (r.scores.isEmpty()) Hint("No attributable fills in this window. A missing history is not a zero-return strategy.")
        r.scores.sortedByDescending { it.net }.forEach { score ->
            Card(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
                Column(Modifier.padding(12.dp)) {
                    Text("${score.label} · ${score.symbol}", style = MaterialTheme.typography.titleSmall)
                    Text(String.format(Locale.UK, "%+.2f %s booked", score.net, session.state?.currency.orEmpty()), color = if (score.net >= 0) ProfitGreen else LossRed)
                    Hint("${score.closed} completed baskets · ${score.wins} wins · ${score.losses} losses · ${score.open} open")
                    Hint("Expectancy ${score.expectancy?.let { String.format(Locale.UK, "%.2f", it) } ?: "—"} · cash drawdown ${String.format(Locale.UK, "%.2f", score.cashDrawdown)}")
                    if (score.incomplete > 0) Hint("${score.incomplete} incomplete baskets excluded from win rate and expectancy")
                }
            }
        }
        Hint("${r.unmatchedDeals} unattributed fills · ${r.invalidDeals} invalid records")
        Hint(r.coverage)
    }
}

@Composable
internal fun PortfolioResearchPanel(session: CoreSession, onError: (Throwable) -> Unit, visible: Boolean = true) {
    val scope = rememberCoroutineScope()
    val resolver = LocalContext.current.contentResolver
    var busy by remember(session) { mutableStateOf(false) }
    var report by remember(session) { mutableStateOf<JsonObject?>(null) }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { uri ->
        val result = report
        if (uri != null && result != null) scope.launch {
            runCatching {
                withContext(Dispatchers.IO) {
                    requireNotNull(resolver.openOutputStream(uri)).bufferedWriter().use { it.write(result.toString()) }
                }
            }.onFailure(onError)
        }
    }
    val load = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            busy = true
            scope.launch {
                try {
                    val payload = withContext(Dispatchers.IO) {
                        requireNotNull(resolver.openInputStream(uri)).use { input ->
                            val buffer = ByteArray(8192)
                            val out = java.io.ByteArrayOutputStream()
                            while (true) {
                                val n = input.read(buffer)
                                if (n < 0) break
                                require(out.size() + n <= 16 * 1024 * 1024) {
                                    "Use the desktop research CLI for files larger than 16 MB"
                                }
                                out.write(buffer, 0, n)
                            }
                            out.toString("UTF-8")
                        }
                    }
                    report = session.client.portfolioReplay(payload)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    onError(e)
                } finally {
                    busy = false
                }
            }
        }
    }
    if (!visible) return
    SectionTitle("Portfolio replay")
    Hint("Compare markets and strategies using bid/ask data and shared account capital.")
    OutlinedButton(enabled = !busy, onClick = { load.launch(arrayOf("application/json", "text/plain")) }) {
        Text(if (busy) "Replaying…" else "Import research file")
    }
    if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    report?.let { root ->
        ResearchResult(root)
        OutlinedButton(onClick = { export.launch("portfolio-research.json") }) { Text("Export full report") }
    }
}

private fun JsonObject.number(name: String): Double? =
    this[name]?.jsonPrimitive?.doubleOrNull?.takeIf { it.isFinite() }

private fun researchNumber(value: Double?): String = value?.let { String.format(Locale.UK, "%,.2f", it) } ?: "—"

@Composable
private fun ResearchResult(root: JsonObject) {
    val validation = root["version"]?.jsonPrimitive?.content == "native-validation-v1"
    val result = if (validation) root["holdout"] as? JsonObject else root
    SectionTitle(if (validation) "Reserved holdout" else "Exploratory replay")
    if (validation) Hint("Selected: ${root["selected"]?.jsonPrimitive?.contentOrNull ?: "cash — no qualifying candidate"}")
    else Hint("This run has no separate holdout. Its result is exploratory.")
    if (result == null) {
        Hint("No eligible candidate traded the holdout. Final cash: ${researchNumber(root.number("final_balance"))}")
        return
    }
    val net = result.number("net")
    val currency = result["currency"]?.jsonPrimitive?.content.orEmpty()
    Text("${researchNumber(net)} $currency", style = MaterialTheme.typography.headlineFigures,
        color = if (net != null && net < 0) LossRed else MaterialTheme.colorScheme.onSurface)
    Hint("Net result after supplied costs")
    Gap(12)
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        WorkspaceMetric("Equity drawdown", "${researchNumber(result.number("max_drawdown_pct"))}%", Modifier.weight(1f))
        WorkspaceMetric("Closed trades", (result["trades"]?.jsonArray?.size ?: 0).toString(), Modifier.weight(1f))
    }
    ResearchCurve(result["curve"]?.jsonArray.orEmpty())
    (root["stressed_holdout"] as? JsonObject)?.let { stress ->
        KeyValue("Cost-stressed net", "${researchNumber(stress.number("net"))} $currency")
    }
    val diagnostics = result["diagnostics"] as? JsonObject
    (diagnostics?.get("total") as? JsonObject)?.let { total ->
        SectionTitle("Result quality")
        KeyValue("Net per trade", researchNumber(total.number("expectancy")))
        KeyValue("Longest losing streak", total["max_loss_streak"]?.jsonPrimitive?.content ?: "—")
        KeyValue("Net excluding best win", researchNumber(total.number("net_without_best_win")))
        Hint("Excluding one win is a sensitivity check, not a rerun or a forecast.")
    }
    var details by remember(root) { mutableStateOf(false) }
    TextButton(onClick = { details = !details }) { Text(if (details) "Hide breakdown" else "Markets, costs & methodology") }
    if (!details) return
    diagnostics?.get("by_strategy_symbol")?.jsonArray?.forEach { element ->
        val group = element.jsonObject
        val score = group.getValue("summary").jsonObject
        SectionTitle("${group["symbol"]?.jsonPrimitive?.content} · ${group["strategy"]?.jsonPrimitive?.content}")
        KeyValue("Net / closed trades", "${researchNumber(score.number("net"))} / ${score["closed"]}")
        KeyValue("Gross P&L", researchNumber(score.number("gross")))
        KeyValue("Commission / financing", "${researchNumber(score.number("commission"))} / ${researchNumber(score.number("financing"))}")
        KeyValue("Longest losing streak", score["max_loss_streak"]?.jsonPrimitive?.content ?: "—")
    }
    Hint("Gross P&L already reflects bid/ask fills and supplied slippage. Commission and financing are signed cash changes.")
    result["rejected"]?.jsonObject?.takeIf { it.isNotEmpty() }?.let {
        SectionTitle("Skipped entries")
        it.forEach { (reason, count) -> KeyValue(reason, count.toString()) }
    }
    SectionTitle("Methodology")
    if (validation) Hint("Every candidate and fold is retained in the full export.")
    result["limitations"]?.jsonArray?.forEach { Hint(it.jsonPrimitive.content) }
    root["input_sha256"]?.let { Hint("Input SHA-256: ${it.jsonPrimitive.content}") }
}

@Composable
private fun ResearchCurve(points: List<JsonElement>) {
    val curve = remember(points) {
        points.mapNotNull { element ->
            val point = element.jsonObject
            val time = point["time_ms"]?.jsonPrimitive?.longOrNull
            val equity = point.number("equity")
            if (time != null && equity != null) time to equity else null
        }
    }
    if (curve.size < 2) {
        Hint("Not enough observations for an equity curve.")
        return
    }
    val low = curve.minOf { it.second }
    val high = curve.maxOf { it.second }
    val range = (high - low).takeIf { it > 0 } ?: 1.0
    val from = curve.first().first
    val duration = (curve.last().first - from).coerceAtLeast(1).toDouble()
    val colour = MaterialTheme.colorScheme.primary
    val grid = MaterialTheme.colorScheme.outlineVariant
    Gap(16)
    Hint("Equity · ${researchNumber(low)} – ${researchNumber(high)}")
    Canvas(Modifier.fillMaxWidth().height(150.dp).padding(vertical = 12.dp).semantics {
        contentDescription = "Equity across elapsed time. Low ${researchNumber(low)}, high ${researchNumber(high)}."
    }) {
        for (fraction in listOf(0f, 0.5f, 1f)) {
            drawLine(grid, Offset(0f, size.height * fraction), Offset(size.width, size.height * fraction), 1.dp.toPx())
        }
        val line = Path()
        curve.forEachIndexed { index, (time, equity) ->
            val x = ((time - from) / duration * size.width).toFloat()
            val y = if (high == low) size.height / 2 else (size.height * (1 - (equity - low) / range)).toFloat()
            if (index == 0) line.moveTo(x, y) else line.lineTo(x, y)
        }
        drawPath(line, colour, style = Stroke(width = 2.dp.toPx()))
    }
    val formatter = remember { DateTimeFormatter.ofPattern("dd MMM HH:mm").withZone(ZoneOffset.UTC) }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Hint(formatter.format(Instant.ofEpochMilli(from)))
        Hint(formatter.format(Instant.ofEpochMilli(curve.last().first)) + " UTC")
    }
}
