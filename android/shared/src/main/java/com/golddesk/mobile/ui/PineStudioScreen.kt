package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.golddesk.mobile.chart.PineChartOverlay
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.engine.EngineNative
import com.golddesk.mobile.hub.HubRuntime
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.util.Locale

private val PineJson = Json { ignoreUnknownKeys = true; isLenient = true }

private val PINE_SNIPPETS: List<Pair<String, String>> = listOf(
    "EMA Cross" to "\nfast = ta.ema(close, 9)\nslow = ta.ema(close, 21)\nif ta.crossover(fast, slow)\n    strategy.entry(\"Long\", strategy.long)\n",
    "ATR Stop" to "\natr = ta.atr(14)\nstrategy.exit(\"Exit\", \"Long\", stop=close - atr * 1.5, limit=close + atr * 3.0)\n",
    "RSI Filter" to "\nrsiVal = ta.rsi(close, 14)\ninZone = rsiVal > 30 and rsiVal < 70\n",
    "Session" to "\ninLondon = hour >= 7 and hour < 16\n",
    "VWAP" to "\nvwapVal = ta.vwap(hlc3)\nplot(vwapVal, \"VWAP\", color=color.yellow)\n",
)

private val DEFAULT_PINE_STARTER = """//@version=5
strategy("EMA Crossover ATR", overlay=true, initial_capital=10000, default_qty_type=strategy.fixed, default_qty_value=1)

fastLen = input.int(9, "Fast EMA", minval=2, maxval=200)
slowLen = input.int(21, "Slow EMA", minval=5, maxval=500)
atrLen  = input.int(14, "ATR Length", minval=2, maxval=100)
slMult  = input.float(1.5, "Stop ATR Multiple", minval=0.5, maxval=10.0)
tpMult  = input.float(3.0, "Target ATR Multiple", minval=0.5, maxval=20.0)

fast = ta.ema(close, fastLen)
slow = ta.ema(close, slowLen)
atrVal = ta.atr(atrLen)

plot(fast, "Fast EMA", color=color.blue, linewidth=2)
plot(slow, "Slow EMA", color=color.orange, linewidth=2)

longCond  = ta.crossover(fast, slow)
shortCond = ta.crossunder(fast, slow)

if longCond
    strategy.entry("Long", strategy.long)
    strategy.exit("Long Exit", "Long", stop=close - atrVal * slMult, limit=close + atrVal * tpMult)

if shortCond
    strategy.entry("Short", strategy.short)
    strategy.exit("Short Exit", "Short", stop=close + atrVal * slMult, limit=close - atrVal * tpMult)
"""

private val PINE_AI_CHIPS: List<Pair<String, String>> = listOf(
    "BOS + strong close" to "BOS breakout 20 bars with strong close, London session and 2.5R target",
    "Liquidity sweep" to "Liquidity sweep 20 bar reversal with H1 trend filter and 2.5R target",
    "EMA 9/21 + VWAP" to "EMA 9 and 21 crossover strategy with VWAP confirmation, 1.5 ATR stop and 3R target",
    "EMA + VWAP chart" to "Chart indicator plotting EMA 20, 50, 200, VWAP and 20 bar levels",
    "BB/KC squeeze" to "Bollinger Keltner squeeze breakout strategy with 1.5 ATR stop and 3R target",
    "SuperTrend + 200" to "SuperTrend factor 3 ATR 10 trend follower above 200 EMA",
)

/**
 * Calm, mobile-first Pine Script v4/v5/v6 Studio organized into 3 clean modes:
 *  - **Backtest**: compact context bar (pair · TF · Real-Tick Truth), hero OOS verdict,
 *    shaded equity curve, KPI grid, walk-forward + Monte Carlo + MAE/MFE exit diagnostics.
 *  - **Tune**: auto-generated live `input.*` parameter steppers + CSCV overfit-guarded sweep.
 *  - **Script**: AI Pine Composer, starter templates, 1-tap paste/copy, smart snippets, and publish.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PineStudioScreen(
    session: CoreSession?,
    contentPadding: PaddingValues,
    initialSource: String? = null,
    initialPrompt: String? = null,
    editingScriptId: String? = null,
    initialInputsJson: String? = null,
    initialSymbol: String = com.golddesk.mobile.chart.PineChartBus.lastChartSymbol,
    initialTf: String = com.golddesk.mobile.chart.PineChartBus.lastChartTf,
    onBack: (() -> Unit)? = null,
    onApplyToChart: ((PineChartOverlay) -> Unit)? = null,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
) {
    val context = LocalContext.current
    val prefs = remember(context) { com.golddesk.mobile.data.Prefs(context) }
    val clipboard = LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    val hub = remember { HubRuntime.session(context) }

    LaunchedEffect(Unit) {
        com.golddesk.mobile.chart.PineChartBus.hydrateFromPrefs(prefs)
    }

    var editingId by remember(editingScriptId) { mutableStateOf(editingScriptId?.takeIf { it.isNotBlank() }) }
    var source by remember(initialSource, editingScriptId) { mutableStateOf(initialSource?.takeIf { it.isNotBlank() } ?: DEFAULT_PINE_STARTER) }
    var aiPrompt by remember(initialPrompt) { mutableStateOf(initialPrompt.orEmpty()) }
    var aiSummary by remember { mutableStateOf<List<String>>(emptyList()) }
    var aiEditCurrent by remember { mutableStateOf(false) }
    var aiBusy by remember { mutableStateOf(false) }
    var symbol by remember { mutableStateOf(initialSymbol) }
    var tf by remember { mutableStateOf(initialTf) }
    var barCount by remember { mutableStateOf(1000) }
    // Default to best-in-class Real-Tick Truth execution model.
    var realTickMode by remember { mutableStateOf(true) }
    var initialCapital by remember { mutableStateOf("10000") }
    var spreadText by remember { mutableStateOf("0.25") }
    var commissionText by remember { mutableStateOf("0.0") }
    var leverageText by remember { mutableStateOf("100") }

    var mode by remember(editingScriptId) { mutableStateOf("script") } // "backtest" | "tune" | "script"
    var setupExpanded by remember { mutableStateOf(false) }
    var costsExpanded by remember { mutableStateOf(false) }
    var tradesExpanded by remember { mutableStateOf(false) }
    var publishExpanded by remember { mutableStateOf(false) }
    var templatesOpen by remember { mutableStateOf(false) }

    var busy by remember { mutableStateOf(false) }
    var errorMsg by remember { mutableStateOf<String?>(null) }
    var lastRunJson by remember { mutableStateOf<JsonObject?>(null) }
    var lastReport by remember { mutableStateOf<JsonObject?>(null) }
    var lastExcursions by remember { mutableStateOf<ExcursionSummaryModel?>(null) }
    var lastOpt by remember { mutableStateOf<JsonObject?>(null) }
    var examples by remember { mutableStateOf<List<Triple<String, String, String>>>(emptyList()) }
    val inputValues = remember { mutableStateMapOf<String, Any>() }

    fun loadInputsFromJson(rawJson: String?) {
        inputValues.clear()
        if (rawJson.isNullOrBlank()) return
        runCatching {
            val obj = PineJson.parseToJsonElement(rawJson).jsonObject
            for ((k, v) in obj) {
                val p = v.jsonPrimitive
                when {
                    p.isString -> inputValues[k] = p.content
                    p.booleanOrNull != null -> inputValues[k] = p.booleanOrNull!!
                    p.doubleOrNull != null -> inputValues[k] = p.doubleOrNull!!
                }
            }
        }
    }

    LaunchedEffect(editingScriptId, initialInputsJson) {
        loadInputsFromJson(initialInputsJson)
    }

    // Publish state
    var pubName by remember { mutableStateOf("") }
    var pubDesc by remember { mutableStateOf("") }
    var pubTier by remember { mutableStateOf("open") }
    var pubCategory by remember { mutableStateOf("Trend") }

    val detectedTitle = remember(source, lastRunJson) {
        lastRunJson?.get("title")?.jsonPrimitive?.content?.takeIf { it.isNotBlank() }
            ?: Regex("""(?:strategy|indicator)\s*\(\s*["']([^"']+)["']""").find(source)?.groupValues?.getOrNull(1)
            ?: "Untitled Pine script"
    }
    val detectedVersion = remember(source) {
        Regex("""//@version=(\d)""").find(source)?.groupValues?.getOrNull(1)?.let { "v$it" } ?: "v5"
    }

    LaunchedEffect(session) {
        if (session == null) return@LaunchedEffect
        runCatching {
            val raw = session.client.pineExamples()
            val arr = PineJson.parseToJsonElement(raw).jsonObject["examples"]?.jsonArray ?: return@runCatching
            examples = arr.mapNotNull { el ->
                val o = el.jsonObject
                val n = o["name"]?.jsonPrimitive?.content ?: return@mapNotNull null
                val s = o["source"]?.jsonPrimitive?.content ?: return@mapNotNull null
                val d = o["description"]?.jsonPrimitive?.content.orEmpty()
                Triple(n, d, s)
            }
        }
    }

    fun generateWithAi(promptOverride: String? = null) {
        val prompt = (promptOverride ?: aiPrompt).trim()
        if (prompt.isEmpty() || aiBusy || busy) return
        val client = session?.client ?: run {
            errorMsg = "Connect an engine session to run the AI Pine composer."
            return
        }
        aiBusy = true; errorMsg = null
        scope.launch {
            try {
                val aiCfg = com.golddesk.mobile.engine.AiSettingsStore.load(context)
                val raw = client.pineGenerate(prompt, currentSource = if (aiEditCurrent) source else null, ai = aiCfg)
                val obj = PineJson.parseToJsonElement(raw).jsonObject
                val src = obj["source"]?.jsonPrimitive?.content?.takeIf { it.isNotBlank() }
                    ?: error("Generator returned no Pine source")
                source = src
                obj["title"]?.jsonPrimitive?.content?.takeIf { it.isNotBlank() }?.let { pubName = it }
                val lines = obj["summary"]?.jsonArray?.mapNotNull { it.jsonPrimitive.content }.orEmpty().toMutableList()
                obj["fallback_reason"]?.jsonPrimitive?.content?.takeIf { it.isNotBlank() }?.let {
                    lines.add("Fell back to offline composer ($it)")
                }
                aiSummary = lines
                inputValues.clear()
                mode = "script"
                val engine = obj["engine"]?.jsonPrimitive?.content ?: "offline"
                onInfo("Generated ${obj["title"]?.jsonPrimitive?.content ?: "Pine v5 script"} ($engine)")
            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                errorMsg = e.message ?: "Pine generation failed"
                onError(e)
            } finally { aiBusy = false }
        }
    }

    LaunchedEffect(initialPrompt, session) {
        if (!initialPrompt.isNullOrBlank() && session != null) {
            mode = "script"
            generateWithAi(initialPrompt)
        }
    }

    suspend fun loadBars(): List<CoreBar> {
        session?.let { s -> runCatching { s.client.bars(symbol, tf, barCount) }.getOrNull() }
            ?.takeIf { it.isNotEmpty() }
            ?.let { return it }
        com.golddesk.mobile.chart.PineChartBus.lastChartBars
            .takeIf { it.isNotEmpty() }
            ?.let { return it }
        error("No $symbol candles loaded yet. Open the Chart tab once so candles load, then try again.")
    }
    fun buildInputsJson(): JsonObject = buildJsonObject {
        for ((k, v) in inputValues) {
            when (v) {
                is Boolean -> put(k, v)
                is Number -> put(k, v.toDouble())
                is String -> put(k, v)
            }
        }
    }

    fun buildBarsJson(bars: List<CoreBar>): JsonArray = buildJsonArray {
        for (b in bars) {
            add(buildJsonObject {
                put("time", b.time); put("open", b.open); put("high", b.high)
                put("low", b.low); put("close", b.close); put("volume", b.volume)
            })
        }
    }

    fun applyToChart() {
        if (busy) return
        busy = true; errorMsg = null
        scope.launch {
            try {
                val bars = loadBars()
                val inputsObj = buildInputsJson()
                val req = buildJsonObject {
                    put("source", source)
                    put("symbol", symbol)
                    put("tf", tf)
                    put("bars", buildBarsJson(bars))
                    put("inputs", inputsObj)
                }.toString()
                val raw = withContext(Dispatchers.Default) {
                    if (EngineNative.available()) EngineNative.pineRun(req)
                    else session?.client?.pineRun(req)
                        ?: hub?.client?.send("/v1/pine/run", "POST", PineJson.parseToJsonElement(req).jsonObject)
                        ?: error("Connect an account or sign in to run Pine scripts")
                }
                val parsed = PineJson.parseToJsonElement(raw).jsonObject
                val err = parsed["error"]?.takeIf { it is JsonObject }?.jsonObject
                if (err != null) {
                    val line = err["line"]?.jsonPrimitive?.intOrNull
                    val msg = err["message"]?.jsonPrimitive?.content ?: "Compile error"
                    errorMsg = if (line != null) "Line $line: $msg" else msg
                } else {
                    lastRunJson = parsed
                    val ov = PineChartOverlay.parseFromRunOutputJson(raw)
                        ?: error("Script produced no chart output")
                    val wasEditing = editingId != null
                    val appliedId = com.golddesk.mobile.chart.PineChartBus.apply(
                        title = ov.title,
                        source = source,
                        inputsJson = inputsObj.toString(),
                        overlay = ov,
                        prefs = prefs,
                        existingId = editingId,
                    )
                    editingId = appliedId
                    scope.launch { runCatching { com.golddesk.mobile.hub.ChartWorkspaceSync.sync(context, prefs) } }
                    onApplyToChart?.invoke(ov)
                    onInfo("${if (wasEditing) "Updated" else "Added"} \"${ov.title}\" on chart (${if (ov.overlay) "overlay" else "pane"}) — synced across devices")
                }
            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                errorMsg = e.message ?: "Apply to chart failed"
                onError(e)
            } finally { busy = false }
        }
    }

    fun deployLiveStrategy() {
        if (busy) return
        val s = session ?: run {
            errorMsg = "Connect an MT5 account first to deploy a live Pine strategy."
            return
        }
        busy = true; errorMsg = null
        scope.launch {
            try {
                val bars = loadBars().takeLast(60)
                val inputsObj = buildInputsJson()
                val req = buildJsonObject {
                    put("source", source)
                    put("symbol", symbol)
                    put("tf", tf)
                    put("bars", buildBarsJson(bars))
                    put("inputs", inputsObj)
                }.toString()
                val raw = withContext(Dispatchers.Default) {
                    if (EngineNative.available()) EngineNative.pineRun(req)
                    else s.client.pineRun(req)
                }
                val parsed = PineJson.parseToJsonElement(raw).jsonObject
                val err = parsed["error"]?.takeIf { it is JsonObject }?.jsonObject
                if (err != null) {
                    val line = err["line"]?.jsonPrimitive?.intOrNull
                    val msg = err["message"]?.jsonPrimitive?.content ?: "Compile error"
                    errorMsg = if (line != null) "Line $line: $msg" else msg
                    return@launch
                }
                if (parsed["is_strategy"]?.jsonPrimitive?.booleanOrNull != true) {
                    errorMsg = "This script is a chart indicator — tap Apply to Chart to plot it, or add strategy(...) + strategy.entry(...) to deploy live."
                    return@launch
                }
                val title = (parsed["title"]?.jsonPrimitive?.content?.takeIf { it.isNotBlank() } ?: pubName.ifBlank { "Pine Strategy" }).take(60)
                val resolvedSym = com.golddesk.mobile.data.BrandSymbols.resolve(symbol, s.state?.specs?.keys.orEmpty()) ?: symbol
                val liveStrategy = com.golddesk.mobile.data.Strategy(
                    id = com.golddesk.mobile.data.StrategyBuilder.newId(),
                    name = title,
                    enabled = true,
                    alert = true,
                    symbols = listOf(resolvedSym),
                    timeframe = tf,
                    riskPct = 0.5,
                    tpR = 2.0,
                    stop = com.golddesk.mobile.data.StopMode(mode = "last_swing", padAtr = 0.25),
                    entry = com.golddesk.mobile.data.Entry(
                        kind = "pine",
                        source = source,
                        inputs = inputsObj.takeIf { it.isNotEmpty() },
                    ),
                    autoPauseLosses = 4,
                    autoPauseDrawdownR = 3.0,
                )
                val current = s.client.settings()
                val updated = com.golddesk.mobile.data.StrategyBuilder.upsert(current, liveStrategy)
                s.client.putSettingsPreservingChannels(updated)
                onInfo("Deployed \"$title\" live on $resolvedSym $tf (Alert mode)")
            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                errorMsg = e.message ?: "Deploy failed"
                onError(e)
            } finally { busy = false }
        }
    }

    fun runBacktest() {
        if (busy) return
        busy = true; errorMsg = null
        scope.launch {
            try {
                val bars = loadBars()
                val req = buildJsonObject {
                    put("source", source)
                    put("symbol", symbol)
                    put("tf", tf)
                    put("bars", buildBarsJson(bars))
                    put("inputs", buildInputsJson())
                    put("mode", if (realTickMode) "real_ticks" else "trading_view")
                    initialCapital.toDoubleOrNull()?.let { put("initial_capital", it) }
                    spreadText.toDoubleOrNull()?.let { put("spread", it) }
                    commissionText.toDoubleOrNull()?.let { put("commission_value", it) }
                    leverageText.toDoubleOrNull()?.let { put("leverage", it) }
                }.toString()
                val raw = withContext(Dispatchers.Default) {
                    if (EngineNative.available()) EngineNative.pineBacktest(req)
                    else session?.client?.pineBacktest(req) ?: error("Connect an account or native engine to run backtests")
                }
                val parsed = PineJson.parseToJsonElement(raw).jsonObject
                val chart = parsed["chart"]?.jsonObject
                val err = chart?.get("error")?.takeIf { it is JsonObject }?.jsonObject
                if (err != null) {
                    val line = err["line"]?.jsonPrimitive?.intOrNull
                    val msg = err["message"]?.jsonPrimitive?.content ?: "Compile error"
                    errorMsg = if (line != null) "Line $line: $msg" else msg
                } else {
                    lastRunJson = chart
                    lastReport = parsed["report"]?.takeIf { it is JsonObject }?.jsonObject
                    lastExcursions = parsed["excursions"]?.takeIf { it is JsonObject }?.let {
                        runCatching { PineJson.decodeFromJsonElement(ExcursionSummaryModel.serializer(), it) }.getOrNull()
                    }
                    if (pubName.isBlank()) {
                        pubName = chart?.get("title")?.jsonPrimitive?.content.orEmpty()
                    }
                    PineChartOverlay.parseFromRunOutputJson(raw)?.let { ov ->
                        com.golddesk.mobile.chart.PineChartBus.apply(
                            title = ov.title,
                            source = source,
                            inputsJson = buildInputsJson().toString(),
                            overlay = ov,
                        )
                    }
                    mode = "backtest"
                    setupExpanded = false
                    onInfo("Tested on ${bars.size} $symbol $tf bars")
                }
            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                errorMsg = e.message ?: "Backtest failed"
                onError(e)
            } finally { busy = false }
        }
    }

    fun runOptimize(method: String) {
        if (busy) return
        val inputsArr = lastRunJson?.get("inputs")?.jsonArray.orEmpty()
        val numericInputs = inputsArr.mapNotNull { el ->
            val o = el.jsonObject
            val kind = o["kind"]?.jsonPrimitive?.content ?: return@mapNotNull null
            if (kind != "int" && kind != "float") return@mapNotNull null
            val name = o["name"]?.jsonPrimitive?.content ?: return@mapNotNull null
            val defVal = o["default"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null
            val isInt = kind == "int"
            val minV = o["min"]?.jsonPrimitive?.doubleOrNull ?: (defVal * 0.5).coerceAtLeast(1.0)
            val maxV = o["max"]?.jsonPrimitive?.doubleOrNull ?: (defVal * 2.0).coerceAtLeast(minV + 2.0)
            val span = (maxV - minV).coerceAtLeast(1.0)
            val step = if (isInt) (span / 6.0).coerceAtLeast(1.0) else (span / 6.0).coerceAtLeast(0.1)
            Triple(name, minV to minOf(maxV, minV + step * 5.0), step to isInt)
        }.take(2)
        if (numericInputs.isEmpty()) {
            errorMsg = "Run a backtest once first so numeric input.int / input.float parameters are detected."
            return
        }
        busy = true; errorMsg = null
        scope.launch {
            try {
                val bars = loadBars()
                val req = buildJsonObject {
                    put("source", source)
                    put("symbol", symbol)
                    put("tf", tf)
                    put("bars", buildBarsJson(bars))
                    put("base_inputs", buildInputsJson())
                    put("method", method)
                    put("objective", "sharpe")
                    put("mode", if (realTickMode) "real_ticks" else "trading_view")
                    initialCapital.toDoubleOrNull()?.let { put("initial_capital", it) }
                    put("max_evals", 48)
                    put("params", buildJsonArray {
                        for ((name, bounds, stepInt) in numericInputs) {
                            add(buildJsonObject {
                                put("name", name)
                                put("min", bounds.first)
                                put("max", bounds.second)
                                put("step", stepInt.first)
                                put("is_int", stepInt.second)
                            })
                        }
                    })
                }.toString()
                val raw = withContext(Dispatchers.Default) {
                    if (EngineNative.available()) EngineNative.pineOptimize(req)
                    else session?.client?.pineOptimize(req) ?: error("Engine unavailable")
                }
                lastOpt = PineJson.parseToJsonElement(raw).jsonObject
                mode = "tune"
                onInfo("Parameter sweep complete")
            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                errorMsg = e.message ?: "Parameter sweep failed"
                onError(e)
            } finally { busy = false }
        }
    }

    val symbolChoices = remember(session?.state?.specs?.keys) {
        val defaults = listOf("XAUUSD", "EURUSD", "GBPUSD", "USDJPY", "GBPJPY", "NAS100", "US500", "GER40", "US30", "UK100", "BTCUSD")
        val live = session?.state?.specs?.keys?.take(6).orEmpty()
        (listOf(symbol) + defaults + live).distinct()
    }

    // Templates bottom sheet
    if (templatesOpen) {
        ModalBottomSheet(onDismissRequest = { templatesOpen = false }) {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 28.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text("Starter Pine templates", style = MaterialTheme.typography.titleLarge)
                Hint("Pick a ready-made Pine template or paste your own script from the clipboard.")
                OutlinedButton(
                    onClick = {
                        templatesOpen = false
                        clipboard.getText()?.text?.takeIf { it.isNotBlank() }?.let {
                            source = it
                            inputValues.clear()
                            onInfo("Pasted Pine script from clipboard")
                        } ?: onInfo("Clipboard is empty")
                    },
                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                ) { Text("Paste Pine script from clipboard") }

                if (examples.isEmpty()) {
                    WorkspaceCard {
                        Text("EMA Crossover ATR (built-in)", style = MaterialTheme.typography.titleSmall)
                        Text("Fast/slow EMA cross with ATR-scaled stop and target.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        FilledTonalButton(
                            onClick = { source = DEFAULT_PINE_STARTER; inputValues.clear(); templatesOpen = false; onInfo("Loaded EMA Crossover ATR") },
                            modifier = Modifier.fillMaxWidth(),
                        ) { Text("Use template") }
                    }
                } else {
                    for ((name, desc, src) in examples) {
                        WorkspaceCard {
                            Text(name, style = MaterialTheme.typography.titleSmall)
                            if (desc.isNotBlank()) Text(desc, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            FilledTonalButton(
                                onClick = {
                                    source = src
                                    pubName = name
                                    inputValues.clear()
                                    templatesOpen = false
                                    onInfo("Loaded $name")
                                },
                                modifier = Modifier.fillMaxWidth(),
                            ) { Text("Load template") }
                        }
                    }
                }
            }
        }
    }

    Column(Modifier.fillMaxSize().padding(contentPadding)) {
        // Calm instrument header
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (onBack != null) TextButton(onClick = onBack, contentPadding = PaddingValues(horizontal = 6.dp)) { Text("‹ Back") }
            Column(Modifier.weight(1f)) {
                Text(detectedTitle, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text("Pine $detectedVersion · ${source.lines().size} lines", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Button(onClick = ::runBacktest, enabled = !busy) {
                Text(if (busy) "Testing…" else "▶ Test")
            }
        }
        if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())

        // Compact clickable context bar (Pair · TF · Execution Model · Bars)
        Surface(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 2.dp).clickable { setupExpanded = !setupExpanded },
            shape = RoundedCornerShape(Radius.chip),
            color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f),
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline.copy(alpha = 0.5f)),
        ) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "$symbol · $tf · ${if (realTickMode) "Real-Tick Truth" else "Standard Bar"} · $barCount bars",
                    style = MaterialTheme.typography.labelLarge,
                    modifier = Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(if (setupExpanded) "Hide ▴" else "Setup ▾", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
            }
        }

        // Clean 3-mode workspace switch
        val modes = listOf("backtest" to "Backtest", "tune" to "Tune", "script" to "Script")
        SingleChoiceSegmentedButtonRow(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp),
        ) {
            modes.forEachIndexed { idx, (key, label) ->
                SegmentedButton(
                    selected = mode == key,
                    onClick = { mode = key },
                    shape = SegmentedButtonDefaults.itemShape(index = idx, count = modes.size),
                    label = { Text(label, maxLines = 1) },
                )
            }
        }

        // Direct 1-tap actions for BOTH Custom Pine Charts and Live Custom Pine Strategies
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 2.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Button(
                onClick = ::applyToChart,
                enabled = !busy,
                modifier = Modifier.weight(1f),
            ) { Text(if (editingId != null) "Update on chart" else "+ Add to chart", maxLines = 1) }
            OutlinedButton(
                onClick = ::deployLiveStrategy,
                enabled = !busy && session != null,
                modifier = Modifier.weight(1f),
            ) { Text("Deploy Live (Alert)", maxLines = 1) }
        }

        val savedPineCharts = com.golddesk.mobile.chart.PineChartBus.active.toList()
        if (savedPineCharts.isNotEmpty()) {
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 14.dp, vertical = 2.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                for (sc in savedPineCharts) {
                    FilterChip(
                        selected = sc.enabled,
                        onClick = {
                            com.golddesk.mobile.chart.PineChartBus.toggle(sc.id, prefs)
                            scope.launch { runCatching { com.golddesk.mobile.hub.ChartWorkspaceSync.sync(context, prefs) } }
                        },
                        label = {
                            Text(
                                (if (sc.enabled) "● " else "○ ") + sc.title + if (sc.overlayFlag) "" else " (pane)",
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        },
                    )
                    TextButton(
                        contentPadding = PaddingValues(horizontal = 6.dp),
                        onClick = {
                            editingId = sc.id
                            source = sc.source
                            loadInputsFromJson(sc.inputsJson)
                            pubName = sc.title
                            mode = "script"
                        },
                    ) { Text("Edit") }
                    TextButton(
                        contentPadding = PaddingValues(horizontal = 4.dp),
                        onClick = {
                            com.golddesk.mobile.chart.PineChartBus.remove(sc.id, prefs)
                            scope.launch { runCatching { com.golddesk.mobile.hub.ChartWorkspaceSync.sync(context, prefs) } }
                        },
                    ) { Text("×") }
                }
            }
        }

        errorMsg?.let { err ->
            Surface(
                Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 4.dp),
                shape = RoundedCornerShape(Radius.chip),
                color = LossRed.copy(alpha = 0.14f),
                border = BorderStroke(1.dp, LossRed.copy(alpha = 0.5f)),
            ) {
                Text("▲ $err", color = LossRed, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(10.dp))
            }
        }

        Column(
            Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 14.dp, vertical = 4.dp).padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            // Collapsible Test Setup card
            if (setupExpanded) {
                WorkspaceCard {
                    Text("Execution model", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        FilterChip(
                            selected = realTickMode,
                            onClick = { realTickMode = true },
                            label = { Text("Real-Tick Truth") },
                            modifier = Modifier.weight(1f),
                        )
                        FilterChip(
                            selected = !realTickMode,
                            onClick = { realTickMode = false },
                            label = { Text("Standard Bar") },
                            modifier = Modifier.weight(1f),
                        )
                    }
                    Text("Market", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        for (sym in symbolChoices) {
                            FilterChip(selected = symbol == sym, onClick = { symbol = sym }, label = { Text(sym) })
                        }
                    }
                    Text("Timeframe & history", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        for (t in listOf("M1", "M5", "M15", "H1", "H4", "D1")) {
                            FilterChip(selected = tf == t, onClick = { tf = t }, label = { Text(t) })
                        }
                    }
                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        for (cnt in listOf(500, 1000, 2000)) {
                            FilterChip(selected = barCount == cnt, onClick = { barCount = cnt }, label = { Text("$cnt bars") })
                        }
                    }
                    Row(
                        Modifier.fillMaxWidth().clickable { costsExpanded = !costsExpanded }.padding(top = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("Account & costs (balance $initialCapital · spread $spreadText)", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                        Text(if (costsExpanded) "▴" else "▾", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                    }
                    if (costsExpanded) {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            OutlinedTextField(value = initialCapital, onValueChange = { initialCapital = it }, label = { Text("Balance") }, singleLine = true, modifier = Modifier.weight(1f), keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal))
                            OutlinedTextField(value = spreadText, onValueChange = { spreadText = it }, label = { Text("Spread") }, singleLine = true, modifier = Modifier.weight(1f), keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal))
                            OutlinedTextField(value = commissionText, onValueChange = { commissionText = it }, label = { Text("Comm") }, singleLine = true, modifier = Modifier.weight(1f), keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal))
                            OutlinedTextField(value = leverageText, onValueChange = { leverageText = it }, label = { Text("Lev") }, singleLine = true, modifier = Modifier.weight(1f), keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number))
                        }
                    }
                }
            }

            when (mode) {
                "backtest" -> {
                    // Quick AI / template / paste row
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        FilledTonalButton(onClick = { mode = "script" }, modifier = Modifier.weight(1f)) { Text("AI Compose") }
                        OutlinedButton(onClick = { templatesOpen = true }, modifier = Modifier.weight(1f)) { Text("Templates") }
                        OutlinedButton(
                            onClick = {
                                clipboard.getText()?.text?.takeIf { it.isNotBlank() }?.let {
                                    source = it; inputValues.clear(); onInfo("Pasted Pine script")
                                } ?: onInfo("Clipboard is empty")
                            },
                            modifier = Modifier.weight(1f),
                        ) { Text("Paste") }
                    }

                    // Repaint check banner
                    val repaints = lastRunJson?.get("repaint_warnings")?.jsonArray?.mapNotNull { it.jsonPrimitive.content }.orEmpty()
                    if (repaints.isNotEmpty()) {
                        Surface(
                            Modifier.fillMaxWidth(),
                            shape = RoundedCornerShape(Radius.card),
                            color = WarnAmber.copy(alpha = 0.14f),
                            border = BorderStroke(1.dp, WarnAmber.copy(alpha = 0.5f)),
                        ) {
                            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text("▲ Repaint risk detected", color = WarnAmber, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.labelLarge)
                                for (w in repaints) Text(w, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }

                    val rep = lastReport
                    if (rep == null) {
                        WorkspaceCard {
                            Text("Ready to backtest", style = MaterialTheme.typography.titleMedium)
                            Text(
                                "Runs $detectedTitle on $symbol $tf using ${if (realTickMode) "Real-Tick Truth" else "Standard Bar"} fills, then evaluates walk-forward consistency, Monte Carlo drawdown, and MAE/MFE exit efficiency.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Button(onClick = ::runBacktest, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                                Text("▶ Run backtest")
                            }
                        }
                    } else {
                        val net = rep["net_profit"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val retPct = rep["return_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val pf = rep["profit_factor"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val wr = rep["win_rate_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val dd = rep["max_drawdown_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val sharpe = rep["sharpe_daily"]?.jsonPrimitive?.doubleOrNull ?: rep["sharpe"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val sortino = rep["sortino_daily"]?.jsonPrimitive?.doubleOrNull ?: rep["sortino"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val sqn = rep["sqn"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val trades = rep["total_trades"]?.jsonPrimitive?.intOrNull ?: 0
                        val quality = rep["data_quality"]?.jsonPrimitive?.content ?: "candles"
                        val rob = rep["robustness"]?.jsonObject
                        val wfPassed = rob?.get("walk_forward_passed")?.jsonPrimitive?.booleanOrNull ?: false

                        // Hero Performance & OOS Verdict Card
                        WorkspaceCard {
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Column(Modifier.weight(1f)) {
                                    Text("$symbol · $tf · $quality", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    val netSign = if (net >= 0) "▲ +" else "▼ \u2212"
                                    val retSign = if (retPct >= 0) "+" else "\u2212"
                                    Text(
                                        "$netSign${String.format(Locale.UK, "%.2f", kotlin.math.abs(net))} ($retSign${String.format(Locale.UK, "%.1f%%", kotlin.math.abs(retPct))})",
                                        style = MaterialTheme.typography.headlineSmall,
                                        fontWeight = FontWeight.SemiBold,
                                        color = if (net >= 0) ProfitGreen else LossRed,
                                    )
                                }
                                Surface(
                                    shape = RoundedCornerShape(Radius.chip),
                                    color = Color.Transparent,
                                    border = BorderStroke(1.dp, if (wfPassed && repaints.isEmpty()) ProfitGreen else WarnAmber),
                                ) {
                                    Text(
                                        when {
                                            repaints.isNotEmpty() -> "▲ Repaint risk"
                                            wfPassed -> "✓ Passed OOS"
                                            else -> "▲ Unverified OOS"
                                        },
                                        style = MaterialTheme.typography.labelSmall,
                                        color = if (wfPassed && repaints.isEmpty()) ProfitGreen else WarnAmber,
                                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
                                    )
                                }
                            }

                            val eqPoints = rep["equity_curve"]?.jsonArray?.mapNotNull { it.jsonObject["equity"]?.jsonPrimitive?.doubleOrNull }.orEmpty()
                            if (eqPoints.size >= 2) {
                                PineEquityCurve(eqPoints, Modifier.fillMaxWidth().height(136.dp))
                            }

                            HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = 0.35f))

                            // Clean 2x2 KPI grid
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                MetricCell("Profit factor", String.format(Locale.UK, "%.2f", pf), if (pf >= 1.25) ProfitGreen else WarnAmber, Modifier.weight(1f))
                                MetricCell("Max drawdown", "\u2212${String.format(Locale.UK, "%.1f%%", kotlin.math.abs(dd))}", if (dd <= 15.0) MaterialTheme.colorScheme.onSurface else LossRed, Modifier.weight(1f))
                            }
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                MetricCell("Win rate · trades", "${String.format(Locale.UK, "%.1f%%", wr)} · $trades", MaterialTheme.colorScheme.onSurface, Modifier.weight(1f))
                                MetricCell("Sharpe / Sortino / SQN", String.format(Locale.UK, "%.2f / %.2f / %.1f", sharpe, sortino, sqn), MaterialTheme.colorScheme.onSurface, Modifier.weight(1f))
                            }
                        }

                        // Walk-forward & Monte Carlo stress test card
                        if (rob != null) {
                            val verdict = rob["verdict"]?.jsonPrimitive?.content.orEmpty()
                            val wfPf = rob["walk_forward_holdout_pf"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                            val mc95 = rob["monte_carlo_p95_dd_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                            val breach = rob["monte_carlo_breach_25pct_prob"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                            WorkspaceCard {
                                Text("Out-of-sample & stress test", style = MaterialTheme.typography.titleSmall)
                                Text(
                                    (if (wfPassed) "✓ " else "▲ ") + verdict.ifBlank { if (wfPassed) "Held out-of-sample after costs" else "Did not pass out-of-sample check" },
                                    color = if (wfPassed) ProfitGreen else WarnAmber,
                                    fontWeight = FontWeight.SemiBold,
                                    style = MaterialTheme.typography.bodyMedium,
                                )
                                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                    MetricCell("OOS profit factor", String.format(Locale.UK, "%.2f", wfPf), if (wfPf >= 1.1) ProfitGreen else WarnAmber, Modifier.weight(1f))
                                    MetricCell("MC 95th DD", "\u2212${String.format(Locale.UK, "%.1f%%", kotlin.math.abs(mc95))}", if (mc95 <= 20.0) MaterialTheme.colorScheme.onSurface else LossRed, Modifier.weight(1f))
                                    MetricCell("25% DD risk", String.format(Locale.UK, "%.1f%%", breach * 100.0), if (breach <= 0.05) ProfitGreen else LossRed, Modifier.weight(1f))
                                }
                            }
                        }

                        lastExcursions?.let { exc -> ExcursionDiagnosticsCard(summary = exc) }

                        // Expandable Recent Trades card
                        val tradeList = rep["trades"]?.jsonArray.orEmpty()
                        if (tradeList.isNotEmpty()) {
                            WorkspaceCard {
                                Row(
                                    Modifier.fillMaxWidth().clickable { tradesExpanded = !tradesExpanded },
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text("Simulated trades (${tradeList.size})", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                                    Text(if (tradesExpanded) "Hide ▴" else "Show ▾", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                                }
                                if (tradesExpanded) {
                                    for (tr in tradeList.takeLast(20).reversed()) {
                                        val o = tr.jsonObject
                                        val dir = o["direction"]?.jsonPrimitive?.content ?: ""
                                        val entry = o["entry_price"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                                        val exit = o["exit_price"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                                        val pnl = o["net_profit"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                                        val reason = o["exit_reason"]?.jsonPrimitive?.content ?: ""
                                        val pnlText = if (pnl >= 0) "+${String.format(Locale.UK, "%.2f", pnl)}" else "\u2212${String.format(Locale.UK, "%.2f", kotlin.math.abs(pnl))}"
                                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                            Text("${if (dir == "long") "▲ Long" else "▼ Short"} ${String.format(Locale.UK, "%.2f → %.2f", entry, exit)} ($reason)", style = MaterialTheme.typography.bodySmall)
                                            Text(pnlText, style = MaterialTheme.typography.bodySmall, color = if (pnl >= 0) ProfitGreen else LossRed, fontWeight = FontWeight.SemiBold)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                "tune" -> {
                    val inputs = lastRunJson?.get("inputs")?.jsonArray.orEmpty()
                    WorkspaceCard {
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Text("Strategy parameters", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                            if (inputValues.isNotEmpty()) {
                                TextButton(onClick = { inputValues.clear() }) { Text("Reset") }
                            }
                        }
                        if (inputs.isEmpty()) {
                            Hint("Run a backtest once to detect all input.int, input.float, input.bool, and input.string parameters automatically.")
                            FilledTonalButton(onClick = ::runBacktest, enabled = !busy, modifier = Modifier.fillMaxWidth()) { Text("Detect inputs & run") }
                        } else {
                            for (el in inputs) {
                                val o = el.jsonObject
                                val name = o["name"]?.jsonPrimitive?.content ?: continue
                                val kind = o["kind"]?.jsonPrimitive?.content ?: "float"
                                val cur = inputValues[name] ?: when (kind) {
                                    "bool" -> o["value"]?.jsonPrimitive?.booleanOrNull ?: false
                                    "int", "float" -> o["value"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                                    else -> o["value"]?.jsonPrimitive?.content ?: ""
                                }
                                when (kind) {
                                    "bool" -> Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                        Text(name, modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                                        Switch(checked = cur as? Boolean ?: false, onCheckedChange = { inputValues[name] = it })
                                    }
                                    "int", "float" -> {
                                        val isInt = kind == "int"
                                        val step = if (isInt) 1.0 else 0.25
                                        val num = (cur as? Number)?.toDouble() ?: 0.0
                                        var txt by remember(name, cur) { mutableStateOf(if (isInt) num.toInt().toString() else String.format(Locale.UK, "%.2f", num)) }
                                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                            OutlinedTextField(
                                                value = txt,
                                                onValueChange = {
                                                    txt = it
                                                    it.toDoubleOrNull()?.let { d -> inputValues[name] = d }
                                                },
                                                label = { Text(name) },
                                                singleLine = true,
                                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                                modifier = Modifier.weight(1f),
                                            )
                                            OutlinedButton(onClick = { inputValues[name] = (num - step).coerceAtLeast(0.0) }) { Text("\u2212") }
                                            OutlinedButton(onClick = { inputValues[name] = num + step }) { Text("+") }
                                        }
                                    }
                                    else -> {
                                        val opts = o["options"]?.jsonArray?.mapNotNull { it.jsonPrimitive.content }
                                        if (!opts.isNullOrEmpty()) {
                                            Text(name, style = MaterialTheme.typography.labelLarge)
                                            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                                for (opt in opts) {
                                                    FilterChip(selected = cur.toString() == opt, onClick = { inputValues[name] = opt }, label = { Text(opt) })
                                                }
                                            }
                                        } else {
                                            var txt by remember(name, cur) { mutableStateOf(cur.toString()) }
                                            OutlinedTextField(value = txt, onValueChange = { txt = it; inputValues[name] = it }, label = { Text(name) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                                        }
                                    }
                                }
                            }
                            Button(onClick = ::runBacktest, enabled = !busy, modifier = Modifier.fillMaxWidth()) { Text("Apply & test") }
                        }
                    }

                    // Overfit-guarded Parameter Sweep
                    WorkspaceCard {
                        Text("Overfit-guarded parameter sweep", style = MaterialTheme.typography.titleSmall)
                        Hint("Sweeps numeric parameters and measures CSCV Probability of Backtest Overfitting (PBO) so curve-fit sets are flagged.")
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(onClick = { runOptimize("grid") }, enabled = !busy, modifier = Modifier.weight(1f)) { Text("Grid sweep") }
                            OutlinedButton(onClick = { runOptimize("genetic") }, enabled = !busy, modifier = Modifier.weight(1f)) { Text("Genetic search") }
                        }
                    }

                    lastOpt?.let { opt ->
                        val evals = opt["evaluated"]?.jsonPrimitive?.intOrNull ?: 0
                        val pbo = opt["pbo"]?.jsonPrimitive?.doubleOrNull
                        val pboNote = opt["pbo_note"]?.jsonPrimitive?.content.orEmpty()
                        WorkspaceCard {
                            Text("Sweep results ($evals sets tested)", style = MaterialTheme.typography.titleSmall)
                            if (pbo != null) {
                                val pboTone = when {
                                    pbo < 0.35 -> ProfitGreen
                                    pbo < 0.55 -> WarnAmber
                                    else -> LossRed
                                }
                                Text(
                                    String.format(Locale.UK, "Overfit risk (CSCV PBO): %.1f%% · %s", pbo * 100.0, pboNote),
                                    color = pboTone,
                                    style = MaterialTheme.typography.labelLarge,
                                )
                                LinearProgressIndicator(
                                    progress = { pbo.toFloat().coerceIn(0f, 1f) },
                                    color = pboTone,
                                    modifier = Modifier.fillMaxWidth().height(6.dp),
                                )
                            }
                            for (cand in opt["top"]?.jsonArray.orEmpty().take(8)) {
                                val c = cand.jsonObject
                                val params = c["params"]?.jsonObject?.entries?.joinToString(", ") { "${it.key}=${it.value.jsonPrimitive.content}" }.orEmpty()
                                val pf = c["profit_factor"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                                val dd = c["max_drawdown_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                                val sh = c["sharpe"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                                Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                                    Column(Modifier.weight(1f)) {
                                        Text(params, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.SemiBold)
                                        Text(String.format(Locale.UK, "Sharpe %.2f · PF %.2f · DD \u2212%.1f%%", sh, pf, kotlin.math.abs(dd)), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                    TextButton(onClick = {
                                        c["params"]?.jsonObject?.forEach { (k, v) -> v.jsonPrimitive.doubleOrNull?.let { inputValues[k] = it } }
                                        runBacktest()
                                    }) { Text("Apply") }
                                }
                            }
                        }
                    }
                }

                "script" -> {
                    // AI Pine Composer card — generates compile-verified Pine v5 strategies & charting indicators
                    WorkspaceCard {
                        Text("AI Pine Composer", style = MaterialTheme.typography.titleSmall)
                        Text(
                            "Describe a strategy or chart overlay in plain English. Every generated script is compile-verified and non-repainting.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        OutlinedTextField(
                            value = aiPrompt,
                            onValueChange = { aiPrompt = it },
                            placeholder = { Text("e.g. BOS breakout with strong close & London session, or EMA 20/50 + VWAP indicator") },
                            minLines = 2,
                            maxLines = 4,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            for ((lbl, prompt) in PINE_AI_CHIPS) {
                                FilterChip(
                                    selected = aiPrompt == prompt,
                                    onClick = { aiPrompt = prompt; generateWithAi(prompt) },
                                    label = { Text(lbl) },
                                )
                            }
                        }
                        val activeAi = remember(mode) { com.golddesk.mobile.engine.AiSettingsStore.load(context) }
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            FilterChip(
                                selected = aiEditCurrent,
                                onClick = { aiEditCurrent = !aiEditCurrent },
                                label = { Text(if (aiEditCurrent) "✓ Edit open script" else "Edit open script") },
                            )
                            Text(
                                "AI: ${activeAi.displayLabel()}",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.weight(1f),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(
                                onClick = { generateWithAi() },
                                enabled = !aiBusy && !busy && aiPrompt.isNotBlank(),
                                modifier = Modifier.weight(1f),
                            ) { Text(if (aiBusy) "Composing…" else if (aiEditCurrent) "Edit Pine" else "Generate Pine") }
                            if (aiSummary.isNotEmpty()) {
                                FilledTonalButton(
                                    onClick = ::runBacktest,
                                    enabled = !aiBusy && !busy,
                                ) { Text("▶ Test & chart") }
                            }
                        }
                        Text(
                            "Educational & testing tool only — not financial advice. Best-fit outputs can contain errors or behave unexpectedly; nothing beats manual judgement and your own risk controls.",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        if (aiSummary.isNotEmpty()) {
                            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                for (line in aiSummary) {
                                    Text("• $line", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
                                }
                            }
                        }
                    }

                    // Clean script action bar
                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        OutlinedButton(onClick = { templatesOpen = true }) { Text("Templates") }
                        OutlinedButton(onClick = {
                            clipboard.getText()?.text?.takeIf { it.isNotBlank() }?.let {
                                source = it; inputValues.clear(); onInfo("Pasted Pine script")
                            } ?: onInfo("Clipboard is empty")
                        }) { Text("Paste") }
                        OutlinedButton(onClick = {
                            clipboard.setText(AnnotatedString(source))
                            onInfo("Copied Pine script")
                        }) { Text("Copy") }
                    }

                    // Useful Pine block snippet bar
                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("Insert:", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        for ((lbl, snippet) in PINE_SNIPPETS) {
                            FilterChip(selected = false, onClick = { source += snippet; onInfo("Added $lbl block") }, label = { Text("+ $lbl") })
                        }
                    }

                    OutlinedTextField(
                        value = source,
                        onValueChange = { source = it },
                        label = { Text("Pine Script ($detectedVersion)") },
                        textStyle = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 12.sp, lineHeight = 17.sp),
                        modifier = Modifier.fillMaxWidth().heightIn(min = 300.dp),
                    )

                    // Collapsible Publish to Marketplace card
                    WorkspaceCard {
                        Row(
                            Modifier.fillMaxWidth().clickable { publishExpanded = !publishExpanded },
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text("Share to Marketplace", style = MaterialTheme.typography.titleSmall)
                                Text("Publish open source or closed-source with verified backtest checks", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            Text(if (publishExpanded) "Hide ▴" else "Open ▾", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                        }
                        if (publishExpanded) {
                            OutlinedTextField(value = pubName, onValueChange = { pubName = it }, label = { Text("Script name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                            OutlinedTextField(value = pubDesc, onValueChange = { pubDesc = it }, label = { Text("Description") }, modifier = Modifier.fillMaxWidth())
                            Text("Access tier", style = MaterialTheme.typography.labelLarge)
                            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                for ((k, lbl) in listOf("open" to "Open source", "protected" to "Protected IP", "paid" to "Paid")) {
                                    FilterChip(selected = pubTier == k, onClick = { pubTier = k }, label = { Text(lbl) })
                                }
                            }
                            Text("Category", style = MaterialTheme.typography.labelLarge)
                            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                for (cat in listOf("Trend", "Mean Reversion", "Breakout", "Liquidity", "Volatility", "Utility")) {
                                    FilterChip(selected = pubCategory == cat, onClick = { pubCategory = cat }, label = { Text(cat) })
                                }
                            }
                            Button(
                                onClick = {
                                    val h = hub?.takeIf { it.auth.signedIn } ?: run { errorMsg = "Sign in to your brand account to publish scripts."; return@Button }
                                    if (pubName.isBlank()) { errorMsg = "Enter a script name first."; return@Button }
                                    busy = true; errorMsg = null
                                    scope.launch {
                                        try {
                                            val payload = buildJsonObject {
                                                put("name", pubName.trim())
                                                put("description", pubDesc.trim())
                                                put("source", source)
                                                put("visibility", "brand")
                                                put("language", "pine")
                                                put("access_tier", pubTier)
                                                put("category", pubCategory)
                                            }
                                            h.client.publishScript(payload)
                                            onInfo("Published \"$pubName\" to Marketplace")
                                            publishExpanded = false
                                        } catch (e: CancellationException) { throw e } catch (e: Exception) {
                                            errorMsg = e.message ?: "Publish failed"
                                            onError(e)
                                        } finally { busy = false }
                                    }
                                },
                                enabled = !busy,
                                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                            ) { Text("Publish script") }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun MetricCell(label: String, value: String, color: Color, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(value, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun PineEquityCurve(points: List<Double>, modifier: Modifier = Modifier) {
    val lineColor = if (points.last() >= points.first()) ProfitGreen else LossRed
    val gridColor = MaterialTheme.colorScheme.outline.copy(alpha = 0.35f)
    Canvas(modifier) {
        val minY = points.minOrNull() ?: return@Canvas
        val maxY = points.maxOrNull() ?: return@Canvas
        val span = (maxY - minY).takeIf { it > 1e-9 } ?: 1.0
        val pad = 6.dp.toPx()
        val w = size.width
        val h = size.height - pad * 2
        fun yOf(v: Double): Float = pad + h - (((v - minY) / span) * h).toFloat()

        // Starting-capital dashed reference line
        val startY = yOf(points.first())
        drawLine(
            gridColor,
            Offset(0f, startY),
            Offset(w, startY),
            1.dp.toPx(),
            pathEffect = PathEffect.dashPathEffect(floatArrayOf(5.dp.toPx(), 4.dp.toPx())),
        )

        val line = Path()
        val fill = Path()
        points.forEachIndexed { idx, v ->
            val x = if (points.size == 1) 0f else (idx.toFloat() / (points.size - 1)) * w
            val y = yOf(v)
            if (idx == 0) {
                line.moveTo(x, y)
                fill.moveTo(x, size.height)
                fill.lineTo(x, y)
            } else {
                line.lineTo(x, y)
                fill.lineTo(x, y)
            }
        }
        fill.lineTo(w, size.height)
        fill.close()
        drawPath(
            fill,
            Brush.verticalGradient(listOf(lineColor.copy(alpha = 0.22f), Color.Transparent)),
        )
        drawPath(line, color = lineColor, style = Stroke(width = 2.dp.toPx()))
    }
}
