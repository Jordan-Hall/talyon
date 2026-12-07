package com.golddesk.mobile.orderflow

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.sqrt

/** What a volume dot shows: each side's traded size, or the net of buys and sells. */
enum class BubbleMode { TOTAL, DELTA }

/**
 * One dot at [price]. [value] is signed lots: positive for buyers, negative for sellers.
 * [size] is the dot's size as a fraction of the largest dot, 0..1.
 */
data class Bubble(val price: Long, val value: Long, val size: Double)

object BubbleMath {
    /** A dot of one coin is [REF_RADIUS_DP] across the radius; radii are clamped to [MIN_RADIUS_DP]..[MAX_RADIUS_DP]. */
    const val REF_COINS = 1.0
    const val REF_RADIUS_DP = 7.0
    const val MIN_RADIUS_DP = 2.5
    const val MAX_RADIUS_DP = 18.0

    /** Area grows with volume: the radius with its square root, as a fraction of [MAX_RADIUS_DP]. */
    fun sizeOf(coins: Double): Double =
        (REF_RADIUS_DP * sqrt(max(coins, 0.0) / REF_COINS) / MAX_RADIUS_DP).coerceIn(MIN_RADIUS_DP / MAX_RADIUS_DP, 1.0)

    /**
     * The dots for the first [n] rows, in row order.
     * Total: a buy dot and a sell dot per price, each side only when it reaches [minLots].
     * Delta: one dot per price, sized by |buy - sell|, only when that reaches [minLots]; none when delta is zero.
     */
    fun dots(
        prices: LongArray, buys: LongArray, sells: LongArray, n: Int,
        mode: BubbleMode, minLots: Long, coinsPerLot: Double,
    ): List<Bubble> {
        val out = ArrayList<Bubble>(n * 2)
        for (i in 0 until n) {
            val price = prices[i]
            val buy = buys[i]
            val sell = sells[i]
            if (mode == BubbleMode.TOTAL) {
                if (buy > 0 && buy >= minLots) out.add(Bubble(price, buy, sizeOf(buy * coinsPerLot)))
                if (sell > 0 && sell >= minLots) out.add(Bubble(price, -sell, sizeOf(sell * coinsPerLot)))
            } else {
                val delta = buy - sell
                if (delta != 0L && abs(delta) >= minLots) out.add(Bubble(price, delta, sizeOf(abs(delta) * coinsPerLot)))
            }
        }
        return out
    }
}
