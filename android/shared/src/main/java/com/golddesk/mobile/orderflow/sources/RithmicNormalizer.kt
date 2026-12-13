package com.golddesk.mobile.orderflow.sources

import kotlin.math.pow
import kotlin.math.roundToLong

/**
 * Aggressor side reported by a venue feed. Per docs/RITHMIC_INTEGRATION.md,
 * [UNKNOWN] must never be synthesized into a buy or sell aggressor trade.
 */
enum class RithmicAggressor { BUY, SELL, UNKNOWN }

/** One raw price/size entry before scaling to engine ticks. */
data class RithmicLevel(val price: Double, val qty: Long)

/**
 * Normalized vendor-agnostic event contract for Rithmic market data.
 *
 * Official R|Protocol protobuf decoding will map vendor frames into these
 * events once Rithmic approves the application and provides current schemas.
 * Until then, [GoldProvider.RITHMIC] stays marked [GoldSupport.NeedsApproval].
 */
sealed interface RithmicEvent {
    val seq: Long
    val recvMs: Long
    val vtMs: Long

    data class Snapshot(
        override val seq: Long,
        override val recvMs: Long,
        override val vtMs: Long,
        val bids: List<RithmicLevel>,
        val asks: List<RithmicLevel>,
    ) : RithmicEvent

    data class Diff(
        override val seq: Long,
        override val recvMs: Long,
        override val vtMs: Long,
        val bids: List<RithmicLevel>,
        val asks: List<RithmicLevel>,
    ) : RithmicEvent

    data class Trade(
        override val seq: Long,
        override val recvMs: Long,
        override val vtMs: Long,
        val price: Double,
        val qty: Long,
        val aggressor: RithmicAggressor,
    ) : RithmicEvent

    data class TradeCorrection(
        override val seq: Long,
        override val recvMs: Long,
        override val vtMs: Long,
        val price: Double,
        val qty: Long,
    ) : RithmicEvent

    data class TradeCancel(
        override val seq: Long,
        override val recvMs: Long,
        override val vtMs: Long,
        val price: Double,
        val qty: Long,
    ) : RithmicEvent

    data class Quote(
        override val seq: Long,
        override val recvMs: Long,
        override val vtMs: Long,
        val bid: Double,
        val ask: Double,
    ) : RithmicEvent

    data class Reset(
        override val seq: Long,
        override val recvMs: Long,
        override val vtMs: Long,
    ) : RithmicEvent
}

data class RithmicNormalizeResult(
    val messages: List<GoldMsg>,
    val resnapshotRequired: Boolean = false,
    val rejected: String? = null,
    val unknownAggressorTrades: Int = 0,
    val correctionsOrCancels: Int = 0,
)

/**
 * Stateful normalizer translating [RithmicEvent]s into [GoldMsg]s with:
 * - explicit sequence-gap detection -> [GoldMsg.Reset] + resnapshot request;
 * - out-of-order/duplicate sequence rejection without corrupting book state;
 * - strict preservation of venue timestamps ([GoldMsg.Trade.vt]) separate from
 *   local receive timestamps ([GoldMsg.t]);
 * - zero synthesis of aggressor side when reported [RithmicAggressor.UNKNOWN];
 * - explicit non-directional handling for trade corrections and cancels.
 */
class RithmicNormalizer(private val priceDecimals: Int) {
    private val scale: Double = 10.0.pow(priceDecimals)
    private var lastSeq: Long? = null
    private var waitingForSnapshot: Boolean = true
    var lastVenueMs: Long? = null; private set
    var lastReceiveMs: Long? = null; private set

    val hasLiveSnapshot: Boolean get() = !waitingForSnapshot

    fun process(event: RithmicEvent): RithmicNormalizeResult {
        if (event.seq <= 0L || event.recvMs <= 0L || event.vtMs <= 0L) {
            return RithmicNormalizeResult(emptyList(), rejected = "invalid_timestamps_or_seq")
        }

        if (event is RithmicEvent.Reset) {
            lastSeq = event.seq
            waitingForSnapshot = true
            lastReceiveMs = event.recvMs
            lastVenueMs = event.vtMs
            return RithmicNormalizeResult(listOf(GoldMsg.Reset(event.recvMs)), resnapshotRequired = true)
        }

        if (event is RithmicEvent.Snapshot) {
            val bids = scaleLevels(event.bids, allowZero = false)
                ?: return RithmicNormalizeResult(emptyList(), rejected = "invalid_book")
            val asks = scaleLevels(event.asks, allowZero = false)
                ?: return RithmicNormalizeResult(emptyList(), rejected = "invalid_book")
            lastSeq = event.seq
            waitingForSnapshot = false
            lastReceiveMs = event.recvMs
            lastVenueMs = event.vtMs
            return RithmicNormalizeResult(listOf(GoldMsg.Snapshot(event.recvMs, bids, asks)))
        }

        val prev = lastSeq
        if (prev != null) {
            if (event.seq <= prev) {
                return RithmicNormalizeResult(emptyList(), rejected = "out_of_order")
            }
            if (event.seq > prev + 1L) {
                lastSeq = event.seq
                waitingForSnapshot = true
                return RithmicNormalizeResult(
                    messages = listOf(GoldMsg.Reset(event.recvMs)),
                    resnapshotRequired = true,
                    rejected = "sequence_gap",
                )
            }
        }

        if (waitingForSnapshot && event is RithmicEvent.Diff) {
            lastSeq = event.seq
            return RithmicNormalizeResult(emptyList(), resnapshotRequired = true, rejected = "awaiting_snapshot")
        }

        // The sequence number itself is contiguous on the wire; advance it
        // before payload checks so a single crossed quote or invalid print
        // never triggers a false-positive sequence gap on the next packet.
        lastSeq = event.seq
        lastReceiveMs = event.recvMs
        lastVenueMs = event.vtMs

        return when (event) {
            is RithmicEvent.Diff -> {
                val bids = scaleLevels(event.bids, allowZero = true)
                    ?: return RithmicNormalizeResult(emptyList(), rejected = "invalid_book")
                val asks = scaleLevels(event.asks, allowZero = true)
                    ?: return RithmicNormalizeResult(emptyList(), rejected = "invalid_book")
                RithmicNormalizeResult(listOf(GoldMsg.Diff(event.recvMs, bids, asks)))
            }
            is RithmicEvent.Trade -> {
                if (!event.price.isFinite() || event.price <= 0.0 || event.qty <= 0L) {
                    return RithmicNormalizeResult(emptyList(), rejected = "invalid_trade")
                }
                when (event.aggressor) {
                    RithmicAggressor.BUY -> RithmicNormalizeResult(
                        listOf(GoldMsg.Trade(event.recvMs, toTick(event.price), event.qty, buy = true, vt = event.vtMs)),
                    )
                    RithmicAggressor.SELL -> RithmicNormalizeResult(
                        listOf(GoldMsg.Trade(event.recvMs, toTick(event.price), event.qty, buy = false, vt = event.vtMs)),
                    )
                    RithmicAggressor.UNKNOWN -> RithmicNormalizeResult(
                        messages = emptyList(),
                        unknownAggressorTrades = 1,
                    )
                }
            }
            is RithmicEvent.TradeCorrection, is RithmicEvent.TradeCancel -> {
                val price = if (event is RithmicEvent.TradeCorrection) event.price else (event as RithmicEvent.TradeCancel).price
                val qty = if (event is RithmicEvent.TradeCorrection) event.qty else (event as RithmicEvent.TradeCancel).qty
                if (!price.isFinite() || price <= 0.0 || qty <= 0L) {
                    return RithmicNormalizeResult(emptyList(), rejected = "invalid_trade")
                }
                RithmicNormalizeResult(messages = emptyList(), correctionsOrCancels = 1)
            }
            is RithmicEvent.Quote -> {
                if (!event.bid.isFinite() || !event.ask.isFinite() || event.bid <= 0.0 || event.ask <= 0.0) {
                    return RithmicNormalizeResult(emptyList(), rejected = "invalid_quote")
                }
                if (event.bid > event.ask) {
                    return RithmicNormalizeResult(emptyList(), rejected = "crossed_quote")
                }
                RithmicNormalizeResult(listOf(GoldMsg.Quote(event.recvMs, event.bid, event.ask)))
            }
            is RithmicEvent.Snapshot, is RithmicEvent.Reset -> unreachable()
        }
    }

    private fun toTick(price: Double): Long = (price * scale).roundToLong()

    private fun scaleLevels(levels: List<RithmicLevel>, allowZero: Boolean): List<GoldLevel>? {
        val out = ArrayList<GoldLevel>(levels.size)
        for (l in levels) {
            if (!l.price.isFinite() || l.price <= 0.0) return null
            if (l.qty < 0L || (!allowZero && l.qty == 0L)) return null
            out.add(GoldLevel(toTick(l.price), l.qty))
        }
        return out
    }

    private fun unreachable(): Nothing = error("unreachable")
}

/**
 * Explicit futures-to-CFD basis display. Keeps futures price and CFD price as
 * separate values and never substitutes one instrument's price for the other.
 */
data class FuturesBasis(
    val futuresMid: Double,
    val cfdMid: Double,
    val basis: Double,
) {
    companion object {
        fun compute(futuresBid: Double, futuresAsk: Double, cfdBid: Double, cfdAsk: Double): FuturesBasis? {
            if (!futuresBid.isFinite() || !futuresAsk.isFinite() || !cfdBid.isFinite() || !cfdAsk.isFinite()) return null
            if (futuresBid <= 0.0 || futuresAsk <= 0.0 || cfdBid <= 0.0 || cfdAsk <= 0.0) return null
            if (futuresBid > futuresAsk || cfdBid > cfdAsk) return null
            val fMid = (futuresBid + futuresAsk) / 2.0
            val cMid = (cfdBid + cfdAsk) / 2.0
            return FuturesBasis(futuresMid = fMid, cfdMid = cMid, basis = fMid - cMid)
        }
    }
}

/**
 * Independent toggles for external futures data: chart presentation may be on
 * while automated strategy consumption remains off.
 */
data class ExternalFeedToggles(
    val chartDataEnabled: Boolean = true,
    val strategySignalsEnabled: Boolean = false,
)

/** Fail-closed decision for automated strategies consuming an external futures feed. */
sealed interface StrategyFeedDecision {
    data class Allow(val contract: GoldContract, val quote: GoldMsg.Quote) : StrategyFeedDecision
    data class Block(val reason: String) : StrategyFeedDecision
}

/**
 * Enforces docs/RITHMIC_INTEGRATION.md fail-closed strategy requirements:
 * automated signals are blocked whenever strategy consumption is off, the feed
 * is disconnected/stale/delayed, a snapshot is missing, or the declared symbol
 * does not match the active futures market.
 */
object StrategyFeedGuard {
    const val DEFAULT_MAX_STALE_MS: Long = 10_000L

    fun evaluate(
        toggles: ExternalFeedToggles,
        status: GoldStatus,
        hasLiveSnapshot: Boolean,
        declaredSymbol: String,
        contract: GoldContract?,
        quote: GoldMsg.Quote?,
        lastReceiveMs: Long?,
        nowMs: Long,
        maxStaleMs: Long = DEFAULT_MAX_STALE_MS,
    ): StrategyFeedDecision {
        if (!toggles.strategySignalsEnabled) {
            return StrategyFeedDecision.Block("strategy signals from external futures data are disabled")
        }
        if (status !is GoldStatus.Live) {
            return StrategyFeedDecision.Block("external futures feed is not live")
        }
        if (!hasLiveSnapshot) {
            return StrategyFeedDecision.Block("external futures book snapshot is not ready")
        }
        if (contract == null) {
            return StrategyFeedDecision.Block("no active futures contract selected")
        }
        val expectedMarket = CmeMarket.forChart(declaredSymbol)
        if (expectedMarket == null || expectedMarket != contract.market) {
            return StrategyFeedDecision.Block("declared symbol $declaredSymbol does not match feed market ${contract.market.sym}")
        }
        if (quote == null || !quote.bid.isFinite() || !quote.ask.isFinite() || quote.bid <= 0.0 || quote.bid > quote.ask) {
            return StrategyFeedDecision.Block("missing or invalid futures quote")
        }
        if (lastReceiveMs == null || nowMs - lastReceiveMs > maxStaleMs || nowMs < lastReceiveMs - maxStaleMs) {
            return StrategyFeedDecision.Block("external futures feed is stale")
        }
        return StrategyFeedDecision.Allow(contract, quote)
    }
}
