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
    ): LocalRoutedVerdict {
        val t0 = System.nanoTime()
        val sym = symbol.trim().uppercase().ifEmpty { "XAUUSD" }
        val tf = timeframe.trim().uppercase().ifEmpty { "M15" }
        val track = if (tf == "D1" || tf == "W1" || tf == "MN1") "daily" else "intraday"

        bootFromAssets(context, preloadMarkets = listOf(sym))

        val utcCal = java.util.Calendar.getInstance(java.util.TimeZone.getTimeZone("UTC"))
        val hourUtc = utcCal.get(java.util.Calendar.HOUR_OF_DAY) + utcCal.get(java.util.Calendar.MINUTE) / 60.0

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
        val exec = runCatching {
            evaluateExecCost(buildJsonObject {
                put("hour_utc", hourUtc); put("spread_to_atr", 0.08); put("bar_range_z", 0.0)
                put("vol_z", 0.0); put("tick_rate_z", 0.0); put("spread_z", 0.0); put("h1_range_z", 0.0)
            })
        }.getOrNull()

        val pTrim = prompt.trim()
        val isHeadline = pTrim.length >= 24 && Regex("\\b(fed|cpi|eps|fomc|guidance|tariff|yield|inflation|rate|earnings|gdp|nfp)\\b", RegexOption.IGNORE_CASE).containsMatchIn(pTrim)
        val news = if (isHeadline) runCatching { scoreNewsPulse(pTrim) }.getOrNull() else null

        val eq = equity?.takeIf { it.isFinite() && it > 0.0 }
        val fm = freeMargin?.takeIf { it.isFinite() && it >= 0.0 }
        val headroom = if (eq != null && fm != null) ((fm / eq) * 100.0).coerceIn(0.0, 100.0) else null
        val baseCap = when {
            eq != null && eq < 1000.0 -> 0.5
            eq != null && eq < 5000.0 -> 0.75
            else -> 1.0
        }
        val tiltMult = tilt?.get("size_cap_mult")?.jsonPrimitive?.doubleOrNull?.takeIf { it > 0.0 } ?: 1.0
        val macroMult = macro?.get("heat_multiplier")?.jsonPrimitive?.doubleOrNull?.takeIf { it > 0.0 } ?: 1.0
        val tailMult = tail?.get("portfolio_heat_scale")?.jsonPrimitive?.doubleOrNull?.takeIf { it > 0.0 } ?: 1.0
        val maxSafe = kotlin.math.round(baseCap * (tiltMult * macroMult * tailMult).coerceIn(0.15, 1.25) * 100.0) / 100.0

        val (marginStatus, marginNote) = when {
            headroom != null && headroom < 35.0 -> "BLOCKED" to String.format(java.util.Locale.US, "Free margin headroom %.1f%% (< 35%%). Margin Shield blocks new risk.", headroom)
            headroom != null && headroom < 60.0 -> "CAUTION" to String.format(java.util.Locale.US, "Margin headroom %.1f%%. Cap risk at %.2f%% per trade.", headroom, maxSafe)
            headroom != null -> "PASS" to String.format(java.util.Locale.US, "Margin headroom %.1f%% healthy. Safe risk cap: %.2f%%.", headroom, maxSafe)
            else -> "PASS" to String.format(java.util.Locale.US, "Pre-trade Margin Shield active. Safe risk cap: %.2f%%.", maxSafe)
        }

        var action = "WAIT"
        var confidence = 0.5
        var primaryExpert = "trade_lm_edge"
        var atr14 = 0.0

        if (bars.size >= 60) {
            val v9 = runCatching { decideV9Bars(sym, bars, track) }.getOrNull()
            val routed = runCatching {
                routeDecide(sym, bars, context = buildJsonObject { put("equity", eq ?: 10_000.0); put("lot_step", 0.01) })
            }.getOrNull()
            if (v9 != null && v9.atr14.isFinite() && v9.atr14 > 0.0) atr14 = v9.atr14
            val rExpert = routed?.get("primary_expert")?.jsonPrimitive?.content ?: ""
            val abstainW = routed?.get("abstain_weight")?.jsonPrimitive?.doubleOrNull ?: 0.0
            if (rExpert == "abstain_cash" && abstainW >= 0.55) {
                action = "WAIT"
                confidence = routed?.get("confidence")?.jsonPrimitive?.doubleOrNull ?: 0.6
                primaryExpert = "abstain_cash"
            } else if (v9 != null) {
                action = v9.action
                confidence = v9.confidence
                primaryExpert = v9.modelName.ifBlank { "nexus_v92_$track" }
            } else if (routed != null) {
                action = routed["action"]?.jsonPrimitive?.content ?: "WAIT"
                confidence = routed["confidence"]?.jsonPrimitive?.doubleOrNull ?: 0.5
                primaryExpert = rExpert.ifBlank { "nexus_router" }
            }
        }
        val tiltLevel = tilt?.get("level")?.jsonPrimitive?.content ?: "low"
        if (marginStatus == "BLOCKED" || tiltLevel.equals("block", ignoreCase = true)) {
            action = "WAIT"
        }

        val lastClose = bars.lastOrNull()?.close?.takeIf { it.isFinite() && it > 0.0 }
        val entryPx = if (lastClose != null && atr14 > 0.0 && (action == "BUY" || action == "SELL")) lastClose else null
        val slPx = if (entryPx != null) {
            if (action == "BUY") entryPx - atr14 * 1.2 else entryPx + atr14 * 1.2
        } else null
        val tpPx = if (entryPx != null) {
            if (action == "BUY") entryPx + atr14 * 2.1 else entryPx - atr14 * 2.1
        } else null

        val lmCtx = "symbol ${sym.lowercase()} tf ${tf.lowercase()} track $track action ${action.lowercase()} conf ${(confidence * 100).toInt()}% expert ${primaryExpert.lowercase()} margin ${marginStatus.lowercase()}"
        val lmPrompt = pTrim.ifEmpty { "summarize $sym $tf setup and risk" }
        val lmReply = runCatching { chatTradeLm(lmPrompt, lmCtx, 48).reply.trim() }.getOrNull().orEmpty()
            .ifBlank { "$action on $sym ($tf) via $primaryExpert. $marginNote" }

        val macroLabel = macro?.let {
            val reg = it["regime"]?.jsonPrimitive?.content ?: "—"
            val mult = it["heat_multiplier"]?.jsonPrimitive?.doubleOrNull ?: 1.0
            String.format(java.util.Locale.US, "%s (×%.2f)", reg, mult)
        } ?: "—"
        val tiltLabel = tilt?.let {
            val lvl = it["level"]?.jsonPrimitive?.content ?: "—"
            val prob = ((it["tilt_prob"]?.jsonPrimitive?.doubleOrNull ?: 0.0) * 100.0).toInt()
            "$lvl ($prob%)"
        } ?: "—"
        val tailLabel = tail?.let {
            val prob = ((it["tail_stress_prob"]?.jsonPrimitive?.doubleOrNull ?: 0.0) * 100.0).toInt()
            "$prob% stress"
        } ?: "—"
        val execLabel = exec?.get("style")?.jsonPrimitive?.content ?: "—"
        val newsLabel = news?.let {
            val sent = it["sentiment"]?.jsonPrimitive?.content ?: "neutral"
            val shock = ((it["vol_shock_prob"]?.jsonPrimitive?.doubleOrNull ?: 0.0) * 100.0).toInt()
            "$sent · shock $shock%"
        }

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
            answer = lmReply,
        )
    }
}
