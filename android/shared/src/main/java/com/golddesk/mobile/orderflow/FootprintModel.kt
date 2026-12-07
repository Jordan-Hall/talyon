package com.golddesk.mobile.orderflow

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** Which side an imbalance favours. */
enum class Imbalance { BUY, SELL }

/** One price in a bar: sizes in coins (as the chart counts them), [price] in plain price. */
data class FootprintCell(
    val price: Double,
    val sold: Double,
    val bought: Double,
    val imbalance: Imbalance?,
    val stacked: Boolean,
    val poc: Boolean,
) {
    val delta: Double get() = bought - sold
}

/** The bar's header: totals and the engine's plain-language flags. */
data class FootprintSummary(
    val delta: Double,
    val volume: Double,
    val unfinishedHigh: Boolean,
    val unfinishedLow: Boolean,
    val exhaustionHigh: Boolean,
    val exhaustionLow: Boolean,
) {
    /** Plain notes for the flags that are set. */
    fun notes(): List<String> = listOfNotNull(
        if (unfinishedHigh) "Unfinished at the high" else null,
        if (unfinishedLow) "Unfinished at the low" else null,
        if (exhaustionHigh) "Exhaustion at the high" else null,
        if (exhaustionLow) "Exhaustion at the low" else null,
    )
}

/** One bar's footprint. [cells] run from the highest price down. Empty when there is nothing to show. */
data class FootprintModel(
    val cells: List<FootprintCell> = emptyList(),
    val summary: FootprintSummary? = null,
    /** Decimal places a price needs on this bar's cells. */
    val digits: Int = 2,
) {
    val isEmpty: Boolean get() = cells.isEmpty()

    companion object {
        val EMPTY = FootprintModel()

        private val json = Json { isLenient = true }

        /**
         * Reads the first bar of a `footprint` op's reply. [tick] is the bar's cell size in price units,
         * only used to choose how many decimals prices show. Bad or empty input gives [EMPTY].
         */
        fun parse(text: String?, meta: OfMeta?, tick: Long = 1L): FootprintModel {
            if (text.isNullOrBlank() || meta == null || meta.lot <= 0) return EMPTY
            return runCatching { read(json.parseToJsonElement(text), meta, tick) }.getOrNull() ?: EMPTY
        }

        private fun read(root: JsonElement, meta: OfMeta, tick: Long): FootprintModel {
            val obj = root as? JsonObject ?: return EMPTY
            if ((obj["ok"] as? JsonPrimitive)?.booleanOrNull != true) return EMPTY
            val bar = (obj["bars"] as? JsonArray)?.firstOrNull() as? JsonObject ?: return EMPTY
            val raw = bar["cells"] as? JsonArray ?: return EMPTY
            val poc = (bar["poc"] as? JsonPrimitive)?.longOrNull

            // Stacks as (side, low, high) in price units.
            val stacks = (bar["stacks"] as? JsonArray).orEmpty().mapNotNull { e ->
                val s = e as? JsonObject ?: return@mapNotNull null
                val side = (s["side"] as? JsonPrimitive)?.longOrNull ?: return@mapNotNull null
                val lo = (s["low"] as? JsonPrimitive)?.longOrNull ?: return@mapNotNull null
                val hi = (s["high"] as? JsonPrimitive)?.longOrNull ?: return@mapNotNull null
                Triple(if (side > 0) Imbalance.BUY else Imbalance.SELL, lo, hi)
            }

            val cells = raw.mapNotNull { e ->
                val a = e as? JsonArray ?: return@mapNotNull null
                if (a.size < 3) return@mapNotNull null
                val price = (a[0] as? JsonPrimitive)?.longOrNull ?: return@mapNotNull null
                val buy = (a[1] as? JsonPrimitive)?.longOrNull ?: return@mapNotNull null
                val sell = (a[2] as? JsonPrimitive)?.longOrNull ?: return@mapNotNull null
                val flag = (a.getOrNull(3) as? JsonPrimitive)?.longOrNull ?: 0L
                val imb = when { flag > 0 -> Imbalance.BUY; flag < 0 -> Imbalance.SELL; else -> null }
                val stacked = imb != null && stacks.any { it.first == imb && price in it.second..it.third }
                Triple(price, FootprintCell(
                    price = OrderFlowAlign.price(price, meta.pd),
                    sold = OrderFlowWords.coins(sell, meta.lot, meta.qd),
                    bought = OrderFlowWords.coins(buy, meta.lot, meta.qd),
                    imbalance = imb,
                    stacked = stacked,
                    poc = poc != null && price == poc,
                ), buy - sell)
            }
            if (cells.isEmpty()) return EMPTY
            val ordered = cells.sortedByDescending { it.first }.map { it.second }
            val flag = { k: String -> (bar[k] as? JsonPrimitive)?.booleanOrNull == true }
            val summary = FootprintSummary(
                delta = ordered.sumOf { it.delta },
                volume = ordered.sumOf { it.sold + it.bought },
                unfinishedHigh = flag("unfinished_high"),
                unfinishedLow = flag("unfinished_low"),
                exhaustionHigh = flag("exhaustion_high"),
                exhaustionLow = flag("exhaustion_low"),
            )
            return FootprintModel(ordered, summary, OrderFlowWords.priceDigits(tick.coerceAtLeast(1), meta.pd))
        }
    }
}

/** A run of stacked imbalance cells on one side, from [low] to [high] (cell prices). */
data class StackRange(val low: Double, val high: Double, val buy: Boolean)

/**
 * Groups consecutive stacked cells of the same imbalance side. [cells] run
 * from the highest price down (as in [FootprintModel.cells]); any other cell
 * ends a run.
 */
fun stacks(cells: List<FootprintCell>): List<StackRange> {
    val out = ArrayList<StackRange>()
    var side: Imbalance? = null
    var lo = 0.0
    var hi = 0.0
    fun close() {
        val s = side ?: return
        out.add(StackRange(lo, hi, s == Imbalance.BUY))
        side = null
    }
    for (c in cells) {
        val s = if (c.stacked) c.imbalance else null
        if (s == null) { close(); continue }
        if (s != side) { close(); side = s; lo = c.price; hi = c.price }
        else { lo = minOf(lo, c.price); hi = maxOf(hi, c.price) }
    }
    close()
    return out
}

/** The engine requests for one bar, from the store's bars. */
object FootprintRequests {
    /** Store bars that fall in the chart bar opening at [startSec] and lasting [tfSec], oldest first. */
    fun inChartBar(bars: List<OfBar>, startSec: Long, tfSec: Long): List<OfBar> {
        val from = startSec * 1000
        val to = from + tfSec.coerceAtLeast(1) * 1000
        return bars.filter { it.t >= from && it.t < to }
    }

    private fun barJson(b: OfBar): JsonObject = buildJsonObject {
        put("t", b.t); put("d", b.d); put("tick", b.tick)
        put("o", b.o); put("h", b.h); put("l", b.l); put("c", b.c)
        put("cvd", b.cvd); put("n", b.n)
        put("r", buildJsonArray {
            for (i in 0 until b.rows.size) {
                add(buildJsonArray { add(JsonPrimitive(b.rows.price[i])); add(JsonPrimitive(b.rows.buy[i])); add(JsonPrimitive(b.rows.sell[i])) })
            }
        })
    }

    fun footprint(bars: JsonArray): String = buildJsonObject { put("op", "footprint"); put("bars", bars) }.toString()

    fun footprint(bar: OfBar): String = footprint(buildJsonArray { add(barJson(bar)) })

    /** Several one-minute bars as one bar of [durMs] on cells of [tick]. */
    fun merge(bars: List<OfBar>, durMs: Long, tick: Long): String = buildJsonObject {
        put("op", "merge"); put("dur_ms", durMs); put("tick", tick)
        put("bars", buildJsonArray { bars.forEach { add(barJson(it)) } })
    }.toString()

    /** The merged bar from a `merge` reply, ready for [footprint], or null. */
    fun mergedBars(reply: String): JsonArray? = runCatching {
        val o = Json.parseToJsonElement(reply) as? JsonObject ?: return null
        if ((o["ok"] as? JsonPrimitive)?.booleanOrNull != true) return null
        (o["bars"] as? JsonArray)?.takeIf { it.isNotEmpty() }
    }.getOrNull()
}
