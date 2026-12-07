package com.golddesk.mobile.ui

import com.golddesk.mobile.chart.MarkKind
import com.golddesk.mobile.chart.ReviewWindows
import com.golddesk.mobile.chart.TradeMark
import com.golddesk.mobile.chart.TradeReview
import com.golddesk.mobile.data.Backtest
import com.golddesk.mobile.data.BacktestTrade
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.GroupBacktest
import com.golddesk.mobile.data.Robustness
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.data.Sweep
import com.golddesk.mobile.data.SweepAxis
import com.golddesk.mobile.data.SweepCell
import com.golddesk.mobile.data.SweepChoice
import java.util.Locale

/**
 * The words and pure helpers behind the deeper backtest pieces: Split by
 * session and its copies, testing the copies together, How far to trust it,
 * Try a range of settings, and a tested trade on the chart. Kept apart from
 * the composables so they can be tested on the JVM.
 */
object BacktestDepthWords {

    // ---- Split by session ----------------------------------------------------

    const val SPLIT_TITLE = "Split by session"
    const val SPLIT_BODY = "Make one copy for each session this strategy trades in. " +
        "Each copy starts off, and you can change its hours, stop, target and risk."
    const val SPLIT_KEEP = "Keep it as it is"
    const val SPLIT_BUSY = "Splitting…"
    const val GROUP_TITLE = "Test the sessions together"
    const val GROUP_BUSY = "Testing the sessions…"
    const val GROUP_INTRO = "Replays its session copies together on one account, never holding more trades at once than its limit."

    /** The session copies of the strategy with [id], in the order saved. */
    fun copiesOf(id: String, all: List<Strategy>): List<Strategy> = all.filter { it.splitFrom.isNotEmpty() && it.splitFrom == id }

    /**
     * Whether Split by session is offered: a strategy of your own (not a
     * built-in one) that is not a copy and has no copies yet.
     */
    fun canSplit(st: Strategy?, builtIn: Boolean, all: List<Strategy>): Boolean =
        st != null && !builtIn && st.splitFrom.isEmpty() && copiesOf(st.id, all).isEmpty()

    /** Whether Test the sessions together is offered: an original with copies, or a copy. */
    fun hasGroup(st: Strategy?, all: List<Strategy>): Boolean =
        st != null && (st.splitFrom.isNotEmpty() || copiesOf(st.id, all).isNotEmpty())

    /** "London and New York": the session a copy covers, read from the end of its id. */
    fun sessionLabel(copy: Strategy): String {
        val key = if (copy.splitFrom.isNotEmpty() && copy.id.startsWith(copy.splitFrom + "-")) copy.id.removePrefix(copy.splitFrom + "-")
            else copy.id.substringAfterLast('-')
        return SESSION_LABELS[key] ?: key.replace('-', ' ').replaceFirstChar { it.titlecase(Locale.UK) }
    }

    private val SESSION_LABELS = mapOf("asia" to "Asia", "london" to "London", "overlap" to "London and New York", "new-york" to "New York")

    /** "Copy of Break and retest for London"; null for an original. */
    fun copyLine(st: Strategy, all: List<Strategy>): String? {
        if (st.splitFrom.isEmpty()) return null
        val original = all.firstOrNull { it.id == st.splitFrom }
        return if (original != null) "Copy of ${original.name} for ${sessionLabel(st)}"
            else "A copy for ${sessionLabel(st)}. The strategy it was split from has been deleted."
    }

    /**
     * The list with each copy straight under its original, and whether to
     * indent it. A copy whose original is not in the list stays where it is,
     * not indented.
     */
    fun <T> grouped(items: List<T>, id: (T) -> String, splitFrom: (T) -> String): List<Pair<T, Boolean>> {
        val ids = items.map(id).toSet()
        val out = ArrayList<Pair<T, Boolean>>(items.size)
        for (item in items) {
            val parent = splitFrom(item)
            if (parent.isNotEmpty() && parent in ids) continue
            out += item to false
            val own = id(item)
            for (copy in items) if (splitFrom(copy) == own && own.isNotEmpty()) out += copy to true
        }
        return out
    }

    /** The list rows grouped as above. */
    fun groupedRows(rows: List<StrategyLabWords.Row>): List<Pair<StrategyLabWords.Row, Boolean>> = grouped(rows, { it.id }, { it.splitFrom })

    /**
     * An engine refusal as it came ("Turn off Break first: its session copies
     * trade the same hours."), without the "invalid:" code in front; any other
     * error is returned unchanged.
     */
    fun plainRefusal(e: Exception): Exception =
        if (e is CoreError && e.error == "invalid" && e.detail.isNotBlank()) IllegalStateException(e.detail, e) else e

    // ---- Test the sessions together -----------------------------------------

    /** "At most 2 trades open at once across the copies (limit 2)." */
    fun peakLine(g: GroupBacktest): String =
        "At most ${g.peakOpen} ${if (g.peakOpen == 1) "trade" else "trades"} open at once across the copies (limit ${g.maxPositions})."

    /** A part's name: the saved strategy with its id, else the id. */
    fun partName(part: Backtest, all: List<Strategy>): String {
        val st = all.firstOrNull { it.id == part.id } ?: return part.id
        return if (st.splitFrom.isNotEmpty()) sessionLabel(st) else st.name
    }

    /** "London: 12 trades, ▲ +3.40R". */
    fun partLine(part: Backtest, all: List<Strategy>): String =
        "${partName(part, all)}: ${part.trades} ${if (part.trades == 1) "trade" else "trades"}, ${BacktestWords.r(part.totalR)}"

    // ---- How far to trust it --------------------------------------------------

    const val TRUST_TITLE = "How far to trust it"

    /** "Would pass the quality check", or why it would not. */
    fun gateLine(r: Robustness): String =
        if (r.passesGate) "Would pass the quality check"
        else r.gateReason?.trim()?.takeIf { it.isNotEmpty() } ?: "Would not pass the quality check"

    /** The note under the data badge (why the quality is lower than asked for), or null. */
    fun dataNote(b: Backtest): String? = b.dataNote.trim().takeIf { it.isNotEmpty() }

    /** "Order flow in this test is estimated from volume…" for a strategy with an order-flow check, or null. */
    fun flowNote(b: Backtest): String? = b.flowNote.trim().takeIf { it.isNotEmpty() }

    // ---- Try a range of settings -------------------------------------------------

    const val SWEEP_TITLE = "Try a range of settings"
    const val SWEEP_INTRO = "Replays every pair of two settings on the same candles, and says how likely the best one is luck."
    const val SWEEP_BUSY = "Trying the settings…"
    const val SWEEP_PROGRESS = "Every pair is replayed, so this can take a few minutes. You can leave this page; it stops if you do."
    const val SWEEP_TOO_FEW = "This strategy has fewer than two settings the grid can try."
    const val MAX_VALUES = 6

    /** The two settings picked at first: the first two offered, or null with fewer than two. */
    fun defaultPair(choices: List<SweepChoice>): Pair<Int, Int>? = if (choices.size >= 2) 0 to 1 else null

    /** The side of the grid a choice gives: its key and at most [MAX_VALUES] values. */
    fun axis(c: SweepChoice): SweepAxis = SweepAxis(c.key, c.values.take(MAX_VALUES))

    /** Whether the two picks can be tried: two different settings, each with 1 to [MAX_VALUES] values. */
    fun pairOk(x: SweepChoice?, y: SweepChoice?): Boolean =
        x != null && y != null && x.key != y.key && x.values.isNotEmpty() && y.values.isNotEmpty()

    /** The cell in [row] (a [Sweep.y] value, down) and [col] (an [Sweep.x] value, across), or null. */
    fun cellAt(s: Sweep, row: Int, col: Int): SweepCell? {
        val cols = s.x.values.size
        if (row < 0 || col < 0 || col >= cols || row >= s.y.values.size) return null
        return s.cells.getOrNull(row * cols + col)
    }

    /** Whether the cell at [row], [col] is the best one. */
    fun isBest(s: Sweep, row: Int, col: Int): Boolean = s.best != null && s.best == row * s.x.values.size + col

    /** What a cell shows: its total R, "+2.4" or "−1.0", or a dash when the pair could not be tried. */
    fun cellText(c: SweepCell?): String = when {
        c == null || c.invalid != null -> "–"
        else -> signed(c.totalR, 1)
    }

    /** An axis value without needless decimals: "1.5", "2". */
    fun axisValue(v: Double): String = plainNumber(v)

    /** "Best: Stop (× ATR) 2, Target (R) 1.5, +6.2R over 14 trades.", or null with no best cell. */
    fun bestLine(s: Sweep): String? {
        val i = s.best ?: return null
        val cols = s.x.values.size
        if (cols == 0) return null
        val c = s.cells.getOrNull(i)?.takeIf { it.invalid == null } ?: return null
        return "Best: ${s.yLabel} ${axisValue(c.y)}, ${s.xLabel} ${axisValue(c.x)}, ${signed(c.totalR, 1)}R over ${c.trades} ${if (c.trades == 1) "trade" else "trades"}."
    }

    // ---- A tested trade on the chart ---------------------------------------------

    /** How many trades the list shows at first, and how many more each tap adds. */
    const val TRADES_PAGE = 50

    /** The trades to list, newest first, at most [count]. */
    fun tradesShown(b: Backtest, count: Int): List<BacktestTrade> = b.sample.asReversed().take(count.coerceAtLeast(0))

    /** "target", "stop", "moved stop": how a tested trade ended. */
    fun outcomeWord(outcome: String): String = when (outcome) {
        "target" -> "target"
        "stop" -> "stop"
        "managed_stop" -> "moved stop"
        "partials" -> "partials"
        "closed_by_rule" -> "closed by its rule"
        "open" -> "still open at the end"
        "" -> ""
        else -> outcome.replace('_', ' ')
    }

    /** When the trade opened and closed (UTC seconds): its fill and close, else its signal candle. */
    fun tradeTimes(t: BacktestTrade): Pair<Long, Long> {
        val open = if (t.entryTime > 0) t.entryTime else t.time
        val close = if (t.exitTime >= open && t.exitTime > 0) t.exitTime else open
        return open to close
    }

    /** "Entry 2031.20, stop 2025.00, target 2043.60, exit 2043.60 (target), +2.0 R". */
    fun tradeWords(t: BacktestTrade, digits: Int): String {
        val d = digits.coerceIn(0, 8)
        fun p(v: Double) = String.format(Locale.UK, "%.${d}f", v)
        val parts = mutableListOf("Entry ${p(t.entry)}")
        if (t.stop > 0) parts += "stop ${p(t.stop)}"
        if (t.target > 0) parts += "target ${p(t.target)}"
        val how = outcomeWord(t.outcome)
        parts += "exit ${p(t.exit)}" + if (how.isNotEmpty()) " ($how)" else ""
        parts += "${signed(t.r, 1)} R"
        return parts.joinToString(", ")
    }

    /** "▲ Buy" or "▼ Sell" and the name of the copy that took it, for a trade in a group test. */
    fun tradeTitle(t: BacktestTrade, all: List<Strategy>): String {
        val side = if (t.side.equals("buy", ignoreCase = true)) "${Glyph.UP} Buy" else "${Glyph.DOWN} Sell"
        if (t.strategy.isEmpty()) return side
        val st = all.firstOrNull { it.id == t.strategy }
        val who = when { st == null -> t.strategy; st.splitFrom.isNotEmpty() -> sessionLabel(st); else -> st.name }
        return "$side · $who"
    }

    /** A tested trade as the chart review reads it: the signal, the entry and the exit, with its stop and target. */
    fun tradeReview(t: BacktestTrade, symbol: String): TradeReview {
        val (open, close) = tradeTimes(t)
        val marks = buildList {
            if (t.time in 1 until open) add(TradeMark(MarkKind.SIGNAL, t.time, null))
            add(TradeMark(MarkKind.ENTRY, open, t.entry, t.lots))
            if (t.outcome != "open") add(TradeMark(MarkKind.EXIT, close, t.exit, t.lots))
        }
        return TradeReview(
            symbol = symbol, isBuy = t.side.equals("buy", ignoreCase = true), openTime = open, closeTime = close,
            entry = t.entry, exit = t.exit.takeIf { t.outcome != "open" }, stop = t.stop.takeIf { it > 0 },
            targets = listOfNotNull(t.target.takeIf { it > 0 }), marks = marks, net = t.profit.takeIf { t.lots > 0 },
        )
    }

    /** The chart's first timeframe: the test's own when the review can show it, else null (the review picks). */
    fun reviewTimeframe(timeframe: String): String? = timeframe.takeIf { it in ReviewWindows.TIMEFRAMES }
}
