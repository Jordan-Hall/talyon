package com.golddesk.mobile.orderflow

import android.content.Context
import android.content.SharedPreferences

/**
 * How order flow is drawn on this phone. Sizes are in the stream's own units,
 * as the user reads them: coins for crypto, contracts for gold futures.
 */
data class OrderFlowPrefs(
    /** Order flow on the chart at all; off until the user turns it on. */
    val show: Boolean = false,
    /** Which exchanges are merged; at least one. */
    val venues: Set<Int> = setOf(0, 1, 2),
    /** Colour scale from the data (true) or the fixed range below. */
    val autoScale: Boolean = true,
    val fixedLoCoins: Double = 0.1,
    val fixedHiCoins: Double = 20.0,
    /** Smallest traded size drawn as a bubble. */
    val bubbleMinCoins: Double = 0.05,
    /** Ladder rows with at least this much resting are marked. */
    val largeLotCoins: Double = 2.0,
    val ladder: Boolean = false,
    /** The latest trades as a list, under the ladder. */
    val tape: Boolean = false,
    /** The session's volume profile on the chart's right edge; off until the user turns it on. */
    val profile: Boolean = false,
    /** Imbalance stacks as ticks beside finished candles; off until the user turns it on. */
    val imbalance: Boolean = false,
    /** Session levels (previous POC, VAH, VAL and naked POCs) as lines across the chart; off until the user turns them on. */
    val showLevels: Boolean = false,
    /** Smallest trade listed on the tape. */
    val tapeMinCoins: Double = 0.05,
    val marks: Boolean = true,
    /** Mark kinds (MarkFilter.KINDS) the chart leaves out; none hidden by default. */
    val hiddenMarks: Set<String> = emptySet(),
    /** How many marks are drawn: Quiet hides the smaller half, Normal and Busy draw all. */
    val markLevel: MarkLevel = MarkLevel.NORMAL,
    /** Volume dots sized and coloured by total traded (Total) or by net buy minus sell (Delta). */
    val bubbleMode: BubbleMode = BubbleMode.TOTAL,
) {
    fun venueList(): List<Int> = venues.filter { it in 0..2 }.sorted().ifEmpty { listOf(0, 1, 2) }

    companion object {
        /** Gold futures: whole contracts; large and bubble sizes near the engine's own gold thresholds. */
        val GOLD = OrderFlowPrefs(venues = setOf(0), fixedLoCoins = 1.0, fixedHiCoins = 100.0, bubbleMinCoins = 1.0, tapeMinCoins = 1.0, largeLotCoins = 25.0)
        val GOLD_BUBBLE_CHOICES = listOf(1.0, 2.0, 5.0, 10.0, 25.0)
        val GOLD_LARGE_CHOICES = listOf(10.0, 25.0, 50.0, 100.0)
        val GOLD_LO_CHOICES = listOf(1.0, 2.0, 5.0)
        val GOLD_HI_CHOICES = listOf(50.0, 100.0, 250.0)

        val BUBBLE_CHOICES = listOf(0.01, 0.05, 0.1, 0.5, 1.0)
        val LARGE_CHOICES = listOf(0.5, 1.0, 2.0, 5.0, 10.0)
        val LO_CHOICES = listOf(0.01, 0.1, 0.5)
        val HI_CHOICES = listOf(5.0, 20.0, 50.0)

        /** A coin's defaults: Bitcoin's sizes in that coin's units ([CryptoCoin.sizeX] more coins). */
        fun forCoin(coin: CryptoCoin): OrderFlowPrefs {
            val d = OrderFlowPrefs()
            val x = coin.sizeX
            return d.copy(fixedLoCoins = d.fixedLoCoins * x, fixedHiCoins = d.fixedHiCoins * x, bubbleMinCoins = d.bubbleMinCoins * x,
                largeLotCoins = d.largeLotCoins * x, tapeMinCoins = d.tapeMinCoins * x)
        }

        /** A size choice list in a coin's units. */
        fun scaled(choices: List<Double>, coin: CryptoCoin?): List<Double> = coin?.let { c -> choices.map { it * c.sizeX } } ?: choices

        fun encodeVenues(v: Set<Int>): String = v.filter { it in 0..2 }.sorted().joinToString(",")

        fun decodeVenues(s: String?): Set<Int> =
            s.orEmpty().split(',').mapNotNull { it.trim().toIntOrNull() }.filter { it in 0..2 }.toSet().ifEmpty { setOf(0, 1, 2) }

        fun encodeKinds(k: Set<String>): String = k.filter { it in MarkFilter.KINDS }.sorted().joinToString(",")

        fun decodeKinds(s: String?): Set<String> =
            s.orEmpty().split(',').map { it.trim() }.filter { it in MarkFilter.KINDS }.toSet()
    }
}

/**
 * Kept in plain preferences: nothing here is secret. Each futures market keeps
 * its own, in contracts; gold's has no [market]. Each coin other than Bitcoin
 * keeps its own too, in its units; Bitcoin keeps the file it always had.
 */
class OrderFlowSettings(context: Context, private val gold: Boolean = false, market: String? = null, private val coin: CryptoCoin? = null) {
    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(
            when {
                !gold && (coin == null || coin == CryptoCoin.BTC) -> "orderflow"
                !gold -> "orderflow_crypto_${coin!!.unit}"
                market == null -> "orderflow_gold_view"
                else -> "orderflow_view_$market"
            },
            Context.MODE_PRIVATE,
        )

    fun load(): OrderFlowPrefs {
        val d = if (gold) OrderFlowPrefs.GOLD else if (coin != null) OrderFlowPrefs.forCoin(coin) else OrderFlowPrefs()
        return OrderFlowPrefs(
            show = prefs.getBoolean("show", d.show),
            venues = if (gold) d.venues else OrderFlowPrefs.decodeVenues(prefs.getString("venues", null)),
            autoScale = prefs.getBoolean("auto_scale", d.autoScale),
            fixedLoCoins = prefs.getString("fixed_lo", null)?.toDoubleOrNull()?.takeIf { it > 0 } ?: d.fixedLoCoins,
            fixedHiCoins = prefs.getString("fixed_hi", null)?.toDoubleOrNull()?.takeIf { it > 0 } ?: d.fixedHiCoins,
            bubbleMinCoins = prefs.getString("bubble_min", null)?.toDoubleOrNull()?.takeIf { it > 0 } ?: d.bubbleMinCoins,
            largeLotCoins = prefs.getString("large_lot", null)?.toDoubleOrNull()?.takeIf { it > 0 } ?: d.largeLotCoins,
            ladder = prefs.getBoolean("ladder", d.ladder),
            tape = prefs.getBoolean("tape", d.tape),
            profile = prefs.getBoolean("profile", d.profile),
            imbalance = prefs.getBoolean("imbalance", d.imbalance),
            showLevels = prefs.getBoolean("show_levels", d.showLevels),
            tapeMinCoins = prefs.getString("tape_min", null)?.toDoubleOrNull()?.takeIf { it > 0 } ?: d.tapeMinCoins,
            marks = prefs.getBoolean("marks", d.marks),
            hiddenMarks = if (prefs.contains("marks_hidden")) OrderFlowPrefs.decodeKinds(prefs.getString("marks_hidden", null)) else d.hiddenMarks,
            markLevel = MarkLevel.values().firstOrNull { it.name == prefs.getString("mark_level", null) } ?: d.markLevel,
            bubbleMode = BubbleMode.values().firstOrNull { it.name == prefs.getString("bubble_mode", null) } ?: d.bubbleMode,
        )
    }

    fun save(p: OrderFlowPrefs) {
        prefs.edit()
            .putBoolean("show", p.show)
            .putString("venues", OrderFlowPrefs.encodeVenues(p.venues))
            .putBoolean("auto_scale", p.autoScale)
            .putString("fixed_lo", p.fixedLoCoins.toString())
            .putString("fixed_hi", p.fixedHiCoins.toString())
            .putString("bubble_min", p.bubbleMinCoins.toString())
            .putString("large_lot", p.largeLotCoins.toString())
            .putBoolean("ladder", p.ladder)
            .putBoolean("tape", p.tape)
            .putBoolean("profile", p.profile)
            .putBoolean("imbalance", p.imbalance)
            .putBoolean("show_levels", p.showLevels)
            .putString("tape_min", p.tapeMinCoins.toString())
            .putBoolean("marks", p.marks)
            .putString("marks_hidden", OrderFlowPrefs.encodeKinds(p.hiddenMarks))
            .putString("mark_level", p.markLevel.name)
            .putString("bubble_mode", p.bubbleMode.name)
            .apply()
    }
}
