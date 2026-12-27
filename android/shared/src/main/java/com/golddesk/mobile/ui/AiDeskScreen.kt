package com.golddesk.mobile.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.hub.HubJson
import com.golddesk.mobile.hub.HubSession
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import java.util.Locale

private val AI_SYMBOLS = listOf(
    "XAUUSD", "NAS100", "SPX500", "GER40", "UK100",
    "EURUSD", "GBPUSD", "USDJPY", "USDCAD", "EURJPY", "GBPJPY", "BTCUSD",
)

private val AI_MODES = listOf("auto" to "Auto 15m", "scalp" to "Scalp 5m", "swing" to "Swing 1h")

internal val AI_QUICK_PROMPTS = listOf(
    "What is XAUUSD doing right now?",
    "Mark support and resistance on NAS100",
    "What size fits a \$1,000 account?",
    "I lost three trades in a row. What should I do?",
    "How do I test a strategy properly?",
)

internal fun fmtPx(v: Double): String = when {
    !v.isFinite() || v == 0.0 -> "—"
    v >= 500.0 -> String.format(Locale.US, "%.2f", v)
    v >= 20.0 -> String.format(Locale.US, "%.3f", v)
    else -> String.format(Locale.US, "%.5f", v)
}

/**
 * Native Android AI Trading, Scalping, Ask-AI & Discipline Desk — full mobile parity with Web `/ai`.
 */
@Composable
fun AiDeskScreen(
    hub: HubSession?,
    hubSignedIn: Boolean,
    contentPadding: PaddingValues,
    onSignIn: () -> Unit,
    onInfo: (String) -> Unit,
) {
    val client = hub?.client
    val scope = rememberCoroutineScope()
    var symbol by remember { mutableStateOf("GER40") }
    var mode by remember { mutableStateOf("auto") }
    var busyDecide by remember { mutableStateOf(false) }
    var busyAsk by remember { mutableStateOf(false) }
    var busyExec by remember { mutableStateOf(false) }
    var decision by remember { mutableStateOf<JsonObject?>(null) }
    var rules by remember { mutableStateOf<List<JsonObject>>(emptyList()) }
    var teachings by remember { mutableStateOf<List<JsonObject>>(emptyList()) }
    var selectedTeaching by remember { mutableStateOf<JsonObject?>(null) }
    var paperAccountId by remember { mutableStateOf<Long?>(null) }
    var question by remember { mutableStateOf("") }
    var chat by remember { mutableStateOf<List<JsonObject>>(emptyList()) }
    var errorText by remember { mutableStateOf<String?>(null) }

    fun loadDecision(sym: String, m: String) {
        val c = client ?: return
        if (!hubSignedIn) return
        scope.launch {
            busyDecide = true
            errorText = null
            runCatching {
                val raw = c.aiDecideJson(sym, m)
                HubJson.parseToJsonElement(raw).jsonObject["decision"]?.jsonObject
            }.onSuccess { d ->
                decision = d
            }.onFailure { e ->
                errorText = e.message ?: "Could not evaluate AI decision"
            }
            busyDecide = false
        }
    }

    fun submitAsk(q: String) {
        val c = client ?: return
        val trimmed = q.trim()
        if (!hubSignedIn || trimmed.isEmpty()) return
        scope.launch {
            busyAsk = true
            errorText = null
            runCatching {
                val raw = c.aiAskJson(trimmed, symbol, mode)
                HubJson.parseToJsonElement(raw).jsonObject["answer"]?.jsonObject
            }.onSuccess { ans ->
                if (ans != null) {
                    chat = (listOf(ans) + chat).take(8)
                    ans["decision"]?.jsonObject?.let { d ->
                        decision = d
                        d["symbol"]?.jsonPrimitive?.contentOrNull?.let { symbol = it }
                    }
                    question = ""
                }
            }.onFailure { e ->
                errorText = e.message ?: "Ask AI failed"
            }
            busyAsk = false
        }
    }

    LaunchedEffect(hubSignedIn, client) {
        val c = client ?: return@LaunchedEffect
        if (!hubSignedIn) return@LaunchedEffect
        runCatching {
            val raw = c.aiModelsJson()
            val obj = HubJson.parseToJsonElement(raw).jsonObject
            rules = obj["rules"]?.jsonArray?.mapNotNull { it as? JsonObject }.orEmpty()
            teachings = obj["teachings"]?.jsonArray?.mapNotNull { it as? JsonObject }.orEmpty()
        }
        runCatching {
            val raw = c.paperAccountsJson()
            val accounts = HubJson.parseToJsonElement(raw).jsonObject["accounts"]?.jsonArray
            paperAccountId = accounts?.firstOrNull()?.jsonObject?.get("id")?.jsonPrimitive?.longOrNull
        }
        loadDecision(symbol, mode)
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(contentPadding)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("AI Trading & Discipline Desk", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
        Text(
            "What a market is doing, where its levels are, and what size fits your account. None of its models has proven that it makes money, so it gives no buy or sell calls.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        if (!hubSignedIn) {
            Surface(shape = RoundedCornerShape(12.dp), tonalElevation = 2.dp, modifier = Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Sign in to use the live AI Trading Desk, Ask-AI, and Paper Execution.", style = MaterialTheme.typography.bodyMedium)
                    Button(onClick = onSignIn) { Text("Sign in") }
                }
            }
            return@Column
        }

        if (errorText != null) {
            Surface(shape = RoundedCornerShape(10.dp), color = MaterialTheme.colorScheme.errorContainer, modifier = Modifier.fillMaxWidth()) {
                Text(errorText.orEmpty(), modifier = Modifier.padding(12.dp), color = MaterialTheme.colorScheme.onErrorContainer, style = MaterialTheme.typography.bodySmall)
            }
        }

        // Market & Mode selector
        Row(modifier = Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            AI_SYMBOLS.forEach { s ->
                FilterChip(
                    selected = symbol == s,
                    onClick = { symbol = s; loadDecision(s, mode) },
                    label = { Text(s) },
                )
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            AI_MODES.forEach { (id, label) ->
                FilterChip(
                    selected = mode == id,
                    onClick = { mode = id; loadDecision(symbol, id) },
                    label = { Text(label) },
                )
            }
            OutlinedButton(onClick = { loadDecision(symbol, mode) }, enabled = !busyDecide) {
                Text(if (busyDecide) "..." else "Refresh")
            }
        }

        // Live Decision + Market-Structure Exit Plan + Discipline Card
        decision?.let { d ->
            val action = d["action"]?.jsonPrimitive?.contentOrNull ?: "WAIT"
            val pBuy = (d["p_buy"]?.jsonPrimitive?.doubleOrNull ?: 0.0) * 100.0
            val pSell = (d["p_sell"]?.jsonPrimitive?.doubleOrNull ?: 0.0) * 100.0
            val pFlat = (d["p_flat"]?.jsonPrimitive?.doubleOrNull ?: 0.0) * 100.0
            val entry = d["entry"]?.jsonPrimitive?.doubleOrNull ?: 0.0
            val sl = d["stop_loss"]?.jsonPrimitive?.doubleOrNull ?: 0.0
            val tp = d["take_profit"]?.jsonPrimitive?.doubleOrNull ?: 0.0
            val rr = d["rr"]?.jsonPrimitive?.doubleOrNull ?: 0.0
            val expl = d["explanation"]?.jsonPrimitive?.contentOrNull.orEmpty()
            val disc = d["discipline"]?.jsonObject
            val score = disc?.get("score")?.jsonPrimitive?.intOrNull ?: 0
            val allowExec = disc?.get("allow_execution")?.jsonPrimitive?.booleanOrNull == true
            val exitPlan = d["exit_plan"] as? JsonObject
            val calls = action == "BUY" || action == "SELL"

            Surface(shape = RoundedCornerShape(12.dp), tonalElevation = 2.dp, modifier = Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Text(if (calls) "$symbol · $action" else "$symbol now", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
                        if (calls) Text("Discipline $score/100", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold)
                    }
                    Text(expl, style = MaterialTheme.typography.bodySmall)
                    if (calls) Text(
                        String.format(Locale.US, "Buy %.0f%% · Sell %.0f%% · Flat %.0f%% | Entry %s | SL %s | TP1 %s (%.2fR)", pBuy, pSell, pFlat, fmtPx(entry), fmtPx(sl), fmtPx(tp), rr),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    if (exitPlan != null) {
                        val slR = exitPlan["sl_reason"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        val tp1R = exitPlan["tp1_reason"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        val tp2 = exitPlan["tp2"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val tp2Rr = exitPlan["tp2_rr"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val be = exitPlan["breakeven_trigger"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        val trail = exitPlan["trailing_rule"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        Text("Market-Structure Exit Plan", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold)
                        Text("• SL: $slR\n• TP1: $tp1R\n• TP2: ${fmtPx(tp2)} (${String.format(Locale.US, "%.2f", tp2Rr)}R)\n• BE: $be\n• Trail: $trail", style = MaterialTheme.typography.bodySmall)
                    }
                    if (calls && paperAccountId != null) {
                        Button(
                            onClick = {
                                scope.launch {
                                    val c = client ?: return@launch
                                    busyExec = true
                                    runCatching { c.aiPaperExecuteJson(paperAccountId!!, symbol, mode) }
                                        .onSuccess { raw ->
                                            val ok = HubJson.parseToJsonElement(raw).jsonObject["executed"]?.jsonPrimitive?.booleanOrNull == true
                                            onInfo(if (ok) "AI $action $symbol placed on Paper Account" else "Discipline Gate held trade (WAIT)")
                                        }
                                        .onFailure { e -> errorText = e.message ?: "Paper execute failed" }
                                    busyExec = false
                                }
                            },
                            enabled = allowExec && !busyExec,
                        ) {
                            Text(if (busyExec) "Placing..." else if (allowExec) "Paper-Test AI $action" else "Waiting for Discipline-Approved Edge")
                        }
                    }
                }
            }
        }

        // Ask Talyon AI Card
        Surface(shape = RoundedCornerShape(12.dp), tonalElevation = 2.dp, modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Ask Talyon AI", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
                Row(modifier = Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    AI_QUICK_PROMPTS.forEach { p ->
                        FilterChip(selected = false, onClick = { submitAsk(p) }, label = { Text(p) })
                    }
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(
                        value = question,
                        onValueChange = { question = it },
                        placeholder = { Text("Ask about a market, levels, size or a term") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    Button(onClick = { submitAsk(question) }, enabled = !busyAsk && question.isNotBlank()) {
                        Text(if (busyAsk) "..." else "Ask")
                    }
                }
                chat.forEach { ans ->
                    val q = ans["question"]?.jsonPrimitive?.contentOrNull.orEmpty()
                    val a = ans["answer"]?.jsonPrimitive?.contentOrNull.orEmpty()
                    val bullets = (ans["bullets"] as? JsonArray)?.mapNotNull { it.jsonPrimitive.contentOrNull }.orEmpty()
                    Surface(shape = RoundedCornerShape(8.dp), tonalElevation = 4.dp, modifier = Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text("You: $q", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold)
                            Text(a, style = MaterialTheme.typography.bodySmall)
                            bullets.take(5).forEach { b -> Text("• $b", style = MaterialTheme.typography.bodySmall) }
                        }
                    }
                }
            }
        }

        AiRecordCard(client)

        // Only rules that have passed the evidence test are sent by the hub.
        if (rules.isNotEmpty()) {
            Surface(shape = RoundedCornerShape(12.dp), tonalElevation = 2.dp, modifier = Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Rules that may make calls (${rules.size})", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
                    rules.forEachIndexed { idx, r ->
                        val sym = r["symbol"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        val side = r["side"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        val hz = r["horizon_tag"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        val tested = r["tested"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        val txt = r["rule_text"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        Surface(shape = RoundedCornerShape(8.dp), tonalElevation = 4.dp, modifier = Modifier.fillMaxWidth()) {
                            Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text(
                                    "$sym $side ($hz)",
                                    style = MaterialTheme.typography.labelMedium,
                                    fontWeight = FontWeight.Bold,
                                )
                                Text("IF $txt", style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                                if (tested.isNotBlank()) Text("It $tested.", style = MaterialTheme.typography.bodySmall)
                                teachings.getOrNull(idx)?.let { t ->
                                    OutlinedButton(onClick = { selectedTeaching = if (selectedTeaching == t) null else t }) {
                                        Text(if (selectedTeaching == t) "Hide Code Blueprint" else "Teach & View Code")
                                    }
                                }
                            }
                        }
                    }
                    selectedTeaching?.let { t ->
                        val pe = t["plain_english"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        val rust = t["rust_code"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        val pine = t["pine_script"]?.jsonPrimitive?.contentOrNull.orEmpty()
                        Surface(shape = RoundedCornerShape(8.dp), tonalElevation = 6.dp, modifier = Modifier.fillMaxWidth()) {
                            Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text("Deterministic Strategy Blueprint", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
                                Text(pe, style = MaterialTheme.typography.bodySmall)
                                Text("Rust Predicate:", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold)
                                Text(rust, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                                Text("Pine Script v5:", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold)
                                Text(pine, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                            }
                        }
                    }
                }
            }
        }
        Spacer(Modifier.height(48.dp))
    }
}
