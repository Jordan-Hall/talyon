package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.math.BigDecimal
import java.math.RoundingMode
import kotlin.math.abs
import kotlin.math.max

/*
 * What the trade review draws, as pure logic: the trade as a position tool
 * (green block to the target, red block to the stop, the stop stepping where
 * it moved), and the few marks from gd-core's market_review that explain it,
 * at most [ReviewScene.MAX_ON_SCREEN] at once. Tested against
 * fixtures/trade-review-btc.json.
 */

/** A stop moved (breakeven, trailing) at a time, to a price. */
data class StopChange(val time: Long, val price: Double)

/** One of the review's marks, as gd-core's market_review wrote it. */
@Serializable
data class ReviewFocus(
    val kind: String,
    val direction: String,
    val index: Int,
    @SerialName("known_at") val knownAt: Int,
    val until: Int? = null,
    val price: Double,
    val setup: Boolean,
    val label: String,
    val caption: String,
) {
    val bullish: Boolean get() = direction == "bullish"
    val isBreak: Boolean get() = kind == "bos" || kind == "choch"
}

@Serializable
private data class ReviewResponse(
    val ok: Boolean,
    val events: List<MarketStructureEvent> = emptyList(),
    val focus: List<ReviewFocus> = emptyList(),
    val error: String? = null,
)

class ReviewStructure(val events: List<MarketStructureEvent>, val focus: List<ReviewFocus>)

/** A focus mark on screen at the replay's cursor. */
data class ShownFocus(val focus: ReviewFocus, val alpha: Float, val taken: Boolean)

object ReviewScene {
    const val MAX_ON_SCREEN = 5
    /** Candles a taken mark lingers, faded, before it goes. */
    const val FADE_CANDLES = 3
    /** How long a new mark takes to come in. */
    const val ANIMATION_MS = 450L
    /** How long its caption stays at 1x. */
    const val CAPTION_MS = 2600L
    /** The narrowest the position tool's blocks draw, in candles, while the trade is open. */
    const val MIN_BLOCK = 6
    private val PAST_EVENTS = setOf("sweep", "bos", "choch")

    private val json = Json { ignoreUnknownKeys = true }

    /** The engine request: the candles plus the trade, entered and closed on candles of the window. */
    fun request(bars: List<CoreBar>, isBuy: Boolean, entryIndex: Int, exitIndex: Int?, entry: Double, digits: Int): String = buildJsonObject {
        put("bars", buildJsonArray {
            for (b in bars) add(buildJsonObject {
                put("time", b.time); put("open", b.open); put("high", b.high); put("low", b.low); put("close", b.close)
            })
        })
        put("trade", buildJsonObject {
            put("buy", JsonPrimitive(isBuy)); put("entry_index", entryIndex)
            exitIndex?.let { put("exit_index", it) }
            put("entry", entry); put("digits", digits.coerceIn(0, 8))
        })
    }.toString()

    fun decode(raw: String): ReviewStructure {
        val r = json.decodeFromString(ReviewResponse.serializer(), raw)
        check(r.ok) { "Market structure refused the candles: ${r.error ?: "unknown"}" }
        return ReviewStructure(r.events, r.focus)
    }

    /**
     * The marks on screen once [cursor] candles are showing: known, not gone,
     * at most [MAX_ON_SCREEN]. A taken mark (swept, broken) stays faded for
     * [FADE_CANDLES] candles, then goes. Past the cap the oldest goes first:
     * a faded one, then a past event (sweep, BOS, CHoCH), then a level, so
     * the liquidity and levels still in play stay on screen.
     */
    fun shown(focus: List<ReviewFocus>, cursor: Int): List<ShownFocus> {
        val live = focus.filter { it.knownAt < cursor }.mapNotNullTo(mutableListOf()) { f ->
            val until = f.until?.takeIf { it < cursor }
            when {
                until == null -> ShownFocus(f, 1f, taken = false)
                cursor - 1 - until < FADE_CANDLES -> ShownFocus(f, 0.35f, taken = true)
                else -> null
            }
        }
        while (live.size > MAX_ON_SCREEN) {
            val drop = live.indexOfFirst { it.taken }.takeIf { it >= 0 }
                ?: live.indexOfFirst { it.focus.kind in PAST_EVENTS }.takeIf { it >= 0 } ?: 0
            live.removeAt(drop)
        }
        return live
    }

    /**
     * Marks that came in on this step: only when the replay moved forward by
     * exactly one candle (playing or stepping). A scrub, a step back or a jump
     * places marks without animating them.
     */
    fun arrived(focus: List<ReviewFocus>, previous: Int, cursor: Int): List<ReviewFocus> =
        if (cursor != previous + 1) emptyList() else focus.filter { it.knownAt == previous }

    /** "85,300", "2,650.45": thousands grouped, a whole number without decimals (gd-core price_text). */
    fun price(value: Double, digits: Int): String {
        val d = digits.coerceIn(0, 8)
        val text = BigDecimal.valueOf(abs(value)).setScale(d, RoundingMode.HALF_EVEN).toPlainString()
        val whole = text.substringBefore('.')
        val fraction = text.substringAfter('.', "")
        val grouped = whole.reversed().chunked(3).joinToString(",").reversed()
        val sign = if (value < 0 && text.any { it in '1'..'9' }) "−" else ""
        return if (fraction.all { it == '0' }) "$sign$grouped" else "$sign$grouped.$fraction"
    }

    /** "+2.1R", "−1R", "0R": one decimal, no trailing zero, the true minus. */
    fun r(value: Double): String {
        val rounded = Math.round(value * 10) / 10.0
        if (rounded == 0.0) return "0R"
        val text = BigDecimal.valueOf(abs(rounded)).stripTrailingZeros().toPlainString()
        return (if (rounded > 0) "+" else "−") + text + "R"
    }

    /** "+£12.40" / "−£3.10", in [currency]; a bare "+12.40" when it is not known. */
    fun money(value: Double, currency: String = ""): String = com.golddesk.mobile.data.Money.format(value, currency, signed = true)
}

/**
 * The trade as a position tool, placed on the window's candles: where it was
 * entered and closed, the stop at each candle (it steps where it moved), the
 * target, and the words beside them.
 */
data class PositionTool(
    val entryIndex: Int,
    val exitIndex: Int?,
    val entry: Double,
    val target: Double?,
    /** (candle, stop from that candle on), the first at the entry. Empty with no stop. */
    val stops: List<Pair<Int, Double>>,
    val exit: Double?,
    val isBuy: Boolean,
    val net: Double?,
    val digits: Int,
    val currency: String = "",
) {
    /** The first stop's distance: one R. Null without a stop or with a stop on the wrong side. */
    val risk: Double? get() = stops.firstOrNull()?.second?.let { s -> (if (isBuy) entry - s else s - entry).takeIf { it > 0 } }

    private fun rOf(price: Double): Double? = risk?.let { ((if (isBuy) price - entry else entry - price)) / it }

    /**
     * Where the blocks end (exclusive) once [cursor] candles show: at the exit
     * once closed; while open, the newest candle, but at least
     * [ReviewScene.MIN_BLOCK] candles wide so a fresh entry reads as a block.
     */
    fun blockEnd(cursor: Int): Int {
        val last = cursor - 1
        return if (exitIndex != null && last >= exitIndex) exitIndex + 1 else max(last + 1, entryIndex + ReviewScene.MIN_BLOCK)
    }

    /** The stop in force once candle [index] has closed. */
    fun stopAt(index: Int): Double? = stops.lastOrNull { it.first <= index }?.second

    val targetLabel: String? get() = target?.let { t -> "TP ${ReviewScene.price(t, digits)}" + (rOf(t)?.let { " · ${ReviewScene.r(it)}" } ?: "") }

    fun stopLabel(index: Int): String? = stopAt(index)?.let { s ->
        val moved = stops.indexOfLast { it.first <= index } > 0
        val tail = if (moved && s == entry) "breakeven" else rOf(s)?.let { ReviewScene.r(it) }
        "SL ${ReviewScene.price(s, digits)}" + (tail?.let { " · $it" } ?: "")
    }

    val exitLabel: String? get() = exit?.let { x ->
        listOfNotNull("Exit ${ReviewScene.price(x, digits)}", rOf(x)?.let { ReviewScene.r(it) }, net?.let { ReviewScene.money(it, currency) }).joinToString(" · ")
    }

    /** Closed at a profit (or flat), from the money when known, else the prices; null while open. */
    val won: Boolean? get() = net?.let { it >= 0 } ?: exit?.let { x -> if (isBuy) x >= entry else x <= entry }

    companion object {
        fun of(review: TradeReview, times: LongArray, size: Int, tfSeconds: Long, digits: Int): PositionTool? {
            val entryAt = review.marks.firstOrNull { it.kind == MarkKind.ENTRY }?.time ?: review.openTime
            val entryIndex = candleAt(times, size, entryAt, tfSeconds) ?: return null
            val exitIndex = review.marks.lastOrNull { it.kind == MarkKind.EXIT }?.let { candleAt(times, size, it.time, tfSeconds) }
                ?.takeIf { it >= entryIndex }
            val stops = buildList {
                review.stop?.let { add(entryIndex to it) }
                if (isNotEmpty()) for (c in review.stopChanges.sortedBy { it.time }) {
                    val i = candleAt(times, size, c.time, tfSeconds) ?: continue
                    if (i < entryIndex || (exitIndex != null && i > exitIndex) || c.price == last().second) continue
                    if (last().first == i) set(lastIndex, i to c.price) else add(i to c.price)
                }
            }
            return PositionTool(entryIndex, exitIndex, review.entry, review.targets.firstOrNull(), stops, review.exit, review.isBuy, review.net, digits, review.currency)
        }
    }
}

/** The compact header: "▲ Buy BTCUSD · +138.62" over "84,980 → 85,400". */
fun reviewHeadline(r: TradeReview): String =
    (if (r.isBuy) "▲ Buy " else "▼ Sell ") + r.symbol + (r.net?.let { " · " + ReviewScene.money(it, r.currency) } ?: "")

fun reviewSubline(r: TradeReview, digits: Int): String =
    ReviewScene.price(r.entry, digits) + (r.exit?.let { " → " + ReviewScene.price(it, digits) } ?: " · open")

/** Where the replay stands, in words: "entry in 12 candles", "in the trade, candle 3", "closed". */
fun replayWhere(cursor: Int, t: PositionTool?): String {
    val last = cursor - 1
    return when {
        t == null -> "the entry is outside these candles"
        last < t.entryIndex -> "entry in ${t.entryIndex - last} candles"
        t.exitIndex == null || last < t.exitIndex -> "in the trade, candle ${last - t.entryIndex + 1}"
        last == t.exitIndex -> "closed"
        else -> "after the exit"
    }
}

const val REVIEW_LEGEND = "Green block: from the entry to the take-profit. Red block: from the entry to the stop-loss; its edge steps where the stop moved.\n\n" +
    "Liquidity: equal highs or lows, where stops gather. Swept: price went through them and came back.\n\n" +
    "Support and resistance: the nearest levels price had turned at.\n\n" +
    "CHoCH: the first break against the trend. BOS: a break with it.\n\n" +
    "Each mark appears on the candle it became known, never earlier. Layers adds every swing and order block."

/** Where a candle sits along the scrub slider (0..1), for its entry and exit ticks. */
fun sliderFraction(index: Int, total: Int): Float = if (total <= 1) 1f else (index.toFloat() / (total - 1)).coerceIn(0f, 1f)

