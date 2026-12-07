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

/** One price row of the profile: [price] is the row's lower edge in plain price, [volume] in coins. */
data class ProfileRow(val price: Double, val volume: Double)

/** One drawn bar, in plot pixels. */
data class ProfileBar(val left: Float, val top: Float, val right: Float, val bottom: Float)

/**
 * A session's volume profile as the `profile` op returns it, on the chart's prices.
 * [poc], [vah] and [val] are NaN when the engine gave none. Empty when there is nothing to show.
 */
data class ProfileModel(
    val rows: List<ProfileRow> = emptyList(),
    val poc: Double = Double.NaN,
    val vah: Double = Double.NaN,
    val `val`: Double = Double.NaN,
    /** Row height in price units. */
    val tick: Double = 0.0,
    /** The alignment offset the prices already include. */
    val offset: Double = 0.0,
) {
    val isEmpty: Boolean get() = rows.isEmpty()
    val maxVolume: Double get() = rows.maxOfOrNull { it.volume } ?: 0.0

    /** The same profile moved by [delta] in price, for when the alignment offset has changed since. */
    fun shifted(delta: Double): ProfileModel =
        if (delta == 0.0 || isEmpty) this else copy(
            rows = rows.map { it.copy(price = it.price + delta) },
            poc = poc + delta, vah = vah + delta, `val` = `val` + delta, offset = offset + delta,
        )

    companion object {
        val EMPTY = ProfileModel()

        private val json = Json { isLenient = true }

        /**
         * Reads a `profile` op's reply. Prices are shifted by [offset] to land on the chart.
         * Bad or empty input gives [EMPTY].
         */
        fun parse(text: String?, meta: OfMeta?, offset: Double = 0.0): ProfileModel {
            if (text.isNullOrBlank() || meta == null || meta.lot <= 0) return EMPTY
            return runCatching { read(json.parseToJsonElement(text), meta, offset) }.getOrNull() ?: EMPTY
        }

        private fun read(root: JsonElement, meta: OfMeta, offset: Double): ProfileModel {
            val obj = root as? JsonObject ?: return EMPTY
            if ((obj["ok"] as? JsonPrimitive)?.booleanOrNull != true) return EMPTY
            val raw = obj["rows"] as? JsonArray ?: return EMPTY
            val tickUnits = (obj["tick"] as? JsonPrimitive)?.longOrNull ?: 0L
            val rows = raw.mapNotNull { e ->
                val a = e as? JsonArray ?: return@mapNotNull null
                if (a.size < 3) return@mapNotNull null
                val price = (a[0] as? JsonPrimitive)?.longOrNull ?: return@mapNotNull null
                val buy = (a[1] as? JsonPrimitive)?.longOrNull ?: return@mapNotNull null
                val sell = (a[2] as? JsonPrimitive)?.longOrNull ?: return@mapNotNull null
                ProfileRow(
                    OrderFlowAlign.price(price, meta.pd) + offset,
                    OrderFlowWords.coins(buy + sell, meta.lot, meta.qd),
                )
            }
            if (rows.isEmpty()) return EMPTY
            val level = { k: String ->
                (obj[k] as? JsonPrimitive)?.longOrNull?.let { OrderFlowAlign.price(it, meta.pd) + offset } ?: Double.NaN
            }
            return ProfileModel(
                rows = rows.sortedByDescending { it.price },
                poc = level("poc"), vah = level("vah"), `val` = level("val"),
                tick = OrderFlowAlign.price(tickUnits.coerceAtLeast(0), meta.pd),
                offset = offset,
            )
        }

        /**
         * The bars to draw: the widest row is [maxWidthPx], the rest in proportion, all growing
         * leftwards from [plotRight]. A row's [ProfileRow.price] is its lower edge, so the bar
         * stands from that y up by [rowHeightPx].
         */
        fun bars(
            rows: List<ProfileRow>, maxVolume: Double, plotRight: Float, maxWidthPx: Float,
            priceToY: (Double) -> Float, rowHeightPx: Float,
        ): List<ProfileBar> {
            if (rows.isEmpty() || !(maxVolume > 0.0) || !(maxWidthPx > 0f)) return emptyList()
            return rows.filter { it.volume > 0.0 }.map { r ->
                val bottom = priceToY(r.price)
                ProfileBar(
                    left = plotRight - (r.volume / maxVolume * maxWidthPx).toFloat().coerceIn(0f, maxWidthPx),
                    top = bottom - rowHeightPx, right = plotRight, bottom = bottom,
                )
            }
        }
    }
}

/** The engine request for a session profile, from the store's bars. */
object ProfileRequests {
    private fun barJson(b: OfBar) = buildJsonObject {
        put("t", b.t); put("d", b.d); put("tick", b.tick)
        put("o", b.o); put("h", b.h); put("l", b.l); put("c", b.c)
        put("cvd", b.cvd); put("n", b.n)
        put("r", buildJsonArray {
            for (i in 0 until b.rows.size) {
                add(buildJsonArray { add(JsonPrimitive(b.rows.price[i])); add(JsonPrimitive(b.rows.buy[i])); add(JsonPrimitive(b.rows.sell[i])) })
            }
        })
    }

    /** The bars of the UTC day the newest bar is in (sessions are UTC days), oldest first. */
    fun session(bars: List<OfBar>): List<OfBar> {
        val last = bars.lastOrNull() ?: return emptyList()
        val start = Math.floorDiv(last.t, DAY_MS) * DAY_MS
        return bars.filter { it.t >= start }
    }

    fun profile(bars: List<OfBar>, tick: Long): String = buildJsonObject {
        put("op", "profile"); put("tick", tick)
        put("bars", buildJsonArray { bars.forEach { add(barJson(it)) } })
    }.toString()

    const val DAY_MS = 86_400_000L
}
