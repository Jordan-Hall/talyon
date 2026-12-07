package com.golddesk.mobile.chart

import java.util.Locale
import kotlin.math.abs
import kotlin.math.pow
import kotlin.math.roundToLong

/**
 * What lies between two points on the chart: MT5's electronic ruler.
 *
 * The distance is in points, not pips. A point is the last digit of the quote
 * — 0.01 on a two-digit instrument — so the same move reads as a bigger number
 * than it would in pips, and the two differ by a different factor on every
 * instrument. Points is what MT5 shows, and matching it means a measurement
 * taken here and one taken there are the same number.
 */
data class Measurement(
    val points: Long,
    val pct: Double,
    val move: Double,
    val bars: Int,
    val seconds: Long,
)

fun measurement(fromPrice: Double, toPrice: Double, bars: Int, tfSeconds: Long, digits: Int): Measurement {
    val move = toPrice - fromPrice
    val point = 10.0.pow(-digits)
    return Measurement(
        points = if (point > 0) (move / point).roundToLong() else 0L,
        pct = if (fromPrice != 0.0) move / fromPrice * 100.0 else 0.0,
        move = move,
        bars = bars,
        seconds = bars.toLong() * tfSeconds,
    )
}

/** "4d", "3h 15m", "45m" — the span in the largest unit that says something. */
fun spanText(seconds: Long): String {
    val s = abs(seconds)
    val d = s / 86_400
    val h = s % 86_400 / 3600
    val m = s % 3600 / 60
    return when {
        d > 0 && h > 0 -> "${d}d ${h}h"
        d > 0 -> "${d}d"
        h > 0 && m > 0 -> "${h}h ${m}m"
        h > 0 -> "${h}h"
        else -> "${m}m"
    }
}

/** The two lines MT5 puts in the box, in its order and its wording. */
fun Measurement.lines(digits: Int): List<String> = listOf(
    String.format(Locale.UK, "%d points (%+.2f%%, %+.${digits}f)", points, pct, move),
    String.format(Locale.UK, "%d bars, %s", bars, spanText(seconds)),
)
