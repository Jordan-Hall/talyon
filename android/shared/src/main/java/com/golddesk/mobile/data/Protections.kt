package com.golddesk.mobile.data

import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull

// ---- per-trade trailing ------------------------------------------------------

/** When one trade's trail starts: "pips" in profit, or "r" multiples of its initial risk (needs a stop). */
@Serializable
data class TrailStart(val unit: String = "pips", val value: Double = 30.0)

/**
 * Live 5-mode trailing algorithm (`fixed_pips`, `atr_multiple`, `candle_high_low`,
 * `structure_swing`, `step_ratchet`) matching `gd-core::rules::trailing::TradeTrailMode`.
 */
@Serializable
data class TradeTrailModeDto(
    val kind: String = "fixed_pips",
    val period: Int? = null,
    val multiplier: Double? = null,
    @SerialName("lookback_bars") val lookbackBars: Int? = null,
    @SerialName("pivot_len") val pivotLen: Int? = null,
    @SerialName("buffer_pips") val bufferPips: Double? = null,
    @SerialName("step_r") val stepR: Double? = null,
    @SerialName("lock_r") val lockR: Double? = null,
) {
    fun label(): String = when (kind) {
        "atr_multiple" -> "ATR ×${multiplier ?: 1.5}"
        "candle_high_low" -> "Candle H/L (${lookbackBars ?: 3})"
        "structure_swing" -> "Swing (${pivotLen ?: 2})"
        "step_ratchet" -> "Step ${stepR ?: 1.0}R"
        else -> "Fixed pips"
    }
}

/**
 * One position's own trailing stop, kept by the engine per ticket.
 * [enabled] false means "never trail this position".
 */
@OptIn(ExperimentalSerializationApi::class)
@Serializable
data class TradeTrailing(
    val enabled: Boolean = true,
    val start: TrailStart = TrailStart(),
    @SerialName("distance_pips") val distancePips: Double = 20.0,
    @SerialName("step_pips") val stepPips: Double = 5.0,
    @EncodeDefault(EncodeDefault.Mode.NEVER) val mode: TradeTrailModeDto? = null,
)

/**
 * What the engine holds for one position: its own trailing, or null when the
 * general and channel trailing apply. [lockedChannel] is set when the trade came
 * from a channel whose brand turned trailing off; nothing may then be changed.
 */
@Serializable
data class TradeTrailingStatus(
    val ticket: Long = 0,
    val override: TradeTrailing? = null,
    @SerialName("locked_channel") val lockedChannel: String? = null,
)

/** The sentence shown wherever trailing is switched off by a brand for one channel. */
object TrailingLock {
    fun message(brand: String, channel: String) = "$brand has turned trailing off for $channel"
}

// ---- account protections -------------------------------------------------------

/**
 * Every account protection the engine has, in one place, each one a switch.
 * Defaults are the engine's: nothing protective is on until the owner turns it on.
 * Not an engine wire type: read and written through [ProtectionsJson], which
 * touches only these keys in the settings document.
 */
@Serializable
data class Protections(
    /** Most open risk at once, % of equity; 0 is off. */
    val accountRiskCapPct: Double = 0.0,
    /** Most risk on one currency, % of equity; 0 = off. */
    val currencyExposureCapPct: Double = 0.0,
    /** Largest total position as a multiple of equity; 0 = off. */
    val accountMaxLeverage: Double = 0.0,
    /** Hard cash cap on any single trade's stop-loss risk in account currency; 0 is off. */
    val maxTradeRiskCash: Double = 0.0,
    /** The same cap as a % of equity; 0 is off. */
    val maxTradeRiskPct: Double = 0.0,
    /** No new signal or strategy entries once the day is down this %; 0 is off. */
    val signalDailyLossPct: Double = 0.0,
    /** False: an entry against an open trade on the same symbol is refused, or waits for you. */
    val allowHedging: Boolean = false,
    /** True: never hold a buy and a sell on one symbol. */
    val forbidHedging: Boolean = false,
    /** A signal at the broker's minimum lot may exceed the risk cap. */
    val signalsIgnoreRiskCap: Boolean = true,
    /** False: a signal's layers are trimmed to its risk budget. */
    val signalsKeepAllLayers: Boolean = true,
    /** Always on: no entry on a price older than this. 5000..300000. */
    val maxQuoteAgeMs: Long = 60_000,
    val dailyTargetEnabled: Boolean = false,
    val dailyTargetPct: Double = 2.0,
    /** Close all when in profit (close_in_profit). Off by default. */
    val closeInProfitEnabled: Boolean = false,
    /** Account currency; 0 = unused. */
    val closeInProfitCash: Double = 0.0,
    /** % of equity; 0 = unused. */
    val closeInProfitPct: Double = 0.0,
    val newsBlackoutEnabled: Boolean = false,
    val newsMinutesBefore: Int = 15,
    val newsMinutesAfter: Int = 10,
    /** Strategies without out-of-sample proof do not auto-trade (admission.require_walkforward). */
    val qualityGateEnabled: Boolean = false,
    /** Losing channels are taken off Auto from their record. */
    val autoCullEnabled: Boolean = false,
    /** A strategy whose live results fall below its backtest is switched to Alert (drift_monitor.enabled). */
    val driftMonitorEnabled: Boolean = false,
) {
    companion object {
        const val MIN_QUOTE_AGE_MS = 5_000L
        const val MAX_QUOTE_AGE_MS = 300_000L
    }
}

/**
 * [Protections] read out of, and written into, the engine's raw settings
 * document. Only these keys change; everything else, including the other keys
 * of `daily_target`, `close_in_profit`, `news_blackout`, `admission`, `auto_cull` and `drift_monitor`, is passed
 * through as it came.
 */
object ProtectionsJson {
    fun read(settings: JsonObject): Protections {
        val d = Protections()
        val target = settings["daily_target"] as? JsonObject
        val news = settings["news_blackout"] as? JsonObject
        val cip = settings["close_in_profit"] as? JsonObject
        val admission = settings["admission"] as? JsonObject
        val cull = settings["auto_cull"] as? JsonObject
        val drift = settings["drift_monitor"] as? JsonObject
        return Protections(
            accountRiskCapPct = num(settings["account_risk_cap_pct"]) ?: d.accountRiskCapPct,
            currencyExposureCapPct = num(settings["currency_exposure_cap_pct"]) ?: d.currencyExposureCapPct,
            accountMaxLeverage = num(settings["account_max_leverage"]) ?: d.accountMaxLeverage,
            maxTradeRiskCash = num(settings["max_trade_risk_cash"]) ?: d.maxTradeRiskCash,
            maxTradeRiskPct = num(settings["max_trade_risk_pct"]) ?: d.maxTradeRiskPct,
            signalDailyLossPct = num(settings["signal_daily_loss_pct"]) ?: d.signalDailyLossPct,
            allowHedging = bool(settings["allow_hedging"]) ?: d.allowHedging,
            forbidHedging = bool(settings["forbid_hedging"]) ?: d.forbidHedging,
            signalsIgnoreRiskCap = bool(settings["signals_ignore_risk_cap"]) ?: d.signalsIgnoreRiskCap,
            signalsKeepAllLayers = bool(settings["signals_keep_all_layers"]) ?: d.signalsKeepAllLayers,
            maxQuoteAgeMs = whole(settings["max_quote_age_ms"]) ?: d.maxQuoteAgeMs,
            dailyTargetEnabled = bool(target?.get("enabled")) ?: d.dailyTargetEnabled,
            dailyTargetPct = num(target?.get("target_pct")) ?: d.dailyTargetPct,
            closeInProfitEnabled = bool(cip?.get("enabled")) ?: d.closeInProfitEnabled,
            closeInProfitCash = num(cip?.get("target_cash")) ?: d.closeInProfitCash,
            closeInProfitPct = num(cip?.get("target_pct")) ?: d.closeInProfitPct,
            newsBlackoutEnabled = bool(news?.get("enabled")) ?: d.newsBlackoutEnabled,
            newsMinutesBefore = whole(news?.get("minutes_before"))?.toInt() ?: d.newsMinutesBefore,
            newsMinutesAfter = whole(news?.get("minutes_after"))?.toInt() ?: d.newsMinutesAfter,
            qualityGateEnabled = bool(admission?.get("require_walkforward")) ?: d.qualityGateEnabled,
            autoCullEnabled = bool(cull?.get("enabled")) ?: d.autoCullEnabled,
            driftMonitorEnabled = bool(drift?.get("enabled")) ?: d.driftMonitorEnabled,
        )
    }

    /** [settings] with [p] written into it; integers stay integers, as the engine requires. */
    fun write(settings: JsonObject, p: Protections): JsonObject {
        val out = settings.toMutableMap()
        out["account_risk_cap_pct"] = JsonPrimitive(p.accountRiskCapPct.coerceIn(0.0, 100.0))
        out["currency_exposure_cap_pct"] = JsonPrimitive(p.currencyExposureCapPct.coerceIn(0.0, 100.0))
        out["account_max_leverage"] = JsonPrimitive(p.accountMaxLeverage.coerceIn(0.0, 500.0))
        out["max_trade_risk_cash"] = JsonPrimitive(p.maxTradeRiskCash.coerceAtLeast(0.0))
        out["max_trade_risk_pct"] = JsonPrimitive(p.maxTradeRiskPct.coerceIn(0.0, 100.0))
        out["signal_daily_loss_pct"] = JsonPrimitive(p.signalDailyLossPct.coerceIn(0.0, 100.0))
        out["allow_hedging"] = JsonPrimitive(p.allowHedging)
        out["forbid_hedging"] = JsonPrimitive(p.forbidHedging)
        out["signals_ignore_risk_cap"] = JsonPrimitive(p.signalsIgnoreRiskCap)
        out["signals_keep_all_layers"] = JsonPrimitive(p.signalsKeepAllLayers)
        out["max_quote_age_ms"] = JsonPrimitive(p.maxQuoteAgeMs.coerceIn(Protections.MIN_QUOTE_AGE_MS, Protections.MAX_QUOTE_AGE_MS))
        out["daily_target"] = merged(settings["daily_target"], "enabled" to JsonPrimitive(p.dailyTargetEnabled), "target_pct" to JsonPrimitive(p.dailyTargetPct))
        out["close_in_profit"] = merged(settings["close_in_profit"],
            "enabled" to JsonPrimitive(p.closeInProfitEnabled),
            "target_cash" to JsonPrimitive(p.closeInProfitCash.coerceAtLeast(0.0)),
            "target_pct" to JsonPrimitive(p.closeInProfitPct.coerceIn(0.0, 100.0)))
        out["news_blackout"] = merged(settings["news_blackout"],
            "enabled" to JsonPrimitive(p.newsBlackoutEnabled),
            "minutes_before" to JsonPrimitive(p.newsMinutesBefore.coerceAtLeast(0)),
            "minutes_after" to JsonPrimitive(p.newsMinutesAfter.coerceAtLeast(0)))
        out["admission"] = merged(settings["admission"], "require_walkforward" to JsonPrimitive(p.qualityGateEnabled))
        out["auto_cull"] = merged(settings["auto_cull"], "enabled" to JsonPrimitive(p.autoCullEnabled))
        out["drift_monitor"] = merged(settings["drift_monitor"], "enabled" to JsonPrimitive(p.driftMonitorEnabled))
        return JsonObject(out)
    }

    private fun merged(existing: JsonElement?, vararg keys: Pair<String, JsonPrimitive>): JsonObject =
        JsonObject(((existing as? JsonObject) ?: JsonObject(emptyMap())) + keys)

    private fun num(e: JsonElement?): Double? = (e as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull
    private fun whole(e: JsonElement?): Long? = (e as? JsonPrimitive)?.takeIf { !it.isString }?.let { it.longOrNull ?: it.doubleOrNull?.toLong() }
    private fun bool(e: JsonElement?): Boolean? = (e as? JsonPrimitive)?.takeIf { !it.isString }?.booleanOrNull
}
