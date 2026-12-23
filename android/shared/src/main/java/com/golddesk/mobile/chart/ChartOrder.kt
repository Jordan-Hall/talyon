package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreCommands
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.StopRules
import kotlinx.serialization.json.JsonObject
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToLong

/**
 * An order being drawn on the chart. Nothing here sends anything. [kind] is set
 * when a line is put down, never by a moving price, so what is being agreed to
 * cannot change by itself. [sl] and [tp] are 0 for none: nothing is added unless
 * the trader, or one of their own rules, asks for it.
 */
data class OrderDraft(
    val symbol: String,
    val buy: Boolean,
    /** "limit" or "stop". */
    val kind: String,
    val entry: Double,
    val lots: Double,
    val sl: Double = 0.0,
    val tp: Double = 0.0,
    /** The account it was drawn for (CoreSession.accountKey): it is only ever sent there. */
    val account: String = "",
)

enum class OrderLine { ENTRY, STOP, TARGET }

/** The same rules and words as the web chart (web/src/chart/chartOrder.ts). */
object ChartOrder {
    fun at(price: Double, digits: Int): Double {
        val f = Math.pow(10.0, digits.toDouble())
        return (price * f).roundToLong() / f
    }

    /** Below the price to buy is a limit, above it is a stop. Selling is the reverse. */
    fun kindAt(buy: Boolean, price: Double, bid: Double, ask: Double): String =
        if (buy) (if (price < ask) "limit" else "stop") else if (price > bid) "limit" else "stop"

    /** Whether a price button let go at [x], [y] of the chart was let go over the candles: anywhere else places nothing. */
    fun dropped(x: Float, y: Float, plotWidth: Float, plotHeight: Float): Boolean = x >= 0f && y >= 0f && x <= plotWidth && y <= plotHeight

    /** A new order at [price], with no stop or target. */
    fun new(symbol: String, buy: Boolean, price: Double, bid: Double, ask: Double, lots: Double, digits: Int): OrderDraft {
        val entry = at(price, digits)
        return OrderDraft(symbol, buy, kindAt(buy, entry, bid, ask), entry, lots)
    }

    /** [d] with a stop or target where there is room for it on a chart showing [range], ready to be dragged. */
    fun addLine(d: OrderDraft, line: OrderLine, range: Double, digits: Int): OrderDraft {
        val up = if (d.buy) 1 else -1
        return when (line) {
            OrderLine.ENTRY -> d
            OrderLine.STOP -> d.copy(sl = at(d.entry - up * range * 0.1, digits))
            // A target starts at twice the stop's distance.
            OrderLine.TARGET -> d.copy(tp = at(d.entry + up * (if (d.sl > 0) abs(d.entry - d.sl) * 2 else range * 0.2), digits))
        }
    }

    /** [d] with a line at a new price. Moving the entry takes any stop and target with it. */
    fun move(d: OrderDraft, line: OrderLine, price: Double, bid: Double, ask: Double, digits: Int): OrderDraft {
        val p = at(price, digits)
        return when (line) {
            OrderLine.STOP -> d.copy(sl = p)
            OrderLine.TARGET -> d.copy(tp = p)
            OrderLine.ENTRY -> {
                val by = p - d.entry
                d.copy(kind = kindAt(d.buy, p, bid, ask), entry = p, sl = if (d.sl == 0.0) 0.0 else at(d.sl + by, digits), tp = if (d.tp == 0.0) 0.0 else at(d.tp + by, digits))
            }
        }
    }

    fun priceOf(d: OrderDraft, line: OrderLine): Double = when (line) { OrderLine.ENTRY -> d.entry; OrderLine.STOP -> d.sl; OrderLine.TARGET -> d.tp }

    /** A size the broker takes, nearest to [lots]. */
    fun brokerLots(lots: Double, spec: CoreSpec): Double {
        val step = spec.volumeStep.takeIf { it > 0 } ?: 0.01
        val steps = ((if (lots.isFinite()) lots else 0.0) / step).roundToLong()
        return at((steps * step).coerceAtMost(spec.volumeMax).coerceAtLeast(spec.volumeMin), 8)
    }

    /** Why this order cannot be sent as it is drawn, in words, or null when it can. */
    fun problem(d: OrderDraft, bid: Double, ask: Double, spec: CoreSpec, stopRule: String?): String? {
        if (!(bid > 0 && ask > 0)) return "Waiting for a live price."
        if (!(d.entry > 0)) return "Enter the price."
        if (kindAt(d.buy, d.entry, bid, ask) != d.kind) return "The price has passed your entry, so this can’t be a ${d.kind} there now. Move the entry, or cancel."
        if (d.sl == 0.0 && stopRule != null) return StopRules.ask(stopRule)
        if (!(d.sl >= 0)) return "Enter the stop, or remove it."
        if (!(d.tp >= 0)) return "Enter the target, or remove it."
        if (d.sl > 0 && (if (d.buy) d.sl >= d.entry else d.sl <= d.entry)) return "The stop must be ${if (d.buy) "below" else "above"} the entry."
        if (d.tp > 0 && (if (d.buy) d.tp <= d.entry else d.tp >= d.entry)) return "The target must be ${if (d.buy) "above" else "below"} the entry."
        if (!(d.lots > 0) || abs(brokerLots(d.lots, spec) - d.lots) > 1e-8)
            return "Size must be ${plain(spec.volumeMin)} to ${plain(spec.volumeMax)} lots, in steps of ${plain(spec.volumeStep)}."
        return null
    }

    private fun plain(v: Double) = if (v == Math.rint(v)) v.toLong().toString() else java.math.BigDecimal.valueOf(v).stripTrailingZeros().toPlainString()

    /** What the order is, in words: "Buy limit". */
    fun words(d: OrderDraft): String = "${if (d.buy) "Buy" else "Sell"} ${d.kind}"

    /** Money at the stop or target. Null when there is none, or when the broker has not said what a tick is worth. */
    fun money(d: OrderDraft, line: OrderLine, spec: CoreSpec): Double? {
        val level = priceOf(d, line)
        if (!(spec.tickSize > 0 && spec.tickValue > 0 && d.entry > 0 && level > 0 && d.lots > 0)) return null
        return (level - d.entry) * (if (d.buy) 1 else -1) * d.lots * spec.tickValue / spec.tickSize
    }

    fun command(d: OrderDraft): JsonObject =
        CoreCommands.pending(d.symbol, "${if (d.buy) "buy" else "sell"}_${d.kind}", d.lots, d.entry, d.sl, d.tp, comment = "chart")

    fun price(v: Double, digits: Int): String = String.format(Locale.UK, "%.${digits}f", v)
}

/** Only whether Buy and Sell ask first: a stop and target can be added either way. Turning it on is asked about once; turning it off never is. */
object OneClickWords {
    const val TITLE = "Turn on 1-click trading?"
    const val YES = "Turn on 1-click"
    const val NO = "Keep asking me"
    const val OFF = "1-click is off. You confirm each order first."
    const val ON = "1-click is on. Buy and Sell are sent at once."

    fun body(account: String, stopRule: String?): String = (if (account.isBlank()) "" else "$account. ") +
        "Buy and Sell are sent at once, with no confirmation. A stop and target can still be added. " +
        (if (stopRule != null) "Your rule still counts: ${stopRule.trim().trimEnd('.')}." else "Your own rules still apply.")
}
