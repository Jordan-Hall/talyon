package com.golddesk.mobile.chart

import android.graphics.Paint
import android.graphics.Typeface
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.foundation.magnifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sqrt

private val UpColor: Color get() = com.golddesk.mobile.ui.Palette.up
private val DownColor: Color get() = com.golddesk.mobile.ui.Palette.down
// Chart chrome follows the app theme rather than assuming a dark one: these
// read through Palette so a light theme gets light gutters.
private val GridColor: Color get() = com.golddesk.mobile.ui.Palette.grid
private val AxisBackground: Color get() = com.golddesk.mobile.ui.Palette.axisBackground
private val AxisText: Color get() = com.golddesk.mobile.ui.Palette.axisText
private val LastPrice = Color(0xFFE0B25C)
private val StopColor: Color get() = com.golddesk.mobile.ui.Palette.down
private val TargetColor: Color get() = com.golddesk.mobile.ui.Palette.up

/**
 * The candlestick chart: one draw pass, batched paths, custom gestures.
 *
 * Gestures: drag pans; pinch zooms about the pinch centre; long-press shows the
 * crosshair; tap places a drawing point when a tool is armed, otherwise selects
 * a drawing; dragging a selected drawing (or its handle) moves it; dragging a
 * SL/TP/pending line re-prices it and calls [onTradeLineDragged] on release;
 * double-tap snaps back to the latest bar.
 */
@Composable
fun ChartCanvas(
    model: ChartModel,
    modifier: Modifier = Modifier,
    onDrawingChanged: (Drawing) -> Unit,
    onDrawingCreated: (Drawing) -> Unit,
    onTradeLineDragged: (TradeLine, Double) -> Unit,
    onTradeLineTapped: (TradeLine) -> Unit = {},
    /** The close button on a trade tag was tapped: a position's entry (close) or a pending order's (cancel). */
    onTagClose: (TradeLine) -> Unit = {},
    onNeedOlder: () -> Unit,
    onDrawingTapped: (Drawing) -> Unit = {},
    onLongPressPrice: (Double, Long) -> Unit = { _, _ -> },
    /** A price-alert line was dragged to a new price. */
    onAlertLineDragged: (AlertLine, Double) -> Unit = { _, _ -> },
    /** A take-partial line was dropped at a new price (not yet snapped to the tick). */
    onPartialLineDragged: (PartialLine, Double) -> Unit = { _, _ -> },
    /** A take-partial line was pressed and held, or tapped: the way to remove it. */
    onPartialLineTapped: (PartialLine) -> Unit = {},
    onQuickMenu: (Offset) -> Unit = {},
    /** The price pressed for a new order ("+ Order"). */
    onOrderPrice: (Double) -> Unit = {},
    /** A study was put somewhere on the chart, or, with null, back in its own place. The id is [StudyPlace.id]. */
    onStudyBox: (String, ChartBox?) -> Unit = { _, _ -> },
    /** Turn off was pressed on a placed study. */
    onStudyOff: (String) -> Unit = {},
    autoConfirmDrag: Boolean = false,
    /** Drawn in the plot behind the candles, on this frame's geometry (the order-flow heatmap). */
    underlay: (DrawScope.() -> Unit)? = null,
    /** Drawn in the plot over the candles and indicators (order-flow bubbles and marks). */
    overlay: (DrawScope.() -> Unit)? = null,
) {
    val density = LocalDensity.current
    val view = androidx.compose.ui.platform.LocalView.current
    val touchSlop = with(density) { 6.dp.toPx() }
    val minTouch = with(density) { com.golddesk.mobile.ui.MinTap.toPx() }
    // 70 by 40 of the phone's own dp: the app draws smaller than that (see MinTap).
    val leastBox = Size(minTouch * 70f / 48f, minTouch * 40f / 48f)
    val saveBox by rememberUpdatedState(onStudyBox)
    var lastTapMs = remember { longArrayOf(0L) }
    var lastTapPos = remember { arrayOf(Offset.Zero) }
    var lastSnapPrice = remember { doubleArrayOf(Double.NaN) }
    fun hapticTick() {
        if (com.golddesk.mobile.ui.Haptics.enabled) {
            runCatching { view.performHapticFeedback(android.view.HapticFeedbackConstants.CLOCK_TICK) }
        }
    }
    fun snappedWithHaptic(m: ChartModel, x: Float, y: Float): Double {
        val raw = m.priceAt(y)
        val p = snapped(m, x, y)
        if (m.magnet && abs(p - raw) > 1e-9 && p != lastSnapPrice[0]) {
            lastSnapPrice[0] = p
            hapticTick()
        }
        return p
    }
    // Axis type is small and fixed: the chart zooms, the labels do not grow.
    val textPaint = remember {
        Paint(Paint.ANTI_ALIAS_FLAG).apply { color = android.graphics.Color.argb(255, 168, 178, 193); textSize = with(density) { 9.5.sp.toPx() }; typeface = Typeface.MONOSPACE }
    }
    val labelPaint = remember {
        Paint(Paint.ANTI_ALIAS_FLAG).apply { color = android.graphics.Color.WHITE; textSize = with(density) { 9.5.sp.toPx() }; typeface = Typeface.DEFAULT_BOLD }
    }
    val timeFmt = remember { SimpleDateFormat("HH:mm", Locale.UK).apply { timeZone = TimeZone.getTimeZone("UTC") } }
    val dayFmt = remember { SimpleDateFormat("dd MMM", Locale.UK).apply { timeZone = TimeZone.getTimeZone("UTC") } }
    val secFmt = remember { SimpleDateFormat("HH:mm:ss", Locale.UK).apply { timeZone = TimeZone.getTimeZone("UTC") } }

    Box(modifier.fillMaxSize()) {
    Canvas(
        modifier = Modifier
            .fillMaxSize()
            // moomoo's magnifier: placing or dragging a drawing point shows what is
            // under the finger, twice the size, a little above it.
            .magnifier(
                sourceCenter = { model.magnifyAt ?: androidx.compose.ui.geometry.Offset.Unspecified },
                magnifierCenter = { model.magnifyAt?.let { it - androidx.compose.ui.geometry.Offset(0f, 96.dp.toPx()) } ?: androidx.compose.ui.geometry.Offset.Unspecified },
                zoom = 2f,
                size = androidx.compose.ui.unit.DpSize(112.dp, 112.dp),
                cornerRadius = 56.dp,
            )
            // DrawScope does not clip: without this, candles and labels outside
            // the visible price range paint over the header and the tabs.
            .clipToBounds()
            .pointerInput(model, model.tool) {
                awaitEachGesture {
                    val first = awaitFirstDown(requireUnconsumed = false)
                    val start = first.position
                    // A box, or the name of a study in its own pane, is asked first:
                    // holding one must never pan the chart or move a trade's line.
                    val grab = model.boxGrabAt(start.x, start.y, minTouch)
                    if (grab != null) {
                        val how = holdBox(model, grab, first, touchSlop, leastBox)
                        val id = grab.place.id
                        when (how) {
                            is BoxHeld.Placed -> { saveBox(id, how.box); model.selectedBox = id; hapticTick() }
                            BoxHeld.Tapped -> {
                                // A trade's close button that happens to lie under a name is still that button.
                                val close = if (model.selectedBox != id) model.tagCloseAt(start.x, start.y) else null
                                when {
                                    close != null -> onTagClose(close)
                                    grab.place.box == null -> { saveBox(id, ChartBox.first(model.studyBoxes.size)); model.selectedBox = id }
                                    else -> model.selectedBox = if (model.selectedBox == id) null else id
                                }
                                if (close == null) hapticTick()
                            }
                            BoxHeld.Dropped -> {}
                        }
                        lastTapMs[0] = 0L
                        model.touch()
                        return@awaitEachGesture
                    }
                    var moved = false
                    var longPress = false
                    var pinching = false
                    var lastCentroid = start
                    var lastDistX = 0f
                    var lastDistY = 0f
                    var lastDist = 0f
                    // Ghost bracket handle grab (Entry / SL / TP1 / TP2)
                    var bracketHandle: BracketHandle? = model.bracketDraft?.let { b ->
                        val reach = touchSlop * 3.5f
                        listOfNotNull(
                            BracketHandle.ENTRY to b.entry,
                            BracketHandle.SL to b.sl,
                            BracketHandle.TP1 to b.tp1,
                            b.tp2?.let { BracketHandle.TP2 to it },
                        ).minByOrNull { abs(model.state.yOf(it.second) - start.y) }
                            ?.takeIf { abs(model.state.yOf(it.second) - start.y) <= reach }
                            ?.first
                    }
                    // A grab within a finger's width of the divider resizes the
                    // panes rather than panning the chart.
                    val dividerDrag = bracketHandle == null && model.panes.isNotEmpty() && model.tool == null &&
                        abs(start.y - model.state.subChartTop) <= touchSlop * 3
                    // An order not sent yet: its own lines drag, and until it is sent or dropped nothing else on the chart does.
                    val ordering = model.orderSide != null || model.orderDraft != null
                    val orderLine = if (bracketHandle == null && !dividerDrag && model.tool == null && start.x <= model.state.plotWidth) model.orderLineAt(start.y, touchSlop * 3.5f) else null
                    val target: ChartModel.Target? = if (bracketHandle == null && model.tool == null && !ordering && !dividerDrag) model.hitAt(start.x, start.y, touchSlop * 3.5f) else null
                    var working: Drawing? = (target as? ChartModel.Target.DrawingHit)?.drawing
                    var alertPrice: Double? = null
                    var partialPrice: Double? = null
                    if (target is ChartModel.Target.DrawingHit) model.selectedId = target.drawing.id
                    model.magnifyAt = if (model.tool != null || (target as? ChartModel.Target.DrawingHit)?.hit is Hit.Handle) start else null
                    while (true) {
                        val event = if (!moved && !longPress && !pinching) withTimeoutOrNull(380) { awaitPointerEvent() } else awaitPointerEvent()
                        if (event == null) {
                            longPress = true
                            // First hold raises the crosshair; drag it to the
                            // level you want and let go. Holding again pins
                            // that spot and the next drag measures from it —
                            // two stages, the way MT5 does it.
                            if (model.shows(ChartShown.CROSSHAIR)) {
                                model.crosshairAnchor = if (model.tool == null) model.crosshair else null
                                model.crosshair = start.x to start.y
                            }
                            continue
                        }
                        val pressed = event.changes.filter { it.pressed }
                        if (model.magnifyAt != null) pressed.firstOrNull()?.let { model.magnifyAt = it.position }
                        if (pressed.isEmpty()) { model.magnifyAt = null; break }
                        if (pressed.size >= 2) {
                            model.magnifyAt = null
                            if (!pinching && target is ChartModel.Target.DrawingHit) {
                                model.drawings = model.drawings.map { if (it.id == target.drawing.id) target.drawing else it }
                            }
                            pinching = true
                            model.draggingTrade = null
                            model.crosshair = null; model.crosshairAnchor = null
                            val a = pressed[0].position; val b = pressed[1].position
                            val centroid = Offset((a.x + b.x) / 2, (a.y + b.y) / 2)
                            val dxSpan = abs(a.x - b.x)
                            val dySpan = abs(a.y - b.y)
                            val dist = sqrt(dxSpan * dxSpan + dySpan * dySpan)
                            if (lastDist > 0f) {
                                // Independent X/Y pinch-zoom: vertical spread scales price Y-axis,
                                // horizontal spread scales time X-axis.
                                if (dxSpan > 24f && lastDistX > 24f && dxSpan >= dySpan * 0.45f) {
                                    model.state.zoom(dxSpan / lastDistX, centroid.x)
                                } else if (dySpan <= dxSpan) {
                                    model.state.zoom(dist / lastDist, centroid.x)
                                }
                                if (dySpan > 32f && lastDistY > 32f && dySpan > dxSpan * 1.15f) {
                                    val yRatio = (lastDistY / dySpan).toDouble().coerceIn(0.85, 1.18)
                                    model.state.scalePrice(yRatio)
                                }
                                model.state.pan(centroid.x - lastCentroid.x)
                                model.touch()
                                // Zooming out reaches the oldest bar as surely as panning does.
                                if (model.state.needsOlder()) onNeedOlder()
                            }
                            lastDist = dist; lastDistX = dxSpan; lastDistY = dySpan; lastCentroid = centroid
                        } else if (!pinching) {
                            val ch = pressed[0]
                            val delta = ch.position - ch.previousPosition
                            if (!moved && (ch.position - start).getDistance() > touchSlop) moved = true
                            if (bracketHandle != null) {
                                val nextPx = model.roundPrice(snappedWithHaptic(model, ch.position.x, ch.position.y))
                                model.bracketDraft = model.bracketDraft?.withHandleMoved(bracketHandle!!, nextPx)
                                model.touch()
                            } else if (longPress || (model.crosshair != null && model.tool == null && target == null)) {
                                model.crosshair = ch.position.x to ch.position.y
                            } else if (dividerDrag) {
                                // dragging the divider trades price height for pane height
                                val h = model.state.heightPx.coerceAtLeast(1f)
                                val per = model.panes.size.coerceAtLeast(1)
                                model.state.subChartFraction = (model.state.subChartFraction - delta.y / h / per).coerceIn(0.08f, 0.55f / per)
                                model.touch()
                            } else if (orderLine != null && !longPress) {
                                if (moved) model.orderDraft = model.orderDraft?.let {
                                    ChartOrder.move(it, orderLine, snappedWithHaptic(model, ch.position.x, ch.position.y.coerceIn(2f, model.state.plotHeight - 2f)), model.bid, model.ask, model.spec.digits)
                                }
                                model.touch()
                            } else if (moved) {
                                when (val t = target) {
                                    is ChartModel.Target.DrawingHit -> if (!t.drawing.locked) {
                                        val w = working ?: t.drawing
                                        val p = ch.position
                                        working = when (val h = t.hit) {
                                            is Hit.Handle -> DrawingGeometry.moveHandle(w, h.index, Pt(model.timeAt(p.x), snappedWithHaptic(model, p.x, p.y)))
                                            Hit.Body -> {
                                                val dT = model.timeAt(p.x) - model.timeAt(p.x - delta.x)
                                                val dP = model.priceAt(p.y) - model.priceAt(p.y - delta.y)
                                                DrawingGeometry.move(w, dT, dP)
                                            }
                                        }
                                        model.drawings = model.drawings.map { if (it.id == w.id) working!! else it }
                                    }
                                    is ChartModel.Target.Alert -> {
                                        alertPrice = model.roundPrice(model.priceAt(ch.position.y))
                                        model.draggingAlert = t.line to alertPrice!!
                                    }
                                    is ChartModel.Target.Partial -> {
                                        partialPrice = model.roundPrice(model.priceAt(ch.position.y))
                                        model.draggingPartial = t.line to partialPrice!!
                                    }
                                    is ChartModel.Target.Trade -> if (t.line.draggable) {
                                        model.draggingTrade = t.line to model.roundPrice(model.priceAt(ch.position.y))
                                    }
                                    null -> {
                                        if (ch.position.x > model.state.plotWidth && abs(delta.y) > abs(delta.x)) {
                                            // On the price axis, a vertical drag
                                            // stretches the scale, the way it
                                            // does in every terminal.
                                            model.state.scalePrice(if (delta.y > 0) 1.02 else 0.98)
                                        } else {
                                            // Horizontal drags pan through time while keeping auto-fit intact.
                                            // Only lock/pan the price axis vertically when already unlocked-by-user
                                            // (priceLocked) OR when the user deliberately drags vertically, so a
                                            // slight diagonal swipe never traps half the chart in empty space.
                                            model.state.pan(delta.x)
                                            if (model.state.priceLocked || (abs(delta.y) > abs(delta.x) * 1.8f && abs(delta.y) > 4f)) {
                                                model.state.panPrice(delta.y)
                                            }
                                            if (model.state.needsOlder()) onNeedOlder()
                                        }
                                        model.touch()
                                    }
                                }
                            }
                        }
                        event.changes.forEach { it.consume() }
                    }
                    // release
                    when {
                        longPress -> {
                            // Everything the Trade tab offers, without leaving
                            // the chart, for the times a level is not enough.
                            (target as? ChartModel.Target.Trade)?.let { onTradeLineTapped(it.line) }
                            (target as? ChartModel.Target.Partial)?.let { onPartialLineTapped(it.line) }
                            // The crosshair stays up so the level can be read,
                            // and moved again by dragging it. A tap puts it
                            // away. Long-press used to open an order ticket,
                            // which is not what holding a chart means anywhere
                            // else.
                            if (model.tool != null || target != null) {
                                model.crosshair = null; model.crosshairAnchor = null
                            }
                        }
                        pinching -> {}
                        moved -> {
                            working?.let(onDrawingChanged)
                            val t = target
                            if (t is ChartModel.Target.Alert && alertPrice != null && alertPrice != t.line.price) {
                                onAlertLineDragged(t.line, alertPrice!!)
                            }
                            model.draggingAlert = null
                            // A partial line saves where it was dropped; the screen
                            // snaps it to the tick and puts it back if refused.
                            if (t is ChartModel.Target.Partial && partialPrice != null && partialPrice != t.line.price) {
                                onPartialLineDragged(t.line, partialPrice!!)
                            }
                            model.draggingPartial = null
                            model.releaseTradeDrag()?.let { (line, price) ->
                                // The first move of a live stop is always
                                // deliberate: it is parked where the finger
                                // left it and confirmed on the chart. Dragging
                                // SL and TP on the same trade merges both into
                                // one pending edit so both apply together.
                                model.selectedTicket = line.ticket
                                if (autoConfirmDrag) onTradeLineDragged(line, price)
                                else model.stageTradeEdit(line, price)
                            }
                        }
                        else -> {
                            val nowTap = System.currentTimeMillis()
                            val isDoubleTap = (nowTap - lastTapMs[0]) <= 320L && (start - lastTapPos[0]).getDistance() <= touchSlop * 6f
                            lastTapMs[0] = nowTap
                            lastTapPos[0] = start
                            val tool = model.tool
                            val tagClose = if (tool == null) model.tagCloseAt(start.x, start.y) else null
                            // A tap anywhere else puts the handles away, and does only that.
                            val hadHandles = model.shownBox != null
                            if (hadHandles) { model.selectedBox = null; lastTapMs[0] = 0L }
                            if (tagClose != null) {
                                // The tag's x: asks first, then closes or cancels.
                                onTagClose(tagClose)
                            } else if (tool != null) {
                                val p = Pt(model.timeAt(start.x), snappedWithHaptic(model, start.x, start.y))
                                val pts = model.pendingPoints + p
                                if (pts.size >= tool.points) {
                                    val d = Drawing(symbol = model.symbol, kind = tool, points = pts)
                                    model.drawings = model.drawings + d
                                    model.pendingPoints = emptyList()
                                    model.selectedId = d.id
                                    if (tool != DrawKind.Text) model.tool = null
                                    onDrawingCreated(d)
                                } else {
                                    model.pendingPoints = pts
                                }
                            } else if (model.orderSide != null) {
                                // On the plot only: a press on the axis is not a price that was chosen.
                                if (start.x <= model.state.plotWidth && start.y <= model.state.plotHeight) onOrderPrice(snappedWithHaptic(model, start.x, start.y))
                            } else if (hadHandles) {
                                model.touch()
                            } else if (isDoubleTap && start.x > model.state.plotWidth) {
                                // Double-tap price axis: instant auto-fit!
                                model.state.unlockPrice()
                                model.touch()
                                hapticTick()
                            } else if (isDoubleTap && target == null && model.crosshair == null && model.bracketDraft == null) {
                                // Double-tap empty chart: auto-fit + snap to latest bar.
                                model.state.unlockPrice()
                                model.state.snapToLatest()
                                model.touch()
                                hapticTick()
                            } else if (model.crosshair != null) {
                                // put the crosshair away before anything else
                                // reads the tap
                                model.crosshair = null; model.crosshairAnchor = null
                            } else if (target is ChartModel.Target.DrawingHit) {
                                onDrawingTapped(target.drawing)
                            } else if (target is ChartModel.Target.Partial) {
                                onPartialLineTapped(target.line)
                            } else if (target is ChartModel.Target.Trade) {
                                // Tapping a level selects the whole trade --
                                // entry, stop and target together -- and
                                // leaves the chart visible. Tapping the same
                                // trade again lets go of it. The full controls
                                // are still a long press away.
                                val t = target.line.ticket
                                val nextSelected = if (model.selectedTicket == t) null else t
                                model.selectedTicket = nextSelected
                                if (model.pendingEdit?.ticket != nextSelected) {
                                    model.pendingEdit = null
                                }
                            } else if (target == null) {
                                // A tap off a selected drawing means "let go of
                                // that", and nothing more. Otherwise there is
                                // nothing under the finger and the tap is for
                                // the quick panel — on a phone the toolbar is
                                // the furthest thing from your thumb.
                                if (model.selectedId != null) {
                                    model.selectedId = null
                                } else if (start.x <= model.state.plotWidth && model.bracketDraft == null && model.orderDraft == null) {
                                    onQuickMenu(start)
                                }
                            }
                        }
                    }
                }
            },
    ) {
        val st = model.state
        // Read the palette inside the draw so a colour-blind toggle repaints
        // the chart without leaving the screen.
        @Suppress("UNUSED_VARIABLE") val palette = com.golddesk.mobile.ui.Palette.colourBlind
        // The axes are as wide as their own text: these are raw pixels, and a
        // fixed number is a different size on every phone — 64px is 21dp at 3x,
        // which clipped "4274.44" down to "42".
        val sample = "0".repeat(6 + model.spec.digits) + "."
        if (size.width <= 1f || size.height <= 1f) return@Canvas
        st.priceAxisPx = textPaint.measureText(sample) + 12f
        st.timeAxisPx = textPaint.textSize + 12f
        // Size first, then the pane split. The other way round, the split is
        // measured against the new canvas while `plotHeight` is still working
        // from the old one, so the price pane and the pane beneath it disagree
        // about where the boundary is for the frame after every resize.
        if (st.widthPx != size.width || st.heightPx != size.height) {
            st.setSize(size.width, size.height)
        }
        st.subChartPx = st.panesPx(size.height, model.panes.size)
        if (st.plotWidth <= 1f || st.plotHeight <= 1f) return@Canvas
        @Suppress("UNUSED_VARIABLE") val v = model.version
        val lastPrice = if (model.bid > 0) model.bid else model.series.let { if (it.size > 0) it.closes[it.size - 1] else 0.0 }
        // Set each frame: it follows light and dark, and nothing drawn last frame can leave its own ink behind.
        textPaint.color = AxisText.toArgb()
        val compared = model.compare?.takeIf { !model.isHidden(ChartHidden.COMPARE) }?.let { c -> c.line(model.series, st.firstIndex, st.lastIndex)?.let { c.symbol to it } }
        compared?.second?.values?.filter { it.isFinite() }?.takeIf { it.isNotEmpty() }?.let { st.include(it.min(), it.max()) }
        drawGrid(st, textPaint, timeFmt, dayFmt, secFmt, model.spec.digits, lastPrice, model.shows(ChartShown.GRID))
        clipRect(right = st.plotWidth, bottom = st.plotHeight) {
            drawPineBackground(model)
            // Under everything else, so no label, line or X is ever behind it.
            if (model.shows(ChartShown.RANGE)) drawPriceRange(model)
            drawDockedVolume(model)
            underlay?.invoke(this)
            drawPriceSeries(model)
            compared?.let { (symbol, line) -> drawCompare(st, symbol, line, labelPaint) }
            drawRustStudies(model, labelPaint)
            drawChartProfileOverlay(model, labelPaint)
            drawIndicators(model)
            drawPineOverlays(model, labelPaint)
            overlay?.invoke(this)
        }
        // The trades' labels take their places first and are drawn last, so nothing can cover them.
        val trades = model.shows(ChartShown.TRADES)
        model.labels.clear()
        val tradeLabels = if (trades) layOutTradeLabels(model, labelPaint) else null
        clipRect(right = st.plotWidth, bottom = st.plotHeight) {
            if (!model.isHidden(ChartHidden.PERIOD_LEVELS)) drawPeriodLevels(model, labelPaint)
            drawHtfOverlay(model, labelPaint)
            drawOverlays(model, labelPaint)
            drawOrb(model, if (model.orbShown) listOf(model.studies.orb.spec()) else emptyList(), labelPaint)
            drawOltg(model, labelPaint)
        }
        // Over the candles, under the trades: a stop is never hidden by a study.
        drawBoxedStudies(model, textPaint, labelPaint)
        drawNews(model, labelPaint)
        if (trades) {
            clipRect(right = st.plotWidth, bottom = st.plotHeight) {
                drawPastTrades(model)
            }
            drawTradeLines(model, labelPaint)
        } else model.tagCloseHits = emptyList()
        drawMarks(model, labelPaint)
        if (trades) drawPartialLines(model, labelPaint)
        if (model.shows(ChartShown.ALERTS)) drawAlertLines(model, labelPaint)
        clipRect(right = st.plotWidth, bottom = st.plotHeight) {
            drawShared(model, labelPaint)
        }
        if (model.shows(ChartShown.DRAWINGS)) drawDrawings(model, labelPaint)
        drawLastPrice(model, labelPaint)
        drawOrderDraft(model, labelPaint)
        drawBracketDraft(model, labelPaint)
        tradeLabels?.let { drawTradeLabels(model, labelPaint, it) }
        ChartLabels.onFrame?.invoke(model.labels.placed.toList())
        if (model.panes.isNotEmpty()) {
            val each = st.subChartPx / model.panes.size
            for ((i, sub) in model.panes.withIndex()) {
                drawSubChart(model, sub, st.subChartTop + i * each, each, textPaint)
            }
            // the divider says it can be dragged
            val gripW = 34f
            drawLine(AxisText.copy(alpha = 0.5f), Offset((st.plotWidth - gripW) / 2, st.subChartTop), Offset((st.plotWidth + gripW) / 2, st.subChartTop), 3f)
        }
        val places = studyPlaces(model, textPaint, minTouch)
        // Compared without being watched, or drawing would ask for itself again.
        Snapshot.withoutReadObservation { if (model.studyPlaces != places) model.studyPlaces = places }
        places.firstOrNull { it.id == model.shownBox?.id }?.let { drawBoxHandles(it.rect) }
        model.paneLift?.let { (place, at) -> drawPaneLift(model, place, at, textPaint) }
        if (model.crosshair == null) drawLinkedTime(model, textPaint, timeFmt, dayFmt)
        drawCrosshair(model, textPaint, timeFmt, dayFmt)
    }
    ChartBoxControls(model, leastBox, onBox = { id, box -> saveBox(id, box); model.touch() }, onOff = onStudyOff)
    }
}

/** The lower studies put on the chart, each on its own ground, and the names boxes are moved by. */
private fun DrawScope.drawBoxedStudies(model: ChartModel, paint: Paint, titlePaint: Paint) {
    val st = model.state
    fun boxed(id: String, draw: DrawScope.(Rect) -> Unit) {
        val r = model.boxOf(id)?.rect(st.plotWidth, st.plotHeight) ?: return
        drawBoxGround(r)
        clipRect(r.left, r.top, r.right, r.bottom) { draw(r); drawBoxDots(r) }
    }
    // Volume is drawn behind the candles, where its name would be lost.
    if (model.drawnVolume == VolumePlacement.BOTTOM) model.boxOf(ChartBoxStore.DOCKED_VOLUME)?.rect(st.plotWidth, st.plotHeight)?.let { drawBoxName("Volume", it, paint) }
    if (scriptPaneRect(model) != null) boxed(ChartBoxStore.PINE) { drawScriptPane(model, it, boxed = true, titlePaint); titlePaint.color = android.graphics.Color.WHITE }
    // Its name changes the ink, which the axis is written with too.
    val ink = paint.color
    for (sub in model.boxedStudies) boxed(sub.kind) { drawSubChart(model, sub, it.top, it.height, paint, it) }
    paint.color = ink
}

/** Every study that can be placed, where this frame has it. The last is on top. */
private fun DrawScope.studyPlaces(model: ChartModel, paint: Paint, minTouch: Float): List<StudyPlace> = buildList {
    val st = model.state
    val plot = Rect(0f, 0f, st.plotWidth, st.plotHeight)
    fun handle(name: String, at: Rect, within: Rect): Rect {
        val w = max(minTouch, paint.measureText(name) + boxDotsPx + 12f)
        // Round the name, which is a line at the top left, and kept whole at the edges.
        val left = at.left.coerceAtMost(within.right - w).coerceAtLeast(within.left)
        val top = (at.top + paint.textSize * 0.7f - minTouch / 2).coerceAtMost(within.bottom - minTouch).coerceAtLeast(within.top)
        return Rect(left, top, left + w, min(within.bottom, top + minTouch))
    }
    fun placed(id: String, name: String, standard: ChartBox?, named: Boolean) {
        val own = model.boxOf(id)
        val box = own ?: standard ?: return
        val r = box.rect(st.plotWidth, st.plotHeight)
        add(StudyPlace(id, name, box, own != null, r, if (own != null || named) handle(name, r, plot) else null))
    }
    if (model.series.size > 0) {
        // In its standard place volume has no name on the chart, so there is nothing there to catch a finger.
        if (model.drawnVolume == VolumePlacement.BOTTOM) placed(ChartBoxStore.DOCKED_VOLUME, "Volume", ChartBox.VOLUME, named = false)
        scriptPaneRect(model)?.let { r ->
            placed(ChartBoxStore.PINE, "Scripts", round4(r.height / st.plotHeight.toDouble()).let { h -> ChartBox(0.0, round4(1 - h), 1.0, h) }, named = true)
        }
        for (sub in model.boxedStudies) placed(sub.kind, model.nameOf(sub), null, named = true)
        val panes = model.panes
        val each = if (panes.isEmpty()) 0f else st.subChartPx / panes.size
        val boxed = model.studyBoxes.keys
        // A second study of a kind already on the chart has nowhere else to go: they share one saved place.
        for ((i, sub) in panes.withIndex()) if (sub.kind !in boxed && panes.indexOfFirst { it.kind == sub.kind } == i) {
            val r = Rect(0f, st.subChartTop + i * each, st.plotWidth, st.subChartTop + (i + 1) * each)
            // From the pane's top edge down, so the divider above it can still be dragged.
            add(StudyPlace(sub.kind, model.nameOf(sub), null, false, r, handle(model.nameOf(sub), r, r)))
        }
    }
}

/**
 * Another pane's crosshair, carried here as the same moment: a dashed line on
 * the bar that contains it, its time on the axis and that bar's prices in the
 * corner. Nothing is drawn when this market has no bar then (it was shut).
 */
private fun DrawScope.drawLinkedTime(model: ChartModel, paint: Paint, timeFmt: SimpleDateFormat, dayFmt: SimpleDateFormat) {
    val t = model.linkedTime ?: return
    val st = model.state
    val s = model.series
    val i = CrosshairLink.barIndexAt(s.times, s.size, s.tfSeconds, t) ?: run {
        paint.color = AxisText.toArgb()
        drawContext.canvas.nativeCanvas.drawText("No bar at that time (market shut)", 6f, st.plotHeight - 8f, paint)
        return
    }
    val x = st.xOf(i.toDouble()) + st.barWidthPx.toFloat() / 2
    if (x < 0 || x > st.plotWidth) {
        // The moment is in this series but scrolled out of view: point to it.
        val stamp = Date(s.times[i] * 1000).let { if (s.tfSeconds >= 86_400) dayFmt.format(it) else timeFmt.format(it) }
        paint.color = AxisText.toArgb()
        val label = if (x < 0) "◀ $stamp is off screen" else "$stamp is off screen ▶"
        val lx = if (x < 0) 6f else st.plotWidth - paint.measureText(label) - 6f
        drawContext.canvas.nativeCanvas.drawText(label, lx, st.plotHeight - 8f, paint)
        return
    }
    drawLine(AxisText, Offset(x, 0f), Offset(x, st.plotHeight), 1.5f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(6f, 4f)))
    val stamp = Date(s.times[i] * 1000).let { if (s.tfSeconds >= 86_400) dayFmt.format(it) else timeFmt.format(it) }
    val w = paint.measureText(stamp) + 10f
    val maxLeft = (st.plotWidth - w).coerceAtLeast(0f)
    drawRect(AxisText.copy(alpha = 0.9f), Offset((x - w / 2).coerceIn(0f, maxLeft), st.plotHeight), Size(w, st.timeAxisPx))
    paint.color = android.graphics.Color.BLACK
    drawContext.canvas.nativeCanvas.drawText(stamp, (x - w / 2 + 5f).coerceIn(2f, (st.plotWidth - w + 5f).coerceAtLeast(2f)), size.height - 6f, paint)
    paint.color = AxisText.toArgb()
    val d = model.spec.digits
    val txt = "O %.${d}f  H %.${d}f  L %.${d}f  C %.${d}f".format(Locale.UK, s.opens[i], s.highs[i], s.lows[i], s.closes[i])
    drawContext.canvas.nativeCanvas.drawText(txt, 6f, st.plotHeight - 8f, paint)
}

private fun snapped(model: ChartModel, x: Float, y: Float): Double {
    val raw = model.priceAt(y)
    return if (model.magnet) magnetPrice(model.series, model.state.indexOf(x), raw, model.state) else raw
}

private fun DrawScope.drawGrid(st: ChartState, paint: Paint, timeFmt: SimpleDateFormat, dayFmt: SimpleDateFormat, secFmt: SimpleDateFormat, digits: Int, lastPrice: Double, lines: Boolean) {
    val range = st.priceMax - st.priceMin
    if (range <= 0) return
    val plotW = st.plotWidth
    // the price strip: its own ground, so labels never sit on a candle
    drawRect(AxisBackground, Offset(plotW, 0f), Size(st.priceAxisPx, size.height))
    drawLine(GridColor, Offset(plotW, 0f), Offset(plotW, st.plotHeight), 1f)
    // Label density to match MT5: a gap of about one and a half lines, not the
    // two and a half we had, which showed a third as many levels as the
    // terminal does at the same zoom.
    val lineHeight = paint.textSize * 1.5f
    val wanted = (st.plotHeight / lineHeight).toInt().coerceIn(3, 24)
    // Where the current-price tag sits, or off the plot when price has been
    // scrolled out of view. Off the plot it reserves nothing: the gap below
    // was still being left for a tag that was not drawn, so a grid label near
    // the edge blinked on and off with every tick as price crossed the
    // threshold. That is the flashing.
    val lastY = st.yOf(if (lastPrice > 0) lastPrice else st.priceMin - 1.0)
    val lastOnPlot = lastPrice > 0 && lastY >= 0f && lastY <= st.plotHeight
    for (tick in priceAxisTicks(st.priceMin, st.priceMax, wanted, digits)) {
        val y = st.yOf(tick.value)
        if (y !in 0f..st.plotHeight) continue
        if (lines) drawLine(GridColor, Offset(0f, y), Offset(plotW, y), 1f)
        // The current-price tag draws over the axis; a grid label under it is
        // the garbled overlap. Leave a gap for it.
        if (lastOnPlot && Math.abs(y - lastY) < lineHeight * 0.8f) continue
        val labelText = if (st.scaleMode == ScaleMode.PERCENT) {
            val base = st.percentBasePrice()
            String.format(Locale.UK, "%+.2f%%", (tick.value - base) / base * 100.0)
        } else tick.text
        drawContext.canvas.nativeCanvas.drawText(labelText, plotW + 8f, y + paint.textSize * 0.36f, paint)
    }
    // time axis: labels on round clock times, in a strip of its own
    drawRect(AxisBackground, Offset(0f, st.plotHeight), Size(size.width, st.timeAxisPx))
    drawLine(GridColor, Offset(0f, st.plotHeight), Offset(size.width, st.plotHeight), 1f)
    val s = st.series
    if (s.size == 0) return
    // Pick the interval to fit the label that will actually be drawn. A daily
    // step draws "24 Sept", far wider than "00:00", so sizing the spacing to
    // the time label — as this did — left the wide date labels overlapping and
    // all but two of them culled. So: a first pass sizes on a neutral label to
    // choose the step, then the sample is set to what that step really prints
    // and the step is chosen again. One refinement is enough, and it packs the
    // axis as tightly as the price side rather than leaving two lonely dates.
    val span = st.barsVisible * s.tfSeconds
    fun slotsFor(sample: String) = max(2, (st.plotWidth / (paint.measureText(sample) * 1.35f)).toInt())
    var tStep = niceTimeStep(span / slotsFor("00:00"), s.tfSeconds)
    val sample = when {
        tStep >= 86_400 -> "00 MMM"
        tStep < 60 -> "00:00:00"
        else -> "00:00"
    }
    val slots = slotsFor(sample)
    tStep = niceTimeStep(span / slots, s.tfSeconds)
    val showSeconds = tStep < 60
    // Clock times across the visible window, including where a gap means there
    // is no bar to hang a label on.
    val from = s.timeOfIndex(st.firstVisible)
    val to = s.timeOfIndex(st.firstVisible + st.barsVisible)
    var lastRight = -Float.MAX_VALUE
    for (tick in timeAxisTicks(from, to, tStep, slots + 4, s::openAt)) {
        val x = st.xOfTime(tick.time)
        if (x < 0f || x > st.plotWidth) continue
        if (lines) drawLine(GridColor, Offset(x, 0f), Offset(x, st.plotHeight), 1f)
        val t = Date(tick.time * 1000)
        // The date marks the day it belongs to; everything inside that day is
        // a clock time, which is what makes a zoomed-in chart readable.
        val label = when {
            tStep >= 86_400 || tick.startsDay -> dayFmt.format(t)
            showSeconds -> secFmt.format(t)
            else -> timeFmt.format(t)
        }
        val lw = paint.measureText(label)
        val lx = x - lw / 2
        // Off either end rather than squashed against it: a label clamped to
        // the edge sits on top of its neighbour, which is how the axis became
        // unreadable in the first place.
        if (lx < 2f || lx + lw > st.plotWidth - 2f) continue
        if (lx < lastRight + 10f) continue
        drawContext.canvas.nativeCanvas.drawText(label, lx, size.height - 6f, paint)
        lastRight = lx + lw
    }
}

private fun DrawScope.drawPriceSeries(model: ChartModel) {
    when (model.chartStyle) {
        ChartStyle.LINE -> drawCloseLine(model, fillArea = false)
        ChartStyle.AREA -> drawCloseLine(model, fillArea = true)
        ChartStyle.CANDLES -> drawCandles(model, hollow = false)
        ChartStyle.HOLLOW -> drawCandles(model, hollow = true)
        ChartStyle.BARS -> drawOhlcBars(model)
        ChartStyle.HEIKIN_ASHI -> drawDerivedBars(model, computeHeikinAshi(model.series))
        ChartStyle.RENKO -> drawDerivedBars(model, computeRenko(model.series))
        ChartStyle.RANGE -> drawDerivedBars(model, computeRangeBars(model.series))
    }
}

private fun DrawScope.drawCloseLine(model: ChartModel, fillArea: Boolean = false) {
    val st = model.state
    val s = model.series
    if (s.size == 0) return
    val path = Path()
    val first = (st.firstIndex - 1).coerceAtLeast(0)
    val last = (st.lastIndex + 1).coerceAtMost(s.size - 1)
    var firstX = 0f; var lastX = 0f
    for (i in first..last) {
        val x = st.xOf(i.toDouble()) + st.barWidthPx.toFloat() / 2
        val y = st.yOf(s.closes[i])
        if (i == first) { firstX = x; path.moveTo(x, y) } else path.lineTo(x, y)
        lastX = x
    }
    if (fillArea && last >= first) {
        val fill = Path().apply {
            addPath(path)
            lineTo(lastX, st.plotHeight)
            lineTo(firstX, st.plotHeight)
            close()
        }
        drawPath(fill, LastPrice.copy(alpha = 0.14f))
    }
    drawPath(path, LastPrice, style = Stroke(2.dp.toPx()))
}

/**
 * Dockable volume overlay:
 * - [VolumePlacement.BOTTOM]: vertical buy/sell histogram along the bottom 18% of the price pane
 * - [VolumePlacement.LEFT] / [VolumePlacement.RIGHT]: Visible-Range Volume Profile (VPVR) with POC & 70% Value Area
 */
private fun DrawScope.drawDockedVolume(model: ChartModel) {
    val placement = model.drawnVolume
    if (placement == VolumePlacement.OFF) return
    val st = model.state
    val s = model.series
    if (s.size == 0) return
    val from = st.firstIndex.coerceIn(0, s.size - 1)
    val to = st.lastIndex.coerceIn(from, s.size - 1)

    if (placement == VolumePlacement.BOTTOM) {
        val box = model.boxOf(ChartBoxStore.DOCKED_VOLUME)?.rect(st.plotWidth, st.plotHeight)
        var maxV = 0.0
        for (i in from..to) {
            val v = s.volumes[i]
            if (v > maxV) maxV = v
        }
        if (maxV <= 0.0) return
        val maxH = box?.height ?: (st.plotHeight * 0.18f)
        val foot = box?.bottom ?: st.plotHeight
        val bw = st.barWidthPx.toFloat()
        val w = max(1.5f, bw * 0.68f)
        // Each bar stays under its own candle, so a shorter box shows fewer of them.
        clipRect(box?.left ?: 0f, box?.top ?: 0f, box?.right ?: st.plotWidth, foot) {
            for (i in from..to) {
                val v = s.volumes[i]
                val h = ((v / maxV) * maxH).toFloat().coerceAtLeast(1f)
                val x = st.xOf(i.toDouble()) + bw / 2f - w / 2f
                val col = if (s.closes[i] >= s.opens[i]) UpColor.copy(alpha = 0.28f) else DownColor.copy(alpha = 0.28f)
                drawRect(col, Offset(x, foot - h), Size(w, h))
            }
        }
        return
    }

    val vp = VolumeProfileMath.compute(s.opens, s.highs, s.lows, s.closes, s.volumes, from, to, bins = 26) ?: return
    val maxBarW = min(130f, st.plotWidth * 0.24f)
    val accent = com.golddesk.mobile.ui.Palette.accent

    // Subtle 70% Value Area band
    val maxH = st.plotHeight.coerceAtLeast(0f)
    val vaTop = st.yOf(vp.valueAreaHigh).coerceIn(0f, maxH)
    val vaBot = st.yOf(vp.valueAreaLow).coerceIn(0f, maxH)
    if (vaBot > vaTop) {
        drawRect(
            accent.copy(alpha = 0.06f),
            Offset(0f, vaTop),
            Size(st.plotWidth, vaBot - vaTop),
        )
    }

    for (b in vp.buckets) {
        val yTop = st.yOf(b.priceHigh)
        val yBot = st.yOf(b.priceLow)
        val rowH = max(1.5f, yBot - yTop - 1f)
        if (yBot < 0f || yTop > st.plotHeight) continue
        val w = ((b.total / vp.maxBucketVolume) * maxBarW).toFloat()
        val x = if (placement == VolumePlacement.LEFT) 0f else st.plotWidth - w
        drawRect(accent.copy(alpha = 0.22f), Offset(x, yTop), Size(w, rowH))
    }

    // Point of Control (POC) horizontal line
    val pocY = st.yOf(vp.pocPrice)
    if (pocY in 0f..st.plotHeight) {
        drawLine(
            accent.copy(alpha = 0.78f),
            Offset(0f, pocY),
            Offset(st.plotWidth, pocY),
            1.4f,
            pathEffect = PathEffect.dashPathEffect(floatArrayOf(6f, 4f)),
        )
    }
}

private fun DrawScope.drawCandles(model: ChartModel, hollow: Boolean = false) {
    val st = model.state
    val s = model.series
    if (s.size == 0) return
    val bw = st.barWidthPx.toFloat()
    val bodyW = max(1f, bw * 0.7f)
    val upBodies = Path(); val downBodies = Path(); val upWicks = Path(); val downWicks = Path()
    val thin = bw < 3f
    for (i in st.firstIndex..st.lastIndex) {
        val x = st.xOf(i.toDouble()) + bw / 2
        val o = st.yOf(s.opens[i]); val c = st.yOf(s.closes[i]); val h = st.yOf(s.highs[i]); val l = st.yOf(s.lows[i])
        val up = s.closes[i] >= s.opens[i]
        val wicks = if (up) upWicks else downWicks
        wicks.moveTo(x, h); wicks.lineTo(x, l)
        if (thin) continue
        val top = min(o, c); val bottom = max(o, c)
        val bodies = if (up) upBodies else downBodies
        bodies.addRect(androidx.compose.ui.geometry.Rect(x - bodyW / 2, top, x + bodyW / 2, max(bottom, top + 1f)))
    }
    drawPath(upWicks, UpColor, style = Stroke(1f))
    drawPath(downWicks, DownColor, style = Stroke(1f))
    if (!thin) {
        if (hollow) drawPath(upBodies, UpColor, style = Stroke(1.4f)) else drawPath(upBodies, UpColor)
        drawPath(downBodies, DownColor)
    }
}

private fun DrawScope.drawOhlcBars(model: ChartModel) {
    val st = model.state
    val s = model.series
    if (s.size == 0) return
    val bw = st.barWidthPx.toFloat()
    val tick = max(2f, bw * 0.35f)
    val upPath = Path(); val downPath = Path()
    for (i in st.firstIndex..st.lastIndex) {
        val x = st.xOf(i.toDouble()) + bw / 2
        val o = st.yOf(s.opens[i]); val c = st.yOf(s.closes[i]); val h = st.yOf(s.highs[i]); val l = st.yOf(s.lows[i])
        val p = if (s.closes[i] >= s.opens[i]) upPath else downPath
        p.moveTo(x, h); p.lineTo(x, l)
        p.moveTo(x - tick, o); p.lineTo(x, o)
        p.moveTo(x, c); p.lineTo(x + tick, c)
    }
    drawPath(upPath, UpColor, style = Stroke(1.5f))
    drawPath(downPath, DownColor, style = Stroke(1.5f))
}

private fun DrawScope.drawDerivedBars(model: ChartModel, bars: List<OhlcBar>) {
    if (bars.isEmpty()) return
    val st = model.state
    val bw = st.barWidthPx.toFloat()
    val bodyW = max(1f, bw * 0.72f)
    val upBodies = Path(); val downBodies = Path(); val upWicks = Path(); val downWicks = Path()
    val offset = (model.series.size - bars.size).coerceAtLeast(0)
    for (k in bars.indices) {
        val idx = k + offset
        if (idx < st.firstIndex - 1 || idx > st.lastIndex + 1) continue
        val b = bars[k]
        val x = st.xOf(idx.toDouble()) + bw / 2
        val o = st.yOf(b.open); val c = st.yOf(b.close); val h = st.yOf(b.high); val l = st.yOf(b.low)
        val up = b.close >= b.open
        (if (up) upWicks else downWicks).apply { moveTo(x, h); lineTo(x, l) }
        val top = min(o, c); val bottom = max(o, c)
        (if (up) upBodies else downBodies).addRect(androidx.compose.ui.geometry.Rect(x - bodyW / 2, top, x + bodyW / 2, max(bottom, top + 1f)))
    }
    drawPath(upWicks, UpColor, style = Stroke(1f))
    drawPath(downWicks, DownColor, style = Stroke(1f))
    drawPath(upBodies, UpColor)
    drawPath(downBodies, DownColor)
}

/** The boxes of the shaded range in candles from its start: (from, to, half height), each time only where the shorter one has ended. */
internal fun rangeBoxes(ranges: List<com.golddesk.mobile.data.PriceRange>, barSeconds: Long): List<Triple<Double, Double, com.golddesk.mobile.data.PriceRange>> {
    var from = 0.0
    return ranges.sortedBy { it.hours }.map { r ->
        val to = r.hours * 3_600.0 / barSeconds.coerceAtLeast(1)
        Triple(from, to, r).also { from = to }
    }
}

private fun DrawScope.drawPriceRange(model: ChartModel) {
    val st = model.state
    for ((from, to, r) in rangeBoxes(model.ranges, model.series.tfSeconds)) {
        val start = st.xOfTime(r.at)
        val left = start + (from * st.barWidthPx).toFloat()
        val right = start + (to * st.barWidthPx).toFloat().coerceAtLeast(2f)
        if (right < 0f || left > st.plotWidth) continue
        // One quiet colour: it says nothing about up or down.
        for ((half, alpha) in listOf(r.half95 to 0.07f, r.half50 to 0.10f)) {
            val top = st.yOf(r.price + half)
            drawRect(AxisText.copy(alpha = alpha), Offset(left, top), androidx.compose.ui.geometry.Size(right - left, st.yOf(r.price - half) - top))
        }
    }
}

private fun DrawScope.drawPineBackground(model: ChartModel) {
    if (model.pineOverlays.isEmpty() || model.series.size == 0) return
    val st = model.state
    val bw = max(1f, st.barWidthPx.toFloat())
    for (ov in model.pineOverlays) {
        for (bg in ov.bgcolors) {
            val x = st.xOfTime(bg.time)
            if (x + bw < 0f || x > st.plotWidth) continue
            drawRect(Color(parsePineColor(bg.colorHex, 0x224DA3FF)), Offset(x, 0f), Size(bw, st.plotHeight))
        }
    }
}

private fun DrawScope.drawPineOverlays(model: ChartModel, paint: Paint) {
    if (model.pineOverlays.isEmpty() || model.series.size == 0) return
    val st = model.state
    val series = model.series
    for (ov in model.pineOverlays) {
        if (!ov.overlay) continue
        // Apply custom Pine barcolor tint over matching candles
        if (ov.barcolors.isNotEmpty()) {
            val bw = max(2f, st.barWidthPx.toFloat() * 0.68f)
            val timeIdx = HashMap<Long, Int>(series.size)
            for (i in 0 until series.size) timeIdx[series.times[i]] = i
            for (bc in ov.barcolors) {
                val idx = timeIdx[bc.time] ?: continue
                val x = st.xOfTime(bc.time) + st.barWidthPx.toFloat() / 2f
                if (x < -bw || x > st.plotWidth + bw) continue
                val yO = st.yOf(series.opens[idx])
                val yC = st.yOf(series.closes[idx])
                val col = Color(parsePineColor(bc.colorHex, 0xFFE0B25C))
                drawRect(col, Offset(x - bw / 2f, min(yO, yC)), Size(bw, max(1.5f, abs(yC - yO))))
            }
        }
        if (ov.hlines.isNotEmpty()) {
            val hlineDash = PathEffect.dashPathEffect(floatArrayOf(6f, 6f))
            for (hl in ov.hlines) {
                val y = st.yOf(hl.price)
                if (y < 0f || y > st.plotHeight) continue
                val col = Color(parsePineColor(hl.colorHex, 0xFF7FA8D9))
                drawLine(col.copy(alpha = 0.7f), Offset(0f, y), Offset(st.plotWidth, y), 1.2f, pathEffect = hlineDash)
            }
        }
        for (pl in ov.plots) {
            if (!pl.overlay || pl.points.isEmpty()) continue
            val col = Color(parsePineColor(pl.colorHex, 0xFF4DA3FF))
            val path = Path()
            var started = false
            for ((t, v) in pl.points) {
                val x = st.xOfTime(t) + st.barWidthPx.toFloat() / 2f
                val y = st.yOf(v)
                if (!y.isFinite()) { started = false; continue }
                if (!started) { path.moveTo(x, y); started = true } else path.lineTo(x, y)
            }
            if (started) drawPath(path, col, style = Stroke(pl.width.coerceIn(1f, 5f)))
        }
        for (ln in ov.lines) {
            val col = Color(parsePineColor(ln.colorHex, 0xFFE0B25C))
            drawLine(col, Offset(st.xOfTime(ln.t1), st.yOf(ln.p1)), Offset(st.xOfTime(ln.t2), st.yOf(ln.p2)), ln.width.coerceIn(1f, 5f))
        }
        for (bx in ov.boxes) {
            val x1 = st.xOfTime(bx.t1); val x2 = st.xOfTime(bx.t2)
            val y1 = st.yOf(bx.top); val y2 = st.yOf(bx.bottom)
            val l = min(x1, x2); val t = min(y1, y2)
            val sz = Size(max(2f, abs(x2 - x1)), max(2f, abs(y2 - y1)))
            bx.bgHex?.let { drawRect(Color(parsePineColor(it, 0x334DA3FF)), Offset(l, t), sz) }
            drawRect(Color(parsePineColor(bx.borderHex, 0xFF4DA3FF)), Offset(l, t), sz, style = Stroke(1.2f))
        }
        if (ov.shapes.isNotEmpty()) {
            val tri = Path()
            val r = 5.dp.toPx()
            for (sh in ov.shapes) {
                val x = st.xOfTime(sh.time) + st.barWidthPx.toFloat() / 2f
                if (x < -10f || x > st.plotWidth + 10f) continue
                val y = st.yOf(sh.price)
                val col = Color(parsePineColor(sh.colorHex, 0xFF3FBF7F))
                val up = sh.shape.contains("up", true) || sh.location.contains("below", true)
                val dir = if (up) -1f else 1f
                tri.reset()
                tri.moveTo(x, y + dir * r * 1.4f); tri.lineTo(x - r, y - dir * r * 0.6f); tri.lineTo(x + r, y - dir * r * 0.6f); tri.close()
                drawPath(tri, col)
                if (sh.text.isNotBlank()) {
                    paint.color = col.toArgbInt()
                    drawContext.canvas.nativeCanvas.drawText(sh.text, x - paint.measureText(sh.text) / 2f, y + (if (up) r * 2.6f else -r * 1.8f), paint)
                }
            }
        }
        for (lb in ov.labels) {
            val x = st.xOfTime(lb.time) + st.barWidthPx.toFloat() / 2f
            if (x < -20f || x > st.plotWidth + 20f) continue
            val y = st.yOf(lb.price)
            val col = Color(parsePineColor(lb.colorHex, 0xFFE0B25C))
            val w = paint.measureText(lb.text) + 10f
            val h = paint.textSize + 6f
            drawRect(col.copy(alpha = 0.85f), Offset(x - w / 2f, y - h), Size(w, h))
            paint.color = android.graphics.Color.BLACK
            drawContext.canvas.nativeCanvas.drawText(lb.text, x - w / 2f + 5f, y - 4f, paint)
        }
    }

    drawPineTables(model, paint)

    // Dedicated lower sub-pane for non-overlay custom Pine indicators (overlay=false, e.g. RSI / MACD / oscillators)
    if (model.boxOf(ChartBoxStore.PINE) == null) scriptPaneRect(model)?.let { drawScriptPane(model, it, boxed = false, paint) }
    paint.color = android.graphics.Color.WHITE
}

/** Scripts' tables, each in the corner it asked for; two in one corner are stacked. */
private fun DrawScope.drawPineTables(model: ChartModel, paint: Paint) {
    val st = model.state
    val used = HashMap<Pair<Float, Float>, Float>()
    val padX = 5.dp.toPx(); val gap = 6.dp.toPx()
    val rowH = paint.textSize + 6.dp.toPx()
    for (t in model.pineOverlays.flatMap { it.tables }) {
        val widths = t.rows.first().indices.map { c -> t.rows.maxOf { paint.measureText(it[c].text) } + padX * 2 }
        val w = widths.sum(); val h = rowH * t.rows.size
        val place = t.across to t.down
        val before = used[place] ?: 0f
        used[place] = before + h + gap
        val left = gap + max(0f, st.plotWidth - w - gap * 2) * t.across
        val top = gap + max(0f, st.plotHeight - h - gap * 2) * t.down + if (t.down == 1f) -before else before
        t.rows.forEachIndexed { r, row ->
            var x = left
            row.forEachIndexed { c, square ->
                val at = Offset(x, top + r * rowH); val size = Size(widths[c], rowH)
                val ground = square.groundHex?.let { Color(parsePineColor(it, 0xE610151D)) } ?: Color(0xE610151D)
                drawRect(ground, at, size)
                drawRect(Color(0x33FFFFFF), at, size, style = Stroke(1f))
                val light = ground.alpha > 0.5f && ground.red * 0.299f + ground.green * 0.587f + ground.blue * 0.114f > 0.55f
                paint.color = if (light) android.graphics.Color.BLACK else android.graphics.Color.WHITE
                drawContext.canvas.nativeCanvas.drawText(square.text, x + padX, at.y + rowH - 5.dp.toPx(), paint)
                x += widths[c]
            }
        }
    }
}

/** Where scripts that are not on the price are drawn until they are moved; null when there are none or no room. */
private fun DrawScope.scriptPaneRect(model: ChartModel): Rect? {
    val st = model.state
    if (model.series.size == 0 || st.plotHeight < 160f || model.pineOverlays.all { it.overlay }) return null
    val paneH = (st.plotHeight * 0.24f).coerceIn(72.dp.toPx(), 160.dp.toPx())
    return Rect(0f, st.plotHeight - paneH, st.plotWidth, st.plotHeight)
}

private fun DrawScope.drawScriptPane(model: ChartModel, area: Rect, boxed: Boolean, paint: Paint) {
    val st = model.state
    val subPanes = model.pineOverlays.filter { !it.overlay }
    val paneH = area.height
    val paneTop = area.top
    // In a box the scale fits the candles inside it.
    fun counts(t: Long): Boolean = !boxed || st.xOfTime(t) + st.barWidthPx.toFloat() / 2f in area.left..area.right
    run {
        if (!boxed) {
            drawRect(Color(0xEB0B0F17), Offset(0f, paneTop), Size(st.plotWidth, paneH))
            drawLine(Color(0x5594A3B8), Offset(0f, paneTop), Offset(st.plotWidth, paneTop), 1.2f)
        }
        var loV = Double.POSITIVE_INFINITY
        var hiV = Double.NEGATIVE_INFINITY
        for (ov in subPanes) {
            for (hl in ov.hlines) {
                if (hl.price.isFinite()) { loV = min(loV, hl.price); hiV = max(hiV, hl.price) }
            }
            for (pl in ov.plots) {
                for ((t, v) in pl.points) {
                    if (v.isFinite() && counts(t)) { loV = min(loV, v); hiV = max(hiV, v) }
                }
            }
        }
        if (!loV.isFinite() || !hiV.isFinite()) { loV = 0.0; hiV = 100.0 }
        if (abs(hiV - loV) < 1e-6) { loV -= 1.0; hiV += 1.0 }
        val pad = (hiV - loV) * 0.08
        loV -= pad; hiV += pad
        fun ySub(v: Double): Float {
            val frac = ((v - loV) / (hiV - loV)).coerceIn(0.0, 1.0).toFloat()
            return paneTop + paneH - 8.dp.toPx() - frac * (paneH - 22.dp.toPx())
        }
        val zeroY = ySub(0.0)
        val bw = max(1.5f, st.barWidthPx.toFloat() * 0.6f)
        for (ov in subPanes) {
            for (hl in ov.hlines) {
                val y = ySub(hl.price)
                val col = Color(parsePineColor(hl.colorHex, 0x7794A3B8))
                drawLine(col, Offset(0f, y), Offset(st.plotWidth, y), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(5f, 5f)))
            }
            for (pl in ov.plots) {
                val col = Color(parsePineColor(pl.colorHex, 0xFFA78BFA))
                val isHist = pl.style.equals("histogram", true) || pl.style.equals("columns", true)
                if (isHist) {
                    for ((t, v) in pl.points) {
                        if (!v.isFinite()) continue
                        val x = st.xOfTime(t) + st.barWidthPx.toFloat() / 2f
                        if (x < -bw || x > st.plotWidth + bw) continue
                        val y = ySub(v)
                        val hCol = if (v >= 0.0) Color(0xB334D399) else Color(0xB3F87171)
                        drawRect(hCol, Offset(x - bw / 2f, min(y, zeroY)), Size(bw, max(1f, abs(zeroY - y))))
                    }
                } else {
                    val path = Path()
                    var started = false
                    for ((t, v) in pl.points) {
                        if (!v.isFinite()) { started = false; continue }
                        val x = st.xOfTime(t) + st.barWidthPx.toFloat() / 2f
                        val y = ySub(v)
                        if (!started) { path.moveTo(x, y); started = true } else path.lineTo(x, y)
                    }
                    if (started) drawPath(path, col, style = Stroke(pl.width.coerceIn(1f, 4f)))
                }
            }
        }
        paint.color = android.graphics.Color.rgb(224, 178, 92)
        val title = subPanes.joinToString(" · ") { it.title }
        drawContext.canvas.nativeCanvas.drawText(title, area.left + if (boxed) 6f + boxDotsPx else 8.dp.toPx(), paneTop + paint.textSize + 4.dp.toPx(), paint)
    }
    paint.color = android.graphics.Color.WHITE
}

private fun DrawScope.drawLastPrice(model: ChartModel, paint: Paint) {
    val s = model.series
    if (s.size == 0) return
    // What a buy fills at, named so the two lines are told apart without their colours.
    if (model.ask > model.bid && model.bid > 0 && model.shows(ChartShown.QUOTES)) {
        val askY = model.state.yOf(model.ask)
        if (askY in 0f..model.state.plotHeight) {
            drawLine(AxisText.copy(alpha = 0.7f), Offset(0f, askY), Offset(model.state.plotWidth, askY), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(2f, 5f)))
            // Above its line at the right edge, else below it, else beside whatever is there, else not at all.
            val left = model.state.plotWidth - paint.measureText("Ask") - 4f
            val h = paint.textSize * 1.2f
            fun box(top: Float) = LabelBox(left, top, model.state.plotWidth - 2f, top + h)
            model.labels.fit("ask", listOf(box(askY - 1f - h), box(askY + 2f)))?.let { b ->
                paint.color = AxisText.toArgb()
                drawContext.canvas.nativeCanvas.drawText("Ask", b.left, b.bottom - paint.textSize * 0.2f, paint)
                paint.color = android.graphics.Color.WHITE
            }
        }
    }
    val last = if (model.bid > 0) model.bid else s.closes[s.size - 1]
    val y = model.state.yOf(last)
    if (y < 0 || y > model.state.plotHeight) return
    if (model.shows(ChartShown.QUOTES)) drawLine(LastPrice, Offset(0f, y), Offset(model.state.plotWidth, y), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(6f, 6f)))
    val label = String.format(Locale.UK, "%.${model.spec.digits}f", last)
    // The countdown to the bar close sits under the price, as MT5 shows it.
    val countdown = model.secondsToBarClose()?.takeIf { model.shows(ChartShown.COUNTDOWN) }?.let { left ->
        if (left >= 3600) String.format(Locale.UK, "%d:%02d:%02d", left / 3600, (left % 3600) / 60, left % 60)
        else String.format(Locale.UK, "%d:%02d", left / 60, left % 60)
    }
    val st = model.state
    // Every offset here is measured from the type, not from a pixel count: the
    // countdown sits a full line below the price, and the tag is tall enough
    // for both.
    val line = paint.textSize * 1.15f
    val top = y - line * 0.75f
    val h = if (countdown == null) line * 1.25f else line * 2.25f
    drawRect(LastPrice, Offset(st.plotWidth, top), Size(st.priceAxisPx, h))
    paint.color = android.graphics.Color.BLACK
    drawContext.canvas.nativeCanvas.drawText(label, st.plotWidth + 5f, y + paint.textSize * 0.36f, paint)
    if (countdown != null) {
        drawContext.canvas.nativeCanvas.drawText(countdown, st.plotWidth + 5f, y + line + paint.textSize * 0.36f, paint)
    }
    paint.color = android.graphics.Color.WHITE
}

/** The order drawn on the chart, before it is sent: its entry solid, its stop and target dashed, each named. */
private fun DrawScope.drawOrderDraft(model: ChartModel, paint: Paint) {
    val d = model.orderDraft ?: return
    val st = model.state
    val tagH = paint.textSize * 1.6f
    val entryY = st.yOf(d.entry)
    var entryTagRight = 0f
    for (line in OrderLine.entries) {
        val price = ChartOrder.priceOf(d, line)
        if (price <= 0) continue
        val y = st.yOf(price)
        if (y < -20 || y > st.plotHeight + 20) continue
        val color = when (line) { OrderLine.ENTRY -> LastPrice; OrderLine.STOP -> DownColor; OrderLine.TARGET -> UpColor }
        val money = if (line == OrderLine.ENTRY) null else ChartOrder.money(d, line, model.spec)?.let { com.golddesk.mobile.data.Money.format(it, model.accountCurrency, signed = true) }
        val words = "↕ " + when (line) {
            OrderLine.ENTRY -> (if (d.buy) "▲ " else "▼ ") + ChartOrder.words(d) + " " + com.golddesk.mobile.trading.TradeMath.format(d.lots)
            OrderLine.STOP -> "Stop" + (money?.let { " $it" } ?: "")
            OrderLine.TARGET -> "Target" + (money?.let { " $it" } ?: "")
        }
        drawLine(color, Offset(0f, y), Offset(st.plotWidth, y), 2.5f, pathEffect = if (line == OrderLine.ENTRY) null else PathEffect.dashPathEffect(floatArrayOf(12f, 6f)))
        // Beside the entry's name when it would sit on top of it.
        val left = if (line != OrderLine.ENTRY && abs(y - entryY) < tagH) entryTagRight + 6f else 6f
        val w = paint.measureText(words) + 12f
        if (line == OrderLine.ENTRY) entryTagRight = left + w
        drawRoundRect(color, Offset(left, y - tagH / 2), Size(w, tagH), androidx.compose.ui.geometry.CornerRadius(6f, 6f))
        paint.color = android.graphics.Color.BLACK
        drawContext.canvas.nativeCanvas.drawText(words, left + 6f, y + paint.textSize * 0.36f, paint)
        drawRect(color, Offset(st.plotWidth, y - tagH / 2), Size(st.priceAxisPx, tagH))
        drawContext.canvas.nativeCanvas.drawText(ChartOrder.price(price, model.spec.digits), st.plotWidth + 5f, y + paint.textSize * 0.36f, paint)
    }
    paint.color = android.graphics.Color.WHITE
}

private fun DrawScope.drawCrosshair(model: ChartModel, paint: Paint, timeFmt: SimpleDateFormat, dayFmt: SimpleDateFormat) {
    val c = model.crosshair ?: return
    val st = model.state
    val s = model.series
    val i = st.indexOf(c.first).toInt()
    // With magnet on the crosshair sits on the bar's open, high, low or close
    // rather than between them, so a wick's exact reach is readable.
    val snappedPrice = snapped(model, c.first, c.second)
    val y = if (model.magnet) st.yOf(snappedPrice) else c.second
    // Centre the vertical line on the bar, so it marks a bar and not a pixel.
    val x = if (i in 0 until s.size) st.xOf(i.toDouble()) + st.barWidthPx.toFloat() / 2 else c.first
    drawLine(AxisText, Offset(x, 0f), Offset(x, st.plotHeight), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(4f, 4f)))
    drawLine(AxisText, Offset(0f, y), Offset(st.plotWidth, y), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(4f, 4f)))
    if (model.magnet) drawCircle(LastPrice, 4f, Offset(x, y))
    val price = String.format(Locale.UK, "%.${model.spec.digits}f", if (model.magnet) snappedPrice else st.priceOf(c.second))
    val tagH = paint.textSize * 1.4f
    drawRect(AxisText.copy(alpha = 0.9f), Offset(st.plotWidth, y - tagH / 2), Size(st.priceAxisPx, tagH))
    paint.color = android.graphics.Color.BLACK
    drawContext.canvas.nativeCanvas.drawText(price, st.plotWidth + 5f, y + paint.textSize * 0.36f, paint)
    // and the time, on the time axis where the reading belongs
    if (i in 0 until s.size) {
        val t = Date(s.times[i] * 1000)
        val stamp = if (s.tfSeconds >= 86_400) dayFmt.format(t) else timeFmt.format(t)
        val w = paint.measureText(stamp) + 10f
        val maxLeft = (st.plotWidth - w).coerceAtLeast(0f)
        drawRect(AxisText.copy(alpha = 0.9f), Offset((x - w / 2).coerceIn(0f, maxLeft), st.plotHeight), Size(w, st.timeAxisPx))
        drawContext.canvas.nativeCanvas.drawText(stamp, (x - w / 2 + 5f).coerceIn(2f, (st.plotWidth - w + 5f).coerceAtLeast(2f)), size.height - 6f, paint)
    }
    paint.color = AxisText.toArgb()
    if (i in 0 until s.size) {
        val d = model.spec.digits
        val range = s.highs[i] - s.lows[i]
        val move = s.closes[i] - s.opens[i]
        val txt = "O %.${d}f  H %.${d}f  L %.${d}f  C %.${d}f".format(Locale.UK, s.opens[i], s.highs[i], s.lows[i], s.closes[i])
        // Below the price header the screen lays over the chart's top-left
        // corner; at 16 px the two were drawn on top of each other.
        val top = paint.textSize * 6f
        drawContext.canvas.nativeCanvas.drawText(txt, 6f, top, paint)
        val pip = model.spec.pipSize
        if (pip > 0) {
            val sub = "range %.1f  move %+.1f pips".format(Locale.UK, range / pip, move / pip)
            drawContext.canvas.nativeCanvas.drawText(sub, 6f, top + paint.textSize + 3f, paint)
        }
    }
    drawRuler(model, paint, snappedPrice, x, y)
}

/**
 * The region between the pinned point and the crosshair, and what lies in it:
 * MT5's electronic ruler. Both ends snap to a bar's open, high, low or close
 * when magnet is on, so measuring wick to wick gives the real distance.
 */
private fun DrawScope.drawRuler(model: ChartModel, paint: Paint, toPrice: Double, toX: Float, toY: Float) {
    val anchor = model.crosshairAnchor ?: return
    val st = model.state
    val s = model.series
    val ai = st.indexOf(anchor.first).toInt()
    val fromPrice = if (model.magnet) model.snappedPriceAt(anchor.first, anchor.second) else st.priceOf(anchor.second)
    val fromY = if (model.magnet) st.yOf(fromPrice) else anchor.second
    val fromX = if (ai in 0 until s.size) st.xOf(ai.toDouble()) + st.barWidthPx.toFloat() / 2 else anchor.first
    // Nothing to measure until it has been dragged somewhere.
    if (kotlin.math.abs(fromX - toX) < 4f && kotlin.math.abs(fromY - toY) < 4f) return

    val up = toPrice >= fromPrice
    val colour = if (up) UpColor else DownColor
    // The shaded region says at a glance which bars and which prices are being
    // measured; the box says by how much.
    val left = kotlin.math.min(fromX, toX)
    val top = kotlin.math.min(fromY, toY)
    val size = Size(kotlin.math.abs(toX - fromX), kotlin.math.abs(toY - fromY))
    drawRect(colour.copy(alpha = 0.14f), Offset(left, top), size)
    drawRect(colour.copy(alpha = 0.6f), Offset(left, top), size, style = Stroke(width = 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(6f, 6f))))
    drawCircle(colour, 4f, Offset(fromX, fromY))

    val bars = kotlin.math.abs(st.indexOf(toX) - st.indexOf(anchor.first)).roundToInt()
    val m = measurement(fromPrice, toPrice, bars, s.tfSeconds, model.spec.digits)
    val lines = m.lines(model.spec.digits)

    val w = lines.maxOf { paint.measureText(it) } + 12f
    val lh = paint.textSize * 1.35f
    val h = lh * lines.size + 6f
    // Above the region when there is room, below it when there is not, and
    // never off either edge.
    val bx = ((fromX + toX) / 2 - w / 2).coerceIn(2f, (st.plotWidth - w - 2f).coerceAtLeast(2f))
    val by = (top - h - 6f).let { if (it < 2f) (top + size.height + 6f).coerceAtMost((st.plotHeight - h - 2f).coerceAtLeast(2f)) else it }
    drawRect(colour, Offset(bx, by), Size(w, h))
    paint.color = android.graphics.Color.BLACK
    lines.forEachIndexed { i, line ->
        drawContext.canvas.nativeCanvas.drawText(line, bx + 6f, by + 4f + lh * (i + 0.75f), paint)
    }
    paint.color = AxisText.toArgb()
}

/**
 * Your trades on the chart, the way a terminal shows them: the entry solid,
 * the stop and target dashed, each named on the left and priced on the axis at
 * the right, so the level you care about is readable without tapping anything.
 */
private fun DrawScope.drawNews(model: ChartModel, paint: Paint) {
    if (model.news.isEmpty()) return
    val st = model.state
    val tf = model.series.tfSeconds
    var lastX = Float.NEGATIVE_INFINITY
    for (e in model.news) {
        val t = (e.timestamp).toLong()
        // Snap the event to the bar it falls in, then to that bar's centre, so
        // the line sits on the candle the release actually hit.
        val x = st.xOfTime(t - t % tf) + st.barWidthPx.toFloat() / 2f
        if (x < 0f || x > st.plotWidth) continue
        if (kotlin.math.abs(x - lastX) < 8f) continue   // don't stack a cluster into a smear
        lastX = x
        val color = when (e.importance.lowercase()) {
            "high" -> StopColor
            "medium" -> Color(0xFFE0A106)
            else -> GridColor
        }
        drawLine(
            color.copy(alpha = 0.5f), Offset(x, 0f), Offset(x, st.plotHeight), 1.2f,
            pathEffect = PathEffect.dashPathEffect(floatArrayOf(4f, 6f)),
        )
        // A small tag at the top so the line reads as news, not a drawing.
        val label = e.currency
        paint.color = color.toArgbInt()
        drawContext.canvas.nativeCanvas.drawText("N", x + 3f, paint.textSize + 2f, paint)
        drawContext.canvas.nativeCanvas.drawText(label, x + 3f, paint.textSize * 2f + 4f, paint)
    }
    paint.color = android.graphics.Color.WHITE
}

/** The member's price alerts: dashed violet lines, a hollow ring while paused. */
private fun DrawScope.drawAlertLines(model: ChartModel, paint: Paint) {
    val st = model.state
    val dragging = model.draggingAlert
    val color = androidx.compose.ui.graphics.Color(0xFFC58CFF)
    for (line in model.alertLines) {
        val price = if (dragging != null && dragging.first.id == line.id) dragging.second else line.price
        val y = st.yOf(price)
        if (y < 0f || y > st.plotHeight) continue
        val active = dragging?.first?.id == line.id
        drawLine(color.copy(alpha = if (line.paused) 0.5f else 0.9f), Offset(0f, y), Offset(st.plotWidth, y), if (active) 2.5f else 1.6f,
            pathEffect = PathEffect.dashPathEffect(if (line.paused) floatArrayOf(3f, 9f) else floatArrayOf(12f, 6f)))
        drawCircle(color, if (active) 8f else 6f, Offset(st.plotWidth - 14f, y), style = if (line.paused) androidx.compose.ui.graphics.drawscope.Stroke(2f) else androidx.compose.ui.graphics.drawscope.Fill)
        val label = (if (line.paused) "○ Alert paused " else "◆ Alert ") + String.format(Locale.UK, "%.${model.spec.digits}f", price)
        val x = st.plotWidth * 0.3f
        val at = model.labels.fit("alert", LabelBox(x, y - 5f - paint.textSize, x + paint.measureText(label), y - 1f)) ?: continue
        paint.color = color.toArgbInt()
        drawContext.canvas.nativeCanvas.drawText(label, at.left, y - 5f, paint)
    }
    paint.color = android.graphics.Color.WHITE
}

/**
 * Closed trades on this market, as MT5 draws them: a triangle at the entry
 * pointing the way the trade went, a ring at the exit, and a dotted line
 * between, in the profit or loss colour.
 */
private fun DrawScope.drawPastTrades(model: ChartModel) {
    if (model.pastTrades.isEmpty() || model.series.size == 0) return
    val st = model.state
    val tf = model.series.tfSeconds.coerceAtLeast(1)
    val half = st.barWidthPx.toFloat() / 2f
    val r = 5.dp.toPx()
    for (t in model.pastTrades) {
        val x0 = st.xOfTime(t.openTime - t.openTime % tf) + half
        val x1 = st.xOfTime(t.closeTime - t.closeTime % tf) + half
        if (x1 < 0f || x0 > st.plotWidth) continue
        val y0 = st.yOf(t.entry); val y1 = st.yOf(t.exit)
        val colour = if (t.net >= 0) UpColor else DownColor
        drawLine(colour.copy(alpha = 0.8f), Offset(x0, y0), Offset(x1, y1), 1.4f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(3f, 4f)))
        val side = if (t.buy) UpColor else DownColor
        val tip = if (t.buy) -1f else 1f
        val p = androidx.compose.ui.graphics.Path().apply {
            moveTo(x0, y0 + tip * r * 1.2f); lineTo(x0 - r, y0 - tip * r * 0.6f); lineTo(x0 + r, y0 - tip * r * 0.6f); close()
        }
        drawPath(p, side)
        drawCircle(colour, r * 0.8f, Offset(x1, y1), style = Stroke(1.8f))
    }
}

/**
 * Marked prices: a dotted hairline and a few words at the left, on a ground
 * of their own. Take-partial points take the target's colour; what the market
 * reader saw is drawn in the axis grey, so it never reads as an order.
 */
private fun DrawScope.drawMarks(model: ChartModel, paint: Paint) {
    val st = model.state
    var lastY = Float.NEGATIVE_INFINITY
    for (mark in model.marks.sortedBy { st.yOf(it.price) }) {
        val y = st.yOf(mark.price)
        if (y < 0f || y > st.plotHeight) continue
        val color = if (mark.partial) TargetColor else AxisText
        drawLine(color.copy(alpha = 0.7f), Offset(0f, y), Offset(st.plotWidth, y), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(3f, 6f)))
        if (y - lastY < paint.textSize * 1.4f) continue
        lastY = y
        val w = paint.measureText(mark.label)
        val wanted = (st.plotWidth * 0.35f).coerceAtMost(st.plotWidth - w - 12f).coerceAtLeast(6f)
        val at = model.labels.fit("mark", LabelBox(wanted - 4f, y - paint.textSize * 1.25f, wanted + w + 4f, y)) ?: continue
        val x = at.left + 4f
        drawRect(AxisBackground.copy(alpha = 0.85f), Offset(x - 4f, y - paint.textSize * 1.25f), Size(w + 8f, paint.textSize * 1.2f))
        paint.color = color.toArgbInt()
        drawContext.canvas.nativeCanvas.drawText(mark.label, x, y - paint.textSize * 0.3f, paint)
    }
    paint.color = android.graphics.Color.WHITE
}

/**
 * Take-partial points as lines in the target's colour, named "TP1 50%" at the
 * left, with a handle at the right edge: drag one to move it.
 */
private fun DrawScope.drawPartialLines(model: ChartModel, paint: Paint) {
    val st = model.state
    val dragging = model.draggingPartial
    val digits = model.spec.digits
    var lastY = Float.NEGATIVE_INFINITY
    var lastTagY = Float.NEGATIVE_INFINITY
    val offscreen = mutableListOf<Triple<PartialLine, Double, Boolean>>()
    for (line in model.partialLines.sortedBy { st.yOf(it.price) }) {
        val active = dragging?.first == line
        val price = if (active) dragging!!.second else line.price
        val y = st.yOf(price)
        if (y < 0f || y > st.plotHeight) {
            offscreen += Triple(line, price, y < 0f)
            continue
        }
        drawLine(TargetColor.copy(alpha = if (active) 1f else 0.9f), Offset(0f, y), Offset(st.plotWidth, y), if (active) 2.5f else 1.8f,
            pathEffect = PathEffect.dashPathEffect(floatArrayOf(6f, 5f)))
        drawCircle(TargetColor, 6f, Offset(st.plotWidth - 14f, y))
        drawCircle(TargetColor.copy(alpha = 0.3f), 12f, Offset(st.plotWidth - 14f, y))
        val tagH = paint.textSize * 1.35f
        if (y - lastTagY > tagH || active) {
            val tag = String.format(Locale.UK, "%.${digits}f", price)
            drawRect(TargetColor.copy(alpha = 0.88f), Offset(st.plotWidth, y - tagH / 2), Size(st.priceAxisPx, tagH))
            paint.color = android.graphics.Color.BLACK
            drawContext.canvas.nativeCanvas.drawText(tag, st.plotWidth + 5f, y + paint.textSize * 0.34f, paint)
            lastTagY = y
        }
        if (y - lastY < paint.textSize * 1.4f && !active) continue
        lastY = y
        val text = "${line.label} · ${String.format(Locale.UK, "%.${digits}f", price)}"
        val w = paint.measureText(text)
        val wanted = (st.plotWidth * 0.50f).coerceAtMost(st.plotWidth - w - 36f).coerceAtLeast(6f)
        val at = model.labels.fit("partial", LabelBox(wanted - 5f, y - paint.textSize * 1.25f, wanted + w + 5f, y)) ?: continue
        val x = at.left + 5f
        drawRect(AxisBackground.copy(alpha = 0.9f), Offset(x - 5f, y - paint.textSize * 1.25f), Size(w + 10f, paint.textSize * 1.25f))
        paint.color = TargetColor.toArgbInt()
        drawContext.canvas.nativeCanvas.drawText(text, x, y - paint.textSize * 0.3f, paint)
    }
    if (offscreen.isNotEmpty()) {
        val step = paint.textSize * 1.35f
        for ((line, price, above) in offscreen) {
            val text = (if (above) "▲ " else "▼ ") + line.label + " " + String.format(Locale.UK, "%.${digits}f", price)
            val w = paint.measureText(text)
            val x = (st.plotWidth - w - 10f).coerceAtLeast(6f)
            val y = edgeRow(model, "partial", above, x - 4f, w + 8f, paint.textSize, step) ?: continue
            drawRect(AxisBackground.copy(alpha = 0.9f), Offset(x - 4f, y - paint.textSize * 0.95f), Size(w + 8f, paint.textSize * 1.25f))
            paint.color = TargetColor.toArgbInt()
            drawContext.canvas.nativeCanvas.drawText(text, x, y, paint)
        }
    }
    paint.color = android.graphics.Color.WHITE
}

private fun DrawScope.drawTradeLines(model: ChartModel, paint: Paint) {
    val st = model.state
    val dragging = model.draggingTrade
    val digits = model.spec.digits
    // Nearest-first, so when two levels almost touch the closer one wins the tag.
    var lastTagY = Float.NEGATIVE_INFINITY

    for (line in model.tradeLines().sortedBy { st.yOf(model.displayPrice(it)) }) {
        val price = model.displayPrice(line)
        val y = st.yOf(price)
        if (y < 0f || y > st.plotHeight) continue
        val active = dragging?.first == line
        val staged = model.pendingEdit?.let { it.ticket == line.ticket && it.isOrder == line.isOrder && it.stagedPriceFor(line.role) != null } == true
        val chosen = model.isSelected(line)
        val color = when (line.role) {
            "sl" -> StopColor
            "tp" -> TargetColor
            else -> if (line.isBuy) UpColor else DownColor
        }
        val dashed = line.role != "entry" || line.isOrder
        // A selected trade's three levels are lifted together: brighter, and
        // thick enough to put a finger on without hunting for them.
        if (chosen || staged) {
            drawLine(color.copy(alpha = if (staged) 0.28f else 0.18f), Offset(0f, y), Offset(st.plotWidth, y), 11f)
        }
        drawLine(
            color.copy(alpha = if (active || staged || chosen) 1f else 0.85f),
            Offset(0f, y), Offset(st.plotWidth, y),
            if (active || staged) 2.5f else if (chosen) 2.2f else 1.4f,
            pathEffect = if (dashed) PathEffect.dashPathEffect(floatArrayOf(9f, 6f)) else null,
        )
        // A handle on the side you drag from, so it is obvious it moves.
        if (chosen && line.draggable) {
            drawCircle(color, 7f, Offset(st.plotWidth - 14f, y))
            drawCircle(color.copy(alpha = 0.35f), 13f, Offset(st.plotWidth - 14f, y))
        }

        // right: the price, on the axis, only when it will not sit on top of the
        // tag above it
        val tagH = paint.textSize * 1.4f
        if (y - lastTagY > tagH) {
            val tag = String.format(Locale.UK, "%.${digits}f", price)
            drawRect(color.copy(alpha = 0.95f), Offset(st.plotWidth, y - tagH / 2), Size(st.priceAxisPx, tagH))
            paint.color = android.graphics.Color.BLACK
            drawContext.canvas.nativeCanvas.drawText(tag, st.plotWidth + 5f, y + paint.textSize * 0.36f, paint)
            lastTagY = y
        }
        paint.color = android.graphics.Color.WHITE
    }
}

/**
 * TradingView-style tags at the right edge of the plot, one per on-screen
 * trade level: a position's side, lots and live net P&L with a close button;
 * a pending order's kind and lots with a cancel button; SL / TP / TP1-3 with
 * the money at that level only when the broker's tick terms are known. Tags
 * are stacked so none overlap, with a leader back to the line when moved.
 */
private class TradeLabel(
    val line: TradeLine, val lineY: Float, val text: String, val ink: Color, val box: LabelBox, val close: LabelBox?,
    /** A level off the top or bottom of the view: named at the edge, without a frame. */
    val edge: Boolean = false,
)

/** Every trade label's place this frame, taken before any other label gets one. Also where each X can be tapped. */
private fun DrawScope.layOutTradeLabels(model: ChartModel, paint: Paint): List<TradeLabel> {
    val st = model.state
    val cur = model.accountCurrency.ifEmpty { null }
    val spec = model.spec
    val termsKnown = (spec.symbol.isEmpty() || spec.symbol.equals(model.symbol, ignoreCase = true)) && spec.tickSize > 0 && spec.tickValue > 0
    val tickSize = if (termsKnown) spec.tickSize else null
    val tickValue = if (termsKnown) spec.tickValue else null
    val mine = model.positions.filter { it.symbol == model.symbol }
    val myOrders = model.orders.filter { it.symbol == model.symbol }
    val tpNames = TradeTags.targetLabels(
        mine.map { TradeTags.TargetTrade(it.ticket, false, it.isBuy, it.priceOpen, it.tp) } +
            myOrders.map { TradeTags.TargetTrade(it.ticket, true, it.isBuy, it.price, it.tp) },
    )
    fun moneyAt(line: TradeLine): Double? {
        val entry = (if (line.isOrder) myOrders.firstOrNull { it.ticket == line.ticket }?.price else mine.firstOrNull { it.ticket == line.ticket }?.priceOpen) ?: return null
        return TradeTags.moneyAtLevel(line.isBuy, entry, model.displayPrice(line), line.volume, tickSize, tickValue)
    }
    class T(val line: TradeLine, val y: Float, val text: String, val fg: Color, val close: Boolean)
    val lines = model.tradeLines().map { it to st.yOf(model.displayPrice(it)) }.sortedBy { it.second }
    val (shown, off) = lines.partition { (_, y) -> y in 0f..st.plotHeight }
    val tags = shown.mapNotNull { (line, y) ->
        val pos = if (line.isOrder) null else mine.firstOrNull { it.ticket == line.ticket }
        val ord = if (line.isOrder) myOrders.firstOrNull { it.ticket == line.ticket } else null
        if (pos == null && ord == null) return@mapNotNull null
        when (line.role) {
            "entry" -> if (pos != null) {
                T(line, y, TradeTags.positionTagText(pos.isBuy, pos.volume, pos.net, cur), if (pos.net >= 0) UpColor else DownColor, true)
            } else {
                T(line, y, "⚑ " + TradeTags.pendingTagText(ord!!.kind, ord.isBuy, ord.volume), if (ord.isBuy) UpColor else DownColor, true)
            }
            "sl", "tp" -> {
                val label = if (line.role == "sl") "SL" else tpNames[line.ticket] ?: "TP"
                T(line, y, TradeTags.levelTagText(label, moneyAt(line), cur), if (line.role == "sl") StopColor else TargetColor, false)
            }
            else -> null
        }
    }
    val h = paint.textSize * 1.45f
    val centres = TradeTags.stackTags(tags.map { TradeTags.Tag(it.y, h) }, st.plotHeight, 3f)
    val pad = paint.textSize * 0.4f
    // Clear of the drag handle drawn at the right edge of a selected line.
    val right = st.plotWidth - 30f
    val out = ArrayList<TradeLabel>()
    tags.forEachIndexed { i, t ->
        val textW = paint.measureText(t.text)
        val w = textW + pad * 2 + (if (t.close) h else 0f)
        val left = (right - w).coerceAtLeast(4f)
        val top = centres[i] - h / 2
        val box = LabelBox(left, top, left + w, top + h)
        val x = if (t.close) LabelBox(left + pad * 2 + textW, top, left + w, top + h) else null
        model.labels.take("trade", box)
        x?.let { model.labels.take("close", it) }
        out += TradeLabel(t.line, t.y, t.text, t.fg, box, x)
    }
    model.tagCloseHits = out.mapNotNull { l -> l.close?.let { android.graphics.RectF(it.left, it.top, it.right, it.bottom) to l.line } }

    // The levels that are not on screen, stacked at the edge they left by and clear of the labels above.
    for ((line, y) in off) {
        val above = y < 0f
        val pos = mine.firstOrNull { !line.isOrder && it.ticket == line.ticket }
        val what = when (line.role) { "sl" -> "SL"; "tp" -> tpNames[line.ticket] ?: "TP"; else -> if (line.isBuy) "BUY" else "SELL" }
        // What the level itself would make, as its label says on screen; an entry carries the trade's result so far.
        val money = if (line.role == "entry") pos?.net else moneyAt(line)
        val text = (if (above) "▲ " else "▼ ") + what + " " + String.format(Locale.UK, "%.${spec.digits}f", model.displayPrice(line)) +
            (money?.let { "  " + TradeTags.formatMoney(it, null) } ?: "")
        val w = paint.measureText(text) + 10f
        val left = (st.plotWidth - w - 3f).coerceAtLeast(4f)
        val base = edgeRow(model, "trade", above, left, w, paint.textSize, paint.textSize * 1.35f) ?: continue
        val ink = when (line.role) { "sl" -> StopColor; "tp" -> TargetColor; else -> if (line.isBuy) UpColor else DownColor }
        out += TradeLabel(line, base, text, ink, LabelBox(left, base - paint.textSize, left + w, base + paint.textSize * 0.3f), null, edge = true)
    }
    return out
}

/** The first free row from the top or bottom edge for a label [w] wide, as its text's baseline; null when there is none. */
private fun edgeRow(model: ChartModel, kind: String, above: Boolean, left: Float, w: Float, textSize: Float, step: Float): Float? {
    val h = model.state.plotHeight
    var y = if (above) textSize * 1.6f else h - textSize * 0.8f
    while (y > textSize && y < h) {
        val box = LabelBox(left, y - textSize, left + w, y + textSize * 0.3f)
        if (model.labels.isFree(box)) { model.labels.take(kind, box); return y }
        y += if (above) step else -step
    }
    return null
}

private fun DrawScope.drawTradeLabels(model: ChartModel, paint: Paint, labels: List<TradeLabel>) {
    val native = drawContext.canvas.nativeCanvas
    val pad = paint.textSize * 0.4f
    for (t in labels) {
        val b = t.box
        val size = Size(b.width, b.bottom - b.top)
        // Solid, so no line or candle shows through the words.
        drawRect(AxisBackground, Offset(b.left, b.top), size)
        paint.color = t.ink.toArgbInt()
        if (t.edge) { native.drawText(t.text, b.left + 5f, t.lineY, paint); continue }
        val cy = (b.top + b.bottom) / 2
        if (abs(cy - t.lineY) > 1f) {
            drawLine(t.ink.copy(alpha = 0.7f), Offset(b.left, cy), Offset(b.left - 10f, t.lineY), 1.2f)
            drawCircle(t.ink, 2.5f, Offset(b.left - 10f, t.lineY))
        }
        drawRect(t.ink.copy(alpha = 0.9f), Offset(b.left, b.top), size, style = androidx.compose.ui.graphics.drawscope.Stroke(1.2f))
        native.drawText(t.text, b.left + pad, cy + paint.textSize * 0.36f, paint)
        t.close?.let { x ->
            drawLine(t.ink.copy(alpha = 0.5f), Offset(x.left, x.top), Offset(x.left, x.bottom), 1f)
            val m = x.width * 0.3f
            val c = Color(0xFFE0E0E0)
            drawLine(c, Offset(x.left + m, x.top + m), Offset(x.right - m, x.bottom - m), 1.6f)
            drawLine(c, Offset(x.right - m, x.top + m), Offset(x.left + m, x.bottom - m), 1.6f)
        }
    }
    paint.color = android.graphics.Color.WHITE
}

private fun Color.toArgbInt(): Int = android.graphics.Color.argb(
    (alpha * 255).toInt(), (red * 255).toInt(), (green * 255).toInt(), (blue * 255).toInt(),
)

private val SharedDash = PathEffect.dashPathEffect(floatArrayOf(14f, 8f))

/**
 * Other people's lines: dashed, and each with its owner's name beside it, so
 * they read as someone else's without relying on colour. Only the kinds the
 * hub shares can arrive here.
 */
private fun DrawScope.drawShared(model: ChartModel, paint: Paint) {
    if (model.shared.isEmpty()) return
    val st = model.state
    val pad = 4f
    fun tag(text: String, x: Float, y: Float, argb: Long) {
        val w = paint.measureText(text)
        val h = paint.textSize
        val left = x.coerceIn(0f, (st.plotWidth - w - pad * 2).coerceAtLeast(0f))
        val top = (y - h - pad * 2).coerceAtLeast(0f)
        drawRect(Color(0xE60B0F14), Offset(left, top), Size(w + pad * 2, h + pad * 2))
        drawRect(Color(argb), Offset(left, top), Size(3f, h + pad * 2))
        drawContext.canvas.nativeCanvas.drawText(text, left + pad + 2f, top + pad + h * 0.85f, paint)
    }
    for (layer in model.shared) {
        for (d in layer.drawings) {
            if (d.timeframe.isNotBlank() && !d.timeframe.equals(model.timeframe, ignoreCase = true)) continue
            val pts = d.points.map { DrawingGeometry.px(st, it) }
            if (pts.size != d.kind.points) continue
            val color = Color(d.color)
            val stroke = d.width
            val label = if (d.text.isNotBlank() && d.kind != DrawKind.Text) "${layer.tag}: ${d.text}" else layer.tag
            when (d.kind) {
                DrawKind.HLine -> {
                    drawLine(color, Offset(0f, pts[0].second), Offset(st.plotWidth, pts[0].second), stroke, pathEffect = SharedDash)
                    tag(label, st.plotWidth, pts[0].second, d.color)
                }
                DrawKind.HRay -> {
                    drawLine(color, Offset(pts[0].first, pts[0].second), Offset(st.plotWidth, pts[0].second), stroke, pathEffect = SharedDash)
                    tag(label, st.plotWidth, pts[0].second, d.color)
                }
                DrawKind.TrendLine -> {
                    drawLine(color, Offset(pts[0].first, pts[0].second), Offset(pts[1].first, pts[1].second), stroke, pathEffect = SharedDash)
                    tag(label, pts[1].first, pts[1].second, d.color)
                }
                DrawKind.Ray -> {
                    val (xe, ye) = DrawingGeometry.rayEnd(st, pts[0].first, pts[0].second, pts[1].first, pts[1].second)
                    drawLine(color, Offset(pts[0].first, pts[0].second), Offset(xe, ye), stroke, pathEffect = SharedDash)
                    tag(label, pts[1].first, pts[1].second, d.color)
                }
                DrawKind.Rect -> {
                    val l = min(pts[0].first, pts[1].first); val t = min(pts[0].second, pts[1].second)
                    val sz = Size(abs(pts[1].first - pts[0].first), abs(pts[1].second - pts[0].second))
                    drawRect(color.copy(alpha = 0.08f), Offset(l, t), sz)
                    drawRect(color, Offset(l, t), sz, style = Stroke(stroke, pathEffect = SharedDash))
                    tag(label, l, t, d.color)
                }
                DrawKind.Text -> {
                    paint.color = android.graphics.Color.argb(255, (d.color shr 16 and 0xFF).toInt(), (d.color shr 8 and 0xFF).toInt(), (d.color and 0xFF).toInt())
                    drawContext.canvas.nativeCanvas.drawText(d.text.ifBlank { "text" }, pts[0].first, pts[0].second, paint)
                    paint.color = android.graphics.Color.WHITE
                    tag(layer.tag, pts[0].first, pts[0].second - paint.textSize - 2f, d.color)
                }
                else -> {}
            }
        }
    }
    paint.color = android.graphics.Color.WHITE
}

private fun DrawScope.drawDrawings(model: ChartModel, paint: Paint) {
    val st = model.state
    for (d in model.drawings) {
        // A line drawn for the H1 is noise on the M1; blank means every one.
        if (d.timeframe.isNotBlank() && !d.timeframe.equals(model.timeframe, ignoreCase = true)) continue
        val selected = d.id == model.selectedId
        val color = Color(d.color)
        val stroke = if (selected) d.width + 1.5f else d.width
        val pts = d.points.map { DrawingGeometry.px(st, it) }
        when (d.kind) {
            DrawKind.TrendLine -> if (pts.size == 2) drawLine(color, Offset(pts[0].first, pts[0].second), Offset(pts[1].first, pts[1].second), stroke)
            DrawKind.Ray -> if (pts.size == 2) {
                val (xe, ye) = DrawingGeometry.rayEnd(st, pts[0].first, pts[0].second, pts[1].first, pts[1].second)
                drawLine(color, Offset(pts[0].first, pts[0].second), Offset(xe, ye), stroke)
            }
            DrawKind.HLine -> if (pts.isNotEmpty()) drawLine(color, Offset(0f, pts[0].second), Offset(st.plotWidth, pts[0].second), stroke)
            DrawKind.HRay -> if (pts.isNotEmpty()) drawLine(color, Offset(pts[0].first, pts[0].second), Offset(st.plotWidth, pts[0].second), stroke)
            DrawKind.VLine -> if (pts.isNotEmpty()) drawLine(color, Offset(pts[0].first, 0f), Offset(pts[0].first, size.height), stroke)
            DrawKind.Rect -> if (pts.size == 2) {
                val l = min(pts[0].first, pts[1].first); val t = min(pts[0].second, pts[1].second)
                val sz = Size(abs(pts[1].first - pts[0].first), abs(pts[1].second - pts[0].second))
                drawRect(color.copy(alpha = 0.15f), Offset(l, t), sz)
                drawRect(color, Offset(l, t), sz, style = Stroke(stroke))
            }
            DrawKind.Fib -> if (pts.size == 2) {
                val l = min(pts[0].first, pts[1].first); val r = max(pts[0].first, pts[1].first)
                for ((f, price) in DrawingGeometry.fibPrices(d)) {
                    val y = st.yOf(price)
                    drawLine(color.copy(alpha = if (f == 0.0 || f == 1.0) 1f else 0.7f), Offset(l, y), Offset(r, y), if (f == 0.5) stroke else max(1f, stroke - 1f))
                    drawContext.canvas.nativeCanvas.drawText(String.format(Locale.UK, "%.3f  %.${model.spec.digits}f", f, price), l + 4f, y - 3f, paint)
                }
            }
            DrawKind.FibExt -> if (pts.size == 3) {
                val l = min(pts[0].first, pts[2].first)
                val r = max(pts[0].first, pts[2].first) + 120f
                // the measured move, faint, so the projection reads as the point
                drawLine(color.copy(alpha = 0.45f), Offset(pts[0].first, pts[0].second), Offset(pts[1].first, pts[1].second), max(1f, stroke - 1f), pathEffect = PathEffect.dashPathEffect(floatArrayOf(5f, 5f)))
                drawLine(color.copy(alpha = 0.45f), Offset(pts[1].first, pts[1].second), Offset(pts[2].first, pts[2].second), max(1f, stroke - 1f), pathEffect = PathEffect.dashPathEffect(floatArrayOf(5f, 5f)))
                for ((f, price) in DrawingGeometry.fibExtPrices(d)) {
                    val y = st.yOf(price)
                    if (y < 0 || y > st.plotHeight) continue
                    drawLine(color.copy(alpha = if (f == 1.0 || f == 1.618) 1f else 0.7f), Offset(l, y), Offset(r, y), if (f == 1.618) stroke else max(1f, stroke - 1f))
                    drawContext.canvas.nativeCanvas.drawText(String.format(Locale.UK, "%.3f  %.${model.spec.digits}f", f, price), l + 4f, y - 3f, paint)
                }
            }
            DrawKind.Channel -> if (pts.size == 3) {
                // Two parallel rails: the base line, and a copy through point 3.
                val dy = pts[2].second - DrawingGeometry.projected(pts[0], pts[1], pts[2].first)
                val (xe, ye) = DrawingGeometry.rayEnd(st, pts[0].first, pts[0].second, pts[1].first, pts[1].second)
                val path = Path().apply {
                    moveTo(pts[0].first, pts[0].second); lineTo(xe, ye)
                    lineTo(xe, ye + dy); lineTo(pts[0].first, pts[0].second + dy); close()
                }
                drawPath(path, color.copy(alpha = 0.10f))
                drawLine(color, Offset(pts[0].first, pts[0].second), Offset(xe, ye), stroke)
                drawLine(color, Offset(pts[0].first, pts[0].second + dy), Offset(xe, ye + dy), stroke)
            }
            DrawKind.Arrow -> if (pts.size == 2) {
                drawLine(color, Offset(pts[0].first, pts[0].second), Offset(pts[1].first, pts[1].second), stroke)
                // head sized from the stroke, so it stays in proportion
                val angle = kotlin.math.atan2(pts[1].second - pts[0].second, pts[1].first - pts[0].first)
                val len = 10f + stroke * 3f
                for (spread in listOf(2.6f, -2.6f)) {
                    drawLine(
                        color,
                        Offset(pts[1].first, pts[1].second),
                        Offset(pts[1].first + len * kotlin.math.cos(angle + spread), pts[1].second + len * kotlin.math.sin(angle + spread)),
                        stroke,
                    )
                }
            }
            DrawKind.Ellipse -> if (pts.size == 2) {
                val l = min(pts[0].first, pts[1].first); val t = min(pts[0].second, pts[1].second)
                val sz = Size(abs(pts[1].first - pts[0].first), abs(pts[1].second - pts[0].second))
                drawOval(color.copy(alpha = 0.12f), Offset(l, t), sz)
                drawOval(color, Offset(l, t), sz, style = Stroke(stroke))
            }
            DrawKind.Text -> if (pts.isNotEmpty()) {
                paint.color = android.graphics.Color.argb(255, (d.color shr 16 and 0xFF).toInt(), (d.color shr 8 and 0xFF).toInt(), (d.color and 0xFF).toInt())
                drawContext.canvas.nativeCanvas.drawText(d.text.ifBlank { "text" }, pts[0].first, pts[0].second, paint)
                paint.color = android.graphics.Color.WHITE
            }
            DrawKind.LongPosition, DrawKind.ShortPosition -> if (pts.size == 3) {
                val isLong = d.kind == DrawKind.LongPosition
                val xLeft = pts[0].first
                val xRight = max(xLeft + 110f, max(pts[1].first, pts[2].first))
                val yEntry = pts[0].second; val yStop = pts[1].second; val yTarget = pts[2].second
                // Profit zone (green) and Risk zone (red)
                val tpTop = min(yEntry, yTarget); val tpH = max(2f, abs(yTarget - yEntry))
                val slTop = min(yEntry, yStop); val slH = max(2f, abs(yStop - yEntry))
                drawRect(TargetColor.copy(alpha = 0.22f), Offset(xLeft, tpTop), Size(xRight - xLeft, tpH))
                drawRect(StopColor.copy(alpha = 0.22f), Offset(xLeft, slTop), Size(xRight - xLeft, slH))
                drawLine(Color.White.copy(alpha = 0.9f), Offset(xLeft, yEntry), Offset(xRight, yEntry), stroke)
                drawLine(TargetColor, Offset(xLeft, yTarget), Offset(xRight, yTarget), 1.5f)
                drawLine(StopColor, Offset(xLeft, yStop), Offset(xRight, yStop), 1.5f)
                val rr = RiskRewardMetrics.compute(isLong, d.points[0].price, d.points[1].price, d.points[2].price, model.spec, model.accountBalance, model.riskPercent)
                val tag = String.format(Locale.UK, "%s  R:R %.2f  SL %.1fp  TP %.1fp  %.2f lot", if (isLong) "LONG" else "SHORT", rr.rrRatio, rr.riskPips, rr.rewardPips, rr.suggestedLots)
                val tw = paint.measureText(tag) + 10f
                val th = paint.textSize + 6f
                drawRect(Color(0xDD11161E), Offset(xLeft, yEntry - th / 2f), Size(tw, th))
                paint.color = android.graphics.Color.WHITE
                drawContext.canvas.nativeCanvas.drawText(tag, xLeft + 5f, yEntry + paint.textSize * 0.35f, paint)
            }
            DrawKind.Measure -> if (pts.size == 2) {
                val l = min(pts[0].first, pts[1].first); val t = min(pts[0].second, pts[1].second)
                val sz = Size(abs(pts[1].first - pts[0].first), abs(pts[1].second - pts[0].second))
                val up = d.points[1].price >= d.points[0].price
                val col = if (up) UpColor else DownColor
                drawRect(col.copy(alpha = 0.14f), Offset(l, t), sz)
                drawRect(col, Offset(l, t), sz, style = Stroke(stroke, pathEffect = PathEffect.dashPathEffect(floatArrayOf(6f, 4f))))
                val diff = d.points[1].price - d.points[0].price
                val pct = if (d.points[0].price != 0.0) diff / d.points[0].price * 100.0 else 0.0
                val pip = model.spec.pipSize.takeIf { it > 0 } ?: 0.1
                val txt = String.format(Locale.UK, "%+.1f pips (%+.2f%%)", diff / pip, pct)
                drawRect(col, Offset(l, t - paint.textSize - 6f), Size(paint.measureText(txt) + 10f, paint.textSize + 6f))
                paint.color = android.graphics.Color.BLACK
                drawContext.canvas.nativeCanvas.drawText(txt, l + 5f, t - 4f, paint)
                paint.color = android.graphics.Color.WHITE
            }
            DrawKind.AnchoredVwap -> if (pts.isNotEmpty() && model.series.size > 0) {
                val s = model.series
                val startIdx = s.indexOfTime(d.points[0].time).toInt().coerceIn(0, s.size - 1)
                var pv = 0.0; var v = 0.0
                val path = Path()
                var started = false
                for (i in startIdx until s.size) {
                    val tp = (s.highs[i] + s.lows[i] + s.closes[i]) / 3.0
                    val w = max(s.volumes[i], 1.0)
                    pv += tp * w; v += w
                    val vw = pv / v
                    val x = st.xOf(i.toDouble()) + st.barWidthPx.toFloat() / 2f
                    val y = st.yOf(vw)
                    if (!started) { path.moveTo(x, y); started = true } else path.lineTo(x, y)
                }
                if (started) drawPath(path, color, style = Stroke(stroke))
                drawCircle(color, 5f, Offset(pts[0].first, pts[0].second))
            }
            DrawKind.FixedRangeProfile -> if (pts.size == 2 && model.series.size > 0) {
                val s = model.series
                val tLo = minOf(d.points[0].time, d.points[1].time)
                val tHi = maxOf(d.points[0].time, d.points[1].time)
                val xL = min(pts[0].first, pts[1].first)
                val xR = max(pts[0].first, pts[1].first)
                val yT = min(pts[0].second, pts[1].second)
                val yB = max(pts[0].second, pts[1].second)
                drawRect(color.copy(alpha = 0.06f), Offset(xL, yT), Size((xR - xL).coerceAtLeast(4f), (yB - yT).coerceAtLeast(4f)))
                drawRect(color.copy(alpha = 0.45f), Offset(xL, yT), Size((xR - xL).coerceAtLeast(4f), (yB - yT).coerceAtLeast(4f)), style = Stroke(1f))
                val bins = 24
                var lo = Double.POSITIVE_INFINITY
                var hi = Double.NEGATIVE_INFINITY
                for (i in 0 until s.size) {
                    val bt = s.times[i]
                    if (bt in tLo..tHi) {
                        lo = minOf(lo, s.lows[i]); hi = maxOf(hi, s.highs[i])
                    }
                }
                if (lo.isFinite() && hi > lo) {
                    val step = (hi - lo) / bins
                    val buyVol = DoubleArray(bins)
                    val sellVol = DoubleArray(bins)
                    for (i in 0 until s.size) {
                        val bt = s.times[i]
                        if (bt !in tLo..tHi) continue
                        val typ = (s.highs[i] + s.lows[i] + s.closes[i]) / 3.0
                        val idx = ((typ - lo) / step).toInt().coerceIn(0, bins - 1)
                        val v = max(s.volumes[i], 1.0)
                        if (s.closes[i] >= s.opens[i]) buyVol[idx] += v else sellVol[idx] += v
                    }
                    var maxV = 0.0; var pocIdx = 0
                    for (b in 0 until bins) {
                        val tot = buyVol[b] + sellVol[b]
                        if (tot > maxV) { maxV = tot; pocIdx = b }
                    }
                    if (maxV > 0.0) {
                        val maxW = (xR - xL).coerceAtLeast(24f) * 0.72f
                        for (b in 0 until bins) {
                            val y1 = st.yOf(lo + (b + 1) * step)
                            val y2 = st.yOf(lo + b * step)
                            val bh = max(1.5f, abs(y2 - y1) - 1f)
                            val bw = ((buyVol[b] + sellVol[b]) / maxV).toFloat() * maxW
                            val buyShare = if (buyVol[b] + sellVol[b] > 0.0) (buyVol[b] / (buyVol[b] + sellVol[b])).toFloat() else 0.5f
                            val isPoc = b == pocIdx
                            val col = if (isPoc) Color(0xFFE0B25C) else if (buyShare >= 0.5f) UpColor else DownColor
                            drawRect(col.copy(alpha = if (isPoc) 0.75f else 0.40f), Offset(xL + 2f, min(y1, y2)), Size(bw, bh))
                        }
                        val pocPrice = lo + (pocIdx + 0.5) * step
                        val yPoc = st.yOf(pocPrice)
                        drawLine(Color(0xFFE0B25C), Offset(xL, yPoc), Offset(xR, yPoc), 1.8f)
                        paint.color = android.graphics.Color.argb(240, 224, 178, 92)
                        drawContext.canvas.nativeCanvas.drawText("POC ${String.format(Locale.UK, "%.${model.spec.digits}f", pocPrice)}", xL + 4f, yPoc - 4f, paint)
                        paint.color = android.graphics.Color.WHITE
                    }
                }
            }
            DrawKind.PriceRange -> if (pts.size == 2) {
                val l = min(pts[0].first, pts[1].first); val t = min(pts[0].second, pts[1].second)
                val sz = Size(abs(pts[1].first - pts[0].first), abs(pts[1].second - pts[0].second))
                drawRect(color.copy(alpha = 0.14f), Offset(l, t), sz)
                drawRect(color, Offset(l, t), sz, style = Stroke(stroke))
                val diff = abs(d.points[1].price - d.points[0].price)
                val pip = model.spec.pipSize.takeIf { it > 0 } ?: 0.1
                val pct = if (d.points[0].price > 0.0) diff / d.points[0].price * 100.0 else 0.0
                val txt = String.format(Locale.UK, "%.1f pips (%.2f%%)", diff / pip, pct)
                paint.color = android.graphics.Color.WHITE
                drawContext.canvas.nativeCanvas.drawText(txt, l + 6f, t + paint.textSize + 4f, paint)
            }
            DrawKind.PathLine -> if (pts.size >= 2) {
                for (i in 0 until pts.lastIndex) {
                    drawLine(color, Offset(pts[i].first, pts[i].second), Offset(pts[i + 1].first, pts[i + 1].second), stroke)
                }
            }
        }
        if (selected) {
            for ((hx, hy) in pts) {
                drawCircle(color, 7f, Offset(hx, hy))
                drawCircle(Color.Black, 3f, Offset(hx, hy))
            }
        }
    }
    // the point(s) already placed for the tool in progress
    for (p in model.pendingPoints) {
        val (x, y) = DrawingGeometry.px(st, p)
        drawCircle(LastPrice, 6f, Offset(x, y))
    }
}

/** Higher-timeframe FVG & Order Block zones + dashed HTF EMA-50 rendered on the active chart. */
private fun DrawScope.drawHtfOverlay(model: ChartModel, paint: Paint) {
    val htf = model.htfOverlay ?: return
    val st = model.state
    val maxH = st.plotHeight.coerceAtLeast(0f)
    val maxW = st.plotWidth.coerceAtLeast(0f)
    for (z in htf.zones) {
        val yTop = st.yOf(z.top).coerceIn(0f, maxH)
        val yBot = st.yOf(z.bottom).coerceIn(0f, maxH)
        if (yBot - yTop < 1.5f) continue
        val xStart = st.xOfTime(z.startTime).coerceIn(0f, maxW)
        val col = if (z.bullish) UpColor else DownColor
        val alpha = if (z.kind == "OB") 0.14f else 0.10f
        drawRect(col.copy(alpha = alpha), Offset(xStart, yTop), Size((st.plotWidth - xStart).coerceAtLeast(1f), yBot - yTop))
        drawLine(col.copy(alpha = 0.55f), Offset(xStart, yTop), Offset(st.plotWidth, yTop), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(8f, 4f)))
        drawLine(col.copy(alpha = 0.55f), Offset(xStart, yBot), Offset(st.plotWidth, yBot), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(8f, 4f)))
        val tag = "${z.tf} ${z.kind}"
        paint.color = android.graphics.Color.argb(210, (col.red * 255).toInt(), (col.green * 255).toInt(), (col.blue * 255).toInt())
        drawContext.canvas.nativeCanvas.drawText(tag, (xStart + 6f).coerceAtMost(st.plotWidth - 64f), (yTop + paint.textSize + 2f).coerceAtMost(yBot - 2f), paint)
    }
    if (htf.ema50.size >= 2) {
        val path = Path()
        var started = false
        for ((t, p) in htf.ema50) {
            val x = st.xOfTime(t)
            if (x < -40f || x > st.plotWidth + 40f) continue
            val y = st.yOf(p)
            if (!started) { path.moveTo(x, y); started = true } else path.lineTo(x, y)
        }
        if (started) drawPath(path, LastPrice.copy(alpha = 0.72f), style = Stroke(2.2f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(10f, 6f))))
    }
    paint.color = android.graphics.Color.WHITE
}

/** Interactive Chart-First Visual Ghost Bracket (Entry / SL / TP1 / TP2) with shaded risk/reward zones. */
private fun DrawScope.drawBracketDraft(model: ChartModel, paint: Paint) {
    val b = model.bracketDraft ?: return
    val st = model.state
    val digits = model.spec.digits.coerceIn(0, 6)
    val yEntry = st.yOf(b.entry)
    val ySl = st.yOf(b.sl)
    val yTp1 = st.yOf(b.tp1)
    val yTp2 = b.tp2?.let { st.yOf(it) }

    // Shaded Risk (red) and Reward (green) boxes
    val maxH = st.plotHeight.coerceAtLeast(0f)
    val slTop = min(yEntry, ySl).coerceIn(0f, maxH)
    val slBot = max(yEntry, ySl).coerceIn(0f, maxH)
    if (slBot > slTop) drawRect(StopColor.copy(alpha = 0.14f), Offset(0f, slTop), Size(st.plotWidth, slBot - slTop))

    val tpFar = yTp2 ?: yTp1
    val tpTop = min(yEntry, tpFar).coerceIn(0f, maxH)
    val tpBot = max(yEntry, tpFar).coerceIn(0f, maxH)
    if (tpBot > tpTop) drawRect(TargetColor.copy(alpha = 0.14f), Offset(0f, tpTop), Size(st.plotWidth, tpBot - tpTop))

    fun drawHandleLine(y: Float, col: Color, label: String, price: Double) {
        if (y !in 0f..st.plotHeight) return
        drawLine(col, Offset(0f, y), Offset(st.plotWidth, y), 2.5f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(10f, 5f)))
        val txt = "$label %.${digits}f".format(Locale.UK, price)
        val tw = paint.measureText(txt) + 16f
        val th = paint.textSize + 10f
        val wanted = (st.plotWidth - tw - 6f).coerceAtLeast(4f)
        val xBox = (model.labels.fit("plan", LabelBox(wanted, y - th / 2f, wanted + tw, y + th / 2f)) ?: return).left
        drawRect(col, Offset(xBox, y - th / 2f), Size(tw, th))
        paint.color = android.graphics.Color.BLACK
        drawContext.canvas.nativeCanvas.drawText(txt, xBox + 8f, y + paint.textSize * 0.35f, paint)
        paint.color = android.graphics.Color.WHITE
    }

    drawHandleLine(yEntry, LastPrice, if (b.isBuy) "BUY ENTRY" else "SELL ENTRY", b.entry)
    drawHandleLine(ySl, StopColor, "SL", b.sl)
    drawHandleLine(yTp1, TargetColor, "TP1", b.tp1)
    if (yTp2 != null && b.tp2 != null) drawHandleLine(yTp2, TargetColor.copy(alpha = 0.85f), "TP2", b.tp2)
}

private val CompareColor = Color(0xFFE879C6)

/** The compared market's line, named with its move since the left edge where the line ends. */
private fun DrawScope.drawCompare(st: ChartState, symbol: String, line: CompareOverlay.Line, paint: Paint) {
    val path = Path()
    var started = false
    line.values.forEachIndexed { k, v ->
        if (!v.isFinite()) { started = false; return@forEachIndexed }
        val x = st.xOf(line.first + k + 0.5); val y = st.yOf(v)
        if (!started) { path.moveTo(x, y); started = true } else path.lineTo(x, y)
    }
    drawPath(path, CompareColor, style = Stroke(1.6.dp.toPx()))
    val text = String.format(Locale.UK, "%s %+.2f%%", symbol, line.percent)
    val w = paint.measureText(text) + 8f
    val endX = st.xOf(line.first + line.values.size - 0.5)
    val x = (if (endX + w <= st.plotWidth) endX else st.plotWidth - w).coerceAtLeast(0f)
    val minY = paint.textSize + 8f
    val maxY = (st.plotHeight - 8f).coerceAtLeast(minY)
    val y = st.yOf(line.values.last()).coerceIn(minY, maxY) - 6f
    val before = paint.color
    paint.color = CompareColor.toArgb()
    drawContext.canvas.nativeCanvas.drawText(text, x + 4f, y, paint)
    paint.color = before
}

/**
 * Renders all Rust `gd-studies` price-pane outputs computed by `POST /chart/studies`:
 * SuperTrend (bull/bear line), Ichimoku cloud fill + lines, Keltner & Donchian channels,
 * Daily/Weekly Pivots, and Killzone session boxes.
 */
private fun DrawScope.drawRustStudies(model: ChartModel, paint: Paint) {
    val studies = model.rustStudies
    val s = model.series
    if (studies.isEmpty() || s.size == 0) return
    val st = model.state
    val from = max(0, st.firstIndex - 1)
    val to = min(s.size - 1, st.lastIndex)
    if (to <= from) return

    for (out in studies) {
        if (out.pane != "price" || model.isHidden(out.key)) continue
        val maxW = st.plotWidth.coerceAtLeast(0f)
        val maxH = st.plotHeight.coerceAtLeast(0f)
        // 1. Killzone / Session boxes
        for (box in out.boxes) {
            val x1 = st.xOfTime(box.startTime).coerceIn(0f, maxW)
            val x2 = st.xOfTime(box.endTime).coerceIn(0f, maxW)
            if (x2 <= x1 + 1f) continue
            val yTop = st.yOf(box.high).coerceIn(0f, maxH)
            val yBot = st.yOf(box.low).coerceIn(0f, maxH)
            val tint = when {
                box.name.contains("London", true) -> Color(0xFF4DA3FF)
                box.name.contains("NY", true) -> Color(0xFFE0A106)
                else -> Color(0xFFB07CE8)
            }
            drawRect(tint.copy(alpha = 0.08f), Offset(x1, yTop), Size(x2 - x1, (yBot - yTop).coerceAtLeast(2f)))
            drawLine(tint.copy(alpha = 0.45f), Offset(x1, yTop), Offset(x2, yTop), 1f)
            drawLine(tint.copy(alpha = 0.45f), Offset(x1, yBot), Offset(x2, yBot), 1f)
            paint.color = android.graphics.Color.argb(200, (tint.red * 255).toInt(), (tint.green * 255).toInt(), (tint.blue * 255).toInt())
            drawContext.canvas.nativeCanvas.drawText(box.name, x1 + 4f, yTop + paint.textSize + 2f, paint)
        }
        fun line(role: String) = out.roles.indexOf(role).takeIf { it >= 0 }?.let { out.lines.getOrNull(it)?.values }
        val a = line("cloud_a"); val b = line("cloud_b")
        if (a != null && b != null) {
            val upCloud = Path(); val downCloud = Path()
            var hasUp = false; var hasDown = false
            for (i in from until to) {
                val a0 = a.getOrNull(i) ?: continue; val b0 = b.getOrNull(i) ?: continue
                val a1 = a.getOrNull(i + 1) ?: continue; val b1 = b.getOrNull(i + 1) ?: continue
                val x0 = st.xOf(i.toDouble() + 0.5); val x1 = st.xOf(i.toDouble() + 1.5)
                val target = if (a0 >= b0) { hasUp = true; upCloud } else { hasDown = true; downCloud }
                target.moveTo(x0, st.yOf(a0)); target.lineTo(x1, st.yOf(a1)); target.lineTo(x1, st.yOf(b1)); target.lineTo(x0, st.yOf(b0)); target.close()
            }
            if (hasUp) drawPath(upCloud, UpColor.copy(alpha = 0.12f))
            if (hasDown) drawPath(downCloud, DownColor.copy(alpha = 0.12f))
        }
        out.lines.forEachIndexed { n, l ->
            fun at(i: Int) = l.values.getOrNull(i)?.takeIf { it.isFinite() }
            fun side(i: Int) = if (out.flags.getOrNull(i) != false) UpColor else DownColor
            fun x(i: Int) = st.xOf(i.toDouble() + 0.5)
            when (val role = out.roles.getOrNull(n) ?: "main") {
                "trend" -> for (i in from until to) {
                    val v0 = at(i); val v1 = at(i + 1)
                    if (v0 != null && v1 != null && out.flags.getOrNull(i) == out.flags.getOrNull(i + 1))
                        drawLine(side(i), Offset(x(i), st.yOf(v0)), Offset(x(i + 1), st.yOf(v1)), 2.2f)
                }
                "dots" -> for (i in from..to) at(i)?.let { drawCircle(side(i), 2.2f, Offset(x(i), st.yOf(it))) }
                "mark_up", "mark_down" -> {
                    val up = role == "mark_up"
                    val d = if (up) 1f else -1f
                    val marks = Path()
                    var hasMarks = false
                    for (i in from..to) at(i)?.let {
                        // Outside the candle and pointing at it.
                        val xi = x(i)
                        val y = st.yOf(it) + d * 6f
                        marks.moveTo(xi, y); marks.lineTo(xi - 7f, y + d * 12f); marks.lineTo(xi + 7f, y + d * 12f); marks.close()
                        hasMarks = true
                    }
                    if (hasMarks) drawPath(marks, if (up) UpColor else DownColor)
                }
                else -> {
                    val col = when (role) {
                        "upper", "cloud_a" -> UpColor.copy(alpha = 0.72f)
                        "lower", "cloud_b" -> DownColor.copy(alpha = 0.72f)
                        "middle" -> Color(0xFFE0B25C).copy(alpha = 0.8f)
                        "signal" -> Color(0xFFE0A106)
                        else -> Color(0xFF4DA3FF)
                    }
                    val p = Path()
                    var started = false
                    for (i in from..to) {
                        val v = at(i)
                        if (v == null) { started = false; continue }
                        if (!started) { p.moveTo(x(i), st.yOf(v)); started = true } else p.lineTo(x(i), st.yOf(v))
                    }
                    drawPath(p, col, style = Stroke(if (role == "middle") 1.2f else 1.6f))
                }
            }
        }
    }
    paint.color = android.graphics.Color.WHITE
}

/**
 * Renders Rust `gd-studies` TPO Market Profile (Initial Balance, Value Area, POC, Single Prints)
 * and Visible/Fixed Volume Profile when active on [ChartModel.chartProfile].
 */
private fun DrawScope.drawChartProfileOverlay(model: ChartModel, paint: Paint) {
    val prof = model.chartProfile?.takeIf { !model.isHidden("tpo") } ?: return
    val st = model.state
    val digits = model.spec.digits.coerceIn(0, 6)
    prof.tpoProfile?.let { tpo ->
        val yVah = st.yOf(tpo.vah); val yVal = st.yOf(tpo.valueAreaLow); val yPoc = st.yOf(tpo.poc)
        val yIbH = st.yOf(tpo.ibHigh); val yIbL = st.yOf(tpo.ibLow)
        // Initial Balance rail on right plot edge
        val xIb = (st.plotWidth - 10f).coerceAtLeast(8f)
        drawLine(Color(0xFF4DA3FF), Offset(xIb, yIbH), Offset(xIb, yIbL), 4f)
        // Value Area band + POC
        val vaTop = min(yVah, yVal); val vaH = abs(yVal - yVah)
        if (vaH > 2f) drawRect(Color(0xFF4DA3FF).copy(alpha = 0.06f), Offset(0f, vaTop), Size(st.plotWidth, vaH))
        drawLine(Color(0xFFE0B25C), Offset(0f, yPoc), Offset(st.plotWidth, yPoc), 1.6f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(8f, 4f)))
        paint.color = android.graphics.Color.argb(230, 224, 178, 92)
        drawContext.canvas.nativeCanvas.drawText("TPO POC ${String.format(Locale.UK, "%.${digits}f", tpo.poc)}", 8f, yPoc - 4f, paint)
        for (sp in tpo.singlePrints.take(8)) {
            val ySp = st.yOf(sp)
            if (ySp in 0f..st.plotHeight) {
                drawLine(Color(0xFFB07CE8).copy(alpha = 0.55f), Offset(st.plotWidth * 0.72f, ySp), Offset(st.plotWidth, ySp), 1.2f)
            }
        }
        paint.color = android.graphics.Color.WHITE
    }
}
