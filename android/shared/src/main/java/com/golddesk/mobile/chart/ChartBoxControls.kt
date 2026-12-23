package com.golddesk.mobile.chart

import android.graphics.Paint
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.ui.MinTap
import com.golddesk.mobile.ui.Palette
import com.golddesk.mobile.ui.Radius
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

private val Ink: Color get() = Palette.axisText
private val Ground: Color get() = Palette.axisBackground

/** The room the dots in front of a placed study's name take. */
internal val DrawScope.boxDotsPx: Float get() = 11.dp.toPx()

/** The candles show faintly through, so it is plain the study is on top of them. */
internal fun DrawScope.drawBoxGround(r: Rect) {
    drawRect(Ground.copy(alpha = 0.88f), r.topLeft, r.size)
    drawRect(Palette.grid, r.topLeft, r.size, style = Stroke(1f))
}

/** Six dots: this can be picked up. */
internal fun DrawScope.drawBoxDots(r: Rect) {
    val gap = 4.dp.toPx()
    for (col in 0..1) for (row in 0..2) drawCircle(Ink, 1.2f.dp.toPx(), Offset(r.left + 7f + col * gap, r.top + 5.dp.toPx() + row * gap))
}

/** A name on a ground of its own, for a study that has no ground. */
internal fun DrawScope.drawBoxName(name: String, r: Rect, paint: Paint) {
    val h = paint.textSize + 8f
    drawRect(Ground.copy(alpha = 0.88f), r.topLeft, Size(paint.measureText(name) + boxDotsPx + 12f, h))
    drawBoxDots(r)
    val was = paint.color
    paint.color = Ink.toArgb()
    drawContext.canvas.nativeCanvas.drawText(name, r.left + 6f + boxDotsPx, r.top + paint.textSize + 2f, paint)
    paint.color = was
}

/** The outline and the eight places to pull, light on dark so they show on any candle. */
internal fun DrawScope.drawBoxHandles(r: Rect) {
    drawRect(Ground, r.topLeft, r.size, style = Stroke(4.dp.toPx()))
    drawRect(Ink, r.topLeft, r.size, style = Stroke(1.6f.dp.toPx()))
    val s = 11.dp.toPx()
    val edge = 1.5f.dp.toPx()
    for (x in listOf(r.left, r.center.x, r.right)) for (y in listOf(r.top, r.center.y, r.bottom)) {
        if (x == r.center.x && y == r.center.y) continue
        // Whole on the screen, even when the box is against its edge.
        val at = Offset((x - s / 2).coerceIn(0f, max(0f, size.width - s)), (y - s / 2).coerceIn(0f, max(0f, size.height - s)))
        drawRect(Ink, at, Size(s, s))
        drawRect(Ground, at, Size(s, s), style = Stroke(edge))
    }
}

/** A study on its way out of its pane: its name under the finger and the place it would take. */
internal fun DrawScope.drawPaneLift(model: ChartModel, place: StudyPlace, at: Offset, paint: Paint) {
    val st = model.state
    val over = at.y < st.plotHeight
    if (over) {
        val r = droppedBox(model.studyBoxes.size, at, st.plotWidth, st.plotHeight).rect(st.plotWidth, st.plotHeight)
        drawRect(Ink, r.topLeft, r.size, style = Stroke(1.6f.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(10f, 8f))))
    }
    val words = if (over) "${place.name}: let go to place it here" else "${place.name}: drag it onto the candles"
    val w = paint.measureText(words) + boxDotsPx + 12f
    drawBoxName(words, Rect(Offset(at.x.coerceIn(0f, max(0f, size.width - w)), max(0f, at.y - paint.textSize * 3f)), Size(w, 0f)), paint)
}

/** How holding a box ended. */
internal sealed interface BoxHeld {
    data class Placed(val box: ChartBox) : BoxHeld
    data object Tapped : BoxHeld
    /** Taken away by the system, or let go where it cannot be placed: nothing changes. */
    data object Dropped : BoxHeld
}

/**
 * Follows the one finger that took hold of a box until every finger is up. All
 * of the touch is used here, so nothing else on the chart moves meanwhile and a
 * second finger does not zoom it.
 */
internal suspend fun AwaitPointerEventScope.holdBox(model: ChartModel, grab: BoxGrab, first: PointerInputChange, slop: Float, least: Size): BoxHeld {
    val st = model.state
    val from = grab.place.box
    var moved = false
    var at = first.position
    var ended: BoxHeld? = null
    // The corner of the study, held where it was under the finger.
    fun corner() = Offset(at.x - (first.position.x - grab.place.rect.left), at.y - (first.position.y - grab.place.rect.top))
    first.consume()
    try {
        while (true) {
            val event = awaitPointerEvent()
            val finger = event.changes.firstOrNull { it.id == first.id }
            if (ended == null) {
                // A touch the system takes back arrives already used.
                if (finger == null || (!finger.pressed && finger.isConsumed)) ended = BoxHeld.Dropped
                else {
                    at = finger.position
                    if (!moved && (at - first.position).getDistance() > slop) moved = true
                    if (moved) {
                        if (from == null) model.paneLift = grab.place to corner()
                        else model.boxDraft = grab.place.id to from.dragged(grab.grip, at.x - first.position.x, at.y - first.position.y, st.plotWidth, st.plotHeight, least.width, least.height)
                    }
                    if (!finger.pressed) ended = when {
                        !moved -> BoxHeld.Tapped
                        from != null -> model.boxDraft?.let { BoxHeld.Placed(it.second) } ?: BoxHeld.Dropped
                        // Let go below the candles: it stays in its pane.
                        corner().y >= st.plotHeight -> BoxHeld.Dropped
                        else -> {
                            // Its pane closes, so the candles it lands on are taller than they are now.
                            val tall = max(1f, st.heightPx - st.timeAxisPx - st.panesPx(st.heightPx, model.panes.size - 1))
                            BoxHeld.Placed(droppedBox(model.studyBoxes.size, corner(), st.plotWidth, tall))
                        }
                    }
                }
                if (ended != null && ended !is BoxHeld.Placed) { model.boxDraft = null; model.paneLift = null }
            }
            event.changes.forEach { it.consume() }
            if (event.changes.none { it.pressed }) return ended ?: BoxHeld.Dropped
        }
    } finally {
        model.boxDraft = null
        model.paneLift = null
    }
}

/**
 * What goes over the chart for the studies that can be placed: the buttons
 * beside the one whose handles show, and for a screen reader each study's name,
 * where it is, and every move and size without dragging. Only the buttons take
 * a touch; the canvas underneath decides the rest.
 */
@Composable
internal fun ChartBoxControls(model: ChartModel, least: Size, onBox: (String, ChartBox?) -> Unit, onOff: (String) -> Unit) {
    val density = LocalDensity.current
    val places = model.studyPlaces
    if (places.isEmpty()) return
    val shown = model.shownBox
    fun onTheChart(p: StudyPlace) { onBox(p.id, ChartBox.first(model.studyBoxes.size)); model.selectedBox = p.id }
    fun back(p: StudyPlace) { model.selectedBox = null; onBox(p.id, null) }
    fun off(p: StudyPlace) { model.selectedBox = null; onOff(p.id) }

    for (p in places) key(p.id) {
        val r = p.handle ?: Rect(p.rect.topLeft, Size(p.rect.width, min(p.rect.height, with(density) { MinTap.toPx() })))
        val selected = shown?.id == p.id
        Box(
            Modifier.offset { IntOffset(r.left.roundToInt(), r.top.roundToInt()) }
                .size(with(density) { r.width.toDp() }, with(density) { r.height.toDp() })
                .testTag("study-place-${p.id}")
                .semantics {
                    role = Role.Button
                    contentDescription = p.name
                    stateDescription = p.state + if (selected) ". Handles showing" else ""
                    onClick(if (p.box == null) "Place on the chart" else if (selected) "Hide handles" else "Show handles") {
                        if (p.box == null) onTheChart(p) else model.selectedBox = if (selected) null else p.id
                        model.touch()
                        true
                    }
                    customActions = buildList {
                        fun action(words: String, run: () -> Unit) { add(CustomAccessibilityAction(words) { run(); true }) }
                        val box = p.box
                        if (box == null) action("Place on the chart") { onTheChart(p) }
                        else {
                            for (step in BoxStep.entries) action(step.words) {
                                onBox(p.id, box.stepped(step, model.state.plotWidth, model.state.plotHeight, least.width, least.height))
                            }
                            action("Full width") { onBox(p.id, box.copy(x = 0.0, w = 1.0)) }
                            if (p.moved) action(p.backWords) { back(p) }
                        }
                        action("Turn off") { off(p) }
                    }
                },
        )
    }

    // Not while a finger is moving it: they would only be in the way.
    if (shown == null || model.boxDraft != null) return
    val r = shown.rect
    val edge = with(density) { MinTap.toPx() }
    // A box against the left of the screen is sized from where Android's back swipe starts.
    if (r.left < edge) Box(
        Modifier.offset { IntOffset(0, r.top.roundToInt()) }
            .size(MinTap, with(density) { r.height.toDp() }).systemGestureExclusion(),
    )
    Surface(
        color = MaterialTheme.colorScheme.surface,
        contentColor = MaterialTheme.colorScheme.onSurface,
        shape = RoundedCornerShape(Radius.control),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
        modifier = Modifier.layout { measurable, constraints ->
            val plotW = model.state.plotWidth
            val plotH = model.state.plotHeight
            val bar = measurable.measure(constraints.copy(minWidth = 0, minHeight = 0, maxWidth = plotW.roundToInt().coerceIn(0, constraints.maxWidth)))
            // Clear of the edge's own reach: above, else below, else in the middle of a box that fills the chart.
            val gap = edge / 2 + 4.dp.toPx()
            val y = when {
                r.top - gap - bar.height >= 0 -> r.top - gap - bar.height
                r.bottom + gap + bar.height <= plotH -> r.bottom + gap
                else -> r.center.y - bar.height / 2
            }
            val x = (r.right - bar.width).coerceIn(0f, max(0f, plotW - bar.width))
            layout(constraints.maxWidth, constraints.maxHeight) { bar.place(x.roundToInt(), y.roundToInt().coerceAtLeast(0)) }
        }.testTag("study-place-bar").semantics { paneTitle = "${shown.name} placement" },
    ) {
        Row(Modifier.horizontalScroll(rememberScrollState())) {
            @Composable fun Choice(words: String, run: () -> Unit) = TextButton(onClick = run, contentPadding = PaddingValues(horizontal = 12.dp), modifier = Modifier.heightIn(min = MinTap)) {
                Text(words, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurface, maxLines = 1, softWrap = false)
            }
            Choice("Full width") { shown.box?.let { onBox(shown.id, it.copy(x = 0.0, w = 1.0)) } }
            Choice(shown.backWords) { back(shown) }
            Choice("Turn off") { off(shown) }
        }
    }
}

/** Volume and scripts have a standard place on the candles; every other study has a pane. */
private val StudyPlace.backWords: String
    get() = if (id == ChartBoxStore.DOCKED_VOLUME || id == ChartBoxStore.PINE) "Standard place" else "Own pane"
