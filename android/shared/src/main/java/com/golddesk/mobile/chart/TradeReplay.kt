package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreDeal
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.math.max
import kotlin.math.min

/*
 * Trade Review: a closed trade on the chart at the time it was taken, with a
 * replay that reveals candles one at a time. Pure logic only (no Android or
 * Compose), so the state machine and marker placement are unit-tested.
 *
 * Times are unix seconds throughout, like CoreBar and CoreDeal. A journal
 * entry's milliseconds are converted where it is read.
 */

enum class MarkKind { SIGNAL, ENTRY, PARTIAL, EXIT }

/** Something that happened on the trade, at a time and (except a signal) a price. */
data class TradeMark(val kind: MarkKind, val time: Long, val price: Double?, val volume: Double = 0.0) {
    val label: String get() = when (kind) {
        MarkKind.SIGNAL -> "Signal"
        MarkKind.ENTRY -> "Entry"
        MarkKind.PARTIAL -> "Part"
        MarkKind.EXIT -> "Exit"
    }
}

/**
 * One deal of a journal entry as the hub keeps it (`deals` on
 * `GET /v1/me/journal/{id}`): milliseconds, and `in`, `partial` or `out`.
 */
data class JournalDealRow(val timeMs: Long, val volume: Double, val price: Double, val type: String, val comment: String = "")

/** What the review needs to know about one trade, however it was found. */
data class TradeReview(
    val symbol: String,
    val isBuy: Boolean,
    val openTime: Long,
    val closeTime: Long,
    val entry: Double,
    val exit: Double?,
    val stop: Double?,
    val targets: List<Double>,
    val marks: List<TradeMark>,
    val net: Double?,
    /**
     * Where the stop moved after entry (breakeven, trailing), when a record
     * of it with its time exists. Broker deals and journal entries carry
     * none, so the review draws a step only from a real record.
     */
    val stopChanges: List<StopChange> = emptyList(),
    /** The currency [net] is in (the account's); blank when not known, and the money then shows without a sign. */
    val currency: String = "",
) {
    companion object {
        /**
         * From a position's broker deals: every "in" is an entry, every "out"
         * before the last is a partial close, the last "out" is the exit. The
         * stop or target is known only when the broker stamped the closing
         * deal "[sl 2640.5]" or "[tp 2660]".
         */
        fun fromDeals(deals: List<CoreDeal>, signalTime: Long? = null, stop: Double? = null, targets: List<Double> = emptyList()): TradeReview? {
            val sorted = deals.sortedBy { it.time }
            val ins = sorted.filter { it.entry == "in" || it.entry == "in_out" }
            val outs = sorted.filter { it.entry == "out" || it.entry == "in_out" || it.entry == "out_by" }
            if (ins.isEmpty()) return null
            val inVolume = ins.sumOf { it.volume }
            val entry = if (inVolume > 0) ins.sumOf { it.price * it.volume } / inVolume else ins.first().price
            val outVolume = outs.sumOf { it.volume }
            val exit = if (outs.isEmpty()) null else if (outVolume > 0) outs.sumOf { it.price * it.volume } / outVolume else outs.last().price
            val marks = buildList {
                signalTime?.let { add(TradeMark(MarkKind.SIGNAL, it, null)) }
                ins.forEach { add(TradeMark(MarkKind.ENTRY, it.time, it.price, it.volume)) }
                outs.forEachIndexed { i, d -> add(TradeMark(if (i == outs.lastIndex) MarkKind.EXIT else MarkKind.PARTIAL, d.time, d.price, d.volume)) }
            }
            var sl = stop
            val tps = targets.toMutableList()
            for (d in outs) {
                val m = STAMP.find(d.comment.lowercase()) ?: continue
                val level = m.groupValues[2].toDoubleOrNull() ?: continue
                if (m.groupValues[1] == "sl" && sl == null) sl = level
                if (m.groupValues[1] == "tp" && level !in tps) tps += level
            }
            return TradeReview(
                symbol = ins.first().symbol, isBuy = ins.first().side == "buy",
                openTime = ins.first().time, closeTime = (outs.lastOrNull() ?: ins.last()).time,
                entry = entry, exit = exit, stop = sl, targets = tps, marks = marks,
                net = if (outs.isEmpty()) null else sorted.sumOf { it.net },
            )
        }

        /**
         * From a journal entry's deals, when the phone that synced it sent
         * them: every entry, part close and exit at its own time and price,
         * as History shows a position. The types are the hub's; the broker's
         * "[sl …]" and "[tp …]" stamps still give a stop or target. The net
         * is the entry's (the deals carry no P/L).
         */
        fun fromJournalDeals(
            symbol: String, side: String, deals: List<JournalDealRow>, stopLoss: Double?, takeProfit: Double?,
            profit: Double?, signalTime: Long? = null,
        ): TradeReview? {
            val isBuy = side == "buy"
            val rows = deals.filter { it.timeMs > 0 && it.price > 0 && it.type in setOf("in", "partial", "out") }.sortedBy { it.timeMs }
            val asBroker = rows.map { d ->
                val opening = d.type == "in"
                CoreDeal(symbol = symbol, side = if (opening == isBuy) "buy" else "sell", entry = if (opening) "in" else "out",
                    volume = d.volume, price = d.price, time = d.timeMs / 1000, comment = d.comment)
            }
            val base = fromDeals(asBroker, signalTime, stopLoss, listOfNotNull(takeProfit)) ?: return null
            val marks = buildList {
                signalTime?.let { add(TradeMark(MarkKind.SIGNAL, it, null)) }
                for (d in rows) add(TradeMark(when (d.type) { "in" -> MarkKind.ENTRY; "partial" -> MarkKind.PARTIAL; else -> MarkKind.EXIT }, d.timeMs / 1000, d.price, d.volume))
            }
            return base.copy(symbol = symbol, isBuy = isBuy, marks = marks, net = profit)
        }

        /** From a journal entry's numbers (milliseconds there, seconds here). */
        fun fromJournal(
            symbol: String, side: String, openedMs: Long, closedMs: Long?, openPrice: Double?, closePrice: Double?,
            stopLoss: Double?, takeProfit: Double?, profit: Double?, signalTime: Long? = null,
        ): TradeReview? {
            if (symbol.isBlank() || openedMs <= 0 || openPrice == null) return null
            val open = openedMs / 1000
            val close = closedMs?.let { it / 1000 }?.takeIf { it >= open }
            val marks = buildList {
                signalTime?.let { add(TradeMark(MarkKind.SIGNAL, it, null)) }
                add(TradeMark(MarkKind.ENTRY, open, openPrice))
                if (close != null) add(TradeMark(MarkKind.EXIT, close, closePrice))
            }
            return TradeReview(symbol, side == "buy", open, close ?: open, openPrice, closePrice, stopLoss, listOfNotNull(takeProfit), marks, profit)
        }

        private val STAMP = Regex("""\[(sl|tp)\s+([0-9]+(?:\.[0-9]+)?)""")
    }
}

/** A signal message the desk received: its channel, message id and when. */
data class SignalRef(val channel: String, val messageId: Long, val receivedMs: Long)

/**
 * When the signal behind a trade arrived, in seconds. The desk stamps a
 * signal trade's comment with the channel and the message id
 * ("Omegas Pulses 4203"); the broker may cut a long channel name short, so
 * the name only has to agree as a prefix. Only a message received before
 * the entry (within a week) counts. Null for strategy and hand trades.
 */
fun signalTimeFor(comment: String, openTime: Long, signals: List<SignalRef>): Long? {
    val m = Regex("""^(.*?)\s*(\d{2,})\s*$""").find(comment.trim()) ?: return null
    val name = m.groupValues[1].trim().lowercase()
    val id = m.groupValues[2].toLongOrNull() ?: return null
    if (name.isEmpty() || name.startsWith("auto")) return null
    return signals.filter { s ->
        val channel = s.channel.trim().lowercase()
        s.messageId == id && channel.isNotEmpty() && (channel.startsWith(name) || name.startsWith(channel)) &&
            s.receivedMs / 1000 in (openTime - 7 * 86_400)..(openTime + 60)
    }.maxByOrNull { it.receivedMs }?.receivedMs?.div(1000)
}

/**
 * Which candles to fetch for a review. The study needs history before the
 * replay starts, so swings are already known at entry: [WARMUP] candles
 * before entry, the replay starting [LEAD] candles before it, and [TAIL]
 * candles after the exit to see what price did next.
 */
data class ReviewWindow(
    val timeframe: String,
    val tfSeconds: Long,
    /** Bars strictly before this time (the engine's `before`). */
    val before: Long,
    val count: Int,
    /** The first candle the replay reveals from. */
    val replayFrom: Long,
    /** True when the trade is too long for this timeframe and its start is cut. */
    val truncated: Boolean,
)

object ReviewWindows {
    val TIMEFRAMES = listOf("M1", "M5", "M15", "H1")
    val SECONDS = mapOf("M1" to 60L, "M5" to 300L, "M15" to 900L, "H1" to 3600L)
    const val WARMUP = 150
    const val LEAD = 40
    const val TAIL = 30
    const val MAX_BARS = 2000
    /** The longest trade, in candles, the default timeframe aims to fit. */
    const val SPAN_TARGET = 120

    /** The smallest timeframe that shows the whole trade in [SPAN_TARGET] candles. */
    fun defaultTimeframe(openTime: Long, closeTime: Long): String {
        val duration = max(0L, closeTime - openTime)
        return TIMEFRAMES.firstOrNull { duration / SECONDS.getValue(it) <= SPAN_TARGET } ?: TIMEFRAMES.last()
    }

    fun window(timeframe: String, openTime: Long, closeTime: Long): ReviewWindow {
        val tf = SECONDS[timeframe] ?: error("Review timeframes are ${TIMEFRAMES.joinToString()}")
        val openBar = Math.floorDiv(openTime, tf) * tf
        val closeBar = Math.floorDiv(max(openTime, closeTime), tf) * tf
        val span = ((closeBar - openBar) / tf + 1).toInt()
        val wanted = WARMUP + span + TAIL
        return ReviewWindow(
            timeframe = timeframe, tfSeconds = tf,
            before = closeBar + (TAIL + 1) * tf,
            count = min(wanted, MAX_BARS),
            replayFrom = openBar - LEAD * tf,
            truncated = span + TAIL > MAX_BARS,
        )
    }
}

/**
 * Candles the study accepts: one per time, oldest first, finite, with the
 * wicks covering the body. Merged hub and phone bars can disagree slightly.
 */
fun reviewBars(bars: List<CoreBar>): List<CoreBar> {
    val byTime = sortedMapOf<Long, CoreBar>()
    for (b in bars) {
        if (b.time <= 0 || listOf(b.open, b.high, b.low, b.close).any { !it.isFinite() || it <= 0.0 }) continue
        byTime[b.time] = b.copy(high = maxOf(b.high, b.open, b.close, b.low), low = minOf(b.low, b.open, b.close, b.high))
    }
    return byTime.values.toList()
}

/** Index of the candle containing [time]: the last with open time at or before it, or null off either end. */
fun candleAt(times: LongArray, size: Int, time: Long, tfSeconds: Long): Int? {
    if (size == 0 || time < times[0] || time >= times[size - 1] + tfSeconds) return null
    var lo = 0; var hi = size - 1
    while (lo < hi) {
        val mid = (lo + hi + 1) / 2
        if (times[mid] <= time) lo = mid else hi = mid - 1
    }
    return lo
}

/** A trade mark placed on a candle. Shown once that candle has been revealed. */
data class PlacedMark(val mark: TradeMark, val index: Int)

fun placeMarks(marks: List<TradeMark>, times: LongArray, size: Int, tfSeconds: Long): List<PlacedMark> =
    marks.mapNotNull { m -> candleAt(times, size, m.time, tfSeconds)?.let { PlacedMark(m, it) } }

fun List<PlacedMark>.revealed(cursor: Int): List<PlacedMark> = filter { it.index < cursor }

/**
 * The replay: how many candles are revealed ([cursor], 1..[total]), whether it
 * is playing and how fast. Immutable; every control returns the next state.
 */
data class Replay(val total: Int, val start: Int, val cursor: Int, val playing: Boolean = false, val speed: Int = 1) {
    init {
        require(total >= 1 && start in 1..total && cursor in 1..total && speed in SPEEDS)
    }

    val atEnd: Boolean get() = cursor >= total

    /** Milliseconds between candles: one a second at 1x. */
    val intervalMs: Long get() = 1000L / speed

    /** Play from where it is; from the start again if it has finished. */
    fun play(): Replay = if (atEnd) copy(cursor = start, playing = true) else copy(playing = true)
    fun pause(): Replay = copy(playing = false)
    fun toggle(): Replay = if (playing) pause() else play()

    /** One timer tick: the next candle, stopping at the last. */
    fun tick(): Replay = when {
        !playing -> this
        cursor + 1 >= total -> copy(cursor = total, playing = false)
        else -> copy(cursor = cursor + 1)
    }

    fun stepForward(): Replay = copy(cursor = min(total, cursor + 1), playing = false)
    fun stepBack(): Replay = copy(cursor = max(1, cursor - 1), playing = false)
    fun scrub(to: Int): Replay = copy(cursor = to.coerceIn(1, total))
    fun withSpeed(s: Int): Replay = if (s in SPEEDS) copy(speed = s) else this
    /** Everything revealed: the finished trade, as History shows it. */
    fun showAll(): Replay = copy(cursor = total, playing = false)
    fun restart(): Replay = copy(cursor = start, playing = false)

    companion object {
        val SPEEDS = listOf(1, 2, 5, 10)

        /** A replay over [times] that starts with the candles before [from] already shown. */
        fun over(times: LongArray, size: Int, from: Long): Replay {
            require(size >= 1)
            var start = 0
            while (start < size && times[start] < from) start++
            val shown = start.coerceIn(1, size)
            return Replay(total = size, start = shown, cursor = shown)
        }
    }
}

// ---- market structure (the shared gd-core study) ------------------------------------

@Serializable
data class MarketStructureEvent(
    val kind: String,
    val direction: String,
    val index: Int,
    val time: Long,
    @SerialName("known_at") val knownAt: Int,
    @SerialName("known_time") val knownTime: Long,
    val price: Double,
    val bottom: Double,
) {
    val bullish: Boolean get() = direction == "bullish"

    /** Words and an arrow, never colour alone. */
    val label: String get() = when (kind) {
        "swing_high" -> "H"
        "swing_low" -> "L"
        "bos" -> "BOS " + if (bullish) "▲" else "▼"
        "choch" -> "CHoCH " + if (bullish) "▲" else "▼"
        "order_block" -> "OB " + if (bullish) "▲" else "▼"
        else -> kind
    }
}

@Serializable
private data class StructureResponse(val ok: Boolean, val events: List<MarketStructureEvent> = emptyList(), val error: String? = null)

object MarketStructure {
    private val json = Json { ignoreUnknownKeys = true }

    fun request(bars: List<CoreBar>, left: Int = 2, right: Int = 2, orderBlocks: Boolean = true): String = buildJsonObject {
        put("bars", buildJsonArray {
            for (b in bars) add(buildJsonObject {
                put("time", b.time); put("open", b.open); put("high", b.high); put("low", b.low); put("close", b.close)
            })
        })
        put("config", buildJsonObject { put("left", left); put("right", right); put("order_blocks", JsonPrimitive(orderBlocks)) })
    }.toString()

    fun decode(raw: String): List<MarketStructureEvent> {
        val response = json.decodeFromString(StructureResponse.serializer(), raw)
        check(response.ok) { "Market structure refused the candles: ${response.error ?: "unknown"}" }
        return response.events
    }

    /** Only what was known once [cursor] candles had closed: no look-ahead. */
    fun known(events: List<MarketStructureEvent>, cursor: Int): List<MarketStructureEvent> = events.filter { it.knownAt < cursor }
}
