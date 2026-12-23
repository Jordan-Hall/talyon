package com.golddesk.mobile.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.data.StrategyBuilder
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

private val StrategyAiJson = kotlinx.serialization.json.Json { ignoreUnknownKeys = true; isLenient = true }

private val STRATEGY_AI_CHIPS: List<Pair<String, String>> = listOf(
    "Gold H1 BOS + confirm" to "Gold H1 BOS with strong close, room, higher timeframe bias, target 2.5R, breakeven at 1R",
    "Gold M30 sweep" to "Gold M30 liquidity sweep, strong close, target 2.5R, breakeven at 1R",
    "EURUSD H1 London BOS" to "EURUSD H1 BOS with strong close, London session only, target 2.5R, risk 0.5%",
    "NAS100 H1 FVG + HTF" to "Nasdaq H1 fair value gap retest with higher timeframe bias, target 2.5R",
    "BTC M15 9/21 EMA" to "Bitcoin M15 9 and 21 EMA crossover, stop 2 ATR, target 3R, risk 0.5%",
)

/**
 * A strategy started from words or from Pine. The engine reads it and saves
 * nothing; this page shows exactly what was read and what was not, then opens
 * the strategy in the builder, where it is tested and saved switched off.
 */
@Composable
internal fun StrategyReadScreen(
    session: CoreSession,
    pine: Boolean,
    defaultMarket: String,
    label: (String) -> String,
    contentPadding: PaddingValues,
    initialText: String = "",
    /** What was typed here before, kept while another way is looked at. */
    typed: String = "",
    onTyped: (String) -> Unit = {},
    /** The choice of ways to build one. */
    ways: @Composable () -> Unit = {},
    onError: (Throwable) -> Unit,
    onBack: () -> Unit,
    onOpen: (StrategyBuilder.Draft) -> Unit,
) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val scope = rememberCoroutineScope()
    var text by remember(initialText) { mutableStateOf(initialText.ifEmpty { typed }) }
    LaunchedEffect(text) { onTyped(text) }
    var busy by remember { mutableStateOf(false) }
    var asked by remember { mutableStateOf(false) }
    var strategy by remember { mutableStateOf<Strategy?>(null) }
    var readBack by remember { mutableStateOf<List<StrategyReadWords.Line>>(emptyList()) }
    var notes by remember { mutableStateOf<List<String>>(emptyList()) }
    var unread by remember { mutableStateOf<List<String>>(emptyList()) }

    fun go(overrideText: String? = null) {
        val src = (overrideText ?: text).trim()
        if (src.isEmpty() || busy) return
        busy = true
        scope.launch {
            try {
                if (pine) {
                    val r = session.client.importPine(src)
                    strategy = r.strategy; notes = StrategyReadWords.notes(r.notes); unread = StrategyReadWords.notConvertible(r.notConvertible); readBack = emptyList()
                } else {
                    val aiCfg = com.golddesk.mobile.engine.AiSettingsStore.load(context)
                    if (aiCfg.isExternal()) {
                        val raw = session.client.aiStrategy(src, aiCfg)
                        val obj = StrategyAiJson.parseToJsonElement(raw).jsonObject
                        val parsed = obj["strategy"]?.takeIf { it !is kotlinx.serialization.json.JsonNull }
                            ?.let { StrategyAiJson.decodeFromJsonElement(Strategy.serializer(), it) }
                        if (parsed != null) {
                            strategy = parsed
                            readBack = listOf(StrategyReadWords.Line(obj["summary"]?.jsonPrimitive?.content ?: "Built via ${aiCfg.displayLabel()}", isDefault = false))
                            notes = emptyList()
                            unread = emptyList()
                        } else {
                            val r = session.client.readStrategy(src)
                            strategy = r.strategy; readBack = StrategyReadWords.readBack(r.readBack); unread = StrategyReadWords.unread(r.unread); notes = emptyList()
                        }
                    } else {
                        val r = session.client.readStrategy(src)
                        strategy = r.strategy; readBack = StrategyReadWords.readBack(r.readBack); unread = StrategyReadWords.unread(r.unread); notes = emptyList()
                    }
                }
                asked = true
            } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(e) } finally { busy = false }
        }
    }

    LaunchedEffect(initialText) {
        if (initialText.isNotBlank()) go(initialText)
    }

    Column(Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)) {
        TextButton(onClick = onBack) { Text("‹ Strategy lab") }
        Text(StrategyReadWords.TITLE, style = MaterialTheme.typography.headlineMedium)
        ways()
        Hint(if (pine) StrategyReadWords.PINE_LINE else StrategyReadWords.WORDS_LINE)
        Hint("Educational & testing tool only — not financial advice. Nothing beats manual judgement; automated rules and backtests can fail or contain bugs, and you stay responsible for every trade.")
        if (!pine) {
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((chipLabel, prompt) in STRATEGY_AI_CHIPS) {
                    FilterChip(
                        selected = text == prompt,
                        onClick = { text = prompt; asked = false; go(prompt) },
                        label = { Text(chipLabel) },
                    )
                }
            }
        }
        OutlinedTextField(
            text, { text = it; asked = false },
            label = { Text(if (pine) "Pine source" else "Your strategy") },
            textStyle = if (pine) TextStyle(fontFamily = FontFamily.Monospace) else MaterialTheme.typography.bodyLarge,
            minLines = if (pine) 8 else 4, maxLines = 16,
            modifier = Modifier.fillMaxWidth().testTag(if (pine) "pine-text" else "words-text"),
        )
        BottomPrimary(if (busy) "Reading…" else if (pine) "Convert" else "Read it", enabled = !busy && text.isNotBlank(), tag = "read-go") { go() }
        if (asked) {
            val st = strategy
            if (st == null) Text("▲ " + if (pine) StrategyReadWords.PINE_NONE else StrategyReadWords.WORDS_NONE,
                style = MaterialTheme.typography.bodyMedium, color = WarnAmber, modifier = Modifier.testTag("read-none"))
            if (readBack.isNotEmpty()) {
                SectionTitle(StrategyReadWords.READ_HEADING)
                WorkspaceCard {
                    for (l in readBack) Text(if (l.isDefault) StrategyReadWords.defaultText(l) else l.text,
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (l.isDefault) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface)
                }
            }
            if (notes.isNotEmpty()) {
                SectionTitle(StrategyReadWords.READ_HEADING)
                WorkspaceCard { for (n in notes) Text(n, style = MaterialTheme.typography.bodyMedium) }
            }
            if (unread.isNotEmpty()) {
                SectionTitle(StrategyReadWords.UNREAD_HEADING)
                for (u in unread) Text("▲ $u", style = MaterialTheme.typography.bodyMedium, color = WarnAmber)
            }
            if (st != null) {
                val draft = StrategyBuilder.fromStrategy(StrategyReadWords.switchedOff(st))
                if (draft == null) Text("▲ " + StrategyReadWords.NOT_OPENABLE, style = MaterialTheme.typography.bodyMedium, color = WarnAmber)
                else {
                    Hint(StrategyReadWords.SAVE_HINT)
                    BottomPrimary(StrategyReadWords.OPEN_LABEL, tag = "read-open") {
                        val market = draft.market.ifBlank { defaultMarket }
                        onOpen(draft.copy(id = null, market = market, name = draft.name.ifBlank { StrategyBuilder.draft(draft.template, market, draft.timeframe, label(market)).name }))
                    }
                }
            }
        }
    }
}
