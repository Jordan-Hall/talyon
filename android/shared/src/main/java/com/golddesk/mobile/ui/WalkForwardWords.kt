package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import com.golddesk.mobile.data.WalkForward
import com.golddesk.mobile.data.WalkForwardSummary
import java.util.Locale

/** A walk-forward result in plain words: passed or not, what happened out of sample, and what the Quality gate does about it. */
internal object WalkForwardWords {
    const val BUTTON = "Walk-forward test"
    const val BUSY = "Testing…"
    const val PROGRESS = "Choosing on earlier candles and judging on later ones it has not seen. This can take a minute or two."
    const val INTRO = "Chooses the strategy on earlier candles, then judges it on the latest candles it never saw. This is the test the Quality gate asks for."

    fun headline(w: WalkForward): String =
        if (w.passed) "Passed the walk-forward test" else "Did not pass the walk-forward test"

    /** The out-of-sample result in one or two sentences. */
    fun outOfSample(w: WalkForward, currency: String): String {
        val h = w.holdout
        if (h.closed == 0) return "On the latest candles it had not seen, it made no trades."
        val cash = Money.format(h.net, currency, signed = true)
        val pf = h.profitFactor?.let { ", profit factor ${"%.2f".format(Locale.UK, it)}" }.orEmpty()
        return "On the latest candles it had not seen: ${trades(h.closed)}, ${h.wins} won, $cash$pf."
    }

    /** How the earlier candles, where it was chosen, compare; empty when it made no trades there. */
    fun training(s: WalkForwardSummary, currency: String): String {
        if (s.closed == 0) return ""
        val cash = Money.format(s.net, currency, signed = true)
        return "Earlier candles, where it was chosen: ${trades(s.closed)}, $cash."
    }

    /** What the Quality gate now does with the strategy. */
    fun gate(w: WalkForward): String =
        if (w.passed) "The Quality gate will let it trade on its own while this result is recent."
        else "The Quality gate will keep it alert-only: it can tell you about a setup but will not place trades itself."

    /** Why it did not pass, in the engine's words; null when it passed. */
    fun why(w: WalkForward): String? =
        if (w.passed) null else w.reason?.trim()?.takeIf { it.isNotEmpty() }?.let { "Why: " + it.replaceFirstChar { c -> c.uppercase() } + if (it.endsWith(".")) "" else "." }

    private fun trades(n: Int) = if (n == 1) "1 trade" else "$n trades"

}
