package com.golddesk.mobile.chart

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Where a study sits on the chart, as fractions of the plot, so it keeps its
 * place when the phone turns. The web app has the same maths and reads the same
 * saved boxes (web/src/chart/chartBox.ts).
 */
data class ChartBox(val x: Double, val y: Double, val w: Double, val h: Double) {
    fun rect(plotW: Float, plotH: Float) =
        Rect((x * plotW).toFloat(), (y * plotH).toFloat(), ((x + w) * plotW).toFloat(), ((y + h) * plotH).toFloat())

    /** Where it is, in words. */
    fun words(): String {
        fun pc(v: Double) = "${(v * 100).roundToInt()}%"
        return "${pc(x)} across, ${pc(y)} down, ${pc(w)} wide, ${pc(h)} tall"
    }

    companion object {
        /** The strip along the bottom that volume has always had. */
        val VOLUME = ChartBox(0.0, 0.82, 1.0, 0.18)

        /** Where a study lands when it leaves its own pane, clear of [others] already placed. */
        fun first(others: Int) = ChartBox(0.3, round4(0.06 + (others % 4) * 0.18), 0.68, 0.24)
    }
}

/** What is held: the whole box, or the edges it names. */
enum class BoxGrip(val west: Boolean = false, val north: Boolean = false, val east: Boolean = false, val south: Boolean = false) {
    MOVE,
    N(north = true), S(south = true), W(west = true), E(east = true),
    NW(west = true, north = true), NE(north = true, east = true), SW(west = true, south = true), SE(east = true, south = true);

    companion object {
        fun of(west: Boolean, north: Boolean, east: Boolean, south: Boolean): BoxGrip =
            entries.firstOrNull { it.west == west && it.north == north && it.east == east && it.south == south } ?: MOVE
    }
}

/** A move or a change of size made without dragging. */
enum class BoxStep(val words: String) {
    LEFT("Move left"), RIGHT("Move right"), UP("Move up"), DOWN("Move down"),
    WIDER("Make wider"), NARROWER("Make narrower"), TALLER("Make taller"), SHORTER("Make shorter"),
}

private const val SNAP = 0.02

/** More than [SNAP], or a box on an edge would be pulled straight back to it. */
private const val STEP = 0.05

internal fun round4(v: Double) = Math.round(v * 1e4) / 1e4

// Not coerceIn: that throws when the range is empty, as it is for a full-width box a hair over 1.
private fun clamp(v: Double, lo: Double, hi: Double) = max(lo, min(hi, v))

/** This box after dragging [grip] by a number of pixels. It never leaves the plot. */
fun ChartBox.dragged(grip: BoxGrip, dx: Float, dy: Float, plotW: Float, plotH: Float, minW: Float, minH: Float): ChartBox {
    val fx = dx / plotW.toDouble()
    val fy = dy / plotH.toDouble()
    if (grip == BoxGrip.MOVE) {
        var nx = clamp(x + fx, 0.0, 1 - w)
        var ny = clamp(y + fy, 0.0, 1 - h)
        if (nx < SNAP) nx = 0.0
        if (nx + w > 1 - SNAP) nx = max(0.0, 1 - w)
        if (ny < SNAP) ny = 0.0
        if (ny + h > 1 - SNAP) ny = max(0.0, 1 - h)
        return copy(x = round4(nx), y = round4(ny))
    }
    val leastW = min(1.0, minW / plotW.toDouble())
    val leastH = min(1.0, minH / plotH.toDouble())
    var left = x
    var right = x + w
    var top = y
    var bottom = y + h
    fun near(v: Double) = if (v < SNAP) 0.0 else if (v > 1 - SNAP) 1.0 else v
    if (grip.west) left = clamp(near(left + fx), 0.0, max(0.0, right - leastW))
    if (grip.east) right = clamp(near(right + fx), min(1.0, left + leastW), 1.0)
    if (grip.north) top = clamp(near(top + fy), 0.0, max(0.0, bottom - leastH))
    if (grip.south) bottom = clamp(near(bottom + fy), min(1.0, top + leastH), 1.0)
    return ChartBox(round4(left), round4(top), round4(right - left), round4(bottom - top))
}

/** One [step], for anyone not dragging. A box on an edge grows and shrinks from its other side. */
fun ChartBox.stepped(step: BoxStep, plotW: Float, plotH: Float, minW: Float, minH: Float): ChartBox {
    val dx = (plotW * STEP).toFloat()
    val dy = (plotH * STEP).toFloat()
    fun by(grip: BoxGrip, x: Float, y: Float) = dragged(grip, x, y, plotW, plotH, minW, minH)
    val atRight = x + w > 1 - SNAP
    val atBottom = y + h > 1 - SNAP
    return when (step) {
        BoxStep.LEFT -> by(BoxGrip.MOVE, -dx, 0f)
        BoxStep.RIGHT -> by(BoxGrip.MOVE, dx, 0f)
        BoxStep.UP -> by(BoxGrip.MOVE, 0f, -dy)
        BoxStep.DOWN -> by(BoxGrip.MOVE, 0f, dy)
        BoxStep.WIDER -> if (atRight) by(BoxGrip.W, -dx, 0f) else by(BoxGrip.E, dx, 0f)
        BoxStep.NARROWER -> if (atRight && x > 0) by(BoxGrip.W, dx, 0f) else by(BoxGrip.E, -dx, 0f)
        BoxStep.TALLER -> if (atBottom) by(BoxGrip.N, 0f, -dy) else by(BoxGrip.S, 0f, dy)
        BoxStep.SHORTER -> if (atBottom) by(BoxGrip.N, 0f, dy) else by(BoxGrip.S, 0f, -dy)
    }
}

/** Where a study let go of at [at] lands: its name was held, and that is its top left corner. */
fun droppedBox(others: Int, at: Offset, plotW: Float, plotH: Float): ChartBox {
    val b = ChartBox.first(others)
    return b.copy(
        x = round4(clamp(at.x / plotW.toDouble(), 0.0, 1 - b.w)),
        y = round4(clamp(at.y / plotH.toDouble(), 0.0, 1 - b.h)),
    )
}

/**
 * The boxes as every app saves them: `chart_volume_box` is one box or null, and
 * `chart_study_boxes` is study name -> box. The name has no period: "rsi", not
 * "rsi:14". Custom scripts that are not on the price share the name "pine".
 * What is saved is kept as it came, so a study only another app knows stays.
 */
object ChartBoxStore {
    const val PINE = "pine"

    /** Volume on the candles. Not a name in `chart_study_boxes`, where "volume" is the pane of that name. */
    const val DOCKED_VOLUME = "@volume"

    private val NAME = Regex("^[A-Za-z0-9_]+$")

    fun element(raw: String): JsonElement? = if (raw.isBlank()) null else runCatching { Json.parseToJsonElement(raw) }.getOrNull()

    /** Null when it is not a box that fits on a chart. */
    fun parse(v: JsonElement?): ChartBox? {
        val o = v as? JsonObject ?: return null
        fun n(k: String) = (o[k] as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull?.takeIf { it.isFinite() }
        val b = ChartBox(n("x") ?: return null, n("y") ?: return null, n("w") ?: return null, n("h") ?: return null)
        return b.takeIf { b.w > 0 && b.h > 0 && b.x >= 0 && b.y >= 0 && b.x + b.w <= 1.001 && b.y + b.h <= 1.001 }
    }

    fun volume(raw: String): ChartBox? = parse(element(raw))

    fun studies(raw: String): Map<String, ChartBox> = (element(raw) as? JsonObject).orEmpty()
        .mapNotNull { (k, v) -> if (NAME.matches(k)) parse(v)?.let { k to it } else null }.toMap()

    fun encode(b: ChartBox): JsonObject {
        // 1, not 1.0: the way the web app writes the same number.
        fun n(v: Double) = if (v == Math.rint(v)) JsonPrimitive(v.toLong()) else JsonPrimitive(v)
        return JsonObject(linkedMapOf("x" to n(b.x), "y" to n(b.y), "w" to n(b.w), "h" to n(b.h)))
    }

    /** [raw] with one study's box changed, or taken out, and every other entry as it was. */
    fun withStudy(raw: String, key: String, box: ChartBox?): String {
        val all = (element(raw) as? JsonObject).orEmpty()
        return JsonObject(if (box == null) all - key else all + (key to encode(box))).toString()
    }
}

/** A study that can be placed, as it was last drawn. Pixels, from the chart's top left. */
data class StudyPlace(
    val id: String,
    val name: String,
    /** Where it is on the plot. Null in a pane of its own under the candles. */
    val box: ChartBox?,
    /** The user put it there; otherwise this is its standard place. */
    val moved: Boolean,
    val rect: Rect,
    /** What a finger holds to move it. Null when no name is drawn. */
    val handle: Rect?,
) {
    val state: String get() = when {
        box == null -> "In its own pane"
        moved -> "On the chart, ${box.words()}"
        else -> "In its standard place"
    }
}

data class BoxGrab(val place: StudyPlace, val grip: BoxGrip)

/**
 * The box a finger landed on, or null when the touch is the chart's own. A box
 * without its handles showing is held only by its name, so the candles under
 * it still pan. [target] is the smallest thing a finger is asked to hit.
 */
fun boxGrabAt(places: List<StudyPlace>, selected: String?, x: Float, y: Float, width: Float, height: Float, target: Float): BoxGrab? {
    // The last drawn is on top.
    val named = places.lastOrNull { it.handle?.contains(Offset(x, y)) == true }?.let { BoxGrab(it, BoxGrip.MOVE) }
    places.firstOrNull { it.id == selected && it.box != null }?.let { p ->
        val r = p.rect
        // An edge reaches past its box, but not over the name of the study next to it.
        if (named != null && named.place.id != p.id && !r.contains(Offset(x, y))) return named
        // Each edge reaches out as far as there is room and in for the rest,
        // but never past a third of the box: the middle is for moving it.
        fun inner(room: Float, size: Float) = min(target - min(target / 2, max(0f, room)), size / 3)
        val inW = inner(r.left, r.width); val inE = inner(width - r.right, r.width)
        val inN = inner(r.top, r.height); val inS = inner(height - r.bottom, r.height)
        if (x >= r.left - (target - inW) && x <= r.right + (target - inE) && y >= r.top - (target - inN) && y <= r.bottom + (target - inS)) {
            return BoxGrab(p, BoxGrip.of(west = x <= r.left + inW, north = y <= r.top + inN, east = x >= r.right - inE, south = y >= r.bottom - inS))
        }
    }
    return named
}
