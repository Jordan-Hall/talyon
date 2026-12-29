package com.golddesk.mobile.engine

import com.golddesk.mobile.data.CoreState
import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

/**
 * On-device Android native runtime for Talyon Edge AI (`EngineNative.edgeAi`):
 *   1. System-1 Decision AI (`Nexus v6` compiled f32 SIMD + `Nexus-MoE Router` + AI Dynamic Exit + Portfolio Heat)
 *   2. Local Chat LLM (`TradeLM v5` — 1.54 MB Subword BPE + Per-Row INT8 + O(T) KV-Cache)
 *
 * Bundled models live in Android assets under `models/` (synced from `web/public/models/` at build time).
 * Every call runs off the main thread at < 1 ms/bar with zero external API keys and zero network roundtrips.
 */
object EdgeAiEngine {
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }
    private val bootMutex = Mutex()

    @Volatile private var cachedManifest: Manifest? = null
    @Volatile private var routerLoaded = false
    @Volatile private var tradeLmLoaded = false
    private val loadedMarkets = mutableSetOf<String>()
    private val loadedV9Tracks = mutableSetOf<String>()
    private val loadedAuxModels = mutableSetOf<String>()

    @Serializable
    data class NexusEdgeEntry(
        val url: String = "",
        val format: String = "json_v92",
    )

    @Serializable
    data class Manifest(
        val version: String = "",
        val router: String = "/models/nexus_router.json",
        @SerialName("trade_lm") val tradeLm: String = "/models/trade_lm.json",
        @SerialName("nexus_edge") val nexusEdge: Map<String, NexusEdgeEntry> = emptyMap(),
        @SerialName("nexus_v92") val nexusV92: Map<String, String> = emptyMap(),
        @SerialName("non_decision_ai") val nonDecisionAi: Map<String, String> = emptyMap(),
        val ranker: String = "/models/futures/cross_sectional_ranker.json",
        @SerialName("l2_hft") val l2Hft: String = "/models/l2_btc_hft.json",
        @SerialName("verified_markets") val verifiedMarkets: List<String> = emptyList(),
        @SerialName("verified_futures_equities") val verifiedFuturesEquities: List<String> = emptyList(),
    )

    sealed interface ChartAction {
        data class DrawHLine(
            val id: String,
            val price: Double,
            val label: String,
            val colorHex: String,
            val dashed: Boolean = true,
        ) : ChartAction

        data object ClearAiDrawings : ChartAction
    }

    data class CausalLevels(
        val lastClose: Double,
        val atr14: Double,
        val ema20: Double,
        val swingHigh20: Double,
        val swingLow20: Double,
        val swingHigh60: Double,
        val swingLow60: Double,
        val longEntry: Double,
        val longSl: Double,
        val longTp1: Double,
        val longTp2: Double,
        val shortEntry: Double,
        val shortSl: Double,
        val shortTp1: Double,
        val shortTp2: Double,
    )

    data class LocalRoutedVerdict(
        val symbol: String,
        val timeframe: String,
        val track: String,
        val barsUsed: Int,
        val latencyMs: Long,
        val action: String,
        val confidence: Double,
        val primaryExpert: String,
        val marginStatus: String,
        val marginNote: String,
        val macroLabel: String,
        val tiltLabel: String,
        val tailLabel: String,
        val execLabel: String,
        val newsLabel: String?,
        val entry: Double?,
        val stopLoss: Double?,
        val takeProfit: Double?,
        val intent: String = "why_signal",
        val chartActions: List<ChartAction> = emptyList(),
        val answer: String,
    )

    @Serializable
    data class TradeLmStatus(
        val loaded: Boolean = false,
        val version: Int = 0,
        val vocab: Int = 0,
        val bpe: Boolean = false,
        val loops: Int = 0,
        @SerialName("engram_size") val engramSize: Int = 0,
        @SerialName("controller_accuracy") val controllerAccuracy: Double = 0.0,
        @SerialName("domain_accuracy") val domainAccuracy: Double = 0.0,
    )

    @Serializable
    data class RouterStatus(
        val loaded: Boolean = false,
        val version: String = "",
        @SerialName("num_experts") val numExperts: Int = 0,
        @SerialName("hidden_dim") val hiddenDim: Int = 0,
    )

    @Serializable
    data class Status(
        @SerialName("loaded_markets") val loadedMarkets: List<String> = emptyList(),
        @SerialName("trade_lm") val tradeLm: TradeLmStatus = TradeLmStatus(),
        val router: RouterStatus = RouterStatus(),
        @SerialName("v9_tracks") val v9Tracks: List<String> = emptyList(),
        @SerialName("aux_models") val auxModels: List<String> = emptyList(),
    )

    @Serializable
    data class V9Decision(
        val symbol: String = "",
        val track: String = "intraday",
        val version: String = "",
        @SerialName("model_name") val modelName: String = "",
        val action: String = "WAIT",
        val probs: List<Double> = emptyList(),
        val logits: List<Double> = emptyList(),
        val confidence: Double = 0.0,
        @SerialName("entry_thr") val entryThr: Double = 0.36,
        @SerialName("entry_gap") val entryGap: Double = 0.07,
        val atr14: Double = 0.0,
        @SerialName("spr_atr") val sprAtr: Double = 0.0,
    )

    @Serializable
    data class BarInput(
        val time: Long,
        val open: Double,
        val high: Double,
        val low: Double,
        val close: Double,
        val volume: Double,
    )

    @Serializable
    data class Decision(
        val symbol: String = "",
        @SerialName("model_name") val modelName: String = "",
        val action: String = "WAIT",
        val probs: List<Double> = emptyList(),
        @SerialName("pred_vol") val predVol: Double = 0.0,
        @SerialName("loops_used") val loopsUsed: Int = 0,
        @SerialName("control_state") val controlState: String = "",
        @SerialName("evidence_pass") val evidencePass: Boolean = false,
        @SerialName("evidence_status") val evidenceStatus: String = "",
        @SerialName("evidence_reason") val evidenceReason: String = "",
    )

    @Serializable
    data class AnswerLine(
        val id: String,
        val price: Double,
        val label: String,
        val color: String,
        val dashed: Boolean = true,
    )

    @Serializable
    data class Answer(
        val intent: String = "unclear",
        val topic: String = "",
        val answer: String = "",
        /** How old the prices are, "about 12 hours ago". Null when they are live. */
        @SerialName("as_of") val asOf: String? = null,
        val lines: List<AnswerLine> = emptyList(),
    )

    @Serializable
    data class LmReply(
        val reply: String = "",
        val version: Int = 0,
        val vocab: Int = 0,
        val bpe: Boolean = false,
        @SerialName("int8_quantized") val int8Quantized: Boolean = false,
    )

    @Serializable
    data class OpenPositionInput(
        @SerialName("is_long") val isLong: Boolean,
        @SerialName("entry_price") val entryPrice: Double,
        @SerialName("current_price") val currentPrice: Double,
        @SerialName("stop_loss") val stopLoss: Double,
        @SerialName("take_profit") val takeProfit: Double,
        @SerialName("initial_risk") val initialRisk: Double,
        @SerialName("bar_scale") val barScale: Double,
        @SerialName("bars_held") val barsHeld: Int,
        @SerialName("max_horizon_bars") val maxHorizonBars: Int = 24,
        @SerialName("max_favorable_r") val maxFavorableR: Double = 0.0,
        @SerialName("max_adverse_r") val maxAdverseR: Double = 0.0,
        @SerialName("entry_prob") val entryProb: Double = 0.55,
        @SerialName("current_spread") val currentSpread: Double = 0.0,
        @SerialName("l2_toxicity") val l2Toxicity: Double = 0.0,
        @SerialName("l2_lean") val l2Lean: Double = 0.0,
        val lots: Double = 0.01,
        @SerialName("lot_step") val lotStep: Double = 0.01,
        @SerialName("partial_taken") val partialTaken: Boolean = false,
    )

    @Serializable
    data class OpenRiskLegInput(
        val symbol: String,
        @SerialName("is_long") val isLong: Boolean,
        @SerialName("risk_pct") val riskPct: Double,
    )

    data class BootReport(
        val manifest: Manifest,
        val routerLoaded: Boolean,
        val tradeLmLoaded: Boolean,
        val loadedMarkets: List<String>,
        val loadedV9Tracks: List<String> = emptyList(),
        val loadedAuxModels: List<String> = emptyList(),
    )

    @Serializable
    private data class Envelope(
        val ok: Boolean = false,
        val result: JsonElement? = null,
        val error: String? = null,
    )

    private suspend fun callRaw(payload: JsonObject): JsonElement = withContext(Dispatchers.Default) {
        check(EngineNative.available()) { "Native talyon_core library is not available on this device." }
        val raw = EngineNative.edgeAi(payload.toString())
        val env = json.decodeFromString<Envelope>(raw)
        if (!env.ok || env.result == null) {
            throw IllegalStateException(env.error ?: "On-device Edge AI call failed.")
        }
        env.result
    }

    /** The adviser's answer to a filled-in form (see SizeBoxes). No language model, and nothing leaves the phone. */
    suspend fun adviser(form: JsonObject): com.golddesk.mobile.data.AdviserAnswer =
        json.decodeFromJsonElement(com.golddesk.mobile.data.AdviserAnswer.serializer(), callRaw(JsonObject(mapOf("op" to kotlinx.serialization.json.JsonPrimitive("adviser_answer"), "form" to form))))

    private fun assetPathFor(manifestUrl: String): String =
        manifestUrl.trim().removePrefix("/")

    private fun readAssetText(context: Context, assetPath: String): String =
        context.assets.open(assetPath).bufferedReader(Charsets.UTF_8).use { it.readText() }

    private fun normalizeSymbol(symbol: String): String =
        symbol.trim().uppercase().replace("=", "_")

    /**
     * Idempotent startup boot: loads `models/manifest.json`, `models/nexus_router.json`,
     * `models/trade_lm.json`, and any requested [preloadMarkets] from bundled APK assets.
     */
    suspend fun bootFromAssets(
        context: Context,
        preloadMarkets: List<String> = emptyList(),
    ): BootReport = bootMutex.withLock {
        val manifest = cachedManifest ?: withContext(Dispatchers.IO) {
            json.decodeFromString<Manifest>(readAssetText(context, "models/manifest.json"))
        }.also { cachedManifest = it }

        if (!routerLoaded) {
            val routerJson = withContext(Dispatchers.IO) { readAssetText(context, assetPathFor(manifest.router)) }
            loadRouter(routerJson)
            routerLoaded = true
        }
        if (!tradeLmLoaded) {
            val lmJson = withContext(Dispatchers.IO) { readAssetText(context, assetPathFor(manifest.tradeLm)) }
            loadTradeLm(lmJson)
            tradeLmLoaded = true
        }
        val v9Tracks = buildMap<String, String> {
            putAll(manifest.nexusV92)
            for ((track, entry) in manifest.nexusEdge) {
                if (entry.url.isNotBlank()) put(track, entry.url)
            }
        }
        for ((track, url) in v9Tracks) {
            if (track !in loadedV9Tracks) {
                runCatching {
                    val raw = withContext(Dispatchers.IO) { readAssetText(context, assetPathFor(url)) }
                    loadV9Model(track, raw)
                    loadedV9Tracks.add(track)
                }
            }
        }
        for ((kind, url) in manifest.nonDecisionAi) {
            if (kind !in loadedAuxModels) {
                runCatching {
                    val raw = withContext(Dispatchers.IO) { readAssetText(context, assetPathFor(url)) }
                    loadAuxModel(kind, raw)
                    loadedAuxModels.add(kind)
                }
            }
        }
        for (sym in preloadMarkets) {
            loadMarketAssetLocked(context, manifest, sym)
        }
        BootReport(
            manifest = manifest,
            routerLoaded = routerLoaded,
            tradeLmLoaded = tradeLmLoaded,
            loadedMarkets = loadedMarkets.sorted(),
            loadedV9Tracks = loadedV9Tracks.sorted(),
            loadedAuxModels = loadedAuxModels.sorted(),
        )
    }

    /** Lazy-load one verified market/futures model from bundled APK assets into the Rust runtime. */
    suspend fun ensureMarketModel(context: Context, symbol: String): Boolean = bootMutex.withLock {
        val manifest = cachedManifest ?: withContext(Dispatchers.IO) {
            json.decodeFromString<Manifest>(readAssetText(context, "models/manifest.json"))
        }.also { cachedManifest = it }
        loadMarketAssetLocked(context, manifest, symbol)
    }

    private suspend fun loadMarketAssetLocked(context: Context, manifest: Manifest, symbol: String): Boolean {
        val norm = normalizeSymbol(symbol)
        if (norm in loadedMarkets) return true
        val assetPath = when {
            norm in manifest.verifiedMarkets -> "models/markets/$norm.json"
            norm in manifest.verifiedFuturesEquities -> "models/futures/$norm.json"
            else -> return false
        }
        val raw = runCatching { withContext(Dispatchers.IO) { readAssetText(context, assetPath) } }.getOrNull()
            ?: return false
        loadMarketModel(norm, raw)
        loadedMarkets.add(norm)
        return true
    }

    suspend fun status(): Status =
        json.decodeFromJsonElement(callRaw(buildJsonObject { put("op", "status") }))

    suspend fun loadMarketModel(symbol: String, modelJson: String): JsonObject =
        callRaw(buildJsonObject {
            put("op", "load_market_model")
            put("symbol", symbol)
            put("model_json", modelJson)
        }) as JsonObject

    suspend fun loadTradeLm(modelJson: String): JsonObject =
        callRaw(buildJsonObject {
            put("op", "load_trade_lm")
            put("model_json", modelJson)
        }) as JsonObject

    suspend fun loadRouter(routerJson: String): JsonObject =
        callRaw(buildJsonObject {
            put("op", "load_router")
            put("router_json", routerJson)
        }) as JsonObject

    suspend fun loadV9Model(track: String, modelJson: String): JsonObject =
        callRaw(buildJsonObject {
            put("op", "load_v9_model")
            put("track", track)
            put("model_json", modelJson)
        }) as JsonObject

    suspend fun decideV9Bars(
        symbol: String,
        bars: List<BarInput>,
        track: String = "intraday",
        costAtr: Double? = null,
        spread: Double? = null,
    ): V9Decision {
        val payload = buildJsonObject {
            put("op", "decide_v9_bars")
            put("symbol", symbol)
            put("track", track)
            put("bars", json.parseToJsonElement(json.encodeToString(bars)))
            if (costAtr != null) put("cost_atr", costAtr)
            if (spread != null) put("spread", spread)
        }
        return json.decodeFromJsonElement(callRaw(payload))
    }

    suspend fun loadAuxModel(kind: String, modelJson: String): JsonObject =
        callRaw(buildJsonObject {
            put("op", "load_aux_model")
            put("kind", kind)
            put("model_json", modelJson)
        }) as JsonObject

    suspend fun evaluateMacroRegime(input: JsonObject): JsonObject =
        callRaw(buildJsonObject {
            put("op", "evaluate_macro_regime")
            put("input", input)
        }) as JsonObject

    suspend fun evaluateTilt(input: JsonObject): JsonObject =
        callRaw(buildJsonObject {
            put("op", "evaluate_tilt")
            put("input", input)
        }) as JsonObject

    suspend fun evaluateTailRisk(input: JsonObject): JsonObject =
        callRaw(buildJsonObject {
            put("op", "evaluate_tail_risk")
            put("input", input)
        }) as JsonObject

    suspend fun evaluateExecCost(input: JsonObject): JsonObject =
        callRaw(buildJsonObject {
            put("op", "evaluate_exec_cost")
            put("input", input)
        }) as JsonObject

    suspend fun scoreNewsPulse(headline: String): JsonObject =
        callRaw(buildJsonObject {
            put("op", "score_news_pulse")
            put("headline", headline)
        }) as JsonObject

    suspend fun decideBars(
        symbol: String,
        bars: List<BarInput>,
        peer1Bars: List<BarInput>? = null,
        peer2Bars: List<BarInput>? = null,
        vixZLag1: Double = 0.0,
        tnxRet5Lag1: Double = 0.0,
    ): Decision {
        val payload = buildJsonObject {
            put("op", "decide_bars")
            put("symbol", symbol)
            put("bars", json.parseToJsonElement(json.encodeToString(bars)))
            if (peer1Bars != null) put("peer1_bars", json.parseToJsonElement(json.encodeToString(peer1Bars)))
            if (peer2Bars != null) put("peer2_bars", json.parseToJsonElement(json.encodeToString(peer2Bars)))
            put("vix_z_lag1", vixZLag1)
            put("tnx_ret5_lag1", tnxRet5Lag1)
        }
        return json.decodeFromJsonElement(callRaw(payload))
    }

    suspend fun routeDecide(
        symbol: String,
        bars: List<BarInput>,
        peer1Bars: List<BarInput>? = null,
        peer2Bars: List<BarInput>? = null,
        context: JsonObject = buildJsonObject {},
    ): JsonObject {
        val payload = buildJsonObject {
            put("op", "route_decide")
            put("symbol", symbol)
            put("bars", json.parseToJsonElement(json.encodeToString(bars)))
            if (peer1Bars != null) put("peer1_bars", json.parseToJsonElement(json.encodeToString(peer1Bars)))
            if (peer2Bars != null) put("peer2_bars", json.parseToJsonElement(json.encodeToString(peer2Bars)))
            put("context", context)
        }
        return callRaw(payload) as JsonObject
    }

    suspend fun evaluateExit(
        symbol: String,
        bars: List<BarInput>,
        position: OpenPositionInput,
    ): JsonObject {
        val payload = buildJsonObject {
            put("op", "evaluate_exit")
            put("symbol", symbol)
            put("bars", json.parseToJsonElement(json.encodeToString(bars)))
            put("position", json.parseToJsonElement(json.encodeToString(position)))
        }
        return callRaw(payload) as JsonObject
    }

    suspend fun allocateRisk(
        equity: Double,
        symbol: String,
        isLong: Boolean,
        baseRiskPct: Double,
        forecastVolRatio: Double = 1.0,
        openLegs: List<OpenRiskLegInput> = emptyList(),
        lots: Double = 0.01,
        lotStep: Double = 0.01,
    ): JsonObject {
        val payload = buildJsonObject {
            put("op", "allocate_risk")
            put("equity", equity)
            put("symbol", symbol)
            put("is_long", isLong)
            put("base_risk_pct", baseRiskPct)
            put("forecast_vol_ratio", forecastVolRatio)
            put("open_legs", buildJsonArray {
                for (leg in openLegs) {
                    add(json.parseToJsonElement(json.encodeToString(leg)))
                }
            })
            put("lots", lots)
            put("lot_step", lotStep)
        }
        return callRaw(payload) as JsonObject
    }

    /** What the account tells Ask AI: the open trades and the owner's own daily limit. It stays on this phone. */
    internal fun accountFacts(state: CoreState): JsonObject = buildJsonObject {
        put("trades", json.parseToJsonElement(json.encodeToString(state.positions)))
        put("currency", state.currency)
        state.today?.let { day ->
            put("limits", buildJsonObject {
                put("losses_in_a_row", day.lossStreak.coerceAtLeast(0))
                put("max_daily_loss_pct", day.lossLimitPct)
                put("daily_loss_pct", if (day.forPercent > 0.0) ((day.forPercent - state.equity) / day.forPercent * 100.0).coerceAtLeast(0.0) else 0.0)
            })
        }
    }

    /** What the shared core answers by itself: no model runs and nothing about taking a trade is said. */
    private val PLAIN = setOf("unclear", "price", "trend", "my_trades", "info")

    /** The range from candles given here, switched on or not: for the test that every app gives the same numbers. */
    suspend fun checkRange(symbol: String, timeframe: String, hours: Int, bars: List<BarInput>, nowSec: Long): com.golddesk.mobile.data.PriceRange =
        json.decodeFromJsonElement(callRaw(buildJsonObject {
            put("op", "price_range"); put("symbol", symbol); put("timeframe", timeframe); put("hours", hours)
            put("bars", json.parseToJsonElement(json.encodeToString(bars))); put("now", nowSec); put("check", true)
        }))

    /** The reader's own clock, in minutes from UTC. */
    fun utcOffsetMins(): Int = java.util.TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 60_000

    /** Whether the range may be shown at all. False where the native core cannot run. */
    suspend fun rangeOn(): Boolean = runCatching { callRaw(buildJsonObject { put("op", "price_range_on") }).jsonPrimitive.booleanOrNull == true }.getOrDefault(false)

    /** The answer every app gives to a question, from the shared core. It never says buy or sell. */
    suspend fun answerQuestion(
        prompt: String,
        symbol: String,
        timeframe: String,
        bars: List<BarInput>,
        equity: Double? = null,
        riskPct: Double? = null,
        held: String? = null,
        account: CoreState? = null,
        nowSec: Long = System.currentTimeMillis() / 1000L,
        priceAgeSec: Long? = null,
        ranges: com.golddesk.mobile.data.PriceRanges? = null,
    ): Answer = json.decodeFromJsonElement(callRaw(buildJsonObject {
        put("op", "answer_question")
        put("now", nowSec)
        if (priceAgeSec != null) put("price_age_secs", priceAgeSec)
        put("utc_offset_mins", utcOffsetMins())
        account?.let { accountFacts(it).forEach { (name, fact) -> put(name, fact) } }
        if (ranges != null && ranges.on) {
            put("ranges", json.parseToJsonElement(json.encodeToString(ranges.ranges)))
            put("missing", json.parseToJsonElement(json.encodeToString(ranges.missing)))
        }
        put("prompt", prompt)
        put("symbol", symbol)
        put("timeframe", timeframe)
        put("bars", json.parseToJsonElement(json.encodeToString(bars)))
        if (equity != null) put("equity", equity)
        if (riskPct != null) put("risk_pct", riskPct)
        if (held != null) put("held", held)
    }))

    suspend fun chatTradeLm(
        prompt: String,
        context: String = "",
        maxTokens: Int = 48,
    ): LmReply {
        val payload = buildJsonObject {
            put("op", "chat_lm")
            put("prompt", JsonPrimitive(prompt))
            put("context", JsonPrimitive(context))
            put("max_tokens", JsonPrimitive(maxTokens))
        }
        return json.decodeFromJsonElement(callRaw(payload))
    }

    /**
     * Full 100% on-device routed AI evaluation directly on the Chart's live bars:
     * Nexus v9.2/v10 + Nexus-MoE Router + 5 Non-Decision AI guards + Pre-Trade Margin Shield + TradeLM.
     * Zero network roundtrips; runs in pure-Rust JNI off the main thread in a few milliseconds.
     */
    suspend fun routeOnDevice(
        context: Context,
        symbol: String,
        timeframe: String,
        bars: List<BarInput>,
        prompt: String = "",
        equity: Double? = null,
        freeMargin: Double? = null,
        priceAgeSec: Long? = null,
        account: CoreState? = null,
        ranges: com.golddesk.mobile.data.PriceRanges? = null,
    ): LocalRoutedVerdict {
        val t0 = System.nanoTime()
        val nowSec = System.currentTimeMillis() / 1000L
        val sym = symbol.trim().uppercase().ifEmpty { "XAUUSD" }
        val tf = timeframe.trim().uppercase().ifEmpty { "M15" }
        val track = if (tf == "D1" || tf == "W1" || tf == "MN1") "daily" else "intraday"

        // Answered without a model, or not answerable here. The shared core answers first; where it cannot run, this app's own words do.
        val shared = runCatching { answerQuestion(prompt.trim(), sym, tf, bars, equity, null, null, account, nowSec, priceAgeSec, ranges) }.getOrNull()
        val plain = if (shared != null) shared.takeIf { it.intent in PLAIN }?.let { it.intent to it.answer }
        else plainAnswer(sym, tf, bars, prompt, nowSec, priceAgeSec)
        plain?.let { (asked, words) ->
            return LocalRoutedVerdict(
                symbol = sym, timeframe = tf, track = track, barsUsed = bars.size,
                latencyMs = ((System.nanoTime() - t0) / 1_000_000L).coerceAtLeast(1L),
                action = "WAIT", confidence = 0.0, primaryExpert = "", marginStatus = "", marginNote = "",
                macroLabel = "", tiltLabel = "", tailLabel = "", execLabel = "", newsLabel = null,
                entry = null, stopLoss = null, takeProfit = null, intent = asked, answer = words,
            )
        }

        bootFromAssets(context, preloadMarkets = listOf(sym))

        val utcCal = java.util.Calendar.getInstance(java.util.TimeZone.getTimeZone("UTC"))
        val hourUtc = utcCal.get(java.util.Calendar.HOUR_OF_DAY) + utcCal.get(java.util.Calendar.MINUTE) / 60.0

        // No live VIX, yields, spread or trade history reach this: these are ordinary values that
        // keep the risk cap steady. They describe no real day, so they are never shown as a reading.
        val macro = runCatching {
            evaluateMacroRegime(buildJsonObject {
                put("vix_level", 17.0); put("vix_z60", 0.0); put("vix_chg5", 0.0)
                put("yield_curve_10y2y", 0.25); put("dgs10_chg20", 0.0); put("dgs2_chg20", 0.0)
                put("fed_minus_10y", 0.1); put("unemp_chg60", 0.0)
            })
        }.getOrNull()
        val tilt = runCatching {
            evaluateTilt(buildJsonObject {
                put("loss_streak", 0); put("mins_since_last_loss", 180.0); put("lot_escalation_ratio", 1.0)
                put("sl_widened_count", 0); put("trades_last_2h", 1); put("daily_dd_pct", 0.0)
                put("off_session", hourUtc in 21.5..22.5); put("recent_wr_10", 0.5)
            })
        }.getOrNull()
        val tail = runCatching {
            evaluateTailRisk(buildJsonObject {
                put("rv5", 0.14); put("rv20", 0.15); put("rv60", 0.15)
                put("corr_spy_qqq", 0.85); put("corr_spy_gld", 0.05); put("vix_level", 17.0)
                put("vix_chg5", 0.0); put("yield_curve_10y2y", 0.25); put("dd20_pct", 0.0)
            })
        }.getOrNull()

        val pTrim = prompt.trim()
        val isHeadline = pTrim.length >= 24 && NEWS_WORDS.containsMatchIn(pTrim)
        val news = if (isHeadline) runCatching { scoreNewsPulse(pTrim) }.getOrNull() else null

        val eq = equity?.takeIf { it.isFinite() && it > 0.0 }
        val fm = freeMargin?.takeIf { it.isFinite() && it >= 0.0 }
        val headroom = if (eq != null && fm != null) ((fm / eq) * 100.0).coerceIn(0.0, 100.0) else null
        val baseCap = when {
            eq != null && eq < 1000.0 -> 0.5
            eq != null && eq < 5000.0 -> 0.75
            else -> 1.0
        }
        val tiltMult = tilt?.get("size_cap_mult")?.jsonPrimitive?.doubleOrNull ?: 1.0
        val macroMult = macro?.get("heat_multiplier")?.jsonPrimitive?.doubleOrNull?.takeIf { it > 0.0 } ?: 1.0
        val tailMult = tail?.get("portfolio_heat_scale")?.jsonPrimitive?.doubleOrNull?.takeIf { it > 0.0 } ?: 1.0
        val blockedNow = tiltMult <= 0.0 || (headroom != null && headroom < 35.0)
        val maxSafe = if (blockedNow) 0.0 else kotlin.math.round(baseCap * (tiltMult * macroMult * tailMult).coerceIn(0.15, 1.25) * 100.0) / 100.0

        val (marginStatus, marginNote) = when {
            tiltMult <= 0.0 -> "BLOCKED" to "Recent losses look like revenge trading. Take a break before any new trade."
            headroom != null && headroom < 35.0 -> "BLOCKED" to String.format(java.util.Locale.US, "Free margin headroom %.1f%% (< 35%%). Margin Shield blocks new risk.", headroom)
            headroom != null && headroom < 60.0 -> "CAUTION" to String.format(java.util.Locale.US, "Margin headroom %.1f%%. Cap risk at %.2f%% per trade.", headroom, maxSafe)
            headroom != null -> "PASS" to String.format(java.util.Locale.US, "Margin headroom %.1f%% healthy. Safe risk cap: %.2f%%.", headroom, maxSafe)
            else -> "PASS" to String.format(java.util.Locale.US, "Pre-trade Margin Shield active. Safe risk cap: %.2f%%.", maxSafe)
        }

        var action = "WAIT"
        var confidence = 0.0
        var primaryExpert = "trade_lm_edge"
        var atr14 = 0.0

        var testedModel = false
        val closed = closedBars(bars, tf, nowSec)
        if (closed.size >= 60) {
            val v9 = runCatching { decideV9Bars(sym, closed, track) }.getOrNull()
            val routed = runCatching {
                routeDecide(sym, closed, context = buildJsonObject { put("equity", eq ?: 10_000.0); put("lot_step", 0.01) })
            }.getOrNull()
            if (v9 != null && v9.atr14.isFinite() && v9.atr14 > 0.0) atr14 = v9.atr14
            testedModel = (routed?.get("specialists") as? JsonArray).orEmpty().any {
                val s = it as? JsonObject ?: return@any false
                s["available"]?.jsonPrimitive?.booleanOrNull == true && s["expert_name"]?.jsonPrimitive?.content != "abstain_cash"
            }
            val rExpert = routed?.get("primary_expert")?.jsonPrimitive?.content ?: ""
            val abstainW = routed?.get("abstain_weight")?.jsonPrimitive?.doubleOrNull ?: 0.0
            // The daily model speaks for a market whose own model is tested, on other candles.
            val provenElsewhere = !testedModel && (routed?.get("specialists") as? JsonArray).orEmpty().any {
                val s = it as? JsonObject ?: return@any false
                s["evidence_pass"]?.jsonPrimitive?.booleanOrNull == true && s["expert_name"]?.jsonPrimitive?.content != "abstain_cash"
            }
            if (rExpert == "abstain_cash" && abstainW >= 0.55 && !(v9 != null && provenElsewhere)) {
                action = "WAIT"
                confidence = routed?.get("confidence")?.jsonPrimitive?.doubleOrNull ?: 0.0
                primaryExpert = "abstain_cash"
            } else if (v9 != null) {
                action = v9.action
                confidence = v9.confidence
                primaryExpert = v9.modelName.ifBlank { "nexus_v92_$track" }
            } else if (routed != null) {
                action = routed["action"]?.jsonPrimitive?.content ?: "WAIT"
                confidence = routed["confidence"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                primaryExpert = rExpert.ifBlank { "nexus_router" }
            }
        }
        val held = oldPrices(bars, tf, nowSec) ?: marginNote.takeIf { marginStatus == "BLOCKED" }
        val noView = when {
            closed.size < 60 -> "I have only ${closed.size} finished candles and need 60 to judge it."
            primaryExpert == "abstain_cash" && testedModel -> "conditions are too poor for the tested models to call a direction."
            primaryExpert == "abstain_cash" -> "no tested model covers this market or timeframe, so I can't call a direction."
            confidence <= 0.0 -> "the models could not run, so I can't call a direction."
            else -> null
        }
        if (held != null || noView != null) action = "WAIT"

        val lastClose = bars.lastOrNull()?.close?.takeIf { it.isFinite() && it > 0.0 }
        val causal = computeCausalLevels(bars, atr14)
        val effectiveAtr = causal?.atr14 ?: atr14
        val entryPx = if (lastClose != null && effectiveAtr > 0.0 && (action == "BUY" || action == "SELL")) lastClose else null
        val slPx = if (entryPx != null) {
            if (action == "BUY") entryPx - effectiveAtr * 1.25 else entryPx + effectiveAtr * 1.25
        } else null
        val tpPx = if (entryPx != null) {
            if (action == "BUY") entryPx + effectiveAtr * 1.25 * 1.8 else entryPx - effectiveAtr * 1.25 * 1.8
        } else null

        val macroLabel = "not checked"
        val tiltLabel = "not checked"
        val tailLabel = "not checked"
        val execLabel = "not checked"
        val newsLabel = news?.let {
            val sent = it["sentiment"]?.jsonPrimitive?.content ?: "neutral"
            val shock = ((it["vol_shock_prob"]?.jsonPrimitive?.doubleOrNull ?: 0.0) * 100.0).toInt()
            "$sent · shock $shock%"
        }

        val chartActions = mutableListOf<ChartAction>()
        val calls = action == "BUY" || action == "SELL"
        // With no call to make, every app answers from the same shared place.
        val reply = runCatching {
            answerQuestion(pTrim, sym, tf, bars, eq, null, held, account, nowSec, priceAgeSec, ranges)
        }.getOrNull()
        val intent = reply?.intent ?: classifyPromptIntent(pTrim)
        if (intent == "clear_drawings") {
            chartActions.add(ChartAction.ClearAiDrawings)
        } else if (intent == "draw_entry" && causal != null && calls) {
            chartActions.add(ChartAction.ClearAiDrawings)
            run {
                val stopDist = causal.atr14 * 1.25
                val e = causal.lastClose
                val sl = if (action == "BUY") e - stopDist else e + stopDist
                val tp1 = if (action == "BUY") e + stopDist * 1.8 else e - stopDist * 1.8
                val tp2 = if (action == "BUY") e + stopDist * 2.5 else e - stopDist * 2.5
                chartActions.add(ChartAction.DrawHLine("ai-entry", e, "AI $action Entry ${fmtLevel(e)}", "#D9A441", dashed = false))
                chartActions.add(ChartAction.DrawHLine("ai-sl", sl, "AI SL ${fmtLevel(sl)}", "#EC635E", dashed = true))
                chartActions.add(ChartAction.DrawHLine("ai-tp1", tp1, "AI TP1 (1.8R) ${fmtLevel(tp1)}", "#3FBF7F", dashed = true))
                chartActions.add(ChartAction.DrawHLine("ai-tp2", tp2, "AI TP2 (2.5R) ${fmtLevel(tp2)}", "#3FBF7F", dashed = true))
            }
        }

        val confPct = (confidence * 100.0).toInt()
        val trendDir = if (causal != null && causal.lastClose >= causal.ema20) "above" else "below"
        val groundedAnswer = when {
            intent == "clear_drawings" -> "Cleared all AI lines from your $sym $tf chart."
            intent == "draw_entry" && causal != null && calls -> {
                val stop = causal.atr14 * 1.25 * (if (action == "BUY") 1.0 else -1.0)
                val at = causal.lastClose
                "Drawn $action plan on $sym $tf: entry ${fmtLevel(at)}, stop ${fmtLevel(at - stop)}, first target ${fmtLevel(at + stop * 1.8)} (1.8 times the risk), second ${fmtLevel(at + stop * 2.5)} (2.5 times). $confPct% via $primaryExpert."
            }
            causal != null && calls && intent == "why_signal" ->
                "$action bias on $sym $tf at $confPct% via $primaryExpert. Price is $trendDir EMA20 (${fmtLevel(causal.ema20)}) with ATR14 ${fmtLevel(causal.atr14)}."
            else -> reply?.answer ?: "I couldn't work that out on this device. Try again in a moment."
        }
        if (intent != "clear_drawings" && !(intent == "draw_entry" && calls) && !reply?.lines.isNullOrEmpty()) {
            chartActions.add(ChartAction.ClearAiDrawings)
            reply!!.lines.forEach { chartActions.add(ChartAction.DrawHLine(it.id, it.price, it.label, it.color, it.dashed)) }
        }

        // TradeLM is not asked for words here: on real headlines it wrote broken text such as
        // "ons and eng5 eng and engers", and no check on the words can make its claims true.
        val elapsedMs = ((System.nanoTime() - t0) / 1_000_000L).coerceAtLeast(1L)
        return LocalRoutedVerdict(
            symbol = sym,
            timeframe = tf,
            track = track,
            barsUsed = bars.size,
            latencyMs = elapsedMs,
            action = action,
            confidence = confidence,
            primaryExpert = primaryExpert,
            marginStatus = marginStatus,
            marginNote = marginNote,
            macroLabel = macroLabel,
            tiltLabel = tiltLabel,
            tailLabel = tailLabel,
            execLabel = execLabel,
            newsLabel = newsLabel,
            entry = entryPx,
            stopLoss = slPx,
            takeProfit = tpPx,
            intent = intent,
            chartActions = chartActions,
            answer = groundedAnswer,
        )
    }

    internal fun classifyPromptIntent(prompt: String): String {
        // Whole words only: "plot" is not "lot", and "market" is not "mark".
        val p = " " + prompt.lowercase().map { if (it.isLetterOrDigit() || it == '&' || it == '/') it else ' ' }
            .joinToString("").split(' ').filter { it.isNotEmpty() }.joinToString(" ") + " "
        fun has(vararg keys: String) = keys.any { " $it " in p }
        if (p.isBlank()) return "unclear"
        if (has("clear", "remove", "delete", "erase", "hide", "wipe") &&
            has("line", "lines", "drawing", "drawings", "level", "levels", "zone", "zones", "ai", "clear chart", "clear the chart", "clear my chart")
        ) return "clear_drawings"
        if (has("support", "supports", "resistance", "resistances", "s&r", "s/r", "supply", "demand", "fvg", "fvgs", "key zone", "key zones", "key level", "key levels", "swing high", "swing highs", "swing low", "swing lows")) return "support_resistance"
        // "Mark the levels" is not about an entry.
        if (has("draw", "mark", "plot", "show") && has("level", "levels", "zones", "highs and lows") &&
            !has("entry", "stop loss", "take profit", "sl", "tp", "trade", "buy", "sell")
        ) return "support_resistance"
        if (has("draw", "mark", "plot", "put a line", "add a line")) return "draw_entry"
        if (has("price", "quote", "how much is") && !has("why", "will", "go", "going", "target") &&
            (has("what", "whats", "what s", "current", "now", "latest", "tell", "how much is") || p.trim().split(' ').size <= 3)
        ) return "price"
        if (has("lot", "lots", "size", "sizing", "margin", "leverage", "how much", "risk per trade", "tilt")) return "sizing_risk"
        if (has("my trade", "my trades", "my position", "my positions", "my order", "my orders", "my profit", "my loss", "my account", "my balance", "open trades", "open positions")) return "my_trades"
        if (has("go into", "go in", "get in", "where should i enter", "where to enter", "where do i enter", "entry", "entries", "trigger", "triggers", "stop loss", "take profit", "sl", "tp", "trade plan", "level", "levels")) return "draw_entry"
        if (p.substringAfter(" where ", "").split(' ').any { it in setOf("enter", "buy", "sell", "trade") }) return "draw_entry"
        if (has("trend", "trending", "bullish", "bearish", "momentum", "direction", "up or down", "going up", "going down", "ranging", "sideways")) return "trend"
        if (has("why", "wait", "signal", "signals", "buy", "sell", "long", "short", "bias", "market", "markets", "looking", "look", "looks", "outlook", "setup", "setups", "trade", "trading", "think", "thinking", "view",
                "analysis", "analyse", "analyze", "chart", "breakout", "break", "forecast", "predict", "move", "moving", "happening", "going on", "doing", "heading", "should i", "how is", "how s", "hows", "what about", "price", "up", "down",
                "scalp", "estimate", "estimates", "suggest", "suggestion", "suggestions", "next trade", "market open", "mtf", "timeframe", "timeframes", "multi timeframe", "multiple timeframe", "multiple timeframes") ||
            NEWS_WORDS.containsMatchIn(prompt)
        ) return "why_signal"
        // Never a guess: stray words from the microphone used to come back as a trade call.
        return "unclear"
    }

    private val NEWS_WORDS = Regex("\\b(fed|cpi|eps|fomc|guidance|tariffs?|yields?|inflation|rates?|cfo|earnings|gdp|payrolls?|nfp|sec)\\b", RegexOption.IGNORE_CASE)

    /** "12h", "45m", "90s", as the chart's old-price badge says it. */
    private fun ageWords(sec: Long): String = when {
        sec >= 7_200L -> "${sec / 3_600L}h"
        sec >= 120L -> "${sec / 60L}m"
        else -> "${sec}s"
    }

    /** Whether an answer is a view on taking a trade, so the BUY, SELL or WAIT heading belongs over it. */
    internal fun isTradeCall(intent: String): Boolean = intent == "why_signal" || intent == "draw_entry"

    /** What was asked and the reply, for questions that need no model. Null when the models should answer. */
    internal fun plainAnswer(sym: String, tf: String, bars: List<BarInput>, prompt: String, nowSec: Long, priceAgeSec: Long? = null): Pair<String, String>? {
        val intent = classifyPromptIntent(prompt)
        val levels = computeCausalLevels(bars)
        // The last price's own age where it is known; otherwise how long ago the newest candle finished.
        val age = priceAgeSec ?: bars.lastOrNull()?.let { nowSec - it.time - tfSeconds(tf) } ?: 0L
        val old = if (age > 60L) " That price is ${ageWords(age)} old: the market is closed or prices have stopped." else ""
        val words = when (intent) {
            "unclear" -> (if (prompt.isBlank()) "I didn't hear a question." else "I can't answer “${prompt.trim().take(80)}”.") +
                " Try “what's the trend”, “what's the price”, “mark support and resistance” or “what size should I trade”."
            "my_trades" -> "I can't see your trades from here. They are on the Trades tab, with what each one makes or loses at its stop and target."
            "price" -> if (levels == null) "I have no $sym prices yet." else "$sym was ${fmtLevel(levels.lastClose)} on the newest $tf candle.$old"
            "trend" -> if (levels == null) "I don't have enough $sym candles yet to say." else {
                val from = bars[(bars.size - 20).coerceAtLeast(0)].open
                val pct = if (from > 0.0) (levels.lastClose - from) / from * 100.0 else 0.0
                val span = minOf(20, bars.size)
                val moved = when {
                    kotlin.math.abs(levels.lastClose - from) < levels.atr14 * 0.5 -> "has barely moved"
                    pct > 0 -> String.format(java.util.Locale.US, "is up %.2f%%", pct)
                    else -> String.format(java.util.Locale.US, "is down %.2f%%", -pct)
                }
                val side = if (levels.lastClose >= levels.ema20) "above" else "below"
                "$sym $moved over the last $span $tf candles. At ${fmtLevel(levels.lastClose)} it is $side its 20-candle average of ${fmtLevel(levels.ema20)}. That is where it has been, not where it will go.$old"
            }
            else -> return null
        }
        return intent to words
    }

    private fun tfSeconds(tf: String): Long = when (tf) {
        "M1" -> 60L
        "M5" -> 300L
        "M30" -> 1_800L
        "H1" -> 3_600L
        "H4" -> 14_400L
        "D1" -> 86_400L
        "W1" -> 604_800L
        "MN1" -> 31L * 86_400L
        else -> 900L
    }

    /** The finished candles. The chart ends with the one still being drawn; the models learned from finished ones. */
    internal fun closedBars(bars: List<BarInput>, tf: String, nowSec: Long): List<BarInput> {
        val last = bars.lastOrNull() ?: return bars
        return if (last.time + tfSeconds(tf) > nowSec) bars.dropLast(1) else bars
    }

    /** Why no trade can be called on these candles now, if it cannot (the hub's `no_price_now`). */
    internal fun oldPrices(bars: List<BarInput>, tf: String, nowSec: Long): String? {
        val last = bars.lastOrNull() ?: return null
        val secs = tfSeconds(tf)
        return if (nowSec - last.time > secs + (2 * secs).coerceIn(1_800L, 21_600L)) {
            "The newest candle is old, so the market is closed or its prices have stopped."
        } else null
    }

    internal fun computeCausalLevels(bars: List<BarInput>, fallbackAtr: Double = 0.0): CausalLevels? {
        if (bars.size < 15) return null
        val n = bars.size
        val lastClose = bars.last().close
        if (!lastClose.isFinite() || lastClose <= 0.0) return null

        var trSum = 0.0
        var trCnt = 0
        for (i in kotlin.math.max(1, n - 14) until n) {
            val cur = bars[i]
            val prev = bars[i - 1]
            val tr = kotlin.math.max(cur.high - cur.low, kotlin.math.max(kotlin.math.abs(cur.high - prev.close), kotlin.math.abs(cur.low - prev.close)))
            if (tr.isFinite() && tr > 0.0) {
                trSum += tr
                trCnt++
            }
        }
        val atr14 = when {
            trCnt > 0 -> trSum / trCnt
            fallbackAtr.isFinite() && fallbackAtr > 0.0 -> fallbackAtr
            else -> lastClose * 0.0025
        }
        val start60 = (n - 60).coerceAtLeast(0)
        val alpha = 2.0 / 21.0
        var ema20 = bars[start60].close
        for (i in (start60 + 1) until n) {
            ema20 = alpha * bars[i].close + (1.0 - alpha) * ema20
        }
        val start20 = (n - 20).coerceAtLeast(0)
        var swingHigh20 = Double.NEGATIVE_INFINITY
        var swingLow20 = Double.POSITIVE_INFINITY
        for (i in start20 until n) {
            if (bars[i].high > swingHigh20) swingHigh20 = bars[i].high
            if (bars[i].low < swingLow20) swingLow20 = bars[i].low
        }
        var swingHigh60 = swingHigh20
        var swingLow60 = swingLow20
        for (i in start60 until n) {
            if (bars[i].high > swingHigh60) swingHigh60 = bars[i].high
            if (bars[i].low < swingLow60) swingLow60 = bars[i].low
        }
        val stopDist = atr14 * 1.25
        val longEntry = kotlin.math.max(swingHigh20, lastClose + atr14 * 0.35)
        val shortEntry = kotlin.math.min(swingLow20, lastClose - atr14 * 0.35)
        return CausalLevels(
            lastClose = lastClose,
            atr14 = atr14,
            ema20 = ema20,
            swingHigh20 = swingHigh20,
            swingLow20 = swingLow20,
            swingHigh60 = swingHigh60,
            swingLow60 = swingLow60,
            longEntry = longEntry,
            longSl = longEntry - stopDist,
            longTp1 = longEntry + stopDist * 1.8,
            longTp2 = longEntry + stopDist * 2.5,
            shortEntry = shortEntry,
            shortSl = shortEntry + stopDist,
            shortTp1 = shortEntry - stopDist * 1.8,
            shortTp2 = shortEntry - stopDist * 2.5,
        )
    }

    internal fun fmtLevel(v: Double): String = when {
        !v.isFinite() || v <= 0.0 -> "—"
        v >= 1000.0 -> String.format(java.util.Locale.US, "%,.2f", v)
        v >= 20.0 -> String.format(java.util.Locale.US, "%.3f", v)
        v >= 0.01 -> String.format(java.util.Locale.US, "%.5f", v)
        // A coin at 0.00001234 keeps four figures, or its entry and stop read the same.
        else -> String.format(java.util.Locale.US, "%.${(3 - kotlin.math.floor(kotlin.math.log10(v)).toInt()).coerceIn(5, 15)}f", v)
    }
}
