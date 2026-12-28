package com.golddesk.mobile.data

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.withContext
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import okhttp3.Call
import okhttp3.Callback
import okhttp3.Response
import java.io.IOException
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.putJsonObject
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.util.UUID
import java.util.concurrent.TimeUnit

/** A failed core call: HTTP status plus the core's `error` code and detail. */
class CoreError(val code: Int, val error: String, val detail: String) : java.io.IOException(if (error == "not_on_paper") detail else "$error: $detail") {
    val isLeaseHeld: Boolean get() = error == "lease_held_by"
    val isNotArmed: Boolean get() = error == "not_armed"
}

/**
 * The one client the app uses for gd-core, whether the engine runs on this
 * phone (loopback, random port) or on the desk/VPS (tailnet URL). Mirrors the
 * HTTP/SSE API in crates/talyon-core/src/api.rs.
 */
class CoreClient(
    private val baseUrl: String,
    private val token: String = "",
    private val expectedAccount: TradingAccount? = null,
    /** Set for a paper account: everything is answered there and nothing leaves for an engine. */
    val desk: LocalDesk? = null,
    /** The account a person's own orders on this client are for ([AccountInUse]); null for the background, which has no screen. */
    private val byHandFor: String? = desk?.key,
) {

    val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true; explicitNulls = false }
    private val jsonType = "application/json; charset=utf-8".toMediaType()

    private val client = OkHttpClient.Builder()
        .connectTimeout(5, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.SECONDS)
        .build()

    // Never transparently repeat broker writes after a lost response.
    // A broker can take 25 s to confirm one order, and a call places several.
    private val writeClient = client.newBuilder().readTimeout(120, TimeUnit.SECONDS).retryOnConnectionFailure(false)
        .followRedirects(false).followSslRedirects(false).build()
    private val streamClient = client.newBuilder().readTimeout(0, TimeUnit.SECONDS).build()
    // A broker's first month of history can take a minute; the engine keeps it after that.
    private val historyClient = client.newBuilder().readTimeout(150, TimeUnit.SECONDS).callTimeout(155, TimeUnit.SECONDS).retryOnConnectionFailure(false).build()

    private fun component(value: String) = java.net.URLEncoder.encode(value, "UTF-8")

    private fun url(path: String) = baseUrl.trimEnd('/') + path

    private fun req(path: String): Request.Builder {
        val b = Request.Builder().url(url(path))
        if (token.isNotBlank()) b.header("Authorization", "Bearer $token")
        return b
    }

    private fun fail(code: Int, body: String): Nothing {
        val obj = runCatching { json.parseToJsonElement(body).jsonObject }.getOrNull()
        val error = obj?.get("error")?.jsonPrimitive?.content ?: "http_$code"
        val detail = listOfNotNull(
            obj?.get("detail")?.jsonPrimitive?.content,
            obj?.get("lease_held_by")?.jsonPrimitive?.content?.let { "held by $it" },
            obj?.get("reason")?.jsonPrimitive?.content,
            obj?.get("stale_ms")?.jsonPrimitive?.content?.let { "state ${it}ms old" },
            obj?.get("quote_age_ms")?.jsonPrimitive?.content?.let { "quote ${it}ms old" },
        ).joinToString("; ").ifBlank { if (obj?.get("error") != null) "" else body.take(200) }
        throw CoreError(code, error, detail)
    }

    private suspend fun call(request: Request): String {
        // A write (an order, a close, a setting) holds off an app update until it is answered.
        val write = request.method != "GET"
        // Last thing before it leaves: is this still the account the trader is on? No switch can come between.
        val byHand = byHandFor != null && AccountInUse.byHand(request.method, request.url.encodedPath.removePrefix(basePath))
        if (byHand) AccountInUse.begin(byHandFor!!)
        if (write) WritesInFlight.begin()
        try {
            return if (desk != null) desk.answer(request.method, pathOf(request), textOf(request)) else send(request)
        } finally {
            if (write) WritesInFlight.end()
            if (byHand) AccountInUse.end()
        }
    }

    private val basePath: String get() = url("/").toHttpUrlOrNull()?.encodedPath.orEmpty().trimEnd('/')
    private fun pathOf(request: Request): String = request.url.encodedPath.removePrefix(basePath) + (request.url.encodedQuery?.let { "?$it" } ?: "")
    private fun textOf(request: Request): String? = request.body?.let { b -> okio.Buffer().also { b.writeTo(it) }.readUtf8() }

    /** For what goes round [call]: none of it exists on a paper account. */
    private fun engineOnly() { if (desk != null) throw CoreError(404, "not_on_paper", "That isn't available on a paper account.") }

    /** What a paper chart asks of the MT5 account's engine: reading, working out, and the trader's own lines ([LocalDesk] decides which). */
    internal suspend fun forward(method: String, pathAndQuery: String, body: String?): String {
        val path = pathAndQuery.substringBefore('?')
        if (method != "GET" && (path.startsWith("/drawings") || path.startsWith("/alerts"))) checkWriteAccount()
        return call(req(pathAndQuery).method(method, if (method == "GET") null else body?.toRequestBody(jsonType) ?: if (method == "DELETE") null else "{}".toRequestBody(jsonType)).build())
    }

    private suspend fun send(request: Request): String = suspendCancellableCoroutine { continuation ->
        val http = if (request.method != "GET") writeClient else if (request.url.encodedPath.let { it.endsWith("/deals") || it.endsWith("/propguard/best-day") }) historyClient else client
        val call = http.newCall(request)
        continuation.invokeOnCancellation { call.cancel() }
        call.enqueue(object : Callback {
            override fun onFailure(call: Call, e: IOException) {
                if (continuation.isActive) continuation.resumeWithException(e)
            }
            override fun onResponse(call: Call, response: Response) {
                val result = runCatching { response.use { r ->
                    val body = r.body?.string().orEmpty()
                    if (!r.isSuccessful) fail(r.code, body)
                    body
                } }
                if (continuation.isActive) result.fold(continuation::resume, continuation::resumeWithException)
            }
        })
    }

    private suspend fun get(path: String) = call(req(path).get().build())
    private suspend fun post(path: String, payload: String = "{}"): String {
        // Transport control remains available during a connection failure.
        // The engine checks whether a requested switch is safe.
        if (path != "/disarm" && path != "/telegram" && path != "/log" && path != "/transport") checkWriteAccount()
        return call(req(path).post(payload.toRequestBody(jsonType)).build())
    }
    private suspend fun put(path: String, payload: String): String {
        checkWriteAccount()
        return call(req(path).put(payload.toRequestBody(jsonType)).build())
    }
    private suspend fun checkWriteAccount() {
        if ((expectedAccount?.mtLogin ?: 0) > 0) {
            val account = state()
            check(account.login > 0 && account.engine.transportUp) { "Broker identity is not ready; no changes sent" }
        }
    }
    suspend fun newsAlertAccountScope(): String {
        val snapshot = state()
        check(snapshot.login > 0 && snapshot.server.isNotBlank()) { "News alert account is not ready" }
        verifyAccount(snapshot)
        return "${snapshot.login}|${snapshot.server}|${expectedAccount?.mode?.name ?: "remote"}"
    }

    fun verifyAccount(state: CoreState) {
        val expected = expectedAccount ?: return
        if (expected.mtLogin <= 0 || state.login == 0L) return
        check(state.login == expected.mtLogin && state.server == expected.mtServer) {
            "Account mismatch: expected ${expected.mtLogin} on ${expected.mtServer}; reconnect to the correct account"
        }
    }
    private suspend fun delete(path: String) = call(req(path).delete().build())

    suspend fun lowAccountOverrides(): LowAccountOverrides =
        json.decodeFromString(LowAccountOverrides.serializer(), get("/execution/low-account-override"))

    /** Read-only execution estimate for a native-reviewed market ticket. */
    suspend fun executionPreview(command: JsonObject): JsonObject =
        json.parseToJsonElement(post("/execution/preview", command.toString())).jsonObject

    suspend fun setLowAccountOverride(request: JsonObject): LowAccountOverrides =
        json.decodeFromString(LowAccountOverrides.serializer(), put("/execution/low-account-override", request.toString()))

    /** The caller retains the complete request, including ID, for explicit receipt checks. */
    /** Make these tickets one trade on every screen. Sends nothing to the broker. */
    suspend fun mergeTrades(tickets: List<Long>) { post("/trade-groups", ticketsBody(tickets)) }
    suspend fun splitTrades(tickets: List<Long>) { post("/trade-groups/split", ticketsBody(tickets)) }
    private fun ticketsBody(tickets: List<Long>) = "{\"tickets\":[${tickets.joinToString(",")}]}"

    suspend fun manageTrade(request: JsonObject): BrokerResult =
        decodeBrokerResult(post("/execution/trade-action", request.toString()), json)

    /**
     * Settle commands in doubt against the broker now, as the engine does by
     * itself every minute: `{core_resolved, journal_resolved}`. Never sends an order.
     */
    suspend fun reconcile(): JsonObject = json.parseToJsonElement(post("/execution/reconcile")).jsonObject

    suspend fun health(): JsonObject = json.parseToJsonElement(get("/health")).jsonObject

    /**
     * Each recent order's stages on the way to the broker (3.14): time queued,
     * the link check, the send, the broker's first answer and its final
     * result. `{transport, orders: [...], summary: {stage: {median, p90, max, n}}}`;
     * empty on a transport that does not measure them.
     */
    suspend fun orderTimings(): JsonObject = json.parseToJsonElement(get("/diagnostics/orders")).jsonObject

    suspend fun calendar(): CalendarView = json.decodeFromString(CalendarView.serializer(), get("/calendar"))

    suspend fun state(): CoreState = json.decodeFromString(CoreState.serializer(), get("/state")).also(::verifyAccount)

    /** Isolated chart computation: never a broker command or account mutation. */
    suspend fun runChartScript(payload: String): String {
        require(payload.toByteArray(Charsets.UTF_8).size <= 2*1024*1024)
        val fields=json.parseToJsonElement(payload).jsonObject
        require(fields.keys==setOf("source","inputs","symbol","tf","bars"))
        require(fields.getValue("source").jsonPrimitive.isString && fields.getValue("source").jsonPrimitive.content.toByteArray(Charsets.UTF_8).size<=65536)
        require(fields.getValue("bars").jsonArray.size<=10000 && fields.getValue("inputs").jsonObject.size<=32)
        return call(req("/scripts/run").post(payload.toRequestBody(jsonType)).build())
    }

    /** Run a Pine Script v4/v5/v6 indicator or strategy on bars (pure computation, never mutates broker). */
    suspend fun pineRun(payload: String): String =
        call(req("/pine/run").post(payload.toRequestBody(jsonType)).build())

    /** Dual-mode (Standard Bar 1:1 or Real-Tick Truth) Pine strategy backtest. */
    suspend fun pineBacktest(payload: String): String =
        call(req("/pine/backtest").post(payload.toRequestBody(jsonType)).build())

    /** Grid or Genetic Algorithm parameter optimizer with CSCV PBO overfit check. */
    suspend fun pineOptimize(payload: String): String =
        call(req("/pine/optimize").post(payload.toRequestBody(jsonType)).build())

    /** Built-in Pine Script starter strategies & indicators. */
    suspend fun pineExamples(): String = get("/pine/examples")

    /** Generate or iteratively edit a compile-verified Pine Script v5 script. */
    suspend fun pineGenerate(
        prompt: String,
        currentSource: String? = null,
        ai: com.golddesk.mobile.engine.AiProviderSettings? = null,
    ): String = call(
        req("/pine/generate").post(
            buildJsonObject {
                put("prompt", JsonPrimitive(prompt))
                if (!currentSource.isNullOrBlank()) put("current_source", JsonPrimitive(currentSource))
                if (ai != null && ai.isExternal()) {
                    put("ai", buildJsonObject {
                        put("provider", JsonPrimitive(ai.provider))
                        put("model", JsonPrimitive(ai.resolvedModel()))
                        put("base_url", JsonPrimitive(ai.baseUrl))
                        put("api_key", JsonPrimitive(ai.apiKey))
                    })
                }
            }.toString().toRequestBody(jsonType),
        ).build(),
    )

    /** Generate a validated composable Strategy JSON via BYOK AI (with offline fallback). */
    suspend fun aiStrategy(
        prompt: String,
        ai: com.golddesk.mobile.engine.AiProviderSettings? = null,
    ): String = call(
        req("/ai/strategy").post(
            buildJsonObject {
                put("prompt", JsonPrimitive(prompt))
                if (ai != null && ai.isExternal()) {
                    put("ai", buildJsonObject {
                        put("provider", JsonPrimitive(ai.provider))
                        put("model", JsonPrimitive(ai.resolvedModel()))
                        put("base_url", JsonPrimitive(ai.baseUrl))
                        put("api_key", JsonPrimitive(ai.apiKey))
                    })
                }
            }.toString().toRequestBody(jsonType),
        ).build(),
    )

    /** Verify a BYOK AI provider key / endpoint with a lightweight ping. */
    suspend fun studyCatalogue(): List<StudyInfoDto> {
        val root = json.parseToJsonElement(call(req("/chart/studies/catalogue").get().build())).jsonObject
        return root["studies"]?.let { json.decodeFromJsonElement(ListSerializer(StudyInfoDto.serializer()), it) }.orEmpty()
    }

    /** Draws studies by their [specs]: `{"key":"mfi"}` for the usual one, or a whole one of the catalogue's. One that fails costs only itself. */
    suspend fun chartStudies(bars: List<CoreBar>, specs: List<JsonObject>): ChartStudiesResponse {
        val body = buildJsonObject {
            putJsonArray("bars") {
                for (b in bars) {
                    add(buildJsonObject {
                        put("time", b.time); put("open", b.open); put("high", b.high)
                        put("low", b.low); put("close", b.close); put("volume", b.volume)
                    })
                }
            }
            putJsonArray("specs") { for (s in specs) add(s) }
        }
        val answer = call(req("/chart/studies").post(body.toString().toRequestBody(jsonType)).build())
        return json.decodeFromString(ChartStudiesResponse.serializer(), answer)
    }

    suspend fun chartProfile(
        bars: List<CoreBar>,
        fromTime: Long? = null,
        toTime: Long? = null,
        bins: Int = 32,
        includeTpo: Boolean = false,
        includeCvd: Boolean = false,
    ): ChartProfileResponse {
        val body = buildJsonObject {
            putJsonArray("bars") {
                for (b in bars) {
                    add(buildJsonObject {
                        put("time", b.time); put("open", b.open); put("high", b.high)
                        put("low", b.low); put("close", b.close); put("volume", b.volume)
                    })
                }
            }
            if (fromTime != null) put("from_time", fromTime)
            if (toTime != null) put("to_time", toTime)
            put("bins", bins)
            put("include_tpo", includeTpo)
            put("include_cvd", includeCvd)
        }
        return json.decodeFromString(ChartProfileResponse.serializer(), call(req("/chart/profile").post(body.toString().toRequestBody(jsonType)).build()))
    }

    suspend fun calendarEvents(symbol: String, from: Long? = null, to: Long? = null): List<CalendarChartEventDto> {
        val qs = buildString {
            append("/calendar/events?symbol=").append(component(symbol))
            if (from != null) append("&from=").append(from)
            if (to != null) append("&to=").append(to)
        }
        val root = json.parseToJsonElement(get(qs)).jsonObject
        val arr = root["events"] ?: return emptyList()
        return json.decodeFromJsonElement(ListSerializer(CalendarChartEventDto.serializer()), arr)
    }

    suspend fun smartAlerts(): List<SmartAlertDto> {
        val root = json.parseToJsonElement(get("/smart-alerts")).jsonObject
        val arr = root["alerts"] ?: return emptyList()
        return json.decodeFromJsonElement(ListSerializer(SmartAlertDto.serializer()), arr)
    }

    suspend fun upsertSmartAlert(alert: SmartAlertDto): SmartAlertDto {
        val raw = post("/smart-alerts", json.encodeToString(SmartAlertDto.serializer(), alert))
        val root = json.parseToJsonElement(raw).jsonObject
        return json.decodeFromJsonElement(SmartAlertDto.serializer(), root["alert"] ?: root)
    }

    suspend fun deleteSmartAlert(id: String) {
        delete("/smart-alerts/${component(id)}")
    }

    suspend fun tradePreview(
        symbol: String,
        isBuy: Boolean,
        entryPrice: Double?,
        sl: Double,
        tpLegs: List<Pair<Double, Double>>,
        sizeMode: SizeModeDto,
        allowMinLotOverrisk: Boolean = false,
    ): TicketPreviewResponse {
        val body = buildJsonObject {
            put("symbol", symbol)
            put("side", if (isBuy) "buy" else "sell")
            if (entryPrice != null && entryPrice > 0.0) put("entry_price", entryPrice)
            put("sl", sl)
            putJsonArray("tp_legs") {
                for ((px, pct) in tpLegs) {
                    add(buildJsonObject { put("price", px); put("close_pct", pct) })
                }
            }
            put("size_mode", buildJsonObject { put("mode", sizeMode.mode); put("value", sizeMode.value) })
            put("allow_min_lot_overrisk", allowMinLotOverrisk)
        }
        val raw = call(req("/trade/preview").post(body.toString().toRequestBody(jsonType)).build())
        return json.decodeFromString(TicketPreviewResponse.serializer(), raw)
    }

    suspend fun tradeSplitZone(symbol: String, isBuy: Boolean, entries: List<Double>, sl: Double, totalRiskCash: Double): List<ZoneLegDto> {
        val body = buildJsonObject {
            put("symbol", symbol)
            put("side", if (isBuy) "buy" else "sell")
            putJsonArray("entries") { for (e in entries) add(e) }
            put("sl", sl)
            put("total_risk_cash", totalRiskCash)
        }
        val raw = call(req("/trade/split-zone").post(body.toString().toRequestBody(jsonType)).build())
        val arr = json.parseToJsonElement(raw).jsonObject["legs"] ?: return emptyList()
        return json.decodeFromJsonElement(ListSerializer(ZoneLegDto.serializer()), arr)
    }

    suspend fun tradePresets(): List<ExecutionPresetDto> {
        val arr = json.parseToJsonElement(get("/trade/presets")).jsonObject["presets"] ?: return emptyList()
        return json.decodeFromJsonElement(ListSerializer(ExecutionPresetDto.serializer()), arr)
    }

    suspend fun propGuard(): PropGuardResponse =
        json.decodeFromString(PropGuardResponse.serializer(), get("/propguard"))

    suspend fun savePropGuard(rules: PropRuleSetDto): PropGuardStatusDto {
        val raw = put("/propguard", json.encodeToString(PropRuleSetDto.serializer(), rules))
        val root = json.parseToJsonElement(raw).jsonObject
        return json.decodeFromJsonElement(PropGuardStatusDto.serializer(), root["status"] ?: root)
    }

    /** Null when no best-day share is set. Reads a year of history, so it can take a while. */
    suspend fun propGuardBestDay(): BestDayDto? =
        json.parseToJsonElement(get("/propguard/best-day")).jsonObject["best_day"]?.takeIf { it is JsonObject }
            ?.let { json.decodeFromJsonElement(BestDayDto.serializer(), it) }

    suspend fun propGuardPresets(): List<PropRuleSetDto> {
        val arr = json.parseToJsonElement(get("/propguard/presets")).jsonObject["presets"] ?: return emptyList()
        return json.decodeFromJsonElement(ListSerializer(PropRuleSetDto.serializer()), arr)
    }

    suspend fun createOco(symbol: String, legA: Long, legB: Long): JsonObject =
        json.parseToJsonElement(post("/orders/oco", buildJsonObject {
            put("id", "oco-${System.currentTimeMillis()}")
            put("symbol", symbol); put("leg_a_ticket", legA); put("leg_b_ticket", legB)
        }.toString())).jsonObject

    suspend fun createPendingGuard(
        ticket: Long,
        symbol: String,
        isBuy: Boolean,
        entryPrice: Double,
        invalidateAt: Double?,
        expireAtMs: Long?,
    ): JsonObject = json.parseToJsonElement(post("/orders/guards", buildJsonObject {
        put("order_ticket", ticket)
        put("symbol", symbol)
        put("side", if (isBuy) "buy" else "sell")
        put("entry_price", entryPrice)
        if (invalidateAt != null && invalidateAt > 0.0) put("invalidate_at", invalidateAt)
        if (expireAtMs != null && expireAtMs > 0L) put("expire_at_ms", expireAtMs)
    }.toString())).jsonObject

    suspend fun ordersBatch(kind: String, symbol: String? = null, cushionPrice: Double? = null): JsonObject {
        val body = buildJsonObject {
            put("kind", kind)
            if (symbol != null) put("symbol", symbol)
            if (cushionPrice != null) put("cushion_price", cushionPrice)
        }
        return json.parseToJsonElement(post("/orders/batch", body.toString())).jsonObject
    }

    suspend fun flipPosition(ticket: Long, dryRun: Boolean = false): JsonObject =
        json.parseToJsonElement(post("/positions/$ticket/flip", buildJsonObject {
            put("dry_run", dryRun)
        }.toString())).jsonObject

    suspend fun trailPreview(ticket: Long, modeJson: JsonObject, apply: Boolean = false): JsonObject =
        json.parseToJsonElement(post("/positions/$ticket/trail-preview", buildJsonObject {
            put("mode", modeJson); put("apply", apply)
        }.toString())).jsonObject

    suspend fun analyticsExcursion(days: Int = 30): ExcursionSummaryDto {
        val root = json.parseToJsonElement(get("/analytics/excursion?days=$days")).jsonObject
        return json.decodeFromJsonElement(ExcursionSummaryDto.serializer(), root["excursion"] ?: root)
    }

    suspend fun analyticsHeatmap(days: Int = 30): PerformanceHeatmapDto {
        val root = json.parseToJsonElement(get("/analytics/heatmap?days=$days")).jsonObject
        return json.decodeFromJsonElement(PerformanceHeatmapDto.serializer(), root["heatmap"] ?: root)
    }

    suspend fun replaySyncedHtf(baseBars: List<CoreBar>, cursorTime: Long, htfSeconds: Long): List<CoreBar> {
        val body = buildJsonObject {
            putJsonArray("base_bars") {
                for (b in baseBars) {
                    add(buildJsonObject {
                        put("time", b.time); put("open", b.open); put("high", b.high)
                        put("low", b.low); put("close", b.close); put("volume", b.volume)
                    })
                }
            }
            put("cursor_time", cursorTime)
            put("htf_seconds", htfSeconds)
        }
        val raw = call(req("/replay/synced-htf").post(body.toString().toRequestBody(jsonType)).build())
        val arr = json.parseToJsonElement(raw).jsonObject["htf_bars"] ?: return emptyList()
        return json.decodeFromJsonElement(ListSerializer(CoreBar.serializer()), arr)
    }

    suspend fun scannerMatrix(symbols: List<String>? = null): ScannerMatrixResponse {
        val qs = if (symbols.isNullOrEmpty()) "/scanner/matrix" else "/scanner/matrix?symbols=${component(symbols.joinToString(","))}"
        return json.decodeFromString(ScannerMatrixResponse.serializer(), get(qs))
    }

    suspend fun copierRules(): List<FollowerRuleDto> {
        val arr = json.parseToJsonElement(get("/copier/rules")).jsonObject["rules"] ?: return emptyList()
        return json.decodeFromJsonElement(ListSerializer(FollowerRuleDto.serializer()), arr)
    }

    suspend fun saveCopierRules(rules: List<FollowerRuleDto>) {
        val body = buildJsonObject {
            put("rules", json.encodeToJsonElement(ListSerializer(FollowerRuleDto.serializer()), rules))
        }
        put("/copier/rules", body.toString())
    }

    /** Where price is likely to end up, from this broker's own candles. Null where the engine cannot say: a paper account, or an older engine. */
    suspend fun priceRange(symbol: String): PriceRanges? =
        runCatching { json.decodeFromString(PriceRanges.serializer(), get("/price-range?symbol=${component(symbol)}")) }.getOrNull()

    /** What may be wrong with a stop [distance] away in price, or with none. Empty when nothing is, or nothing is known. */
    suspend fun stopWarnings(symbol: String, distance: Double?): List<StopWarning> =
        runCatching {
            json.decodeFromString(StopWarnings.serializer(), get("/stop-check?symbol=${component(symbol)}" + (distance?.let { "&stop=$it" } ?: "") + "&utc_offset_mins=${com.golddesk.mobile.engine.EdgeAiEngine.utcOffsetMins()}"))
        }.getOrNull()?.warnings.orEmpty()

    /** What to ask before an order this large goes. [SizeAnswer.UNKNOWN] when the engine did not answer; an engine or account that has no such check asks nothing. */
    suspend fun sizeQuestion(symbol: String, lots: Double): SizeAnswer = try {
        SizeAnswer(json.decodeFromString(SizeQuestion.serializer(), get("/size-check?symbol=${component(symbol)}&lots=$lots")).question?.takeIf { it.isNotBlank() })
    } catch (e: kotlinx.coroutines.CancellationException) { throw e }
    catch (_: CoreError) { SizeAnswer(null) }
    catch (_: kotlinx.serialization.SerializationException) { SizeAnswer(null) }
    catch (_: Exception) { SizeAnswer.UNKNOWN }

    /** Whether the saved rules let this trade go, in fixed words. [stop]: how far away it is, in price. */
    suspend fun ruleAdvice(symbol: String, buy: Boolean, lots: Double, stop: Double): AdviserDecision =
        json.decodeFromString(AdviserDecision.serializer(), post("/rulebook/advice", buildJsonObject {
            put("symbol", symbol); put("side", if (buy) "buy" else "sell"); put("lots", lots); put("stop", stop)
        }.toString()))

    suspend fun executionQuality(): ExecutionQualityResponse =
        json.decodeFromString(ExecutionQualityResponse.serializer(), get("/diagnostics/execution-quality"))
    suspend fun aiTest(ai: com.golddesk.mobile.engine.AiProviderSettings): String = call(
        req("/ai/test").post(
            buildJsonObject {
                put("provider", JsonPrimitive(ai.provider))
                put("model", JsonPrimitive(ai.resolvedModel()))
                put("base_url", JsonPrimitive(ai.baseUrl))
                put("api_key", JsonPrimitive(ai.apiKey))
            }.toString().toRequestBody(jsonType),
        ).build(),
    )

    /** Built-in 34+ TA study catalog JSON. */
    suspend fun studyCatalog(): String = get("/studies/catalog")

    /** Compute any built-in TA study on bars (`{id, period, param2?, bars}`). */
    suspend fun studyCompute(payload: String): String =
        call(req("/studies/compute").post(payload.toRequestBody(jsonType)).build())

    suspend fun bars(symbol: String, tf: String, count: Int = 500, before: Long? = null, stored: Boolean = false): List<CoreBar> {
        val q = buildString {
            append("/bars?symbol=${component(symbol)}&tf=$tf&count=$count")
            if (before != null) append("&before=$before")
            if (stored) append("&stored=true")
        }
        return json.decodeFromString(ListSerializer(CoreBar.serializer()), get(q))
    }

    suspend fun deals(from: Long, to: Long): List<CoreDeal> =
        json.decodeFromString(ListSerializer(CoreDeal.serializer()), get("/deals?from=$from&to=$to"))

    /** Send one mutation. `command` is the core's tagged JSON (`{"type": "market", ...}`). */
    suspend fun mutate(command: JsonObject, id: String = UUID.randomUUID().toString(), riskCash: Double? = null): BrokerResult {
        val body = buildJsonObject {
            put("client_mutation_id", id)
            put("command", command)
            if (riskCash != null) put("risk_cash", riskCash)
        }
        return timed { decodeBrokerResult(post("/mutate", body.toString()), json) }
    }

    /** Replay the immutable native-owned request with its original mutation ID. */
    suspend fun replayReviewedEntry(request: String): BrokerResult =
        timed { decodeBrokerResult(post("/mutate", request), json) }

    /** An order's round trip to the broker's answer, for Diagnostics. */
    private inline fun timed(send: () -> BrokerResult): BrokerResult {
        val started = System.currentTimeMillis()
        val result = runCatching(send)
        Timing.order(System.currentTimeMillis() - started, result.getOrNull()?.ok == true)
        return result.getOrThrow()
    }

    /**
     * Send a new order the trader placed by hand. With no stop it goes the way
     * that allows that; the trader's own rules are checked either way.
     */
    suspend fun placeByHand(command: JsonObject, riskCash: Double? = null, id: String = UUID.randomUUID().toString()): BrokerResult =
        if (CoreCommands.withoutStop(command)) oneClick(command, id) else mutate(command, id, riskCash)

    /** An order in several parts (see [OrderPlans]). An engine older than this answers 404, and has then sent nothing. */
    suspend fun placePlan(plan: JsonObject): PlanAnswer = json.decodeFromString(PlanAnswer.serializer(), post("/orders/plan", plan.toString()))
    suspend fun finishPlan(id: String): PlanAnswer = json.decodeFromString(PlanAnswer.serializer(), post("/orders/plan/$id/finish", "{}"))
    suspend fun cancelPlan(id: String) { post("/orders/plan/$id/cancel", "{}") }

    suspend fun oneClick(command: JsonObject, id: String = UUID.randomUUID().toString()): BrokerResult {
        val body = buildJsonObject { put("client_mutation_id", id); put("command", command) }
        return timed { json.decodeFromString(BrokerResult.serializer(), post("/one-click", body.toString())) }
    }

    suspend fun settings(): CoreSettings = json.decodeFromString(CoreSettings.serializer(), get("/settings"))

    /** The rulebook: rules in force and changes waiting. An older engine answers 404. */
    suspend fun rulebook(): RulebookView = json.decodeFromString(RulebookView.serializer(), get("/rulebook"))
    /** A paper account's own rules alone, without the MT5 account's that hold there too. */
    suspend fun ownRulebook(): RulebookView = json.decodeFromString(RulebookView.serializer(), get("/rulebook?own=true"))
    /** Rules typed in plain English, read into fixed rules. Saves nothing. */
    suspend fun readRulebook(text: String): RulebookReading =
        json.decodeFromString(RulebookReading.serializer(), post("/rulebook/read", buildJsonObject { put("text", JsonPrimitive(text)) }.toString()))
    /** The next follow-up question for an unread rule sentence, as the raw step JSON (gd-core clarify.rs). Saves nothing. */
    suspend fun clarifyRule(sentence: String, answers: JsonObject): String =
        post("/rulebook/clarify", buildJsonObject { put("sentence", JsonPrimitive(sentence)); put("answers", answers) }.toString())
    /** Add one rule, exactly as read. It starts at once. */
    suspend fun addRule(rule: JsonObject): RulebookView =
        json.decodeFromString(RulebookView.serializer(), post("/rulebook/rules", rule.toString()))
    /** A rule set on another device: it keeps its id and the age it has there. An older engine answers 404. */
    suspend fun adoptRule(rule: JsonObject) { post("/rulebook/synced/rules", rule.toString()) }
    /** A change already waiting on another device (id, to, requested_ms, effective_ms): its wait goes on here. An older engine answers 404. */
    suspend fun adoptRuleChange(change: JsonObject) { post("/rulebook/synced/changes", change.toString()) }
    /** Replaces rule [id]: at once in its first 24 hours, else as a change that waits. */
    suspend fun changeRule(id: String, rule: JsonObject): RulebookView =
        json.decodeFromString(RulebookView.serializer(), put("/rulebook/rules/${component(id)}", rule.toString()))
    suspend fun removeRule(id: String): RulebookView =
        json.decodeFromString(RulebookView.serializer(), delete("/rulebook/rules/${component(id)}"))
    suspend fun cancelRuleChange(id: String): RulebookView =
        json.decodeFromString(RulebookView.serializer(), delete("/rulebook/pending/${component(id)}"))
    /** Where the owner's rules stand for an order not yet placed. An older engine (404) has none to show. */
    suspend fun ruleStatus(symbol: String, buy: Boolean, lots: Double, sl: Double, tp: Double): List<TicketRuleLine> {
        val body = buildJsonObject {
            put("symbol", JsonPrimitive(symbol)); put("side", JsonPrimitive(TicketRuleLines.side(buy)))
            put("lots", JsonPrimitive(lots)); put("sl", JsonPrimitive(sl)); put("tp", JsonPrimitive(tp))
        }.toString()
        return try {
            json.decodeFromString(TicketRuleStatus.serializer(), post("/rulebook/status", body)).lines
        } catch (e: CoreError) {
            if (e.code == 404) emptyList() else throw e
        }
    }

    suspend fun putSettings(s: CoreSettings): CoreSettings =
        json.decodeFromString(CoreSettings.serializer(), put("/settings", json.encodeToString(CoreSettings.serializer(), s)))

    suspend fun arm(ack: ArmAck): EngineStatus =
        json.decodeFromString(EngineStatus.serializer(), post("/arm", json.encodeToString(ArmAck.serializer(), ack)))

    /** The phone changed network: the engine reconnects to the broker at once. */
    suspend fun networkChanged() { post("/network") }
    suspend fun disarm(): EngineStatus = json.decodeFromString(EngineStatus.serializer(), post("/disarm"))

    /** How a desk reaches its broker, and which connections it is configured for. Absent on a phone engine. */
    suspend fun deskTransport(): DeskTransport = json.decodeFromString(DeskTransport.serializer(), get("/transport"))

    /** Ask the desk to restart its engine on another connection; it refuses unless that is safe. */
    suspend fun switchTransport(mode: String): JsonObject =
        json.parseToJsonElement(post("/transport", buildJsonObject { put("mode", mode) }.toString())).jsonObject

    /** A chart is showing these: the engine streams them for the next minute. */
    /** The markets whose live order flow the engine's strategies want (LiveFlowFeed). */
    suspend fun liveFlowWanted(): String = get("/orderflow/live")

    /** What the hub said about one market's live order flow. */
    suspend fun liveFlowReport(report: String) { post("/orderflow/live", report) }

    suspend fun watch(symbols: List<String>) {
        post("/watch", buildJsonObject { put("symbols", kotlinx.serialization.json.JsonArray(symbols.map { kotlinx.serialization.json.JsonPrimitive(it) })) }.toString())
    }

    suspend fun markup(symbol: String, tf: String, bars: Int = 500): Markup =
        json.decodeFromString(Markup.serializer(), get("/markup?symbol=${component(symbol)}&tf=$tf&bars=$bars"))

    /** What the chart is showing now, in plain words (talyon-core market_read.rs): described, never predicted. */
    suspend fun marketRead(symbol: String, tf: String): MarketReading =
        json.decodeFromString(MarketReading.serializer(), get("/market-read?symbol=${component(symbol)}&tf=$tf"))

    /**
     * One step of the local decision review. `replies` are earlier on-device model lines.
     * With `auto`, the engine fills missing calendar, announcements and headlines itself.
     */
    suspend fun decisionReview(symbol: String, tf: String, replies: List<String>, auto: Boolean): String {
        val body = buildJsonObject {
            put("auto", auto)
            putJsonArray("replies") { for (r in replies) add(r) }
        }.toString()
        return post("/decision/review?symbol=${component(symbol)}&tf=${component(tf)}", body)
    }

    /** Fit the trading decision model on this market's closed candles. */
    suspend fun trainDecisionModel(symbol: String, tf: String): String =
        post("/decision/train?symbol=${component(symbol)}&tf=${component(tf)}")

    /** Train the dedicated trading language model. `text` is extra trading lines. */
    suspend fun trainTradeLm(text: String = ""): String =
        post("/decision/lm/train", buildJsonObject { put("text", text) }.toString())

    /** Talk directly to the locally-trained small trading language model. */
    suspend fun chatTradeLm(prompt: String): String =
        post("/decision/lm/chat", buildJsonObject { put("prompt", prompt) }.toString())

    /**
     * The assistant reader (gd-core assistant.rs): a typed or spoken request as the raw reading JSON. It only reads, so
     * it skips the broker-identity gate the writes keep. An older engine answers 404 ([CoreError.code]).
     */
    suspend fun assistantRead(text: String, context: JsonObject? = null): String =
        call(req("/assistant/read").post(buildJsonObject { put("text", JsonPrimitive(text)); if (context != null) put("context", context) }.toString().toRequestBody(jsonType)).build())

    suspend fun drawings(symbol: String): List<CoreDrawing> =
        json.decodeFromString(ListSerializer(CoreDrawing.serializer()), get("/drawings?symbol=${component(symbol)}"))

    suspend fun putDrawing(d: CoreDrawing): CoreDrawing =
        json.decodeFromString(CoreDrawing.serializer(), put("/drawings", json.encodeToString(CoreDrawing.serializer(), d)))

    suspend fun deleteDrawing(id: String) { delete("/drawings/$id") }

    suspend fun listAlerts(): List<AlertInfo> =
        json.decodeFromString(ListSerializer(AlertInfo.serializer()), get("/alerts"))

    /** An alert kept on this account only (no brand sign-in to sync it through). */
    suspend fun createAlert(draft: AlertDraft): AlertInfo =
        json.decodeFromString(AlertInfo.serializer(), post("/alerts", json.encodeToString(AlertDraft.serializer(), draft)))

    suspend fun updateAlert(id: String, draft: AlertDraft): AlertInfo =
        json.decodeFromString(AlertInfo.serializer(), put("/alerts/${component(id)}", json.encodeToString(AlertDraft.serializer(), draft.copy(id = id))))

    /**
     * The member's list from the hub becomes this account's: the engine adds,
     * changes and removes to match, keeping what unchanged alerts remember.
     */
    /** Returns the alerts made on this account that the hub does not have yet, for upload. */
    suspend fun syncAlerts(alerts: List<AlertInfo>): List<AlertInfo> {
        val body = kotlinx.serialization.json.buildJsonObject {
            put("alerts", json.encodeToJsonElement(ListSerializer(AlertInfo.serializer()), alerts))
        }
        val answer = json.parseToJsonElement(put("/alerts", body.toString())) as? JsonObject ?: return emptyList()
        val local = answer["local"] ?: return emptyList()
        return runCatching { json.decodeFromJsonElement(ListSerializer(AlertInfo.serializer()), local) }.getOrDefault(emptyList())
    }

    suspend fun deleteAlert(id: String) {
        checkWriteAccount()
        delete("/alerts/${component(id)}")
    }

    /** What is waiting, what is on, and how each channel is set. */
    suspend fun signals(): SignalsState = json.decodeFromString(SignalsState.serializer(), get("/signals"))
    suspend fun signalHistory(): List<SignalRecord> = json.decodeFromString(ListSerializer(SignalRecord.serializer()), get("/signals/history"))

    /**
     * Which channels the auto-cull gate is currently holding off auto. A
     * channel set to auto but held asks instead of trading, and without this
     * the app shows it as auto and the owner is left wondering why approvals
     * keep arriving.
     */
    suspend fun standings(): ChannelStandings = json.decodeFromString(ChannelStandings.serializer(), get("/standings"))

    /**
     * Answer the quality gate's suggestion for one channel: accept the hold
     * (it stops placing and asks instead), or leave it trading.
     *
     * A dedicated endpoint, not a settings round-trip -- the app does not
     * model every engine setting, and sending back only what it understands
     * would drop the rest.
     */
    suspend fun decideHold(channelId: Long, hold: Boolean): ChannelStandings {
        val body = buildJsonObject { put("channel_id", channelId); put("hold", hold) }
        return json.decodeFromString(ChannelStandings.serializer(), post("/standings/hold", body.toString()))
    }
    /** Every channel's "Stop copying at a loss" and its count since it was set. */
    suspend fun copyStops(): List<CopyStopStatus> = json.decodeFromString(CopyStopList.serializer(), get("/signals/copy-stop")).channels

    /** Set one channel's copy stop; the engine starts a fresh count from now. */
    suspend fun setCopyStop(channelId: Long, setting: CopyStopSetting): List<CopyStopStatus> =
        json.decodeFromString(CopyStopList.serializer(), put("/signals/copy-stop/$channelId", json.encodeToString(CopyStopSetting.serializer(), setting))).channels

    /** "Copy again": the channel is copied again, on a fresh count. */
    suspend fun resetCopyStop(channelId: Long): List<CopyStopStatus> =
        json.decodeFromString(CopyStopList.serializer(), post("/signals/copy-stop/$channelId/reset")).channels

    suspend fun performance(): PerformanceReport =json.decodeFromString(PerformanceReport.serializer(), get("/performance?days=30"))
    suspend fun telegramStatus(): TelegramStatus = json.decodeFromString(TelegramStatus.serializer(), get("/telegram"))
    suspend fun telegramAction(payload: JsonObject): TelegramStatus = json.decodeFromString(TelegramStatus.serializer(), post("/telegram", payload.toString()))
    suspend fun portfolioReplay(payload: String): JsonObject = withContext(Dispatchers.IO) {
        engineOnly()
        val researchClient = writeClient.newBuilder().readTimeout(180, TimeUnit.SECONDS).build()
        researchClient.newCall(req("/research/portfolio").post(payload.toRequestBody(jsonType)).build()).execute().use { r ->
            val body = r.body?.string().orEmpty()
            if (!r.isSuccessful) fail(r.code, body)
            json.parseToJsonElement(body).jsonObject
        }
    }

    /**
     * Place a signal that was waiting — every layer of it, as one trade.
     *
     * This is the path a notification button takes, so it does nothing else on
     * the way: no refresh, no navigation, no app launch.
     */
    suspend fun approveSignal(id: String): String = post("/signals/$id/approve")

    /** "Place this trade" on an Alert-mode strategy's setup: the broker's answer, as for any order. */
    suspend fun placeStrategyAlert(id: String): BrokerResult =
        decodeBrokerResult(post("/strategies/alerts/${java.net.URLEncoder.encode(id, "UTF-8")}/place"), json)

    /** How near each watched strategy is to a setup. Read only. */
    suspend fun strategyWatch(): List<StrategyWatchRow> =
        json.decodeFromString(ListSerializer(StrategyWatchRow.serializer()), get("/strategies/watch"))

    suspend fun dismissStrategyAlert(id: String) { post("/strategies/alerts/${java.net.URLEncoder.encode(id, "UTF-8")}/dismiss") }

    suspend fun rejectSignal(id: String): String = post("/signals/$id/reject")

    /**
     * Save a screen's settings without touching channel modes. The Rules and
     * Strategies screens load the whole settings blob when opened and save the
     * whole blob later; between those two moments the Signals screen (or the
     * desk) may have changed a channel's mode, and the stale copy would put it
     * back (19 Sep: ten channels silently returned to auto). Channel modes are
     * edited only through setChannelMode, so a save always carries the live ones.
     */
    suspend fun putSettingsPreservingChannels(edited: CoreSettings): CoreSettings {
        val mine = json.encodeToJsonElement(CoreSettings.serializer(), edited).jsonObject
        return putRaw(SettingsJson.overlay(rawSettings(), mine))
    }

    /**
     * Adds a channel the engine has not heard of, in [mode]. A channel it
     * already has keeps its own mode: the owner's choice is never overwritten.
     */
    suspend fun ensureChannel(id: Long, name: String, mode: String, setup: JsonObject? = null): Boolean {
        val base = json.encodeToJsonElement(SignalChannel.serializer(), SignalChannel(id = id, name = name, mode = mode)).jsonObject
        // The recommended setup first, then this phone's id, name and mode over it.
        val channel = JsonObject((setup ?: JsonObject(emptyMap())) + base.filterKeys { it in setOf("id", "name", "mode") })
        val current = rawSettings()
        val added = SettingsJson.addChannel(current, channel)
        if (added == current) return false
        putRaw(added)
        return true
    }

    /**
     * Takes these channels off the engine, read from its live settings and
     * written straight back. Their waiting signals are not touched: the
     * engine keeps a pending signal whatever its channel, so the caller
     * declines those itself.
     */
    suspend fun removeChannels(ids: Set<Long>) {
        if (ids.isEmpty()) return
        val current = rawSettings()
        val removed = SettingsJson.removeChannels(current, ids)
        if (removed != current) putRaw(removed)
    }

    /**
     * Which engine this is, for the records of setups put on its channels:
     * the phone's own engine is one engine whatever port it started on.
     */
    val engineKey: String
        get() = baseUrl.trimEnd('/').let { u -> if ("//127.0.0.1:" in u || "//localhost:" in u) "phone" else u }

    /**
     * The brand's current recommended setups onto the channels this engine
     * already has ([SetupAdoption.decide]): a channel still on the last one
     * this phone put there takes the new one, its mode untouched; one the
     * owner has changed is left and comes back as an offer, by channel id.
     * One channel the engine refuses does not stop the rest.
     *
     * Each channel is decided on the settings as the engine has them at that
     * moment and written straight back, never from a copy read earlier: a
     * stale copy would put back a mode the owner changed in between.
     */
    suspend fun adoptSetups(recommended: Map<Long, JsonObject>, records: SetupLedger): Map<Long, SetupStep.Offer> {
        val offers = mutableMapOf<Long, SetupStep.Offer>()
        // How each channel is read comes first, whatever the owner has changed.
        runCatching { putReading(recommended) }
        for ((id, setup) in recommended) {
            val settings = runCatching { rawSettings() }.getOrNull() ?: break
            when (val step = SetupAdoption.decide(settings, id, setup, records.applied(engineKey, id), records.dismissed(engineKey, id))) {
                is SetupStep.Adopt -> runCatching { putRaw(step.settings) }.onSuccess { records.remember(engineKey, id, step.applied) }
                is SetupStep.Remember -> records.remember(engineKey, id, step.applied)
                is SetupStep.Offer -> offers[id] = step
                SetupStep.Unchanged -> {}
            }
        }
        return offers
    }

    /** Channels whose reader this client has already made sure of on its engine. */
    internal val readersDone: MutableSet<Long> = java.util.concurrent.ConcurrentHashMap.newKeySet()

    /** Each of these channels read the way the hub says ([SetupAdoption.reading]); written only when something was wrong. */
    suspend fun putReading(recommended: Map<Long, JsonObject>) {
        SetupAdoption.reading(rawSettings(), recommended)?.let { putRaw(it) }
    }

    /** An offered setup taken by the owner: on the channel, its mode unchanged, and remembered as applied. */
    suspend fun acceptSetup(id: Long, offer: SetupStep.Offer, records: SetupLedger): CoreSettings =
        applySetup(id, offer.setup).also { records.remember(engineKey, id, AppliedSetup(offer.hash, offer.setup)) }

    /** A channel message for the engine to read, as the desk's watcher sends one. */
    suspend fun inbound(message: JsonObject): String = post("/signals/inbound", message.toString())

    suspend fun addTelegramChannel(chat: TelegramChat): CoreSettings {
        val channel = json.encodeToJsonElement(SignalChannel.serializer(), SignalChannel(id = chat.id, name = chat.title, mode = "off")).jsonObject
        val current = rawSettings()
        val added = SettingsJson.addChannel(current, channel)
        return if (added == current) json.decodeFromJsonElement(CoreSettings.serializer(), current) else putRaw(added)
    }

    /** The settings document as the engine sent it, every key included. */
    private suspend fun rawSettings(): JsonObject = json.parseToJsonElement(get("/settings")).jsonObject

    private suspend fun putRaw(settings: JsonObject): CoreSettings =
        json.decodeFromString(CoreSettings.serializer(), put("/settings", settings.toString()))

    /** Raw settings JSON for per-account 2-way cloud sync (secrets are stripped before upload). */
    suspend fun rawSettingsJson(): JsonObject = rawSettings()

    /** Apply a merged settings JSON document from per-account 2-way cloud sync. */
    suspend fun putRawSettingsJson(settings: JsonObject): CoreSettings = putRaw(settings)

    /** Raw rulebook JSON for per-account 2-way cloud sync. */
    suspend fun rawRulebookJson(): JsonObject = json.parseToJsonElement(get("/rulebook")).jsonObject

    /** One channel's take-profit plan and entry rules, as the engine holds them now. */
    suspend fun channelRules(id: Long): ChannelRules? =
        ChannelRules.from(rawSettings(), id)

    /**
     * Save one channel's trading rules. The settings are read and written as
     * raw JSON with only this channel's rule keys changed, so nothing the app
     * does not model — another channel's exit policy, the auto-cull — is lost
     * on the way through. A refused plan comes back as the engine's reason.
     */
    suspend fun saveChannelRules(rules: ChannelRules): ChannelRules {
        val saved = json.parseToJsonElement(put("/settings", ChannelRules.merge(rawSettings(), rules).toString())).jsonObject
        return ChannelRules.from(saved, rules.id) ?: rules
    }

    /** Off, notify or auto, for one channel. */
    /** One channel onto the brand's setup, its mode unchanged. */
    suspend fun applySetup(id: Long, setup: JsonObject): CoreSettings =
        putRaw(SettingsJson.applySetup(rawSettings(), id, setup))

    suspend fun setChannelMode(id: Long, mode: String): CoreSettings =
        putRaw(SettingsJson.channelMode(rawSettings(), id, mode))

    /** Who each channel on this engine follows, by channel id ([TraderFollow.state]). */
    suspend fun channelFollows(): Map<Long, ChannelFollow> {
        val settings = rawSettings()
        return SettingsJson.channels(settings).mapNotNull { SettingsJson.idOf(it) }.associateWith { TraderFollow.state(settings, it) }
    }

    /**
     * Which traders of one channel it follows, read from the live settings
     * and written straight back with only `sources` changed. An engine built
     * before traders existed drops the key; that comes back as an error
     * rather than a switch that claims to have done something.
     */
    suspend fun setChannelSources(id: Long, sources: List<String>): ChannelFollow {
        val saved = json.parseToJsonElement(put("/settings", SettingsJson.channelFollow(rawSettings(), id, sources = sources).toString())).jsonObject
        val state = TraderFollow.state(saved, id)
        if (!TraderFollow.kept(state, sources)) throw IllegalStateException("This engine cannot follow single traders in a channel yet. Update it, then try again.")
        return state
    }

    /**
     * One trader's own rules on a channel where several post ([rules] null
     * takes them off, as does a form left all on the channel's), read from
     * the live settings and written straight back with only
     * `source_rules.<source>` changed. Built over the trader's object as it
     * is, so a key this app does not know stays. An engine built before
     * trader rules existed drops the key; that comes back as an error rather
     * than a save that claims to have done something.
     */
    suspend fun setChannelSourceRules(id: Long, source: String, rules: SourceRules?): SourceRules? {
        val current = rawSettings()
        val sent = rules?.takeUnless { it.isEmpty }?.let { SourceRules.writeOver(SourceRules.rawFor(current, id, source), it) }
        val saved = json.parseToJsonElement(put("/settings", SettingsJson.channelSourceRules(current, id, source, sent).toString())).jsonObject
        val back = SourceRules.rawFor(saved, id, source)
        if (sent != null && (back == null || !SetupAdoption.holds(back, sent))) {
            throw IllegalStateException("This engine cannot keep a trader's rules yet. Update it, then try again.")
        }
        return SourceRules.read(back)
    }

    suspend fun postLabel(l: CoreLabel): CoreLabel =
        json.decodeFromString(CoreLabel.serializer(), post("/labels", json.encodeToString(CoreLabel.serializer(), l)))

    suspend fun trainRanker(): Ranker = json.decodeFromString(Ranker.serializer(), post("/ranker/train"))

    /** Replay a strategy over stored bars, from [money]'s start balance (null: the engine's 10,000, not compounding). */
    suspend fun backtest(id: String, symbol: String = "", bars: Int = 1500, money: BacktestMoneySettings? = null): Backtest =
        json.decodeFromString(Backtest.serializer(), post("/strategies/$id/backtest?symbol=${component(symbol)}&bars=$bars", BacktestRequests.backtestBody(money)))

    /**
     * Walk-forward test a strategy on its stored candles; the engine saves the
     * evidence on the strategy. It takes a minute or two, so it waits longer than a write.
     */
    suspend fun walkForward(id: String): WalkForward = withContext(Dispatchers.IO) {
        engineOnly()
        checkWriteAccount()
        val slow = writeClient.newBuilder().readTimeout(300, TimeUnit.SECONDS).callTimeout(310, TimeUnit.SECONDS).build()
        slow.newCall(req("/strategies/$id/walkforward").post("{}".toRequestBody(jsonType)).build()).execute().use { r ->
            val body = r.body?.string().orEmpty()
            if (!r.isSuccessful) fail(r.code, body)
            json.decodeFromString(WalkForward.serializer(), body)
        }
    }

    /** A POST that may take minutes (several replays), so it waits longer than a write. */
    private suspend fun slowPost(path: String, payload: String): String = withContext(Dispatchers.IO) {
        engineOnly()
        checkWriteAccount()
        val slow = writeClient.newBuilder().readTimeout(300, TimeUnit.SECONDS).callTimeout(310, TimeUnit.SECONDS).build()
        slow.newCall(req(path).post(payload.toRequestBody(jsonType)).build()).execute().use { r ->
            val body = r.body?.string().orEmpty()
            if (!r.isSuccessful) fail(r.code, body)
            body
        }
    }

    /**
     * Split by session: one copy of the strategy for each session it trades
     * in, each off and listed under it. The engine refuses a copy, or a
     * strategy that already has copies.
     */
    suspend fun splitStrategy(id: String): SplitResult =
        json.decodeFromString(SplitResult.serializer(), post("/strategies/$id/split", "{}"))

    /** A split strategy's session copies replayed together on one account ([id]: the original or any copy). */
    suspend fun groupBacktest(id: String, symbol: String = "", bars: Int = 1500, money: BacktestMoneySettings? = null): GroupBacktest =
        json.decodeFromString(GroupBacktest.serializer(),
            slowPost("/strategies/$id/group_backtest?symbol=${component(symbol)}&bars=$bars", BacktestRequests.backtestBody(money)))

    /** The settings the grid can vary for [st], each with suggested values. */
    suspend fun sweepChoices(st: Strategy, symbol: String = ""): List<SweepChoice> =
        json.decodeFromString(ListSerializer(SweepChoice.serializer()),
            post("/strategies/sweep/choices", json.encodeToString(StrategyRequest.serializer(), StrategyRequest(st, symbol))))

    /** Try a range of settings: every pair of [x] and [y]'s values replayed on the same candles. */
    suspend fun sweep(st: Strategy, symbol: String, x: SweepAxis, y: SweepAxis, bars: Int = 1500, money: BacktestMoneySettings? = null): Sweep {
        val body = SweepRequest(st, symbol, bars, x, y, startBalance = money?.startBalance ?: 0.0, compounding = money?.compounding ?: false)
        return json.decodeFromString(Sweep.serializer(), slowPost("/strategies/sweep", json.encodeToString(SweepRequest.serializer(), body)))
    }

    /** The ready-made strategies, each with what it did on every market we trade. */
    suspend fun strategyLibrary(): StrategyLibrary =
        json.decodeFromString(StrategyLibrary.serializer(), get("/strategies/library"))

    /** Curated per-market strategy packs from gd-core (shared by Android, Web, Desktop). */
    suspend fun strategyPacks(symbol: String? = null): PacksResponse {
        val q = symbol?.takeIf { it.isNotBlank() }?.let { "?symbol=${java.net.URLEncoder.encode(it, "UTF-8")}" }.orEmpty()
        return json.decodeFromString(PacksResponse.serializer(), get("/strategies/packs$q"))
    }

    /** AI multi-candidate strategy discovery + live broker backtest ranking in gd-core. */
    suspend fun discoverStrategies(
        prompt: String,
        symbol: String,
        timeframe: String,
        style: String = "auto",
        riskPct: Double = 0.5,
        ai: com.golddesk.mobile.engine.AiProviderSettings? = null,
    ): DiscoverResponse {
        val body = buildJsonObject {
            put("prompt", prompt)
            put("symbol", symbol)
            put("timeframe", timeframe)
            put("style", style)
            put("risk_pct", riskPct)
            if (ai != null && ai.isExternal()) {
                put("ai", buildJsonObject {
                    put("provider", ai.provider)
                    put("model", ai.resolvedModel())
                    put("base_url", ai.baseUrl)
                    put("api_key", ai.apiKey)
                })
            }
        }
        return json.decodeFromString(DiscoverResponse.serializer(), post("/ai/strategy/discover", body.toString()))
    }

    /** A strategy replayed without saving it. */
    suspend fun testStrategy(st: Strategy, symbol: String = "", bars: Int = 1500, money: BacktestMoneySettings? = null): Backtest =
        json.decodeFromString(Backtest.serializer(), post("/strategies/test", BacktestRequests.testBody(st, symbol, bars, money)))

    /** Whether the engine would accept [st]; the problem in plain words when not. */
    suspend fun checkStrategy(st: Strategy): StrategyCheck =
        json.decodeFromString(StrategyCheck.serializer(), post("/strategies/check", json.encodeToString(Strategy.serializer(), st)))

    /** A strategy written in English, read by the engine; saves nothing. An older engine answers 404. */
    suspend fun readStrategy(text: String): com.golddesk.mobile.ui.StrategyReading =
        json.decodeFromString(com.golddesk.mobile.ui.StrategyReading.serializer(), post("/strategies/read", buildJsonObject { put("text", text) }.toString()))

    /** A TradingView strategy converted by the engine where it can; saves nothing. An older engine answers 404. */
    suspend fun importPine(source: String): com.golddesk.mobile.ui.PineConversion =
        json.decodeFromString(com.golddesk.mobile.ui.PineConversion.serializer(), post("/strategies/import-pine", buildJsonObject { put("source", source) }.toString()))

    /** Variations of [st] chosen on the first half of the candles and judged on the second. */
    suspend fun optimiseStrategy(st: Strategy, symbol: String = "", bars: Int = 2000): Optimised =
        json.decodeFromString(Optimised.serializer(), post("/strategies/optimise", json.encodeToString(StrategyRequest.serializer(), StrategyRequest(st, symbol, bars))))

    /** The reports this engine has collected, oldest first. */
    suspend fun logs(limit: Int = 100): List<ClientLog> =
        json.decodeFromString(ListSerializer(ClientLog.serializer()), get("/log?limit=$limit"))

    /** Per-strategy results over the last [days] of broker history. */
    suspend fun strategyStats(days: Int = 30): List<StrategyStats> =
        json.decodeFromString(ListSerializer(StrategyStats.serializer()), get("/strategies/stats?days=$days"))

    /** What build the engine is offering, for over-the-air updates. */
    suspend fun appLatest(): AppRelease = json.decodeFromString(AppRelease.serializer(), get("/app/latest"))

    /** Stream a file from the engine straight to disk (the APK is tens of MB). */
    suspend fun download(path: String, into: java.io.File): Unit = withContext(Dispatchers.IO) {
        engineOnly()
        streamClient.newCall(req(path).get().build()).execute().use { resp ->
            if (!resp.isSuccessful) fail(resp.code, resp.body?.string().orEmpty())
            val body = resp.body ?: error("empty response")
            into.outputStream().use { out -> body.byteStream().copyTo(out) }
        }
    }

    /** Send one client report (crash, error) to the engine for the desk to read. */
    suspend fun log(entry: JsonObject) { post("/log", entry.toString()) }

    suspend fun scheduledBreakeven(ticket: Long): JsonObject =
        json.parseToJsonElement(get("/positions/$ticket/breakeven")).jsonObject

    suspend fun setTrailing(ticket: Long, enabled: Boolean): JsonObject =
        json.parseToJsonElement(post("/positions/$ticket/trailing", "{\"enabled\":$enabled}")).jsonObject

    /** This position's own trailing, if it has one, and whether its channel's brand has locked trailing. */
    /** One position's take-partial points (gd-core partials.rs), or null when it has none. */
    /** [pending]: a pending order's points, which apply once it fills (`/orders/:ticket/partials`). */
    suspend fun tradePartials(ticket: Long, pending: Boolean = false): PartialPlan? =
        get(partialsPath(ticket, pending)).takeIf { it.trim() != "null" }?.let { json.decodeFromString(PartialPlan.serializer(), it) }
    suspend fun putTradePartials(ticket: Long, request: PartialPointsRequest, pending: Boolean = false): PartialPlan =
        json.decodeFromString(PartialPlan.serializer(), put(partialsPath(ticket, pending), json.encodeToString(PartialPointsRequest.serializer(), request)))
    suspend fun clearTradePartials(ticket: Long, pending: Boolean = false) { delete(partialsPath(ticket, pending)) }
    private fun partialsPath(ticket: Long, pending: Boolean) = (if (pending) "/orders/" else "/positions/") + "$ticket/partials"

    suspend fun tradeTrailing(ticket: Long): TradeTrailingStatus =
        json.decodeFromString(TradeTrailingStatus.serializer(), get("/positions/$ticket/trailing"))

    /** Give this position its own trailing (or, with enabled=false, none at all). Refused when its channel is locked. */
    suspend fun setTradeTrailing(ticket: Long, t: TradeTrailing): TradeTrailingStatus =
        json.decodeFromString(TradeTrailingStatus.serializer(), put("/positions/$ticket/trailing", json.encodeToString(TradeTrailing.serializer(), t)))

    /** Drop this position's own trailing: the general and channel trailing apply to it again. */
    suspend fun clearTradeTrailing(ticket: Long): TradeTrailingStatus {
        checkWriteAccount()
        return json.decodeFromString(TradeTrailingStatus.serializer(), delete("/positions/$ticket/trailing"))
    }

    /** Smart Reversal Protection status (effective rule + override) for one open position. */
    suspend fun tradeReversalGuard(ticket: Long): TradeReversalGuardStatus =
        json.decodeFromString(TradeReversalGuardStatus.serializer(), get("/positions/$ticket/reversal-guard"))

    /** Toggle or customize Smart Reversal Protection for one open trade live. */
    suspend fun setTradeReversalGuard(ticket: Long, rule: ReversalGuardRule): TradeReversalGuardStatus =
        json.decodeFromString(
            TradeReversalGuardStatus.serializer(),
            put("/positions/$ticket/reversal-guard", json.encodeToString(ReversalGuardRule.serializer(), rule)),
        )

    /** Remove this trade's override so it inherits its strategy, channel, or account default. */
    suspend fun clearTradeReversalGuard(ticket: Long): TradeReversalGuardStatus =
        json.decodeFromString(TradeReversalGuardStatus.serializer(), delete("/positions/$ticket/reversal-guard"))

    /** Every account protection, as the engine holds it now. */
    suspend fun protections(): Protections = ProtectionsJson.read(rawSettings())

    /**
     * Save the protections. Read and written on the raw settings document with
     * only the protection keys changed, so nothing the app does not model is lost.
     */
    suspend fun saveProtections(p: Protections): Protections {
        val saved = json.parseToJsonElement(put("/settings", ProtectionsJson.write(rawSettings(), p).toString())).jsonObject
        return ProtectionsJson.read(saved)
    }

    /**
     * The brand's trailing policy onto the engine's channels: [allowed] by
     * channel id. Read from the live settings and written once, only when a
     * channel's `trailing_allowed` actually differs.
     */
    suspend fun syncChannelTrailing(allowed: Map<Long, Boolean>): Boolean {
        if (allowed.isEmpty()) return false
        val current = rawSettings()
        val next = allowed.entries.fold(current) { s, (id, on) -> SettingsJson.channelTrailing(s, id, on) }
        if (next === current) return false
        putRaw(next)
        return true
    }

    /**
     * `/events` as a cold Flow. Cancelling the collector closes the stream; the
     * caller re-collects to reconnect. The first event is always a snapshot.
     */
    fun events(): Flow<CoreEvent> = desk?.events() ?: flow {
        val resp = streamClient.newCall(req("/events").get().build()).execute()
        if (!resp.isSuccessful) fail(resp.code, resp.body?.string().orEmpty())
        resp.body?.source()?.use { source ->
            var eventName = ""
            while (!source.exhausted()) {
                val line = source.readUtf8Line() ?: break
                val parsed = parseSseLine(line, eventName)
                eventName = parsed.first
                parsed.second?.let { emit(it) }
                if (line.isEmpty()) eventName = ""
            }
        }
    }.flowOn(Dispatchers.IO)

    companion object {
        /**
         * Feed one SSE line; returns the (possibly updated) pending event name
         * and an event when the line carried its data. Pure, so it is unit-tested.
         */
        fun parseSseLine(line: String, pendingName: String, json: Json = Json { ignoreUnknownKeys = true }): Pair<String, CoreEvent?> {
            if (line.startsWith("event:")) return line.removePrefix("event:").trim() to null
            if (line.startsWith("data:")) {
                val payload = line.removePrefix("data:").trim()
                if (payload.isEmpty()) return pendingName to null
                val obj = runCatching { json.parseToJsonElement(payload).jsonObject }.getOrNull() ?: return pendingName to null
                val type = pendingName.ifBlank { (obj["type"] as? JsonPrimitive)?.content.orEmpty() }
                return pendingName to CoreEvent(type, obj)
            }
            return pendingName to null
        }
    }
}

/** Builders for the core's tagged command JSON. */
object CoreCommands {
    /** A new order with no stop. A stop-limit order always needs one. */
    fun withoutStop(command: JsonObject): Boolean =
        (command["sl"] as? JsonPrimitive)?.doubleOrNull == 0.0 &&
            (command["kind"] as? JsonPrimitive)?.contentOrNull?.endsWith("stop_limit") != true

    fun market(symbol: String, buy: Boolean, volume: Double, sl: Double, tp: Double, comment: String = "") = buildJsonObject {
        put("type", "market"); put("symbol", symbol); put("side", if (buy) "buy" else "sell")
        put("volume", volume); put("sl", sl); put("tp", tp); put("comment", comment)
    }

    /**
     * A pending order. For a stop-limit, [price] is the stop that arms it and
     * [stopLimit] the limit price placed when it does. [expiry] is unix seconds;
     * 0 means good till cancelled.
     */
    fun pending(
        symbol: String, kind: String, volume: Double, price: Double, sl: Double, tp: Double,
        stopLimit: Double = 0.0, expiry: Long = 0, comment: String = "",
    ) = buildJsonObject {
        put("type", "pending"); put("symbol", symbol); put("kind", kind); put("volume", volume)
        put("price", price); put("sl", sl); put("tp", tp)
        put("stop_limit", stopLimit); put("expiry", expiry); put("comment", comment)
    }

    fun modifyPosition(ticket: Long, sl: Double, tp: Double) = buildJsonObject {
        put("type", "modify_position"); put("ticket", ticket); put("sl", sl); put("tp", tp)
    }

    fun modifyOrder(ticket: Long, price: Double, sl: Double, tp: Double) = buildJsonObject {
        put("type", "modify_order"); put("ticket", ticket); put("price", price); put("sl", sl); put("tp", tp)
    }

    fun close(ticket: Long, volume: Double? = null) = buildJsonObject {
        put("type", "close_position"); put("ticket", ticket); if (volume != null) put("volume", volume)
    }

    fun cancel(ticket: Long) = buildJsonObject { put("type", "cancel_order"); put("ticket", ticket) }
}
