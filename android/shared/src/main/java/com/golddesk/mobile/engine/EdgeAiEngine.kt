package com.golddesk.mobile.engine

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.decodeFromJsonElement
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
    data class Manifest(
        val version: String = "",
        val router: String = "/models/nexus_router.json",
        @SerialName("trade_lm") val tradeLm: String = "/models/trade_lm.json",
        @SerialName("nexus_v92") val nexusV92: Map<String, String> = emptyMap(),
        @SerialName("non_decision_ai") val nonDecisionAi: Map<String, String> = emptyMap(),
        val ranker: String = "/models/futures/cross_sectional_ranker.json",
        @SerialName("l2_hft") val l2Hft: String = "/models/l2_btc_hft.json",
        @SerialName("verified_markets") val verifiedMarkets: List<String> = emptyList(),
        @SerialName("verified_futures_equities") val verifiedFuturesEquities: List<String> = emptyList(),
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
        for ((track, url) in manifest.nexusV92) {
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
}
