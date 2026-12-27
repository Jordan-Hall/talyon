package com.golddesk.mobile.chart

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreOrder
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.Markup
import com.golddesk.mobile.data.DefaultMarkets

/** Which auto-markup layers are drawn. Names match Prefs.overlays. */
object Overlay {
    const val SWINGS = "swings"
    const val TREND_LINES = "trend_lines"
    const val LEVELS = "levels"
    const val STRUCTURE = "structure"
    const val FVG = "fvg"
    const val IFVG = "ifvg"
    const val FIB = "fib"
    const val SESSIONS = "sessions"
    val ALL = listOf(SWINGS to "Swings (HH/HL)", TREND_LINES to "Auto trend lines", LEVELS to "S/R zones", STRUCTURE to "BOS / CHoCH / MSS", FVG to "Fair value gaps (FVG)", IFVG to "Inverse gaps (iFVG)", FIB to "Fib retracement (auto)", SESSIONS to "Session high / low")

    /** The colour each layer is drawn in, so a list of them reads at a glance. */
    fun colorOf(key: String): androidx.compose.ui.graphics.Color = when (key) {
        SWINGS -> androidx.compose.ui.graphics.Color(0xFF7FA8D9)
        TREND_LINES -> androidx.compose.ui.graphics.Color(0xFFD9A441)
        LEVELS -> androidx.compose.ui.graphics.Color(0xFF3FBF7F)
        FVG -> androidx.compose.ui.graphics.Color(0xFF57C9D5)
        IFVG -> androidx.compose.ui.graphics.Color(0xFFB893F3)
        FIB -> androidx.compose.ui.graphics.Color(0xFFD9A441)
        SESSIONS -> androidx.compose.ui.graphics.Color(0xFF8FB8DE)
        else -> androidx.compose.ui.graphics.Color(0xFFEC635E)
    }
}

/**
 * A draggable line belonging to a position or order (entry, SL, TP).
 *
 * A position's entry is history and cannot move; a working order's entry is
 * just a price, so it drags like its stop does.
 */
/** A member's price alert at a level on this market: drawn, and dragged to move it. */
data class AlertLine(val id: String, val price: Double, val paused: Boolean)

/** One closed trade as the chart draws it: times in UTC seconds, its net in money. */
data class PastTrade(val openTime: Long, val entry: Double, val closeTime: Long, val exit: Double, val buy: Boolean, val net: Double)

/** A price marked on the chart with a few words: [partial] is a take-partial point, else something the market reader saw. */
data class ChartMark(val label: String, val price: Double, val partial: Boolean)

data class TradeLine(val ticket: Long, val isOrder: Boolean, val role: String, val price: Double, val isBuy: Boolean, val volume: Double) {
    val draggable: Boolean get() = isOrder || role != "entry"
}

/**
 * Staged chart-drag edits for one trade (position or pending order).
 *
 * Dragging Stop and then dragging Target on the same trade merges both levels
 * here so they stay parked where dropped and are sent to the broker together
 * in one atomic modify call.
 */
data class PendingTradeEdit(
    val ticket: Long,
    val isOrder: Boolean,
    val isBuy: Boolean,
    val sl: Double? = null,
    val tp: Double? = null,
    val entry: Double? = null,
    val origSl: Double? = null,
    val origTp: Double? = null,
    val origEntry: Double? = null,
) {
    fun stagedPriceFor(role: String): Double? = when (role) {
        "sl" -> sl
        "tp" -> tp
        "entry" -> entry
        else -> null
    }
    val count: Int get() = listOfNotNull(sl, tp, entry).size
    val isEmpty: Boolean get() = sl == null && tp == null && entry == null
}

/**
 * Everything the chart draws, as Compose state. `version` is bumped on every
 * change to the series so the canvas redraws without diffing arrays.
 */
class ChartModel(tfSeconds: Long) {
    var series = BarSeries(tfSeconds); private set
    var state = ChartState(series); private set
    var version by mutableIntStateOf(0); private set

    var symbol by mutableStateOf(DefaultMarkets.FIRST)
    var timeframe by mutableStateOf("M15")
    var chartStyle by mutableStateOf(ChartStyle.CANDLES)
    /** Where volume sits on the chart: Bottom histogram, Left/Right Volume Profile (VPVR), or Off. */
    var volumePlacement by mutableStateOf(VolumePlacement.OFF)
    /** Where the volume bars were put; null along the bottom. */
    var volumeBox by mutableStateOf<ChartBox?>(null)
    /** Lower studies put on the chart, by [SubChart.kind], or [ChartBoxStore.PINE]. One not here has its own pane. */
    var studyBoxes by mutableStateOf<Map<String, ChartBox>>(emptyMap())
    /** The study whose handles are showing. */
    var selectedBox by mutableStateOf<String?>(null)
    /** A box under a finger, not saved until it is let go of. */
    var boxDraft by mutableStateOf<Pair<String, ChartBox>?>(null)
    /** A study being dragged out of its pane, and where its name now is. */
    var paneLift by mutableStateOf<Pair<StudyPlace, androidx.compose.ui.geometry.Offset>?>(null)
    /** Every study that can be placed, where it was last drawn. */
    var studyPlaces by mutableStateOf<List<StudyPlace>>(emptyList())

    fun boxOf(id: String): ChartBox? = boxDraft?.takeIf { it.first == id }?.second
        ?: if (id == ChartBoxStore.DOCKED_VOLUME) volumeBox else studyBoxes[id]

    /** The place whose handles show: none while a drawing tool or the crosshair has the chart, or once its study is gone. */
    val shownBox: StudyPlace? get() = if (tool != null || crosshair != null) null else studyPlaces.firstOrNull { it.id == selectedBox && it.box != null }

    /**
     * Whether a touch is for a box and not for the chart. Asked before anything
     * else, so holding a box can never pan the chart or move a trade's line;
     * only a drawing tool or the crosshair, which own the whole chart, are first.
     */
    fun boxGrabAt(x: Float, y: Float, target: Float): BoxGrab? =
        if (tool != null || crosshair != null || orderSide != null) null
        else boxGrabAt(studyPlaces, shownBox?.id, x, y, state.widthPx, state.heightPx, target)

    /** Legacy alias kept in sync with [chartStyle] for backwards compatibility. */
    var lineChart: Boolean
        get() = chartStyle == ChartStyle.LINE
        set(value) {
            if (value) chartStyle = ChartStyle.LINE
            else if (chartStyle == ChartStyle.LINE) chartStyle = ChartStyle.CANDLES
        }
    /** Active Pine Script visual overlays rendered directly on the chart canvas. */
    var pineOverlays by mutableStateOf<List<PineChartOverlay>>(emptyList())
    /** Universal bar replay state. */
    var replay by mutableStateOf(ChartReplayState())
    /** Drawing undo/redo history. */
    val undoStack = ChartUndoStack()
    /** Active 1-tap workspace preset. */
    var workspacePreset by mutableStateOf(WorkspacePreset.CLEAN)
    /** Account balance & risk % for live Risk-Reward box lot sizing. */
    var accountBalance by mutableStateOf(10_000.0)
    var riskPercent by mutableStateOf(1.0)
    var spec by mutableStateOf(CoreSpec(tickValue = 0.0))
    var drawings by mutableStateOf<List<Drawing>>(emptyList())
    /**
     * Other people's lines on this chart: shared charts I am looking at and
     * ones I copy. Drawn apart from [drawings], dashed and named, and never
     * hit-tested, so they cannot be moved, edited or cleared from here.
     */
    var shared by mutableStateOf<List<SharedLayer>>(emptyList())
    var markup by mutableStateOf<Markup?>(null)
    /** Automatic markup is opt-in: the chart you open is your chart. */
    var overlays by mutableStateOf<Set<String>>(emptySet())
    /** Day, week and month levels: the previous day and week until changed in Chart settings. */
    var levels by mutableStateOf(LevelChoice())

    /** What the study sheets set: opening range, zones, VWAP bands, own colours, the OLTG study. */
    var studies by mutableStateOf(StudySettings())
    /** Opening ranges, worked out once per series version. */
    val orbMemo = OrbMemo()

    /** Everything the chart must compute: the lines you added, plus what the OLTG study draws. */
    fun studyIndicators(): List<Indicator> = (indicators + studies.oltg.neededIndicators()).distinctBy { it.id }

    fun colorOf(ind: Indicator): androidx.compose.ui.graphics.Color = studies.lookOf(ind.id).colour?.let { androidx.compose.ui.graphics.Color(it) } ?: ind.color
    fun widthOf(ind: Indicator, standard: Float): Float = studies.lookOf(ind.id).width ?: standard

    /**
     * Macro events to mark on the chart, as vertical lines at their time.
     * The chart shows the release where it lands against the candles, which is
     * where its effect actually is; the list itself lives on the Calendar
     * screen. Empty unless the owner turns news markers on.
     */
    var news by mutableStateOf<List<com.golddesk.mobile.data.CalendarReading>>(emptyList())

    /** Moving averages and bands you added yourself. */
    var indicators by mutableStateOf<List<Indicator>>(emptyList())

    /** Studies with a pane of their own under the price: RSI, MACD, volume. */
    var subCharts by mutableStateOf<List<SubChart>>(emptyList())

    /** Derived series, recomputed only when the bars change. */
    var cache = SeriesCache(); private set
    var studyStatus by mutableStateOf<String?>(null)

    fun installStudies(source: BarSeries, sourceVersion: Int, result: SeriesCache): Boolean {
        if (series !== source || series.version != sourceVersion) return false
        cache = result
        studyStatus = null
        touch()
        return true
    }

    private var orderedFor: Markup? = null
    private var ordered: OrderedMarkup = OrderedMarkup()

    /**
     * The markup layers in draw order, capped, sorted once per markup rather
     * than on every frame.
     */
    fun orderedMarkup(): OrderedMarkup {
        val m = markup
        if (m !== orderedFor) {
            orderedFor = m
            ordered = if (m == null) OrderedMarkup() else OrderedMarkup(
                levels = m.levels.filter { it.touches >= 2 }.sortedByDescending { it.score }.take(MAX_LEVELS),
                trendLines = m.trendLines.filter { it.brokenAt == null && it.touches >= 3 }.sortedByDescending { it.score }.take(MAX_TREND_LINES),
                swings = m.swings.sortedByDescending { it.time },
                structure = m.structure.sortedByDescending { it.time },
            )
        }
        return ordered
    }
    var positions by mutableStateOf<List<CorePosition>>(emptyList())
    var orders by mutableStateOf<List<CoreOrder>>(emptyList())
    /** The account currency, for the money on the trade tags ("" when not known yet). */
    var accountCurrency by mutableStateOf("")
    /** Where each trade tag's close button was last drawn, so a tap on it can be answered. Not state: set while drawing. */
    var tagCloseHits: List<Pair<android.graphics.RectF, TradeLine>> = emptyList()
    /** What each label took of the plot in the frame being drawn. Not state: set while drawing. */
    val labels = ChartLabels()
    /** The trade line whose tag close button is under a tap, if any. */
    fun tagCloseAt(x: Float, y: Float, slop: Float = 8f): TradeLine? =
        tagCloseHits.firstOrNull { (r, _) -> x >= r.left - slop && x <= r.right + slop && y >= r.top - slop && y <= r.bottom + slop }?.second
    /**
     * "+ Order" was chosen and the next press on the chart is its price: true to
     * buy, false to sell. Null otherwise.
     */
    var orderSide by mutableStateOf<Boolean?>(null)
    /** An order drawn on the chart and not sent. Its lines drag; the card beside it sends or drops it. */
    var orderDraft by mutableStateOf<OrderDraft?>(null)

    /** The line of the unsent order under a finger, the nearest within [reach]. */
    fun orderLineAt(y: Float, reach: Float): OrderLine? {
        val d = orderDraft ?: return null
        return OrderLine.entries.filter { ChartOrder.priceOf(d, it) > 0 }
            .minByOrNull { kotlin.math.abs(state.yOf(ChartOrder.priceOf(d, it)) - y) }
            ?.takeIf { kotlin.math.abs(state.yOf(ChartOrder.priceOf(d, it)) - y) <= reach }
    }

    /** Wall clock, ticked once a second so the countdown redraws. */
    var nowMs by mutableStateOf(0L)

    /** Broker clock minus UTC, for the session time shown in the toolbar. */
    var serverOffsetSeconds by mutableStateOf(0L)

    /** Seconds until the forming bar closes, or null when there is no series. Months close on the calendar. */
    fun secondsToBarClose(): Long? {
        if (series.size == 0 || nowMs == 0L) return null
        val tf = series.tfSeconds
        val open = series.times[series.size - 1]
        val close = if (timeframe.startsWith("MN")) {
            val months = timeframe.substring(2).toLongOrNull() ?: 1L
            com.golddesk.mobile.chart.Timeframes.frameStart(open + months * 31 * 86_400, timeframe, serverOffsetSeconds)
        } else open + tf
        val left = close - nowMs / 1000
        return left.coerceIn(0, (close - open).coerceAtLeast(0))
    }

    var bid by mutableStateOf(0.0)
    var ask by mutableStateOf(0.0)

    /**
     * When the broker stamped the price we are showing.
     *
     * A price that stops arriving looks identical to a quiet market: the last
     * one sits there looking current. Keeping its age lets the screen say
     * which it is instead of leaving you to guess.
     */
    var quoteMs by mutableStateOf(0L)

    /** Drawing tool currently armed, or null for navigate/select. */
    var tool by mutableStateOf<DrawKind?>(null)
    var pendingPoints by mutableStateOf<List<Pt>>(emptyList())
    var selectedId by mutableStateOf<String?>(null)
    var magnet by mutableStateOf(true)
    /** Crosshair position in px while long-pressing. */
    var crosshair by mutableStateOf<Pair<Float, Float>?>(null)

    /**
     * The moment another stacked pane's crosshair is on, in unix seconds, or
     * null. Drawn here as a time line only: this pane's own price at that
     * moment is its own reading.
     */
    var linkedTime by mutableStateOf<Long?>(null)

    /**
     * Where the crosshair was first put down. Dragging away from it measures
     * the distance — MT5's electronic ruler — in pips, bars and percent.
     */
    var crosshairAnchor by mutableStateOf<Pair<Float, Float>?>(null)

    /** Price under a point, snapped to the bar's open/high/low/close. */
    fun snappedPriceAt(x: Float, y: Float): Double =
        magnetPrice(series, state.indexOf(x), priceAt(y), state)
    /** A trade line being dragged: (line, current price). */
    var draggingTrade by mutableStateOf<Pair<TradeLine, Double>?>(null)

    /** The open take-partial points of this market's positions and pending orders, drawn as lines you can drag. */
    var partialLines by mutableStateOf<List<PartialLine>>(emptyList())
    /** A partial line being dragged: (line, current price). */
    var draggingPartial by mutableStateOf<Pair<PartialLine, Double>?>(null)

    /** Prices marked for reading, not for dragging: take-partial points and the market reader's levels. */
    var marks by mutableStateOf<List<ChartMark>>(emptyList())

    /** Where a finger is placing or dragging a drawing point; the chart shows a magnifier above it. Null otherwise. */
    var magnifyAt by mutableStateOf<androidx.compose.ui.geometry.Offset?>(null)

    /** On the chart but not drawn, by the names every app shares ([ChartHidden]). */
    var hidden by mutableStateOf<Set<String>>(emptySet())
    fun isHidden(key: String): Boolean = key in hidden
    val orbShown: Boolean get() = studies.orb.enabled && studies.orb.validZone && !isHidden(StudyKeys.ORB)
    val oltgShown: Boolean get() = studies.oltg.enabled && !isHidden(StudyKeys.OLTG)

    /** What the Layout sheet turned off ([ChartShown]). What is not drawn is not there to touch either. */
    var switchedOff by mutableStateOf<Set<String>>(emptySet())
    fun shows(key: String): Boolean = key !in switchedOff

    /** Where price is likely to end up, for the next 1, 4 and 24 open hours. Empty when it is off or cannot be said. */
    var ranges by mutableStateOf<List<com.golddesk.mobile.data.PriceRange>>(emptyList())

    /** Volume as it is drawn: hidden is the same as off, and keeps its place. */
    val drawnVolume: VolumePlacement get() = if (isHidden(ChartHidden.VOLUME)) VolumePlacement.OFF else volumePlacement

    /** This market's closed trades, drawn as an entry arrow, an exit mark and a dotted line between. */
    var pastTrades by mutableStateOf<List<PastTrade>>(emptyList())

    /** The member's price alerts with a level on this market. */
    var alertLines by mutableStateOf<List<AlertLine>>(emptyList())
    /** An alert line being dragged: (line, current price). */
    var draggingAlert by mutableStateOf<Pair<AlertLine, Double>?>(null)

    /**
     * The trade whose levels are selected, or null.
     *
     * Selecting one level selects all three, because entry, stop and target
     * are one trade and you judge a stop against where you got in and what
     * you are aiming at. Picking them off one at a time hides the thing you
     * are actually deciding.
     */
    var selectedTicket by mutableStateOf<Long?>(null)

    /**
     * One or more levels of the same trade dragged to new prices and waiting
     * to be confirmed together (e.g. both SL and TP moved before tapping Apply).
     *
     * Held here rather than sent, so the first move of a live stop is always
     * deliberate. `Prefs.dragAutoConfirm` lets an owner who is sure of the
     * gesture skip it later.
     */
    var pendingEdit by mutableStateOf<PendingTradeEdit?>(null)

    /** Stage a dragged trade line, merging SL/TP/entry moves on the same ticket. */
    fun stageTradeEdit(line: TradeLine, newPrice: Double) {
        val current = pendingEdit?.takeIf { it.ticket == line.ticket && it.isOrder == line.isOrder }
            ?: PendingTradeEdit(ticket = line.ticket, isOrder = line.isOrder, isBuy = line.isBuy)
        val sameAsOrig = kotlin.math.abs(newPrice - line.price) < 1e-9
        val next = when (line.role) {
            "sl" -> current.copy(
                sl = if (sameAsOrig) null else newPrice,
                origSl = if (sameAsOrig) null else (current.origSl ?: line.price),
            )
            "tp" -> current.copy(
                tp = if (sameAsOrig) null else newPrice,
                origTp = if (sameAsOrig) null else (current.origTp ?: line.price),
            )
            "entry" -> current.copy(
                entry = if (sameAsOrig) null else newPrice,
                origEntry = if (sameAsOrig) null else (current.origEntry ?: line.price),
            )
            else -> current
        }
        pendingEdit = if (next.isEmpty) null else next
        touch()
    }

    /** Ends a trade-line drag: the line and where it was dropped, or null if it did not move. */
    fun releaseTradeDrag(): Pair<TradeLine, Double>? {
        val drag = draggingTrade ?: return null
        draggingTrade = null
        return drag.takeIf { it.second != restingPrice(it.first) }
    }

    /** Current visual/hit-test price for a trade line (active drag > staged edit > broker price). */
    fun displayPrice(line: TradeLine): Double {
        val drag = draggingTrade
        if (drag != null && drag.first.ticket == line.ticket && drag.first.isOrder == line.isOrder && drag.first.role == line.role) {
            return drag.second
        }
        return restingPrice(line)
    }

    /** Where a line sits with no finger on it: the staged edit, else the broker's price. */
    private fun restingPrice(line: TradeLine): Double =
        pendingEdit?.takeIf { it.ticket == line.ticket && it.isOrder == line.isOrder }?.stagedPriceFor(line.role) ?: line.price

    /** Interactive visual Ghost Bracket (Entry/SL/TP1/TP2) dragged directly on the chart. */
    var bracketDraft by mutableStateOf<BracketDraft?>(null)
    /** Higher-timeframe overlay (H1/H4 FVG, Order Blocks, HTF EMA-50) on this chart. */
    var htfOverlay by mutableStateOf<HtfOverlayData?>(null)
    /** Another market laid over this one, both level at the left edge. */
    var compare by mutableStateOf<CompareOverlay?>(null)
    /** Interactive Bar Replay Practice session. */
    var replaySession by mutableStateOf(BarReplaySession())
    /** Rust `gd-studies` bundle overlays/sub-panes computed via `POST /chart/studies`. */
    var rustStudies by mutableStateOf<List<com.golddesk.mobile.data.StudyOutputDto>>(emptyList())
    /** The studies the engine offers, for the picker. */
    var studyCatalogue by mutableStateOf<List<com.golddesk.mobile.data.StudyInfoDto>>(emptyList())
    /** Each study's own lengths ([StudyValues]). */
    var studyValues by mutableStateOf(kotlinx.serialization.json.JsonObject(emptyMap()))
    fun nameOf(sub: SubChart): String = StudyValues.name(sub, studyCatalogue, studyValues)
    /** Studies that are on and could not be drawn. */
    var failedStudies by mutableStateOf<Set<String>>(emptySet())
    /** Every lower study: the member's own, then studies that need a pane. */
    private val lowerStudies: List<SubChart> get() =
        (subCharts + StudyDrawing.ownPanes(rustStudies, activeRustStudies, subCharts)).filter { !isHidden(ChartHidden.of(it)) }
    /** The lower studies put on the chart. Of two of a kind, the first takes the box. */
    val boxedStudies: List<SubChart> get() = lowerStudies.filter { it.kind in studyBoxes }.distinctBy { it.kind }
    /** Every pane under the chart. */
    val panes: List<SubChart> get() = lowerStudies - boxedStudies.toSet()
    /** Rust `gd-studies` FRVP / VPVR / TPO / CVD profile computed via `POST /chart/profile`. */
    var chartProfile by mutableStateOf<com.golddesk.mobile.data.ChartProfileResponse?>(null)
    /** Enabled Rust study keys (e.g. "supertrend", "ichimoku", "keltner", "donchian", "pivots", "killzones", "tpo"). */
    var activeRustStudies by mutableStateOf<Set<String>>(emptySet())
    /** Synced HTF replay candles (no future-wick leakage) from `POST /replay/synced-htf`. */
    var syncedReplayHtfBars by mutableStateOf<List<CoreBar>>(emptyList())
    /** Pinned Favorite Drawing floating dock state. */
    var favoriteDockOpen by mutableStateOf(false)

    /** Lines belonging to the selected trade, for drawing them emphasised. */
    fun isSelected(line: TradeLine): Boolean = selectedTicket != null && line.ticket == selectedTicket

    fun resetSeries(tfSeconds: Long, bars: List<CoreBar>) {
        val previous = state
        series = BarSeries(tfSeconds)
        series.replaceAll(bars)
        // A new series can have the same version number as the previous symbol.
        cache = SeriesCache()
        studyStatus = null
        state = ChartState(series)
        state.priceAxisPx = previous.priceAxisPx
        state.timeAxisPx = previous.timeAxisPx
        state.subChartFraction = previous.subChartFraction
        state.subChartPx = previous.subChartPx
        state.setSize(previous.widthPx, previous.heightPx)
        crosshair = null; crosshairAnchor = null; draggingTrade = null; orderSide = null; orderDraft = null
        touch()
    }

    fun setBars(bars: List<CoreBar>) {
        series.replaceAll(bars)
        state.snapToLatest()
        touch()
    }

    fun upsertBar(b: CoreBar) {
        series.upsert(b)
        state.onSeriesChanged()
        touch()
    }

    /**
     * A live bar of the base timeframe, folded into the bar of a built
     * timeframe that opens at [start]: a new bar when [start] is newer than
     * the last, else the last widened to it. Its volume stays as loaded.
     */
    fun mergeBaseBar(b: CoreBar, start: Long) {
        val n = series.size
        val last = if (n > 0) series.bar(n - 1) else null
        val merged = when {
            last == null || start > last.time -> b.copy(time = start)
            start == last.time -> last.copy(high = maxOf(last.high, b.high), low = minOf(last.low, b.low), close = b.close)
            else -> return
        }
        upsertBar(merged)
    }

    fun prependBars(bars: List<CoreBar>): Int {
        val n = series.prepend(bars)
        if (n > 0) {
            // keep what the user is looking at where it is
            state.pan(-(n * state.barWidthPx).toFloat())
            touch()
        }
        return n
    }

    fun touch() { version++ }

    fun tradeLines(): List<TradeLine> {
        val out = ArrayList<TradeLine>()
        for (p in positions.filter { it.symbol == symbol }) {
            out += TradeLine(p.ticket, false, "entry", p.priceOpen, p.isBuy, p.volume)
            if (p.sl > 0) out += TradeLine(p.ticket, false, "sl", p.sl, p.isBuy, p.volume)
            if (p.tp > 0) out += TradeLine(p.ticket, false, "tp", p.tp, p.isBuy, p.volume)
        }
        for (o in orders.filter { it.symbol == symbol }) {
            out += TradeLine(o.ticket, true, "entry", o.price, o.isBuy, o.volume)
            if (o.sl > 0) out += TradeLine(o.ticket, true, "sl", o.sl, o.isBuy, o.volume)
            if (o.tp > 0) out += TradeLine(o.ticket, true, "tp", o.tp, o.isBuy, o.volume)
        }
        return out
    }

    /** What is under a touch: a drawing handle/body, or a trade line. */
    sealed interface Target {
        data class DrawingHit(val drawing: Drawing, val hit: Hit) : Target
        data class Trade(val line: TradeLine) : Target
        data class Alert(val line: AlertLine) : Target
        data class Partial(val line: PartialLine) : Target
    }

    /**
     * What is under a touch. [reach] is how close a finger has to be, in
     * pixels, and comes from the caller because only it knows the density.
     */
    fun hitAt(x: Float, y: Float, reach: Float = 20f): Target? {
        if (shows(ChartShown.DRAWINGS)) for (d in drawings.asReversed()) {
            val h = DrawingGeometry.hitTest(d, state, x, y) ?: continue
            return Target.DrawingHit(d, h)
        }
        // Every trade line answers a tap, including a position's entry: it
        // cannot be dragged anywhere, but it is the line you press to reach
        // the trade's controls, and excluding it meant the tap fell through
        // to the quick panel instead. Whether it can then be MOVED is
        // TradeLine.draggable, checked by the drag, not here.
        val nearest = (if (shows(ChartShown.TRADES)) tradeLines() else emptyList())
            .minByOrNull { kotlin.math.abs(state.yOf(displayPrice(it)) - y) }
        // A finger is about forty dp across and the line was given seven, in
        // the right-hand half only. Grabbing a stop to move it is one of the
        // few things you do on a chart while a trade is live, and it should
        // not need a second attempt. The left quarter stays free so panning
        // from there never snatches a level instead.
        // A partial line is grabbed on the same terms, and wins only when it is
        // closer to the finger than the stop, target or entry beside it.
        val partial = (if (shows(ChartShown.TRADES)) partialLines else emptyList()).minByOrNull { kotlin.math.abs(state.yOf(it.price) - y) }
        if (partial != null && kotlin.math.abs(state.yOf(partial.price) - y) <= reach && x > state.widthPx * 0.25f &&
            (nearest == null || kotlin.math.abs(state.yOf(partial.price) - y) < kotlin.math.abs(state.yOf(displayPrice(nearest)) - y))) {
            return Target.Partial(partial)
        }
        if (nearest != null && kotlin.math.abs(state.yOf(displayPrice(nearest)) - y) <= reach && x > state.widthPx * 0.25f) {
            return Target.Trade(nearest)
        }
        // Then an alert line, on the same terms: grabbed from the right-hand
        // side, dragged to move the alert.
        val alert = (if (shows(ChartShown.ALERTS)) alertLines else emptyList()).minByOrNull { kotlin.math.abs(state.yOf(it.price) - y) }
        if (alert != null && kotlin.math.abs(state.yOf(alert.price) - y) <= reach && x > state.widthPx * 0.25f) {
            return Target.Alert(alert)
        }
        return null
    }

    fun priceAt(y: Float): Double = state.priceOf(y)
    fun timeAt(x: Float): Long = series.timeOfIndex(state.indexOf(x))

    fun roundPrice(p: Double): Double {
        val f = Math.pow(10.0, spec.digits.toDouble())
        return Math.round(p * f) / f
    }
}

/** Someone else's lines on my chart, and whose they are. */
data class SharedLayer(val chartId: Long, val owner: String, val copied: Boolean, val drawings: List<Drawing>) {
    /** The tag each of its lines carries on the chart. */
    val tag: String get() = if (copied) "$owner (copied)" else owner
}

/** Markup, ordered and capped for drawing. */
data class OrderedMarkup(
    val levels: List<com.golddesk.mobile.data.Level> = emptyList(),
    val trendLines: List<com.golddesk.mobile.data.TrendLine> = emptyList(),
    val swings: List<com.golddesk.mobile.data.Swing> = emptyList(),
    val structure: List<com.golddesk.mobile.data.StructureEvent> = emptyList(),
)

/** How much of each layer is worth drawing on a phone screen. */
const val MAX_LEVELS = 4
const val MAX_TREND_LINES = 3
