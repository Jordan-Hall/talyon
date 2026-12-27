package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject

// ---- Modular Rust Crate Wire Models (gd-studies, gd-alerts, gd-sizing, gd-propguard,
//      gd-orders, gd-positions, gd-copier, gd-analytics, gd-scanner, gd-exec-audit) ----

@Serializable
data class StudyLineDto(
    val name: String = "",
    val values: List<Double?> = emptyList(),
)

@Serializable
data class SessionBoxDto(
    val name: String = "",
    @SerialName("start_time") val startTime: Long = 0,
    @SerialName("end_time") val endTime: Long = 0,
    val high: Double = 0.0,
    val low: Double = 0.0,
)

@Serializable
data class StudyOutputDto(
    val id: String = "",
    val pane: String = "price",
    val lines: List<StudyLineDto> = emptyList(),
    val boxes: List<SessionBoxDto> = emptyList(),
    val flags: List<Boolean> = emptyList(),
    /** The catalogue's name for it, how each line is drawn, and its pane's levels and scale. */
    val key: String = "",
    val name: String = "",
    val roles: List<String> = emptyList(),
    val levels: List<Double> = emptyList(),
    val range: List<Double>? = null,
    val volume: Boolean = false,
)

/** One study the engine offers. */
@Serializable
data class StudyInfoDto(
    val key: String = "",
    val name: String = "",
    val about: String = "",
    val group: String = "",
    val pane: String = "price",
    val volume: Boolean = false,
    val listed: Boolean = true,
    /** Its usual settings, as the engine draws it; an older engine sends none. */
    val spec: kotlinx.serialization.json.JsonObject? = null,
)

@Serializable
data class StudyFailureDto(val index: Int = -1, val error: String = "")

@Serializable
data class ChartStudiesResponse(
    val studies: List<StudyOutputDto> = emptyList(),
    val failed: List<StudyFailureDto> = emptyList(),
)

@Serializable
data class VolumeBucketDto(
    @SerialName("price_low") val priceLow: Double = 0.0,
    @SerialName("price_high") val priceHigh: Double = 0.0,
    @SerialName("buy_volume") val buyVolume: Double = 0.0,
    @SerialName("sell_volume") val sellVolume: Double = 0.0,
)

@Serializable
data class VolumeProfileDto(
    @SerialName("from_time") val fromTime: Long = 0,
    @SerialName("to_time") val toTime: Long = 0,
    val poc: Double = 0.0,
    val vah: Double = 0.0,
    val valPrice: Double = 0.0,
    @SerialName("val") val valueAreaLow: Double = 0.0,
    @SerialName("max_bucket_volume") val maxBucketVolume: Double = 0.0,
    val buckets: List<VolumeBucketDto> = emptyList(),
)

@Serializable
data class TpoProfileDto(
    val poc: Double = 0.0,
    val vah: Double = 0.0,
    @SerialName("val") val valueAreaLow: Double = 0.0,
    @SerialName("ib_high") val ibHigh: Double = 0.0,
    @SerialName("ib_low") val ibLow: Double = 0.0,
    @SerialName("poor_high") val poorHigh: Boolean = false,
    @SerialName("poor_low") val poorLow: Boolean = false,
    @SerialName("single_prints") val singlePrints: List<Double> = emptyList(),
)

@Serializable
data class ChartProfileResponse(
    @SerialName("volume_profile") val volumeProfile: VolumeProfileDto? = null,
    @SerialName("tpo_profile") val tpoProfile: TpoProfileDto? = null,
    val cvd: List<Double?>? = null,
)

@Serializable
data class CalendarChartEventDto(
    val time: Long = 0,
    val name: String = "",
    val currency: String = "",
    val importance: String = "",
    val actual: Double? = null,
    val forecast: Double? = null,
    val previous: Double? = null,
)

@Serializable
data class PropRuleSetDto(
    val enabled: Boolean = false,
    @SerialName("preset_name") val presetName: String = "Off",
    @SerialName("initial_balance") val initialBalance: Double = 0.0,
    @SerialName("max_daily_loss_pct") val maxDailyLossPct: Double = 5.0,
    @SerialName("max_total_drawdown_pct") val maxTotalDrawdownPct: Double = 10.0,
    @SerialName("drawdown_kind") val drawdownKind: String = "static_initial",
    @SerialName("max_trade_risk_pct") val maxTradeRiskPct: Double = 1.5,
    @SerialName("max_open_risk_pct") val maxOpenRiskPct: Double = 3.0,
    @SerialName("consistency_cap_pct") val consistencyCapPct: Double = 0.0,
    @SerialName("blocked_utc_hours") val blockedUtcHours: List<Int> = emptyList(),
    @SerialName("news_blackout_minutes") val newsBlackoutMinutes: Int = 0,
    @SerialName("hard_block") val hardBlock: Boolean = true,
    /** When the firm's day starts. Null from an engine older than limits in money. */
    @SerialName("day_reset") val dayReset: String? = null,
    /** Limits in money. The percentages above are then worked out from them by the engine. */
    val custom: CustomLimitsDto? = null,
)

@Serializable
data class CustomLimitsDto(
    @SerialName("daily_loss") val dailyLoss: Double = 0.0,
    @SerialName("total_loss") val totalLoss: Double = 0.0,
    @SerialName("trail_day_end") val trailDayEnd: Boolean = false,
    @SerialName("lock_at") val lockAt: Double? = null,
    @SerialName("highest_day_end") val highestDayEnd: Double = 0.0,
)

/** How much of the profit came from the best day. A warning only: it never stops a trade. */
@Serializable
data class BestDayDto(
    val best: Double = 0.0,
    val total: Double = 0.0,
    @SerialName("share_pct") val sharePct: Double? = null,
    @SerialName("cap_pct") val capPct: Double = 0.0,
    val within: Boolean = true,
    val needed: Double = 0.0,
)

@Serializable
data class PropGuardStatusDto(
    val level: String = "off",
    @SerialName("daily_loss_used_pct") val dailyLossUsedPct: Double = 0.0,
    /** Null when that limit is off. */
    @SerialName("daily_buffer_cash") val dailyBufferCash: Double? = null,
    @SerialName("total_dd_used_pct") val totalDdUsedPct: Double = 0.0,
    @SerialName("total_buffer_cash") val totalBufferCash: Double? = null,
    @SerialName("blocked_reasons") val blockedReasons: List<String> = emptyList(),
    /** The lowest the account may go today, null with no limit set. */
    val floor: Double? = null,
    /** The engine keeps limits in money. An older one would ignore them. */
    @SerialName("custom_limits") val customLimits: Boolean = false,
)

@Serializable
data class PropPreTradeVerdictDto(
    val allowed: Boolean = true,
    val level: String = "off",
    val reasons: List<String> = emptyList(),
    /** Null when the Guardian is off, so nothing caps it. */
    @SerialName("max_safe_risk_cash") val maxSafeRiskCash: Double? = null,
)

@Serializable
data class PropGuardResponse(
    val rules: PropRuleSetDto = PropRuleSetDto(),
    val status: PropGuardStatusDto = PropGuardStatusDto(),
)

@Serializable
data class TicketPreviewDto(
    @SerialName("order_kind") val orderKind: String = "market_buy",
    val entry: Double = 0.0,
    val sl: Double = 0.0,
    @SerialName("final_tp") val finalTp: Double = 0.0,
    val volume: Double = 0.0,
    @SerialName("sl_pips") val slPips: Double = 0.0,
    @SerialName("tp_pips") val tpPips: Double = 0.0,
    @SerialName("risk_cash") val riskCash: Double = 0.0,
    @SerialName("risk_pct_equity") val riskPctEquity: Double = 0.0,
    @SerialName("reward_cash") val rewardCash: Double = 0.0,
    @SerialName("rr_ratio") val rrRatio: Double = 0.0,
    @SerialName("spread_pips") val spreadPips: Double = 0.0,
    @SerialName("spread_cost_cash") val spreadCostCash: Double = 0.0,
    @SerialName("spread_pct_of_sl") val spreadPctOfSl: Double = 0.0,
    @SerialName("margin_required") val marginRequired: Double = 0.0,
    @SerialName("free_margin_after") val freeMarginAfter: Double = 0.0,
    val warnings: List<String> = emptyList(),
)

@Serializable
data class TicketPreviewResponse(
    val preview: TicketPreviewDto = TicketPreviewDto(),
    @SerialName("prop_guard") val propGuard: PropPreTradeVerdictDto = PropPreTradeVerdictDto(),
    /** Blank when the engine did not say: a figure is then shown without one. */
    val currency: String = "",
)

@Serializable
data class SizeModeDto(
    val mode: String = "risk_pct_equity",
    val value: Double = 1.0,
)

@Serializable
data class ExecutionPresetDto(
    val id: String = "",
    val name: String = "",
    @SerialName("size_mode") val sizeMode: SizeModeDto = SizeModeDto(),
    @SerialName("default_rr") val defaultRr: Double = 2.0,
    @SerialName("auto_be_at_r") val autoBeAtR: Double? = null,
    @SerialName("partial_close_pct_at_tp1") val partialClosePctAtTp1: Double? = null,
    @SerialName("cancel_pending_if_tp1_hit") val cancelPendingIfTp1Hit: Boolean = false,
)

@Serializable
data class ZoneLegDto(
    val entry: Double = 0.0,
    val volume: Double = 0.0,
    @SerialName("risk_cash") val riskCash: Double = 0.0,
)

@Serializable
data class ExcursionRowDto(
    @SerialName("trade_id") val tradeId: String = "",
    @SerialName("mae_pips") val maePips: Double = 0.0,
    @SerialName("mfe_pips") val mfePips: Double = 0.0,
    @SerialName("mae_r") val maeR: Double = 0.0,
    @SerialName("mfe_r") val mfeR: Double = 0.0,
    @SerialName("realized_r") val realizedR: Double = 0.0,
    @SerialName("capture_pct") val capturePct: Double = 0.0,
    @SerialName("left_on_table_pips") val leftOnTablePips: Double = 0.0,
)

@Serializable
data class ExcursionSummaryDto(
    val rows: List<ExcursionRowDto> = emptyList(),
    @SerialName("avg_mae_r") val avgMaeR: Double = 0.0,
    @SerialName("avg_mfe_r") val avgMfeR: Double = 0.0,
    @SerialName("avg_capture_pct") val avgCapturePct: Double = 0.0,
    @SerialName("winners_avg_left_pips") val winnersAvgLeftPips: Double = 0.0,
)

@Serializable
data class HeatmapBucketDto(
    val key: String = "",
    val trades: Int = 0,
    val wins: Int = 0,
    @SerialName("win_rate_pct") val winRatePct: Double = 0.0,
    @SerialName("net_pnl") val netPnl: Double = 0.0,
    @SerialName("profit_factor") val profitFactor: Double = 0.0,
)

@Serializable
data class PerformanceHeatmapDto(
    @SerialName("by_session") val bySession: List<HeatmapBucketDto> = emptyList(),
    @SerialName("by_weekday") val byWeekday: List<HeatmapBucketDto> = emptyList(),
    @SerialName("by_utc_hour") val byUtcHour: List<HeatmapBucketDto> = emptyList(),
    @SerialName("losing_utc_hours") val losingUtcHours: List<Int> = emptyList(),
)

@Serializable
data class ScanCellDto(
    val symbol: String = "",
    val timeframe: String = "",
    val price: Double = 0.0,
    val bias: String = "neutral",
    val rsi: Double? = null,
    @SerialName("supertrend_bullish") val supertrendBullish: Boolean = false,
    @SerialName("squeeze_on") val squeezeOn: Boolean = false,
    val atr: Double? = null,
    val score: Int = 0,
    val summary: String = "",
)

@Serializable
data class ScannerMatrixResponse(
    val symbols: List<String> = emptyList(),
    val timeframes: List<String> = emptyList(),
    val cells: List<ScanCellDto> = emptyList(),
)

@Serializable
data class BrokerScorecardDto(
    val broker: String = "",
    val symbol: String = "",
    @SerialName("total_orders") val totalOrders: Int = 0,
    @SerialName("filled_orders") val filledOrders: Int = 0,
    /** Fills whose slippage is known. Null from an older engine. */
    @SerialName("priced_fills") val pricedFills: Int? = null,
    @SerialName("reject_rate_pct") val rejectRatePct: Double = 0.0,
    @SerialName("median_fill_ms") val medianFillMs: Double = 0.0,
    @SerialName("p95_fill_ms") val p95FillMs: Double = 0.0,
    @SerialName("avg_slippage_pips") val avgSlippagePips: Double = 0.0,
    @SerialName("total_slippage_cash") val totalSlippageCash: Double = 0.0,
    @SerialName("positive_slippage_pct") val positiveSlippagePct: Double = 0.0,
)

@Serializable
data class ExecutionQualityResponse(
    val scorecards: List<BrokerScorecardDto> = emptyList(),
    @SerialName("sample_count") val sampleCount: Int = 0,
)

@Serializable
data class SmartAlertDto(
    val id: String = "",
    val symbol: String = "",
    val timeframe: String = "M15",
    val trigger: JsonObject = JsonObject(emptyMap()),
    @SerialName("one_shot") val oneShot: Boolean = true,
    @SerialName("cooldown_ms") val cooldownMs: Long = 0,
    val note: String = "",
    val paused: Boolean = false,
)

@Serializable
data class FollowerRuleDto(
    @SerialName("account_id") val accountId: String = "",
    val enabled: Boolean = true,
    @SerialName("scale_mode") val scaleMode: JsonElement? = null,
    val invert: Boolean = false,
    @SerialName("copy_sl_tp") val copySlTp: Boolean = true,
    @SerialName("max_slippage_pips") val maxSlippagePips: Double = 15.0,
    @SerialName("symbol_overrides") val symbolOverrides: Map<String, String> = emptyMap(),
    @SerialName("prop_rules") val propRules: PropRuleSetDto = PropRuleSetDto(),
)
