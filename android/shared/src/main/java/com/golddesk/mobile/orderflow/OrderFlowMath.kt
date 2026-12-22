package com.golddesk.mobile.orderflow

import com.golddesk.mobile.orderflow.sources.CmeMarket
import java.util.Locale
import kotlin.math.abs
import kotlin.math.ln
import kotlin.math.pow
import kotlin.math.roundToLong

/**
 * The heatmap's colours: a 256-step sequential ramp from dark blue through
 * grey-teal to yellow, after cividis, which reads the same to colour-blind
 * eyes. Never red against green. Index 0 is "no resting size worth showing"
 * and is transparent, so the chart's own ground shows through.
 *
 * Packed by hand as ARGB ints, so it needs nothing from Android and is the
 * same in unit tests as on the phone.
 */
object HeatColours {
    const val STEPS = 256

    /** Cividis at 0, ¼, ½, ¾ and 1. */
    private val STOPS = intArrayOf(0x00224E, 0x3F4D6B, 0x7C7B78, 0xBCAF6F, 0xFEE838)

    /** ARGB for each level; built once. */
    val LUT: IntArray = IntArray(STEPS) { i -> if (i == 0) 0 else colourAt(i / (STEPS - 1).toDouble()) }

    private fun colourAt(f: Double): Int {
        val pos = f.coerceIn(0.0, 1.0) * (STOPS.size - 1)
        val k = pos.toInt().coerceAtMost(STOPS.size - 2)
        val u = pos - k
        val a = STOPS[k]; val b = STOPS[k + 1]
        fun ch(shift: Int): Int {
            val x = (a shr shift) and 0xFF
            val y = (b shr shift) and 0xFF
            return (x + (y - x) * u).toInt().coerceIn(0, 255)
        }
        // Thin size is faint, thick size is solid: the candles stay readable over it.
        val alpha = (70 + 170 * f).toInt().coerceIn(0, 255)
        return (alpha shl 24) or (ch(16) shl 16) or (ch(8) shl 8) or ch(0)
    }

    /**
     * Level 0..255 for [q] lots against the scale: 0 at or below [lo], 255 at
     * or above [hi], `ln(q/lo) / ln(hi/lo)` between (docs/ORDERFLOW.md).
     * Callers pass a usable scale ([HeatScale.effective]); a broken one draws nothing.
     */
    fun level(q: Long, lo: Long, hi: Long): Int {
        if (q <= 0 || lo <= 0 || hi <= lo || q <= lo) return 0
        if (q >= hi) return STEPS - 1
        val f = ln(q.toDouble() / lo) / ln(hi.toDouble() / lo)
        return (f * (STEPS - 1)).toInt().coerceIn(1, STEPS - 1)
    }
}

/** The colour scale actually used, in lots. */
data class HeatScale(val lo: Long, val hi: Long) {
    companion object {
        /**
         * A fixed scale from the settings first; then the frame's own; and
         * when the frame has none (`lo = hi = 0`, the hub's histogram not
         * warmed up) the one the phone worked out from the cells
         * ([OrderFlowStore.autoLo], [OrderFlowStore.autoHi]).
         */
        fun effective(frameLo: Long, frameHi: Long, autoLo: Long, autoHi: Long, fixedLo: Long? = null, fixedHi: Long? = null): HeatScale {
            if (fixedLo != null && fixedHi != null && fixedLo > 0 && fixedHi > fixedLo) return HeatScale(fixedLo, fixedHi)
            if (frameLo > 0 && frameHi > frameLo) return HeatScale(frameLo, frameHi)
            // Below lo draws nothing, so start just under the 20th percentile.
            val lo = (autoLo - 1).coerceAtLeast(1)
            return HeatScale(lo, autoHi.coerceAtLeast(lo + 1))
        }
    }
}

/**
 * Exchange prices are not the broker's chart prices. The offset is
 * `chart mid − order-flow mid`, averaged over the last [window] samples, so
 * one odd quote does not move every level on the chart.
 */
class OffsetAverager(private val window: Int = 120, private val minSamples: Int = 3) {
    private val samples = DoubleArray(window)
    private var next = 0
    private var count = 0
    private var sum = 0.0

    @Synchronized
    fun add(chartMid: Double, flowMid: Double) {
        if (!chartMid.isFinite() || !flowMid.isFinite() || chartMid <= 0 || flowMid <= 0) return
        val d = chartMid - flowMid
        if (count == window) sum -= samples[next] else count++
        samples[next] = d
        sum += d
        next = (next + 1) % window
    }

    /** The averaged offset, or null until there are enough samples to trust. */
    @Synchronized
    fun offset(): Double? = if (count >= minSamples) sum / count else null

    @Synchronized
    fun count(): Int = count

    @Synchronized
    fun clear() { next = 0; count = 0; sum = 0.0; java.util.Arrays.fill(samples, 0.0) }
}

object OrderFlowAlign {
    fun scale(pd: Int): Double = 10.0.pow(pd)

    /** An order-flow price (integer units) as a plain price. */
    fun price(units: Long, pd: Int): Double = units / scale(pd)

    /** The middle of the best bid and ask, or null when either side is empty. */
    fun mid(bb: Long, ba: Long, pd: Int): Double? = if (bb > 0 && ba > 0) (bb + ba) / 2.0 / scale(pd) else null

    /**
     * A ladder price as the price to send to the broker: shifted by the offset
     * and rounded to the broker's digits.
     */
    fun brokerPrice(units: Long, pd: Int, offset: Double, digits: Int): Double {
        val raw = price(units, pd) + offset
        val f = 10.0.pow(digits.coerceIn(0, 10))
        return (raw * f).roundToLong() / f
    }

    /** "Aligned to your chart: −$12.40". A minus sign for a negative offset, none for zero. */
    fun label(offset: Double): String = "Aligned to your chart: " + signedDollars(offset)

    /**
     * Gold futures on the spot chart: "COMEX gold futures order flow, aligned
     * to spot by −$12.40". The offset is spot mid − futures mid, averaged.
     */
    fun goldLabel(offset: Double): String = "COMEX gold futures order flow, aligned to spot by " + signedDollars(offset)

    /** The same for any market: gold as [goldLabel], the rest in their own price units. */
    fun marketLabel(market: CmeMarket, offset: Double): String {
        if (market.gold) return goldLabel(offset)
        val body = String.format(Locale.UK, "%,.${maxOf(1, market.decimals)}f", abs(offset))
        val sign = if (body.none { it in '1'..'9' }) "" else if (offset > 0) "+" else "−"
        return "${market.exchange} ${market.label} futures order flow, aligned to your chart by $sign$body"
    }

    fun signedDollars(v: Double): String {
        val cents = (v * 100).roundToLong()
        val body = "$" + String.format(Locale.UK, "%,.2f", abs(cents) / 100.0)
        return when {
            cents > 0 -> "+$body"
            cents < 0 -> "−$body"
            else -> body
        }
    }
}

/**
 * The coins the hub reads from the public exchange feeds, as
 * crates/talyon-orderflow/src/crypto.rs lists them. [sizeX] is how many more
 * coins than bitcoin make the same dollars, for size settings' defaults.
 */
enum class CryptoCoin(val sym: String, val unit: String, val sizeX: Double, private val names: List<String>) {
    BTC("BTCUSD", "BTC", 1.0, listOf("BTCUSD", "XBTUSD")),
    ETH("ETHUSD", "ETH", 30.0, listOf("ETHUSD")),
    SOL("SOLUSD", "SOL", 600.0, listOf("SOLUSD")),
    XRP("XRPUSD", "XRP", 45_000.0, listOf("XRPUSD"));

    companion object {
        /** The coin a broker's chart symbol is: BTCUSD, BTCUSD.r, ETHUSDm and so on; a USDT pair counts too. */
        fun forChart(chartSymbol: String): CryptoCoin? {
            val s = chartSymbol.trim().uppercase(Locale.UK)
            return entries.firstOrNull { c -> c.names.any { s.startsWith(it) } }
        }

        fun bySym(sym: String?): CryptoCoin? = entries.firstOrNull { it.sym == sym }
    }
}

object OrderFlowSymbols {
    /**
     * The hub's symbol for a chart symbol, or null when the hub has no order
     * flow for it: the coins in [CryptoCoin]. The broker may call Bitcoin
     * BTCUSD, BTCUSD.r, BTCUSDm and so on.
     */
    fun forChart(chartSymbol: String): String? = CryptoCoin.forChart(chartSymbol)?.sym

    /** Spot gold as brokers name it: XAUUSD, XAUUSD.r, XAUUSDm, GOLD, GOLD.i and so on. */
    fun isGold(chartSymbol: String): Boolean {
        val s = chartSymbol.trim().uppercase(Locale.UK)
        return s.startsWith("XAUUSD") || s.startsWith("GOLD")
    }
}

/** Sizes and words for order flow, free of Compose so they are tested. */
object OrderFlowWords {
    /** Lots as coins: one lot is `lot / 10^qd` coins. */
    fun coins(lots: Long, lot: Long, qd: Int): Double = lots.toDouble() * lot / 10.0.pow(qd)

    /** Coins back to whole lots, at least one. */
    fun lots(coins: Double, lot: Long, qd: Int): Long {
        if (lot <= 0 || !coins.isFinite() || coins <= 0) return 1
        return (coins * 10.0.pow(qd) / lot).roundToLong().coerceAtLeast(1)
    }

    fun size(coins: Double): String = when {
        coins == 0.0 -> "0"
        abs(coins) >= 100 -> String.format(Locale.UK, "%,.0f", coins)
        abs(coins) >= 10 -> String.format(Locale.UK, "%.1f", coins)
        else -> String.format(Locale.UK, "%.2f", coins)
    }

    /** What a size is counted in, from the stream's meta: BTC, futures contracts or broker lots. */
    /** The tape speed badge: "Fast · 5.3/s", from the short-window rate. */
    fun pace(p: OfPace): String {
        val word = when (p.pace) { "fast" -> "Fast"; "slow" -> "Slow"; else -> "Normal" }
        return word + " · " + String.format(java.util.Locale.ROOT, "%.1f", p.shortTps) + "/s"
    }

    fun unit(meta: OfMeta?): String = when {
        meta == null -> ""
        meta.source.endsWith("futures order flow") -> "contracts"
        meta.source.startsWith("Broker depth") -> "lots"
        else -> CryptoCoin.bySym(meta.sym)?.unit ?: "BTC"
    }

    /** A size as this stream counts it: whole contracts without decimals, coins and lots as [size]. */
    fun amount(v: Double, meta: OfMeta?): String =
        if (meta != null && meta.qd == 0 && meta.lot == 1L) String.format(Locale.UK, "%,.0f", v) else size(v)

    /** [delta] in this stream's units. */
    fun delta(v: Double, meta: OfMeta?): String = when {
        meta == null || meta.qd != 0 || meta.lot != 1L -> delta(v)
        v >= 0.5 -> "▲ +" + amount(v, meta)
        v <= -0.5 -> "▼ −" + amount(-v, meta)
        else -> "0"
    }

    /** A delta with its arrow and sign: "▲ +1.25", "▼ −0.40", "0". */
    fun delta(coins: Double): String = when {
        coins > 0.0049 -> "▲ +" + size(coins)
        coins < -0.0049 -> "▼ −" + size(-coins)
        else -> "0"
    }

    /** A venue's state as a shape and words. */
    fun venueState(state: String): String = when (state) {
        "live" -> "● live"
        "syncing" -> "◐ catching up"
        "stale" -> "▲ paused, re-syncing"
        "empty" -> "○ no data yet"
        else -> "○ $state"
    }

    /**
     * Never a data vendor's name: the hub's own labels are "Exchange 1" and so
     * on; an exchange ("COMEX") or "Your broker" is shown as it is.
     */
    fun venueLabel(meta: OfMeta?, id: Int): String =
        meta?.venues?.firstOrNull { it.id == id }?.label?.takeIf { it.startsWith("Exchange") || it in PLAIN_VENUES } ?: "Exchange ${id + 1}"

    private val PLAIN_VENUES = CmeMarket.ALL.map { it.exchange }.toSet() + "Your broker"

    fun refused(reason: String): String = when (reason) {
        "off" -> "Order flow is not switched on for this app."
        "unknown_symbol" -> "There is no order flow for this market."
        "not_running" -> "Order flow is not running on the server just now. It will try again when the connection restarts."
        else -> "Order flow is not available just now."
    }

    /** What a detector mark saw, in words. */
    fun markWords(what: String): String = when (what) {
        "large_lot" -> "Large trade"
        "sweep" -> "Sweep through several prices"
        "stop_run" -> "Stop run past the recent high or low"
        "iceberg" -> "Hidden size refilling (iceberg)"
        "absorption" -> "Absorption: heavy trading, little movement"
        "pulled" -> "Resting size pulled"
        "wall" -> "Wall"
        else -> what.replace('_', ' ')
    }

    /** The letter drawn on the chart for a mark. */
    fun markLetter(what: String): String = when (what) {
        "large_lot" -> "L"
        "sweep" -> "S"
        "stop_run" -> "R"
        "iceberg" -> "I"
        "absorption" -> "A"
        "pulled" -> "P"
        "wall" -> "W"
        else -> "?"
    }

    /** Decimal places a price needs at this tick, e.g. 0 for $1 cells in cents. */
    fun priceDigits(tick: Long, pd: Int): Int {
        var d = pd
        var t = tick
        while (d > 0 && t % 10 == 0L) { t /= 10; d-- }
        return d
    }

    fun price(units: Long, pd: Int, digits: Int): String =
        String.format(Locale.UK, "%,.${digits}f", OrderFlowAlign.price(units, pd))
}
