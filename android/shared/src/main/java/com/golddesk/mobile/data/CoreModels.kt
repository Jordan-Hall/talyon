package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject

/**
 * Wire types for gd-core (the Rust trade-management core). Field names are the
 * core's JSON contract; every field the core may omit is defaulted so a partial
 * payload never fails to parse.
 */

@Serializable
data class CoreBar(
    val time: Long,
    val open: Double,
    val high: Double,
    val low: Double,
    val close: Double,
    val volume: Double,
)

@Serializable
data class CoreTick(
    val symbol: String = "",
    @SerialName("time_ms") val timeMs: Long = 0,
    val bid: Double = 0.0,
    val ask: Double = 0.0,
)

/**
 * The pip an instrument has whatever its broker's digits, the engine's
 * pip_by_name: one index point on SP500/NAS100/GER40, a tenth on gold (also
 * when the broker quotes three decimals), a cent on silver, a dollar on
 * Bitcoin. Null for FX and everything else, which go by digits.
 */
fun pipByName(symbol: String): Double? {
    val s = symbol.trim().uppercase().filter { it in 'A'..'Z' || it in '0'..'9' }
    return when {
        listOf("SP500", "US500", "NAS100", "US100", "USTEC", "GER40", "GER30").any { s.startsWith(it) } -> 1.0
        s.startsWith("XAU") || s.startsWith("GOLD") -> 0.1
        s.startsWith("XAG") || s.startsWith("SILVER") -> 0.01
        s.startsWith("BTC") || s.startsWith("XBT") || s.startsWith("BITCOIN") -> 1.0
        else -> null
    }
}

@Serializable
data class CoreSpec(
    val symbol: String = "",
    val digits: Int = 2,
    val point: Double = 0.01,
    @SerialName("tick_size") val tickSize: Double = 0.01,
    @SerialName("tick_value") val tickValue: Double = 1.0,
    @SerialName("volume_min") val volumeMin: Double = 0.01,
    @SerialName("volume_step") val volumeStep: Double = 0.01,
    @SerialName("volume_max") val volumeMax: Double = 100.0,
    @SerialName("contract_size") val contractSize: Double = 100.0,
    @SerialName("stops_level_points") val stopsLevelPoints: Long = 0,
    @SerialName("freeze_level_points") val freezeLevelPoints: Long = 0,
    @SerialName("margin_per_lot") val marginPerLot: Double = 0.0,
    /** A recent price, only used to choose this instrument's pip. */
    @SerialName("reference_price") val referencePrice: Double = 0.0,
) {
    /**
     * The move a trader calls a pip here. FX uses the 3/5-digit convention;
     * everything else is scaled to its own price, because ten points of
     * Bitcoin is ten cents and reported a 593-dollar move as 5,935 pips.
     */
    val pipSize: Double get() = pipByName(symbol) ?: when (digits) {
        3, 5 -> point * 10
        0, 1 -> point
        else -> if ((referencePrice.takeIf { it > 0 } ?: 1000.0) >= 10_000.0) 1.0 else point * 10
    }
    fun pipValue(volume: Double): Double = if (tickSize <= 0) 0.0 else tickValue * (pipSize / tickSize) * volume
}

@Serializable
data class CorePosition(
    val ticket: Long = 0,
    val symbol: String = "",
    val side: String = "buy",
    val volume: Double = 0.0,
    @SerialName("price_open") val priceOpen: Double = 0.0,
    val sl: Double = 0.0,
    val tp: Double = 0.0,
    val profit: Double = 0.0,
    val swap: Double = 0.0,
    val commission: Double = 0.0,
    @SerialName("time_open") val timeOpen: Long = 0,
    val comment: String = "",
    val magic: Long = 0,
) {
    val isBuy: Boolean get() = side == "buy"
    val net: Double get() = profit + swap + commission
}

@Serializable
data class CoreOrder(
    val ticket: Long = 0,
    val symbol: String = "",
    val kind: String = "buy_limit",
    val volume: Double = 0.0,
    val price: Double = 0.0,
    val sl: Double = 0.0,
    val tp: Double = 0.0,
    @SerialName("time_setup") val timeSetup: Long = 0,
    /** Limit price of a stop-limit order; 0 for every other kind. */
    @SerialName("stop_limit") val stopLimit: Double = 0.0,
    /** Unix seconds the broker cancels it at; 0 = good till cancelled. */
    val expiry: Long = 0,
    val comment: String = "",
) {
    val isBuy: Boolean get() = kind.startsWith("buy")
}

@Serializable
data class CoreDeal(
    val ticket: Long = 0,
    val order: Long = 0,
    @SerialName("position_id") val positionId: Long = 0,
    val symbol: String = "",
    val side: String = "buy",
    val entry: String = "in",
    val volume: Double = 0.0,
    val price: Double = 0.0,
    val profit: Double = 0.0,
    val swap: Double = 0.0,
    val commission: Double = 0.0,
    val time: Long = 0,
    val comment: String = "",
) {
    val net: Double get() = profit + swap + commission
}

@Serializable
data class LeaseInfo(
    @SerialName("engine_id") val engineId: String = "",
    @SerialName("acquired_ms") val acquiredMs: Long = 0,
    @SerialName("heartbeat_ms") val heartbeatMs: Long = 0,
    @SerialName("expires_ms") val expiresMs: Long = 0,
)

@Serializable
data class Capabilities(
    val ticks: Boolean = false,
    val history: Boolean = false,
    val deals: Boolean = false,
    val orders: Boolean = false,
)

@Serializable
data class EngineStatus(
    @SerialName("engine_id") val engineId: String = "",
    val armed: Boolean = false,
    val lease: LeaseInfo? = null,
    @SerialName("lease_mine") val leaseMine: Boolean = false,
    val transport: String = "",
    val capabilities: Capabilities = Capabilities(),
    @SerialName("transport_up") val transportUp: Boolean = false,
    @SerialName("broker_error") val brokerError: String? = null,
    @SerialName("stale_ms") val staleMs: Long? = null,
    val uncertain: List<String> = emptyList(),
    val version: String = "",
    /** Set for a while after the desk undid a connection switch: what happened. */
    @SerialName("transport_notice") val transportNotice: String? = null,
    /** The desk finds signals and never trades; phones trade their own accounts. */
    @SerialName("find_only") val findOnly: Boolean = false,
)

/** `/transport` on a desk: the connection it runs on and the ones it could switch to. */
@Serializable
data class DeskTransport(
    val current: String = "",
    val modes: List<DeskTransportMode> = emptyList(),
    val last: DeskTransportChoice? = null,
)

@Serializable
data class DeskTransportMode(val mode: String, val label: String = "", val ready: Boolean = false, val detail: String = "")

@Serializable
data class DeskTransportChoice(
    val mode: String = "",
    val previous: String? = null,
    @SerialName("at_ms") val atMs: Long = 0,
    val note: String = "",
)

/** The engine's own name for a desk connection mode. */
fun deskTransportMode(engineTransport: String): String = when (engineTransport) {
    "mt5-native" -> "native"
    else -> engineTransport
}

/** `/state`: the account snapshot flattened with an `engine` block. */
@Serializable
data class CoreState(
    val login: Long = 0,
    /** "demo" | "contest" | "real" | "sim" from the broker; null when unknown. */
    @SerialName("account_mode") val accountMode: String? = null,
    /** Broker clock minus UTC, in seconds; all other times here are UTC. */
    @SerialName("server_utc_offset_seconds") val serverUtcOffsetSeconds: Long? = null,
    val server: String = "",
    val currency: String = "",
    val balance: Double = 0.0,
    val equity: Double = 0.0,
    val margin: Double = 0.0,
    @SerialName("margin_free") val marginFree: Double = 0.0,
    @SerialName("margin_level") val marginLevel: Double = 0.0,
    val positions: List<CorePosition> = emptyList(),
    val orders: List<CoreOrder> = emptyList(),
    val specs: Map<String, CoreSpec> = emptyMap(),
    val quotes: Map<String, CoreTick> = emptyMap(),
    @SerialName("timestamp_ms") val timestampMs: Long = 0,
    val engine: EngineStatus = EngineStatus(),
    /** How the day stands against the daily target; null when that rule is off. */
    @SerialName("daily_target") val dailyTarget: DailyTargetState? = null,
    /** The day so far; null from an engine older than this field. */
    val today: TodayState? = null,
    /** Tickets the owner merged to act as one; the engine keeps only open ones. */
    @SerialName("trade_groups") val tradeGroups: List<List<Long>> = emptyList(),
    /** Orders that stopped half-way, for the trader to finish or cancel. */
    val unfinished: List<UnfinishedOrder> = emptyList(),
)

/** Where the day stands (gd-core engine.rs TodayState); the day is the UTC day. */
@Serializable
data class TodayState(
    @SerialName("start_equity") val startEquity: Double = 0.0,
    /** What today's percentage is measured against: [startEquity], carried over money paid in or out today. 0 from an older engine. */
    @SerialName("share_start") val shareStart: Double = 0.0,
    /** How that is known when the engine was not running at midnight: "worked out from today's closed trades". */
    @SerialName("start_note") val startNote: String = "",
    /** Equity through the day, oldest first, ending with now. */
    val equity: List<Double> = emptyList(),
    /** When each equity sample was taken (ms since the epoch); empty from older desks. */
    @SerialName("equity_ms") val equityMs: List<Long> = emptyList(),
    /** The tightest daily loss limit that is on, % of the day's start; 0 is none. */
    @SerialName("loss_limit_pct") val lossLimitPct: Double = 0.0,
    /** That limit stops every new trade; otherwise only copied and strategy trades. */
    @SerialName("loss_limit_all") val lossLimitAll: Boolean = false,
    val losses: Int = 0,
    @SerialName("loss_streak") val lossStreak: Int = 0,
    /** Each earlier day's close, oldest first, up to a year back (rebuilt from broker history, from the first deal). */
    val days: List<DayClose> = emptyList(),
) {
    /** The day's start for a percentage. */
    val forPercent: Double get() = shareStart.takeIf { it > 0 } ?: startEquity
    /** Money was paid in or out today, so an amount and a percentage no longer say the same. */
    val moneyMoved: Boolean get() = startEquity > 0 && kotlin.math.abs(forPercent - startEquity) > startEquity * 1e-6
}

/** One earlier day's last equity; [dayMs] is the start of that UTC day. */
@Serializable
data class DayClose(@SerialName("day_ms") val dayMs: Long = 0, val equity: Double = 0.0)

/** The day's progress towards the target, as the engine sees it. */
@Serializable
data class DailyTargetState(
    /** Broker trading day, YYYY-MM-DD. */
    val day: String = "",
    @SerialName("start_equity") val startEquity: Double = 0.0,
    /** Gain on the day including open profit, as a percentage of the start. */
    @SerialName("gain_pct") val gainPct: Double = 0.0,
    @SerialName("target_pct") val targetPct: Double = 0.0,
    val hit: Boolean = false,
    /** "stop" | "reduce" | "continue" */
    val mode: String = "stop",
)

@Serializable
data class BrokerResult(
    val ok: Boolean,
    val retcode: Int? = null,
    val order: Long? = null,
    val deal: Long? = null,
    val position: Long? = null,
    val price: Double? = null,
    val error: String = "",
)

@Serializable
data class ArmAck(
    @SerialName("warning_read") val warningRead: Boolean = false,
    @SerialName("real_account") val realAccount: Boolean = false,
)

// ---- settings --------------------------------------------------------------

@Serializable
data class Trigger(val unit: String = "pips", val value: Double = 20.0)

@Serializable
data class BreakevenRule(
    val enabled: Boolean = false,
    val trigger: Trigger = Trigger("pips", 20.0),
    @SerialName("lock_pips") val lockPips: Double = 0.0,
)

@Serializable
data class TrailingRule(
    val enabled: Boolean = false,
    @SerialName("activate_after") val activateAfter: Trigger = Trigger("pips", 30.0),
    @SerialName("distance_pips") val distancePips: Double = 20.0,
    @SerialName("step_pips") val stepPips: Double = 5.0,
)

@Serializable
data class LayerMode(
    val mode: String = "pips",
    @SerialName("spacing_pips") val spacingPips: Double? = null,
    @SerialName("min_gap_pips") val minGapPips: Double? = null,
    /** with_trade: add each time price is this many R beyond the last fill. */
    @SerialName("step_r") val stepR: Double? = null,
    @SerialName("max_adds") val maxAdds: Int? = null,
    /** with_trade: only once the first trade's stop is at entry or better. */
    @SerialName("require_protected") val requireProtected: Boolean? = null,
    /** with_trade: profit-locked adds; every stop goes where the whole basket still makes this many R. Null = off. */
    @SerialName("lock_r") val lockR: Double? = null,
)

@Serializable
data class LotRule(val rule: String = "same", val factor: Double? = null)

@Serializable
data class SlMode(val mode: String = "shared", val pips: Double? = null)

@Serializable
data class LayeringRule(
    val enabled: Boolean = false,
    val mode: LayerMode = LayerMode("pips", 20.0),
    val count: Int = 2,
    @SerialName("lot_rule") val lotRule: LotRule = LotRule(),
    @SerialName("sl_mode") val slMode: SlMode = SlMode(),
    @SerialName("tp_pips") val tpPips: Double? = null,
    /** "signals_and_strategies" (default — protects manual trades), "signals_only", "strategies_only", or "manual_and_auto". */
    val scope: String = "signals_and_strategies",
)

/** Bank the day once it is up by a set amount. Account-wide, not per symbol. */
@Serializable
data class DailyTargetRule(
    val enabled: Boolean = false,
    @SerialName("target_pct") val targetPct: Double = 2.0,
    /** What automatic entries do afterwards: "stop", "reduce" or "continue". */
    val mode: String = "stop",
    @SerialName("reduced_risk_pct") val reducedRiskPct: Double = 0.25,
    /** Trail distance as a percentage of price — one setting, every instrument. */
    @SerialName("trail_pct") val trailPct: Double = 0.25,
    @SerialName("step_pct") val stepPct: Double = 0.05,
    @SerialName("lock_target") val lockTarget: Boolean = true,
)

/** Close every open position in scope once together they are up by the target. Off by default. */
@Serializable
data class CloseInProfitRule(
    val enabled: Boolean = false,
    /** Account currency; 0 = unused. */
    @SerialName("target_cash") val targetCash: Double = 0.0,
    /** % of equity; 0 = unused. */
    @SerialName("target_pct") val targetPct: Double = 0.0,
    /** One symbol, or empty for every open position. */
    val symbol: String = "",
)

@Serializable
data class SymbolRules(
    val breakeven: BreakevenRule = BreakevenRule(),
    val trailing: TrailingRule = TrailingRule(),
    val layering: LayeringRule = LayeringRule(),
)

@Serializable
data class TransportConfig(val kind: String = "mt5_native", val url: String = "", val token: String = "")

@Serializable
data class MarkupConfig(
    @SerialName("swing_left") val swingLeft: Int = 3,
    @SerialName("swing_right") val swingRight: Int = 3,
    @SerialName("max_trend_lines") val maxTrendLines: Int = 6,
    @SerialName("max_levels") val maxLevels: Int = 8,
    @SerialName("level_tolerance_atr") val levelToleranceAtr: Double = 0.5,
    @SerialName("atr_period") val atrPeriod: Int = 14,
    @SerialName("max_distance_atr") val maxDistanceAtr: Double = 6.0,
    @SerialName("max_line_distance_atr") val maxLineDistanceAtr: Double = 2.5,
    @SerialName("fvg_stale_bars") val fvgStaleBars: Int = 0,
)

@Serializable
data class CoreSettings(
    val transport: TransportConfig = TransportConfig(),
    val symbols: List<String> = DefaultMarkets.LIST,
    /** Most open risk at once, % of equity; 0 is off (the engine's default). */
    @SerialName("account_risk_cap_pct") val accountRiskCapPct: Double = 0.0,
    /** No new signal entries once equity is this % below the day's start; 0 is off (the default). */
    @SerialName("signal_daily_loss_pct") val signalDailyLossPct: Double = 0.0,
    @SerialName("max_stale_ms") val maxStaleMs: Long = 5000,
    @SerialName("max_quote_age_ms") val maxQuoteAgeMs: Long = 60000,
    /** Refuse a trade that would hold a buy and a sell on one symbol at once. */
    @SerialName("forbid_hedging") val forbidHedging: Boolean = false,
    @SerialName("poll_ms") val pollMs: Long = 200,
    @SerialName("default_rules") val defaultRules: SymbolRules = SymbolRules(),
    val rules: Map<String, SymbolRules> = emptyMap(),
    @SerialName("daily_target") val dailyTarget: DailyTargetRule = DailyTargetRule(),
    @SerialName("close_in_profit") val closeInProfit: CloseInProfitRule = CloseInProfitRule(),
    @SerialName("reversal_guard") val reversalGuard: ReversalGuardRule = ReversalGuardRule(),
    @SerialName("signal_channels") val signalChannels: List<SignalChannel> = emptyList(),
    /** Let signal trades place even when they exceed the account risk cap. */
    @SerialName("signals_ignore_risk_cap") val signalsIgnoreRiskCap: Boolean = true,
    val strategies: List<Strategy> = emptyList(),
    /** Every strategy's trades run on the account's Trade management; off, each strategy's own choice holds. */
    @SerialName("strategies_use_account_management") val strategiesUseAccountManagement: Boolean = false,
    val markup: MarkupConfig = MarkupConfig(),
    /** Folder of the broker tick day files a backtest replays; empty is none. Kept so a save never drops it. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("tick_store") val tickStore: String = "",
    /** Keep the ticks the desk streams in [tickStore]. Kept so a save never drops it. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("record_ticks") val recordTicks: Boolean = false,
)

// ---- strategies: automatic entries -----------------------------------------

/** What has to happen for a strategy to take a trade. */
@Serializable
data class Entry(
    val kind: String = "structure_break",
    /** structure_break: which breaks count ("bos", "choch", "mss"). */
    val kinds: List<String> = listOf("bos", "choch"),
    /** level_bounce: how many touches the level needs already. */
    @SerialName("min_touches") val minTouches: Int = 2,
    /** trend_line_break: the ranker score a line must reach. */
    @SerialName("min_score") val minScore: Double = 0.5,
    /** Preserve native model and account policy through unrelated settings edits. */
    val model: JsonObject = JsonObject(emptyMap()),
    @SerialName("small_account") val smallAccount: JsonObject = JsonObject(emptyMap()),
    /** failed_break: which previous periods ("day", "week", "month"). */
    val periods: List<String>? = null,
    /** failed_break: "mid" or "opposite" of the previous range, when the strategy sets no target.
     *  level_cluster: "next_cluster" or "next_line". */
    val aim: String? = null,
    /** level_cluster: the previous-period lines it reads ("PDH", "PWL", "PMM"...). */
    val lines: List<String>? = null,
    /** level_cluster: lines within this many ATRs of each other are one cluster. */
    @SerialName("width_atr") val widthAtr: Double? = null,
    /** level_cluster: how many lines make a cluster. */
    @SerialName("min_lines") val minLines: Int? = null,
    /** vwap: "day" or "week", where VWAP starts again. */
    val anchor: String? = null,
    /** vwap: the band in standard deviations from VWAP (0 = VWAP itself). */
    val band: Double? = null,
    /** vwap: "pullback" (with the trend, back to VWAP) or "fade" (from a band back to VWAP). */
    val mode: String? = null,
    /** order_block: candles each side that make a swing. */
    val pivot: Int? = null,
    /** order_block: the oldest block it trades, in candles. */
    @SerialName("max_age") val maxAge: Int? = null,
    /** order_block: only price's first return to the block. */
    val fresh: Boolean? = null,
    /** double_pattern: "second_top", "break" or "retest" of the M's (or W's) middle line. */
    val way: String? = null,
    /** double_pattern: the two tops within this many ATRs of each other. */
    @SerialName("tolerance_atr") val toleranceAtr: Double? = null,
    /** double_pattern: at least this many ATRs from the tops to the middle line. */
    @SerialName("depth_atr") val depthAtr: Double? = null,
    /** double_pattern: the second top within this many candles. */
    val lookback: Int? = null,
    /** ma_cross: the fast average's length in candles. */
    val fast: Int? = null,
    /** ma_cross: "sma" (simple) or "ema" (exponential). */
    @SerialName("fast_ma") val fastMa: String? = null,
    /** ma_cross: the slow average's length, always more candles than the fast one. */
    val slow: Int? = null,
    @SerialName("slow_ma") val slowMa: String? = null,
    /** ma_cross: take the buy when fast crosses above slow, the sell when it crosses below. */
    val buy: Boolean? = null,
    val sell: Boolean? = null,
    /** pine: custom Pine Script v4/v5/v6 strategy source executed by gd-pine inside gd-core. */
    val source: String? = null,
    /** pine: optional input.* parameter overrides for the custom Pine script. */
    val inputs: JsonObject? = null,
    /** smt: correlated peer symbol (e.g. USDJPY, GBPUSD, USDCAD). */
    val peer: String? = null,
    /** smt: true for negatively correlated pairs (e.g. EURUSD or XAUUSD vs USDJPY). */
    val inverted: Boolean? = null,
    /** smt: require strict full-range engulfing confirmation (close beyond prior high/low). */
    @SerialName("require_full_engulfing") val requireFullEngulfing: Boolean? = null,
    /** smt: use 2-swing SMT invalidation stop placement. */
    @SerialName("two_swing_stop") val twoSwingStop: Boolean? = null,
    /** smt: require the SMT bar to touch an active higher-timeframe FVG (IRL). */
    @SerialName("require_htf_irl") val requireHtfIrl: Boolean? = null,
)

/**
 * Where the protective stop goes. `last_swing`, `atr`, `pips`, and the stops
 * at market structure (gd-core rules/structure_exits.rs): `swing`, `level`
 * and `structure_break`. A field the mode does not use stays null and is
 * left out; the engine fills its own defaults for any left out.
 */
@Serializable
data class StopMode(
    val mode: String = "last_swing",
    @SerialName("pad_atr") val padAtr: Double? = 0.25,
    val multiple: Double? = null,
    val pips: Double? = null,
    @SerialName("pad_pips") val padPips: Double? = null,
    /** swing, structure_break: how many candles back to look. */
    val lookback: Int? = null,
    /** level: sr, period, session, swing, fvg. */
    val kinds: List<String>? = null,
    /** Structural stops: refuse the trade when the stop is nearer or further than this many ATRs. */
    @SerialName("min_stop_atr") val minStopAtr: Double? = null,
    @SerialName("max_stop_atr") val maxStopAtr: Double? = null,
) {
    /** A stop at market structure, trusted after entry. */
    val structural: Boolean get() = mode in STRUCTURAL

    companion object {
        val STRUCTURAL = setOf("swing", "level", "structure_break")
        /** Each structural mode with the engine's defaults (structure_exits.rs). */
        fun structural(mode: String): StopMode = when (mode) {
            "level" -> StopMode("level", padAtr = 0.1, padPips = 0.0, kinds = listOf("sr", "period", "session"), minStopAtr = 0.25, maxStopAtr = 6.0)
            "structure_break" -> StopMode("structure_break", padAtr = 0.1, padPips = 0.0, lookback = 120, minStopAtr = 0.25, maxStopAtr = 6.0)
            else -> StopMode("swing", padAtr = 0.1, padPips = 0.0, lookback = 48, minStopAtr = 0.25, maxStopAtr = 6.0)
        }
    }
}

/**
 * Where the target goes (gd-core `TargetMode`): `r_multiple` {r} or
 * `next_level` {kinds, min_r, buffer_atr, buffer_pips, fallback_r}. None on
 * the strategy is `tp_r` times the stop. Fields the mode does not use stay null.
 */
@Serializable
data class TargetMode(
    val mode: String = "r_multiple",
    val r: Double? = null,
    val kinds: List<String>? = null,
    @SerialName("min_r") val minR: Double? = null,
    @SerialName("buffer_atr") val bufferAtr: Double? = null,
    @SerialName("buffer_pips") val bufferPips: Double? = null,
    /** next_level: 0 skips the trade when no level qualifies; more places the target at this many R. */
    @SerialName("fallback_r") val fallbackR: Double? = null,
) {
    companion object {
        /** The next level with the engine's defaults. */
        fun nextLevel(): TargetMode = TargetMode("next_level", kinds = listOf("sr", "period", "session", "swing"), minR = 1.0, bufferAtr = 0.1, bufferPips = 0.0, fallbackR = 0.0)
    }
}

/**
 * When the strategy may act. Either one daily window on the broker's clock
 * ([startMinute]..[endMinute] on [days]), or hours painted on a week grid in
 * UK time ([ukHours]), which replaces the window when set. See [HoursGrid].
 */
@Serializable
data class Session(
    @SerialName("start_minute") val startMinute: Int = 0,
    @SerialName("end_minute") val endMinute: Int = 0,
    /** Monday first. */
    val days: List<Boolean> = listOf(true, true, true, true, true, false, false),
    /** Seven day masks, Monday first; bit n is block n of [HoursGrid.BLOCKS]. Null keeps the broker window. */
    @SerialName("uk_hours") val ukHours: List<Int>? = null,
)

@Serializable
data class Strategy(
    val id: String = "",
    val name: String = "New strategy",
    val enabled: Boolean = false,
    val symbols: List<String> = emptyList(),
    val timeframe: String = "M15",
    val entry: Entry = Entry(),
    @SerialName("with_bias_only") val withBiasOnly: Boolean = true,
    @SerialName("risk_pct") val riskPct: Double = 0.5,
    val stop: StopMode = StopMode(),
    @SerialName("tp_r") val tpR: Double = 2.0,
    val session: Session = Session(),
    @SerialName("max_positions") val maxPositions: Int = 1,
    @SerialName("cooldown_bars") val cooldownBars: Int = 3,
    @SerialName("daily_loss_stop") val dailyLossStop: Double = 0.0,
    /** Close when an H1 close goes back through the entry after +0.25R; null is the preset's default. */
    @SerialName("exit_h1_against") val exitH1Against: Boolean? = null,
    /** Alert only (see [RunMode]): told, not placed. Read only while [enabled]. */
    val alert: Boolean = false,
    /** Skip an entry while the spread is over this many times its usual; 0 is off. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("spread_guard_k") val spreadGuardK: Double = 0.0,
    /** Skip entries around the daily rollover. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("rollover_guard") val rolloverGuard: Boolean = false,
    /** Skip entries this many minutes after the market opens; 0 is off. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("open_guard_minutes") val openGuardMinutes: Int = 0,
    /** Skip an entry after a gap bigger than this many ATR; 0 is off. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("gap_guard_atr") val gapGuardAtr: Double = 0.0,
    /** Size to this yearly volatility, %; 0 is off. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("vol_target_pct") val volTargetPct: Double = 0.0,
    /** Most leverage the volatility sizing may use; 0 is off. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("vol_max_leverage") val volMaxLeverage: Double = 0.0,
    /** Skip an entry while ticks move this many times the usual volatility; 0 is off. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("tick_vol_guard_k") val tickVolGuardK: Double = 0.0,
    /** The latest walk-forward result the engine wrote; kept as it came so a save never drops it. */
    val evidence: JsonElement? = null,
    /**
     * Its own exit plan in R. Null leaves its trades to the account's
     * breakeven and trailing, unless its stop or target is set from market
     * structure (then nothing moves its stop: StrategyPlan.accountRunsStops);
     * set, the strategy manages them itself.
     * The fields below are null when absent, as the engine leaves them out,
     * so an older strategy saves exactly as it came.
     */
    val exits: StrategyExits? = null,
    /** Checks the signal candle must all pass. */
    val confirmations: List<Confirmation>? = null,
    /** More entry triggers besides [entry], each as the engine wrote it. */
    val also: List<JsonObject>? = null,
    /** "any", or null for all (the engine's default, which it leaves out). */
    val combine: String? = null,
    /** For all: candles the triggers may spread over; null is this candle only. */
    @SerialName("within_bars") val withinBars: Int? = null,
    /** Where the target goes; null is [tpR] times the stop. */
    val target: TargetMode? = null,
    /**
     * Whose Trade management runs its trades: null or [MANAGEMENT_OWN] is its
     * own exits, [MANAGEMENT_ACCOUNT] the account's (its own are kept, unused).
     */
    val management: String? = null,
    /**
     * The id of the strategy this is a session copy of (Split by session);
     * empty for an original. The engine leaves it out when empty.
     */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("split_from") val splitFrom: String = "",
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("auto_pause_losses") val autoPauseLosses: Int = 0,
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("auto_pause_drawdown_r") val autoPauseDrawdownR: Double = 0.0,
    /** Optional per-strategy Smart Reversal Protection (null inherits account default). */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("reversal_guard") val reversalGuard: ReversalGuardRule? = null,
) {
    /** True when the account's Trade management runs this strategy's trades. */
    val usesAccountManagement: Boolean get() = management == MANAGEMENT_ACCOUNT

    companion object {
        const val MANAGEMENT_OWN = "own"
        const val MANAGEMENT_ACCOUNT = "account"
    }
}

/**
 * A confirmation the signal candle must pass (gd-core rules/confirm.rs),
 * flat: `kind` says which fields it uses, and the others stay null and are
 * left out of the JSON.
 */
@Serializable
data class Confirmation(
    /** ema_trend, rsi, atr_band, htf_bias, near_level, away_from_level or candle. */
    val kind: String,
    val fast: Int? = null,
    val slow: Int? = null,
    val timeframe: String? = null,
    val period: Int? = null,
    val min: Double? = null,
    val max: Double? = null,
    val mirror: Boolean? = null,
    @SerialName("min_pips") val minPips: Double? = null,
    @SerialName("max_pips") val maxPips: Double? = null,
    /** near_level: period_levels, sr_levels, session or fvg. */
    val levels: String? = null,
    @SerialName("max_atr") val maxAtr: Double? = null,
    /** candle: engulfing, pin_bar, inside_bar_break or strong_close. */
    val pattern: String? = null,
    /** vwap_side: "day" or "week". */
    val anchor: String? = null,
    /** flow: how many candles' order flow to add up. */
    val bars: Int? = null,
    /** volume: how many candles the average is over (with `min` times it). */
    val lookback: Int? = null,
    /** in_order_block: candles each side that make a swing. */
    val pivot: Int? = null,
    /** in_order_block: the oldest block, in candles. */
    @SerialName("max_age") val maxAge: Int? = null,
    /** rsi_divergence: the latest high or low is looked for in this many candles. */
    val recent: Int? = null,
    /** when_near: list of zones (period_levels, fvg, sr_levels, session) that trigger [require]. */
    val zones: List<String>? = null,
    /** when_near: confirmation required only when price is near one of [zones]. */
    val require: Confirmation? = null,
    /** any_of: at least this many of [checks] must pass. */
    @SerialName("min_pass") val minPass: Int? = null,
    /** any_of: list of sub-confirmations in an OR / K-of-N group. */
    val checks: List<Confirmation>? = null,
)

/** "Add with the trade" for one strategy (gd-core rules/layering.rs `WithTrade`). */
@Serializable
data class WithTrade(
    @SerialName("step_r") val stepR: Double = 1.0,
    @SerialName("max_adds") val maxAdds: Int = 2,
    @SerialName("require_protected") val requireProtected: Boolean = true,
    @SerialName("lot_rule") val lotRule: LotRule = LotRule(),
    /** Profit-locked adds: every stop goes where the whole basket still makes this many R. Null = off. */
    @SerialName("lock_r") val lockR: Double? = null,
    /**
     * Where to add: null or "step" (every [stepR] R), or "zone" (at the next
     * zone after a reaction; always locked). Null when absent, as the engine
     * leaves "step" out, so an older strategy saves exactly as it came.
     */
    val at: String? = null,
) {
    val atZone: Boolean get() = at == ZONE
    companion object {
        const val STEP = "step"
        const val ZONE = "zone"
    }
}

/** A strategy's exit plan in R (gd-core rules/exits.rs); the defaults are the engine's. */
@Serializable
data class StrategyExits(
    @SerialName("breakeven_r") val breakevenR: Double = 0.0,
    @SerialName("lock_r") val lockR: Double = 0.05,
    @SerialName("trail_after_r") val trailAfterR: Double = 0.0,
    @SerialName("trail_atr") val trailAtr: Double = 1.0,
    @SerialName("target_at_level") val targetAtLevel: Boolean = false,
    @SerialName("level_min_r") val levelMinR: Double = 0.5,
    @SerialName("level_buffer_atr") val levelBufferAtr: Double = 0.1,
    val pyramid: WithTrade? = null,
    /** "Take partials": steps in R, each closing a share of the opening lots; null is none. */
    val partials: List<Partial>? = null,
    /** Stop moved to the lowest low (highest high for a sell) of the last this many candles; 0 is off. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("trail_bars") val trailBars: Int = 0,
    /** Close once a candle closes past the average of the last this many closes in the trade's favour; 0 is off. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("close_past_average") val closePastAverage: Int = 0,
    /** Close after this many candles in the trade; 0 is off. */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("exit_after_bars") val exitAfterBars: Int = 0,
) {
    /** True when any part of the plan is on. */
    val anyOn: Boolean get() = breakevenR > 0 || trailAfterR > 0 || targetAtLevel || pyramid != null || !partials.isNullOrEmpty() ||
        trailBars > 0 || closePastAverage > 0 || exitAfterBars > 0
}

/** One partial close: [closePct] % of the lots the trade opened with, once it is [atR] R ahead. */
@Serializable
data class Partial(
    @SerialName("at_r") val atR: Double = 1.0,
    @SerialName("close_pct") val closePct: Double = 50.0,
)

/** One trade a replay produced. */
@Serializable
data class BacktestTrade(
    val time: Long = 0,
    val side: String = "buy",
    val entry: Double = 0.0,
    val exit: Double = 0.0,
    val r: Double = 0.0,
    val reason: String = "",
    val outcome: String = "",
    /** When the position filled and closed (UTC seconds); 0 from an older engine. */
    @SerialName("entry_time") val entryTime: Long = 0,
    @SerialName("exit_time") val exitTime: Long = 0,
    /** Lots at the strategy's risk % of the money results' balance (0: too small to size). */
    val lots: Double = 0.0,
    val stop: Double = 0.0,
    val target: Double = 0.0,
    /** The money it made or lost at those lots. */
    val profit: Double = 0.0,
    /** The worst (0 or below) and best (0 or above) it stood while open, in R. */
    @SerialName("mae_r") val maeR: Double = 0.0,
    @SerialName("mfe_r") val mfeR: Double = 0.0,
    /** In a group test (session copies together), the id of the copy that took it; empty otherwise. */
    val strategy: String = "",
)

/** The balance after the trade that closed at [time], and how far below its high it was. */
@Serializable
data class EquityPoint(
    val time: Long = 0,
    val balance: Double = 0.0,
    @SerialName("drawdown_pct") val drawdownPct: Double = 0.0,
)

/** One month of a backtest in money: "2026-01", the money made and the return on its opening balance. */
@Serializable
data class MonthReturn(
    val month: String = "",
    val profit: Double = 0.0,
    @SerialName("return_pct") val returnPct: Double = 0.0,
    val trades: Int = 0,
)

/** A backtest's closed trades on a starting balance at the strategy's risk %. Ratios are 0 with too few trades. */
@Serializable
data class BacktestMoney(
    @SerialName("start_balance") val startBalance: Double = 0.0,
    @SerialName("end_balance") val endBalance: Double = 0.0,
    @SerialName("risk_pct") val riskPct: Double = 0.0,
    val compounding: Boolean = false,
    @SerialName("net_profit") val netProfit: Double = 0.0,
    @SerialName("return_pct") val returnPct: Double = 0.0,
    @SerialName("max_drawdown_pct") val maxDrawdownPct: Double = 0.0,
    @SerialName("max_drawdown_money") val maxDrawdownMoney: Double = 0.0,
    /** The longest time below a high, in days. */
    @SerialName("max_drawdown_days") val maxDrawdownDays: Double = 0.0,
    /** Money per sized trade, on average. */
    val expectancy: Double = 0.0,
    @SerialName("longest_losing_streak") val longestLosingStreak: Int = 0,
    val sharpe: Double = 0.0,
    val sortino: Double = 0.0,
    val calmar: Double = 0.0,
    val sqn: Double = 0.0,
    @SerialName("trades_sized") val tradesSized: Int = 0,
    @SerialName("trades_too_small") val tradesTooSmall: Int = 0,
    /** The currency every money figure here is in: the account's when the engine had its prices, else "USD". Blank from an older engine. */
    val currency: String = "",
    val equity: List<EquityPoint> = emptyList(),
    val monthly: List<MonthReturn> = emptyList(),
)

/** The commission and swap a replay charged (rough per-market defaults unless set). */
@Serializable
data class BacktestCosts(
    @SerialName("commission_per_lot_side") val commissionPerLotSide: Double = 0.0,
    @SerialName("swap_long") val swapLong: Double = 0.0,
    @SerialName("swap_short") val swapShort: Double = 0.0,
    /** "money" per lot per night, or "percent" of the position's value. */
    @SerialName("swap_unit") val swapUnit: String = "money",
    @SerialName("triple_swap_day") val tripleSwapDay: Int? = 2,
    @SerialName("weekend_swap") val weekendSwap: Boolean = false,
)

/** What a strategy would have done over the bars the engine holds. */
@Serializable
data class Backtest(
    val id: String = "",
    val symbol: String = "",
    val timeframe: String = "",
    val bars: Int = 0,
    val from: Long = 0,
    val to: Long = 0,
    val trades: Int = 0,
    val wins: Int = 0,
    val losses: Int = 0,
    @SerialName("total_r") val totalR: Double = 0.0,
    @SerialName("max_drawdown_r") val maxDrawdownR: Double = 0.0,
    /** Bars where the entry held, and why any were refused. */
    val signals: Int = 0,
    val blocked: Map<String, Int> = emptyMap(),
    val sample: List<BacktestTrade> = emptyList(),
    @SerialName("gross_win_r") val grossWinR: Double = 0.0,
    @SerialName("gross_loss_r") val grossLossR: Double = 0.0,
    @SerialName("first_half_trades") val firstHalfTrades: Int = 0,
    @SerialName("first_half_r") val firstHalfR: Double = 0.0,
    @SerialName("second_half_trades") val secondHalfTrades: Int = 0,
    @SerialName("second_half_r") val secondHalfR: Double = 0.0,
    /** The closed trades split by session, hours block and weekday, UK time. Empty from an older engine. */
    @SerialName("by_session") val bySession: SessionSplit = SessionSplit(),
    /** The commission and swap charged; null when only the spread and slippage were. */
    val costs: BacktestCosts? = null,
    /** Swap in R over the closed trades (negative is a charge), and commission in R (charged). */
    @SerialName("swap_r") val swapR: Double = 0.0,
    @SerialName("commission_r") val commissionR: Double = 0.0,
    /** What the exits were read from: "bars", "m1" (minute by minute) or "ticks". */
    @SerialName("data_quality") val dataQuality: String = "bars",
    /** Why the quality is lower than asked for, when it is. */
    @SerialName("data_note") val dataNote: String = "",
    /** Set when the strategy has an order-flow check: the test estimates it from volume. */
    @SerialName("flow_note") val flowNote: String = "",
    /** The closed trades in money. */
    val money: BacktestMoney = BacktestMoney(),
    /** True when [sample] lists every closed trade; false from an older engine, which stopped at 200. */
    @SerialName("trades_listed_all") val tradesListedAll: Boolean = false,
    /** How far the result can be trusted; null with too few trades or from an older engine. */
    val robustness: Robustness? = null,
) {
    /** Winning R over losing R; 0 with no losses. */
    val profitFactor: Double get() = if (grossLossR > 0) grossWinR / grossLossR else 0.0
}

/**
 * How far a backtest can be trusted (gd-core rules/backtest_robust.rs): the
 * last part held out, the Quality gate's verdict, the deflated Sharpe and the
 * trades reshuffled. [words] is one plain sentence per finding. The engine's
 * walk-forward evidence is left out; nothing here shows it.
 */
@Serializable
data class Robustness(
    val trades: Int = 0,
    /** Where the held-out part starts (UTC seconds). */
    @SerialName("holdout_from") val holdoutFrom: Long = 0,
    @SerialName("passes_gate") val passesGate: Boolean = false,
    @SerialName("gate_reason") val gateReason: String? = null,
    val trials: Int = 1,
    /** 0 to 1; null when there were too few trades to judge. */
    @SerialName("deflated_sharpe") val deflatedSharpe: Double? = null,
    @SerialName("monte_carlo") val monteCarlo: MonteCarlo = MonteCarlo(),
    @SerialName("start_balance") val startBalance: Double = 0.0,
    val words: List<String> = emptyList(),
)

/** Every closed trade reshuffled many times: how deep the drop can get, in the account's currency. */
@Serializable
data class MonteCarlo(
    val samples: Int = 0,
    val trades: Int = 0,
    @SerialName("median_max_drawdown") val medianMaxDrawdown: Double = 0.0,
    @SerialName("p95_max_drawdown") val p95MaxDrawdown: Double = 0.0,
    @SerialName("worst_max_drawdown") val worstMaxDrawdown: Double = 0.0,
    @SerialName("probability_of_ruin") val probabilityOfRuin: Double = 0.0,
    @SerialName("median_final_equity") val medianFinalEquity: Double = 0.0,
)

/**
 * A strategy's session copies replayed together on one account
 * (`POST /strategies/{id}/group_backtest`): all of them as one, each part as
 * it traded inside the group, the shared limit and the most open at once.
 */
@Serializable
data class GroupBacktest(
    val combined: Backtest = Backtest(),
    val parts: List<Backtest> = emptyList(),
    @SerialName("max_positions") val maxPositions: Int = 0,
    @SerialName("peak_open") val peakOpen: Int = 0,
)

/** What Split by session made (`POST /strategies/{id}/split`): the copies, each off, and notes to show. */
@Serializable
data class SplitResult(
    val copies: List<Strategy> = emptyList(),
    val notes: List<String> = emptyList(),
)

/** One side of a settings grid: the setting's key and the values to try. */
@Serializable
data class SweepAxis(
    val key: String = "",
    val values: List<Double> = emptyList(),
)

/** A setting the grid can try for a strategy, with its plain label and suggested values. */
@Serializable
data class SweepChoice(
    val key: String = "",
    val label: String = "",
    val values: List<Double> = emptyList(),
)

/** One cell of a settings grid; [invalid] says why the pair could not be tried (then the numbers are 0). */
@Serializable
data class SweepCell(
    val x: Double = 0.0,
    val y: Double = 0.0,
    val invalid: String? = null,
    val trades: Int = 0,
    @SerialName("total_r") val totalR: Double = 0.0,
    @SerialName("profit_factor") val profitFactor: Double = 0.0,
    @SerialName("win_rate") val winRate: Double = 0.0,
    @SerialName("max_drawdown_r") val maxDrawdownR: Double = 0.0,
    val sharpe: Double? = null,
)

/**
 * "Try a range of settings" (`POST /strategies/sweep`): every pair of two
 * settings replayed on the same candles. [cells] is row by row, [y] down and
 * [x] across: `cells[row * x.values.size + col]`. [best] is the index of the
 * cell with the most R; [pbo] the chance the best is luck (0 to 1).
 */
@Serializable
data class Sweep(
    val x: SweepAxis = SweepAxis(),
    @SerialName("x_label") val xLabel: String = "",
    val y: SweepAxis = SweepAxis(),
    @SerialName("y_label") val yLabel: String = "",
    val cells: List<SweepCell> = emptyList(),
    val best: Int? = null,
    val pbo: Double? = null,
    @SerialName("deflated_sharpe") val deflatedSharpe: Double? = null,
    val symbol: String = "",
    val timeframe: String = "",
    val from: Long = 0,
    val to: Long = 0,
    @SerialName("data_quality") val dataQuality: String = "bars",
    val words: List<String> = emptyList(),
)

/** The body of `POST /strategies/sweep`: a strategy, where to test it and the two settings to vary. */
@Serializable
data class SweepRequest(
    val strategy: Strategy,
    val symbol: String = "",
    val bars: Int = 1500,
    val x: SweepAxis,
    val y: SweepAxis,
    @SerialName("start_balance") val startBalance: Double = 0.0,
    val compounding: Boolean = false,
)

/** One row of a backtest's session split: the closed trades that opened in it. */
@Serializable
data class BucketStats(
    val key: String = "",
    val label: String = "",
    val trades: Int = 0,
    val wins: Int = 0,
    val losses: Int = 0,
    @SerialName("total_r") val totalR: Double = 0.0,
    @SerialName("gross_win_r") val grossWinR: Double = 0.0,
    @SerialName("gross_loss_r") val grossLossR: Double = 0.0,
    @SerialName("average_r") val averageR: Double = 0.0,
)

/**
 * A backtest's closed trades by when they opened (UK time): the market
 * sessions (London and New York overlap, so those rows do not add up), the
 * five hours blocks and the weekdays. [suggestedUkHours] is "Trade only these
 * hours": the blocks that made money on at least five trades, or null.
 */
@Serializable
data class SessionSplit(
    val sessions: List<BucketStats> = emptyList(),
    val blocks: List<BucketStats> = emptyList(),
    val days: List<BucketStats> = emptyList(),
    @SerialName("suggested_uk_hours") val suggestedUkHours: List<Int>? = null,
)

/** A strategy and where to test it, for the calls that need no saved copy. [startBalance] 0 is the engine's 10,000. */
@Serializable
data class StrategyRequest(
    val strategy: Strategy,
    val symbol: String = "",
    val bars: Int = 1500,
    @SerialName("start_balance") val startBalance: Double = 0.0,
    val compounding: Boolean = false,
)

/**
 * How a backtest turns R into money (gd-core rules/backtest_money.rs
 * `MoneySettings`): the balance it starts from, in the account's currency,
 * and whether each trade risks a share of the balance at the time
 * (compounding) or of the start balance.
 */
@Serializable
data class BacktestMoneySettings(
    @SerialName("start_balance") val startBalance: Double = DEFAULT_START,
    val compounding: Boolean = false,
) {
    companion object {
        /** The engine's start when it is told none. */
        const val DEFAULT_START = 10_000.0
        const val MAX_START = 1_000_000_000.0

        /** The start balance a test begins with: the connected account's balance when known, else 10,000. */
        fun startFor(balance: Double?): Double = balance?.takeIf { it.isFinite() && it > 0 && it <= MAX_START } ?: DEFAULT_START

        /** A typed start balance as a number ("12,500" reads 12500); null when it is not one the engine would use. */
        fun parse(typed: String): Double? = typed.trim().replace(",", "").replace(" ", "").toDoubleOrNull()
            ?.takeIf { it.isFinite() && it > 0 && it <= MAX_START }

        /** Why a typed start balance cannot be used, in plain words; null when it can. */
        fun problem(typed: String): String? {
            val v = typed.trim().replace(",", "").replace(" ", "").toDoubleOrNull()
            return when {
                v == null || !v.isFinite() -> "Start balance: type a number"
                v <= 0 -> "Start balance: more than 0"
                v > MAX_START -> "Start balance: at most 1,000,000,000"
                else -> null
            }
        }
    }
}

/** The request bodies of the two backtest calls, written exactly as the engine reads them. */
object BacktestRequests {
    private val json = kotlinx.serialization.json.Json { encodeDefaults = true; explicitNulls = false }

    /** The body of `POST /strategies/{id}/backtest`: the start balance and compounding, or `{}` for the engine's own. */
    fun backtestBody(money: BacktestMoneySettings?): String =
        if (money == null) "{}" else json.encodeToString(BacktestMoneySettings.serializer(), money)

    /** The body of `POST /strategies/test`: the strategy, where to test it, and the money settings at the top level. */
    fun testBody(st: Strategy, symbol: String = "", bars: Int = 1500, money: BacktestMoneySettings? = null): String =
        json.encodeToString(StrategyRequest.serializer(), StrategyRequest(st, symbol, bars, money?.startBalance ?: 0.0, money?.compounding ?: false))
}

@Serializable
data class StrategyCheck(val ok: Boolean = false, val problem: String? = null)

/** One ready-made strategy on one market's history. */
@Serializable
data class MarketResult(
    val symbol: String = "",
    val label: String = "",
    val timeframe: String = "",
    val from: Long = 0,
    val to: Long = 0,
    val trades: Int = 0,
    val wins: Int = 0,
    @SerialName("total_r") val totalR: Double = 0.0,
    @SerialName("profit_factor") val profitFactor: Double = 0.0,
    @SerialName("max_drawdown_r") val maxDrawdownR: Double = 0.0,
    @SerialName("first_half_trades") val firstHalfTrades: Int = 0,
    @SerialName("first_half_r") val firstHalfR: Double = 0.0,
    @SerialName("second_half_trades") val secondHalfTrades: Int = 0,
    @SerialName("second_half_r") val secondHalfR: Double = 0.0,
    /** holds, mixed, loses, too_few, or no_history (no candles of this market and timeframe). */
    val verdict: String = "",
    /** The running total of R through the test, from 0; empty from older results. */
    val curve: List<Double> = emptyList(),
    /** What the R is after: "spread", "spread and swap", "spread, swap and commission"; empty from older desks. */
    val costs: String = "",
    /** Swap over the test in R, already in [totalR]. */
    @SerialName("swap_r") val swapR: Double = 0.0,
    /**
     * Held both halves with 20+ trades and passed the walk-forward after costs
     * (out-of-sample holdout, deflated Sharpe over every try, Monte Carlo
     * ruin). False from older desks: nothing reads as proven without it.
     */
    val proven: Boolean = false,
) {
    /** What the app shows: "proven" when it passed every check, else the plain verdict. */
    val shown: String get() = if (proven) "proven" else verdict
}

/** A well-known setup written as an engine strategy, with its results per market. */
@Serializable
data class LibraryStrategy(
    val id: String = "",
    val name: String = "",
    val family: String = "",
    val line: String = "",
    val how: List<String> = emptyList(),
    val origin: String = "",
    val timeframe: String = "",
    /** Every timeframe it runs on, shortest first; empty from an older desk (only [timeframe]). */
    val timeframes: List<String> = emptyList(),
    /** The markets it is for; empty is every market. */
    val markets: List<String> = emptyList(),
    val strategy: Strategy = Strategy(),
    /** Each market's best timeframe, best market first. */
    val results: List<MarketResult> = emptyList(),
    /** Every market on every timeframe it offers; empty from an older desk. */
    @SerialName("by_timeframe") val byTimeframe: List<MarketResult> = emptyList(),
    /** The strategy as it runs on each timeframe; empty from an older desk. */
    val variants: Map<String, Strategy> = emptyMap(),
) {
    /** The timeframes it offers, its own included. */
    val offered: List<String> get() = timeframes.ifEmpty { listOf(timeframe) }

    /** True when it is for [symbol]. */
    fun forMarket(symbol: String): Boolean = markets.isEmpty() || symbol in markets

    /** Its result on [symbol] and [tf]: from [byTimeframe], or [results] from an older desk. */
    fun resultOn(symbol: String, tf: String): MarketResult? =
        byTimeframe.firstOrNull { it.symbol == symbol && it.timeframe == tf }
            ?: results.firstOrNull { it.symbol == symbol && (it.timeframe == tf || it.timeframe.isEmpty()) }

    /** Its best timeframe on [symbol], never one without history. */
    fun bestOn(symbol: String): MarketResult? = results.firstOrNull { it.symbol == symbol && it.verdict != "no_history" }
}

@Serializable
data class LibraryMarket(val symbol: String = "", val label: String = "")

@Serializable
data class StrategyLibrary(
    val strategies: List<LibraryStrategy> = emptyList(),
    val markets: List<LibraryMarket> = emptyList(),
    val note: String = "",
)

/** One variation the optimiser tried. */
@Serializable
data class Scored(
    val label: String = "",
    val strategy: Strategy = Strategy(),
    val trades: Int = 0,
    @SerialName("total_r") val totalR: Double = 0.0,
    @SerialName("profit_factor") val profitFactor: Double = 0.0,
    @SerialName("max_drawdown_r") val maxDrawdownR: Double = 0.0,
    @SerialName("first_half_trades") val firstHalfTrades: Int = 0,
    @SerialName("first_half_r") val firstHalfR: Double = 0.0,
    @SerialName("second_half_trades") val secondHalfTrades: Int = 0,
    @SerialName("second_half_r") val secondHalfR: Double = 0.0,
    val holds: Boolean = false,
)

@Serializable
data class Optimised(
    val current: Scored = Scored(),
    val ranked: List<Scored> = emptyList(),
    /** Index into [ranked] of the one to apply; null keeps the strategy as it is. */
    val best: Int? = null,
    val summary: String = "",
)

/** One report this app sent to the engine. */
@Serializable
data class ClientLog(
    val level: String = "",
    val message: String = "",
    val detail: String = "",
    val client: String = "",
    @SerialName("app_version") val appVersion: String = "",
    @SerialName("time_ms") val timeMs: Long = 0,
)

/** What a strategy has actually done, from the broker's own deals. */
@Serializable
data class StrategyStats(
    val id: String = "",
    val open: Int = 0,
    val closed: Int = 0,
    val wins: Int = 0,
    val losses: Int = 0,
    val realised: Double = 0.0,
    @SerialName("realised_today") val realisedToday: Double = 0.0,
    val floating: Double = 0.0,
    /** Why it last declined to enter, if it did. */
    val blocked: String? = null,
    /** Why it was switched off (no live order flow), or that it can be switched on again. */
    val notice: String? = null,
    /** For a strategy with an order-flow check: "live", "starting" or "down". */
    @SerialName("live_flow") val liveFlow: String? = null,
    /** Live regime guard health (`healthy`, `caution`, or `paused`). */
    val health: RegimeHealth? = null,
)

@Serializable
data class RegimeHealth(
    val status: String = "healthy",
    @SerialName("consecutive_losses") val consecutiveLosses: Int = 0,
    @SerialName("rolling_r") val rollingR: Double = 0.0,
    @SerialName("recent_trades") val recentTrades: Int = 0,
    val reason: String? = null,
)

@Serializable
data class PackSetup(
    @SerialName("library_id") val libraryId: String = "",
    val name: String = "",
    val family: String = "",
    val line: String = "",
    val symbol: String = "",
    val timeframe: String = "",
    val verdict: String = "",
    val proven: Boolean = false,
    val holds: Boolean = false,
    val trades: Int = 0,
    val wins: Int = 0,
    @SerialName("win_rate_pct") val winRatePct: Double = 0.0,
    @SerialName("total_r") val totalR: Double = 0.0,
    @SerialName("profit_factor") val profitFactor: Double = 0.0,
    @SerialName("max_drawdown_r") val maxDrawdownR: Double = 0.0,
    @SerialName("first_half_r") val firstHalfR: Double = 0.0,
    @SerialName("second_half_r") val secondHalfR: Double = 0.0,
    @SerialName("return_to_dd") val returnToDd: Double = 0.0,
    val curve: List<Double> = emptyList(),
    val costs: String = "",
    val strategy: Strategy = Strategy(),
)

@Serializable
data class MarketPack(
    val symbol: String = "",
    val label: String = "",
    @SerialName("asset_class") val assetClass: String = "",
    @SerialName("total_tested") val totalTested: Int = 0,
    @SerialName("both_halves_count") val bothHalvesCount: Int = 0,
    @SerialName("pack_ids") val packIds: List<String> = emptyList(),
    @SerialName("pack_total_r") val packTotalR: Double = 0.0,
    @SerialName("pack_avg_pf") val packAvgPf: Double = 0.0,
    @SerialName("pack_max_dd_r") val packMaxDdR: Double = 0.0,
    @SerialName("pack_curve") val packCurve: List<Double> = emptyList(),
    val setups: List<PackSetup> = emptyList(),
)

@Serializable
data class PacksResponse(
    val generated: String = "",
    val packs: List<MarketPack> = emptyList(),
)

@Serializable
data class DiscoveredCandidate(
    val label: String = "",
    @SerialName("style_tag") val styleTag: String = "",
    val why: String = "",
    val trades: Int = 0,
    val wins: Int = 0,
    @SerialName("win_rate_pct") val winRatePct: Double = 0.0,
    @SerialName("total_r") val totalR: Double = 0.0,
    @SerialName("profit_factor") val profitFactor: Double = 0.0,
    @SerialName("max_drawdown_r") val maxDrawdownR: Double = 0.0,
    @SerialName("first_half_r") val firstHalfR: Double = 0.0,
    @SerialName("second_half_r") val secondHalfR: Double = 0.0,
    val holds: Boolean = false,
    val curve: List<Double> = emptyList(),
    val strategy: Strategy = Strategy(),
)

@Serializable
data class DiscoverResponse(
    val symbol: String = "",
    val timeframe: String = "",
    val engine: String = "",
    val summary: String = "",
    @SerialName("best_index") val bestIndex: Int? = null,
    val candidates: List<DiscoveredCandidate> = emptyList(),
)

// ---- markup ----------------------------------------------------------------

@Serializable
data class Swing(val index: Int, val time: Long, val price: Double, val high: Boolean, val label: String = "")

@Serializable
data class TrendLine(
    val t1: Long, val p1: Double, val t2: Long, val p2: Double,
    val i1: Int = 0, val i2: Int = 0,
    val touches: Int = 0, val violations: Int = 0,
    @SerialName("broken_at") val brokenAt: Long? = null,
    val kind: String = "support", val score: Double = 0.0,
    val features: List<Double> = emptyList(),
)

@Serializable
data class Level(
    val price: Double, val lo: Double, val hi: Double,
    val touches: Int = 0, @SerialName("last_index") val lastIndex: Int = 0,
    @SerialName("first_time") val firstTime: Long = 0,
    @SerialName("last_time") val lastTime: Long = 0,
    val kind: String = "support", val score: Double = 0.0,
)

@Serializable
data class StructureEvent(val index: Int, val time: Long, val price: Double, val bullish: Boolean, val kind: String)

@Serializable
data class Bias(val direction: String = "ranging", val strength: Double = 0.0, val summary: String = "")

@Serializable
data class FairValueGap(
    @SerialName("formed_at") val formedAt: Long,
    @SerialName("active_from") val activeFrom: Long,
    val lo: Double, val hi: Double,
    val bullish: Boolean, val inverted: Boolean = false,
    @SerialName("fill_fraction") val fillFraction: Double = 0.0,
)

@Serializable
data class FibLevel(val ratio: Double, val price: Double, val reached: Boolean = false)

@Serializable
data class Fib(
    @SerialName("from_time") val fromTime: Long = 0,
    @SerialName("to_time") val toTime: Long = 0,
    @SerialName("from_price") val fromPrice: Double = 0.0,
    @SerialName("to_price") val toPrice: Double = 0.0,
    val up: Boolean = true,
    val levels: List<FibLevel> = emptyList(),
    val retraced: Double = 0.0,
)

@Serializable
data class SessionRange(
    val name: String = "",
    val start: Long = 0,
    val end: Long = 0,
    val high: Double = 0.0,
    val low: Double = 0.0,
    @SerialName("high_time") val highTime: Long = 0,
    @SerialName("low_time") val lowTime: Long = 0,
    val open: Boolean = false,
    @SerialName("high_taken") val highTaken: Boolean = false,
    @SerialName("low_taken") val lowTaken: Boolean = false,
)

@Serializable
data class CalendarReading(
    val name: String = "",
    val currency: String = "",
    val importance: String = "",
    val timestamp: Double = 0.0,
    @SerialName("seconds_away") val secondsAway: Long = 0,
    val forecast: Double? = null,
    val previous: Double? = null,
    val actual: Double? = null,
    val surprise: Double? = null,
    @SerialName("surprise_pct") val surprisePct: Double? = null,
    @SerialName("expected_change") val expectedChange: Double? = null,
    val released: Boolean = false,
)

@Serializable
data class CalendarView(
    val ok: Boolean = false,
    @SerialName("updated_ts") val updatedTs: Double = 0.0,
    // The release causing a blackout ("Core PCE Price Index m/m in 5 min"), or
    // null. The engine sends text: a Boolean here failed to decode the whole
    // calendar the moment a blackout began, blanking News and the chart.
    val blackout: String? = null,
    @SerialName("blackout_enabled") val blackoutEnabled: Boolean = false,
    val events: List<CalendarReading> = emptyList(),
    /** Plain-English reason the calendar is empty, old or failed to refresh. */
    val note: String? = null,
    /** "feed" (fetched by the engine), "file" or "none". */
    val source: String = "",
    @SerialName("age_secs") val ageSecs: Long? = null,
    val stale: Boolean = false,
    @SerialName("refresh_failed") val refreshFailed: Boolean = false,
    val error: String? = null,
    /** False when the feed publishes no actual figures (the weekly feed never does). */
    @SerialName("has_actuals") val hasActuals: Boolean = true,
)

@Serializable
data class Markup(
    val symbol: String = "",
    val timeframe: String = "",
    val atr: Double = 0.0,
    val swings: List<Swing> = emptyList(),
    @SerialName("trend_lines") val trendLines: List<TrendLine> = emptyList(),
    val levels: List<Level> = emptyList(),
    val gaps: List<FairValueGap> = emptyList(),
    val structure: List<StructureEvent> = emptyList(),
    val fib: Fib? = null,
    val sessions: List<SessionRange> = emptyList(),
    /** Previous and current day, week and month high, low and middle. */
    val periods: List<PeriodLevel> = emptyList(),
    val bias: Bias = Bias(),
)

/** One day, week or month's range (gd-core markup/periods.rs). */
@Serializable
data class PeriodLevel(
    /** "day", "week" or "month". */
    val period: String = "day",
    /** True for the period still running. */
    val current: Boolean = false,
    val start: Long = 0,
    val end: Long = 0,
    val high: Double = 0.0,
    val low: Double = 0.0,
    val mid: Double = 0.0,
    @SerialName("high_taken") val highTaken: Boolean = false,
    @SerialName("low_taken") val lowTaken: Boolean = false,
)

/**
 * A stored drawing; `points` are `[time, price]` pairs.
 *
 * The time half is a whole number of seconds and must stay one on the wire —
 * the engine's tuple is `(i64, f64)`, and a JSON `1789387451.0` is refused.
 */
@Serializable
data class CoreDrawing(
    val id: String = "",
    val symbol: String,
    val kind: String,
    val points: List<JsonArray>,
    val props: JsonElement = JsonNull,
    @SerialName("updated_ms") val updatedMs: Long = 0,
)

@Serializable
data class CoreLabel(
    val id: String = "",
    val symbol: String,
    val timeframe: String,
    val kind: String,
    val features: List<Double>,
    val positive: Boolean,
    @SerialName("created_ms") val createdMs: Long = 0,
)

@Serializable
data class Ranker(val weights: List<Double> = emptyList(), val bias: Double = 0.0, val samples: Int = 0)

/** One SSE event from `/events`; `data` is the raw object so callers decode what they need. */
data class CoreEvent(val type: String, val data: JsonObject)

// ---- signals ---------------------------------------------------------------

/**
 * A signal waiting for an answer. Carries both our reading of the message and
 * the message itself: approving a trade is agreeing with an interpretation, and
 * you cannot agree with one you have not seen.
 */
@Serializable
data class CorePending(
    val id: String = "",
    @SerialName("channel_id") val channelId: Long = 0,
    val channel: String = "",
    @SerialName("message_id") val messageId: Long = 0,
    @SerialName("at_ms") val atMs: Long = 0,
    val text: String = "",
    val plan: CorePlan = CorePlan(),
    /** Open trades on the other side, with hedging off: approving closes them first, then places it. */
    val opposite: List<Long> = emptyList(),
) {
    fun summary(): String {
        val legs = if (plan.legs.size > 1) " x${plan.legs.size}" else ""
        val entry = plan.legs.firstOrNull()?.entry?.takeIf { it > 0 }
        val at = if (entry != null) String.format(java.util.Locale.UK, "%.2f", entry) else "market"
        return "${plan.side.uppercase()}$legs ${plan.symbol} @ $at"
    }

    fun risk(): String {
        val sl = String.format(java.util.Locale.UK, "%.2f", plan.stop)
        val ours = if (plan.stopAssumed) " (ours)" else ""
        val tp = plan.targets.firstOrNull()?.let { "  TP " + String.format(java.util.Locale.UK, "%.2f", it) } ?: ""
        val over = if (plan.overBudget) "  · over budget" else ""
        return "SL $sl$ours$tp  · risks " + String.format(java.util.Locale.UK, "%.2f", plan.riskCash) + over
    }
}

@Serializable
data class CorePlan(
    val symbol: String = "",
    val side: String = "buy",
    val legs: List<CoreLeg> = emptyList(),
    val stop: Double = 0.0,
    val targets: List<Double> = emptyList(),
    @SerialName("stop_assumed") val stopAssumed: Boolean = false,
    @SerialName("risk_cash") val riskCash: Double = 0.0,
    @SerialName("dropped_legs") val droppedLegs: Int = 0,
    @SerialName("over_budget") val overBudget: Boolean = false,
    /** [riskCash] as a share of the account; 0 from an engine that does not say. */
    @SerialName("risk_pct") val riskPct: Double = 0.0,
)

@Serializable
data class CoreLeg(val entry: Double = 0.0, val volume: Double = 0.0)

/** One signal's layers, carried as a single trade. */
@Serializable
data class SignalBasket(
    val id: String = "",
    @SerialName("channel_id") val channelId: Long = 0,
    val channel: String = "",
    val symbol: String = "",
    val side: String = "buy",
    val tickets: List<Long> = emptyList(),
    val stop: Double = 0.0,
    @SerialName("risk_free") val riskFree: Boolean = false,
    /** The targets the channel posted, TP1 first; the engine already sends them. */
    val targets: List<Double> = emptyList(),
    @SerialName("trail_pips") val trailPips: Double? = null,
)

@Serializable
data class SignalChannel(
    val id: Long = 0,
    val name: String = "",
    val mode: String = "off",
    @SerialName("default_stop_pips") val defaultStopPips: Double = 100.0,
    @SerialName("breakeven_at_pips") val breakevenAtPips: Double = 20.0,
    @SerialName("trail_pips") val trailPips: Double = 30.0,
    val symbols: List<String> = emptyList(),
    @SerialName("default_symbol") val defaultSymbol: String = "XAUUSD",
    @SerialName("risk_pct") val riskPct: Double = 0.5,
    @SerialName("risk_cap_pct") val riskCapPct: Double = 1.0,
    @SerialName("max_stop_pips") val maxStopPips: Double = 400.0,
    @SerialName("max_entry_distance_pct") val maxEntryDistancePct: Double = 2.0,
    @SerialName("default_target_pips") val defaultTargetPips: List<Double> = emptyList(),
    @SerialName("range_layers") val rangeLayers: Int = 1,
    @SerialName("max_layers") val maxLayers: Int = 6,
    @SerialName("after_breakeven") val afterBreakeven: String = "trail",
    @SerialName("trail_step_pips") val trailStepPips: Double = 5.0,
    @SerialName("pending_ttl_minutes") val pendingTtlMinutes: Int = 240,
    @SerialName("max_baskets") val maxBaskets: Int = 2,
    @SerialName("follow_management") val followManagement: Boolean = true,
    @SerialName("follow_size_multiple") val followSizeMultiple: Boolean = true,
    /** False when the channel's brand turned trailing off: the engine never trails its trades. */
    @SerialName("trailing_allowed") val trailingAllowed: Boolean = true,
    /** "near_edge", "middle" or "far_edge": where one layer goes in a zone. */
    // Read, and written back only when set: the channel goes out as it came
    // in, as the engine leaves an empty `sources` out of its JSON.
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("zone_entry") val zoneEntry: String = "middle",
    /**
     * For a channel where several traders post, the tags of the ones it
     * follows; empty follows all. Written only through [SettingsJson.channelFollow].
     */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    val sources: List<String> = emptyList(),
    /**
     * Each trader's own rules, by tag ([SourceRules]), kept as the raw object
     * so nothing in it is lost. Written only through [SettingsJson.channelSourceRules].
     */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("source_rules") val sourceRules: JsonObject = JsonObject(emptyMap()),
    // Preserve the parser's complete extensible object, including unknown dialect keys.
    val dialect: JsonObject = JsonObject(emptyMap()),
    /** Optional per-channel Smart Reversal Protection (null inherits account default). */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    @kotlinx.serialization.EncodeDefault(kotlinx.serialization.EncodeDefault.Mode.NEVER)
    @SerialName("reversal_guard") val reversalGuard: ReversalGuardRule? = null,
)

/** Smart Reversal Protection rule (gd-core rules/reversal_guard.rs). */
@Serializable
data class ReversalGuardRule(
    val enabled: Boolean = false,
    @SerialName("min_profit_r") val minProfitR: Double = 1.0,
    val timeframe: String = "M15",
    val engulfing: Boolean = true,
    @SerialName("pin_bar") val pinBar: Boolean = true,
    @SerialName("strong_close") val strongClose: Boolean = false,
    /** "alert", "tighten_sl", "take_partial", or "auto_close". */
    val action: String = "alert",
    @SerialName("partial_fraction") val partialFraction: Double = 0.5,
)

/** One open position's effective Smart Reversal Protection and override status. */
@Serializable
data class TradeReversalGuardStatus(
    val ticket: Long = 0,
    val override: ReversalGuardRule? = null,
    val effective: ReversalGuardRule = ReversalGuardRule(),
    /** "trade", "strategy", "channel", or "account". */
    val source: String = "account",
    @SerialName("last_fired_bar_time") val lastFiredBarTime: Long = 0,
)

@Serializable
data class SignalsState(
    val pending: List<CorePending> = emptyList(),
    val baskets: List<SignalBasket> = emptyList(),
    val channels: List<SignalChannel> = emptyList(),
)

/**
 * The auto-cull gate's verdict per channel. `configuredMode` is what the owner
 * set; `effectiveMode` is what the engine will actually do. They differ when a
 * channel's measured expectancy has gone negative, and the difference is the
 * whole point of showing this.
 */
@Serializable
data class ChannelStanding(
    val id: Long = 0,
    val name: String = "",
    @SerialName("configured_mode") val configuredMode: String = "",
    @SerialName("effective_mode") val effectiveMode: String = "",
    /** What is actually happening now. */
    val held: Boolean = false,
    /** The gate's opinion, which may be waiting on an answer. */
    @SerialName("hold_suggested") val holdSuggested: Boolean = false,
    @SerialName("hold_approved") val holdApproved: Boolean = false,
    @SerialName("hold_dismissed") val holdDismissed: Boolean = false,
    val reason: String? = null,
)

@Serializable
data class ChannelStandings(
    @SerialName("policy_enabled") val policyEnabled: Boolean = false,
    @SerialName("ask_first") val askFirst: Boolean = true,
    val channels: List<ChannelStanding> = emptyList(),
)

/**
 * One strategy and market on the engine's watch (GET /strategies/watch): how close it is to
 * a setup, for the strategy watch widget. Read only; nothing here places a trade.
 */
@Serializable
data class StrategyWatchRow(
    val id: String = "",
    val name: String = "",
    val symbol: String = "",
    /** "alert" or "auto". */
    val mode: String = "",
    /** "setup" (an alert is waiting), "near", "waiting" or "off". */
    val state: String = "waiting",
    /** 0 (far) to 1 (at the level). */
    val nearness: Double = 0.0,
    val line: String = "",
    @SerialName("alert_id") val alertId: String? = null,
)
