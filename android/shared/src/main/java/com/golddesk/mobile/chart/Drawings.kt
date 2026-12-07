package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreDrawing
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.double
import kotlinx.serialization.json.put
import java.util.UUID
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt

/** A chart anchor: bar time (unix seconds) and price. */
data class Pt(val time: Long, val price: Double)

enum class DrawKind(val wire: String, val points: Int, val label: String) {
    TrendLine("trend_line", 2, "Trend line"),
    Ray("ray", 2, "Ray"),
    HLine("hline", 1, "Horizontal line"),
    HRay("hray", 1, "Horizontal ray"),
    VLine("vline", 1, "Vertical line"),
    Rect("rect", 2, "Rectangle"),
    Fib("fib", 2, "Fib retracement"),
    FibExt("fib_ext", 3, "Fib extension"),
    Channel("channel", 3, "Channel"),
    Arrow("arrow", 2, "Arrow"),
    Ellipse("ellipse", 2, "Ellipse"),
    Text("text", 1, "Text"),
    LongPosition("long_position", 3, "Long R:R"),
    ShortPosition("short_position", 3, "Short R:R"),
    Measure("measure", 2, "Measure"),
    AnchoredVwap("anchored_vwap", 1, "Anchored VWAP"),
    FixedRangeProfile("frvp", 2, "Fixed-range VP"),
    PriceRange("price_range", 2, "Price range"),
    PathLine("path", 3, "Path");

    companion object {
        fun fromWire(w: String) = entries.firstOrNull { it.wire == w } ?: TrendLine
    }
}

val FIB_LEVELS = doubleArrayOf(0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0)

/**
 * A user (or kept auto) drawing. Immutable; edits produce copies so Compose
 * state changes are cheap to detect.
 */
data class Drawing(
    val id: String = UUID.randomUUID().toString(),
    val symbol: String,
    val kind: DrawKind,
    val points: List<Pt>,
    val color: Long = 0xFFE0B25C,
    val width: Float = 2f,
    val locked: Boolean = false,
    /** Tell me when price crosses this line. */
    val alert: Boolean = false,
    /** Only show on this timeframe; blank shows on all of them. */
    val timeframe: String = "",
    val text: String = "",
    /** Set when the drawing came from an auto-markup line the user kept. */
    val source: String = "manual",
    /** Stays off my shared chart even when the chart is shared. */
    val keepPrivate: Boolean = false,
) {
    fun toCore(): CoreDrawing = CoreDrawing(
        id = id,
        symbol = symbol,
        kind = kind.wire,
        points = points.map { JsonArray(listOf(JsonPrimitive(it.time), JsonPrimitive(it.price))) },
        props = buildJsonObject {
            put("color", color); put("width", width); put("locked", locked); put("text", text); put("source", source)
            put("alert", alert); put("timeframe", timeframe)
            if (keepPrivate) put("private", true)
        },
    )

    companion object {
        fun fromCore(d: CoreDrawing): Drawing {
            val props = d.props as? JsonObject
            fun prim(k: String): JsonPrimitive? = props?.get(k) as? JsonPrimitive
            return Drawing(
                id = d.id,
                symbol = d.symbol,
                kind = DrawKind.fromWire(d.kind),
                points = d.points.map { Pt((it[0] as JsonPrimitive).long, (it[1] as JsonPrimitive).double) },
                color = prim("color")?.contentOrNull?.toLongOrNull() ?: 0xFFE0B25C,
                width = prim("width")?.floatOrNull ?: 2f,
                locked = prim("locked")?.booleanOrNull ?: false,
                text = prim("text")?.contentOrNull.orEmpty(),
                source = prim("source")?.contentOrNull ?: "manual",
                alert = prim("alert")?.booleanOrNull ?: false,
                timeframe = prim("timeframe")?.contentOrNull.orEmpty(),
                keepPrivate = prim("private")?.booleanOrNull ?: false,
            )
        }
    }
}

sealed interface Hit {
    data class Handle(val index: Int) : Hit
    data object Body : Hit
}

/** Screen-space geometry for one drawing, derived from the viewport. */
/** The extension levels traders actually watch, beyond the retracement set. */
private val FIB_EXT_LEVELS = listOf(0.0, 0.618, 1.0, 1.272, 1.618, 2.0, 2.618)

object DrawingGeometry {
    fun px(st: ChartState, p: Pt): Pair<Float, Float> = st.xOfTime(p.time) to st.yOf(p.price)

    private fun distToSegment(x: Float, y: Float, x1: Float, y1: Float, x2: Float, y2: Float): Float {
        val dx = x2 - x1; val dy = y2 - y1
        val len2 = dx * dx + dy * dy
        val t = if (len2 == 0f) 0f else (((x - x1) * dx + (y - y1) * dy) / len2).coerceIn(0f, 1f)
        val px = x1 + t * dx; val py = y1 + t * dy
        return sqrt((x - px) * (x - px) + (y - py) * (y - py))
    }

    /** End point of a ray from p1 through p2, extended to the right edge. */
    fun rayEnd(st: ChartState, x1: Float, y1: Float, x2: Float, y2: Float): Pair<Float, Float> {
        if (x2 <= x1) return x2 to y2
        val slope = (y2 - y1) / (x2 - x1)
        val xe = st.widthPx + 10f
        return xe to (y1 + slope * (xe - x1))
    }

    fun hitTest(d: Drawing, st: ChartState, x: Float, y: Float, tol: Float = 24f): Hit? {
        val pts = d.points.map { px(st, it) }
        // handles first, so a small drawing can still be resized
        pts.forEachIndexed { i, (hx, hy) ->
            if (d.kind != DrawKind.HLine && d.kind != DrawKind.VLine && abs(hx - x) <= tol && abs(hy - y) <= tol) return Hit.Handle(i)
        }
        val near = when (d.kind) {
            DrawKind.TrendLine -> pts.size == 2 && distToSegment(x, y, pts[0].first, pts[0].second, pts[1].first, pts[1].second) <= tol
            DrawKind.Ray -> pts.size == 2 && run {
                val (xe, ye) = rayEnd(st, pts[0].first, pts[0].second, pts[1].first, pts[1].second)
                distToSegment(x, y, pts[0].first, pts[0].second, xe, ye) <= tol
            }
            DrawKind.HLine -> pts.isNotEmpty() && abs(pts[0].second - y) <= tol
            DrawKind.HRay -> pts.isNotEmpty() && abs(pts[0].second - y) <= tol && x >= pts[0].first - tol
            DrawKind.VLine -> pts.isNotEmpty() && abs(pts[0].first - x) <= tol
            DrawKind.Rect -> pts.size == 2 && run {
                val l = min(pts[0].first, pts[1].first) - tol; val r = max(pts[0].first, pts[1].first) + tol
                val t = min(pts[0].second, pts[1].second) - tol; val b = max(pts[0].second, pts[1].second) + tol
                x in l..r && y in t..b
            }
            DrawKind.Fib -> pts.size == 2 && run {
                val l = min(pts[0].first, pts[1].first) - tol; val r = max(pts[0].first, pts[1].first) + tol
                val y0 = pts[0].second; val y1 = pts[1].second
                x in l..r && FIB_LEVELS.any { f -> abs((y0 + (y1 - y0) * f) - y) <= tol }
            }
            DrawKind.FibExt -> pts.size == 3 && run {
                val l = min(pts[0].first, pts[2].first) - tol
                val r = max(pts[0].first, pts[2].first) + tol + 200f
                x in l..r && fibExtPrices(d).any { (_, price) -> abs(st.yOf(price) - y) <= tol }
            }
            DrawKind.Channel -> pts.size == 3 && run {
                // either rail counts: the second is the first, offset by the third
                val dy = pts[2].second - projected(pts[0], pts[1], pts[2].first)
                distToSegment(x, y, pts[0].first, pts[0].second, pts[1].first, pts[1].second) <= tol ||
                    distToSegment(x, y, pts[0].first, pts[0].second + dy, pts[1].first, pts[1].second + dy) <= tol
            }
            DrawKind.Arrow -> pts.size == 2 && distToSegment(x, y, pts[0].first, pts[0].second, pts[1].first, pts[1].second) <= tol
            DrawKind.Ellipse -> pts.size == 2 && run {
                val cx = (pts[0].first + pts[1].first) / 2
                val cy = (pts[0].second + pts[1].second) / 2
                val rx = abs(pts[1].first - pts[0].first) / 2 + tol
                val ry = abs(pts[1].second - pts[0].second) / 2 + tol
                if (rx <= 0 || ry <= 0) false else {
                    val nx = (x - cx) / rx
                    val ny = (y - cy) / ry
                    nx * nx + ny * ny <= 1f
                }
            }
            DrawKind.Text -> pts.isNotEmpty() && abs(pts[0].first - x) <= tol * 2 && abs(pts[0].second - y) <= tol
            DrawKind.LongPosition, DrawKind.ShortPosition -> pts.size == 3 && run {
                val l = min(pts[0].first, max(pts[1].first, pts[2].first)) - tol
                val r = max(pts[0].first + 120f, max(pts[1].first, pts[2].first)) + tol
                val t = min(pts[0].second, min(pts[1].second, pts[2].second)) - tol
                val b = max(pts[0].second, max(pts[1].second, pts[2].second)) + tol
                x in l..r && y in t..b
            }
            DrawKind.Measure, DrawKind.FixedRangeProfile, DrawKind.PriceRange -> pts.size == 2 && run {
                val l = min(pts[0].first, pts[1].first) - tol; val r = max(pts[0].first, pts[1].first) + tol
                val t = min(pts[0].second, pts[1].second) - tol; val b = max(pts[0].second, pts[1].second) + tol
                x in l..r && y in t..b
            }
            DrawKind.PathLine -> pts.size >= 2 && (0 until pts.lastIndex).any { i ->
                distToSegment(x, y, pts[i].first, pts[i].second, pts[i + 1].first, pts[i + 1].second) <= tol
            }
            DrawKind.AnchoredVwap -> pts.isNotEmpty() && x >= pts[0].first - tol && abs(pts[0].second - y) <= tol * 2
        }
        return if (near) Hit.Body else null
    }

    fun move(d: Drawing, dTime: Long, dPrice: Double): Drawing =
        d.copy(points = d.points.map { Pt(it.time + dTime, it.price + dPrice) })

    fun moveHandle(d: Drawing, index: Int, p: Pt): Drawing =
        d.copy(points = d.points.mapIndexed { i, old -> if (i == index) p else old })

    /** y of the line through a and b at x — the channel's own rail. */
    fun projected(a: Pair<Float, Float>, b: Pair<Float, Float>, x: Float): Float {
        val dx = b.first - a.first
        return if (dx == 0f) a.second else a.second + (b.second - a.second) * (x - a.first) / dx
    }

    /**
     * Fib extension: the move from point 1 to point 2 projected from point 3,
     * which is how a retracement's targets are read.
     */
    fun fibExtPrices(d: Drawing): List<Pair<Double, Double>> {
        if (d.points.size < 3) return emptyList()
        val move = d.points[1].price - d.points[0].price
        val from = d.points[2].price
        return FIB_EXT_LEVELS.map { f -> f to (from + move * f) }
    }

    /**
     * The price this drawing marks at [time], for alerting — a horizontal line
     * is its own price, a sloped one is interpolated (and extrapolated for a
     * ray). Shapes without a single level return null.
     */
    fun levelAt(d: Drawing, time: Long): Double? = when (d.kind) {
        DrawKind.HLine, DrawKind.HRay -> d.points.firstOrNull()?.price
        DrawKind.TrendLine, DrawKind.Ray -> {
            val p = d.points
            if (p.size < 2) null else {
                val dt = (p[1].time - p[0].time).toDouble()
                if (dt == 0.0) p[0].price
                else {
                    val t = (time - p[0].time) / dt
                    // a trend line stops at its second anchor; a ray carries on
                    if (d.kind == DrawKind.TrendLine && (t < 0.0 || t > 1.0)) null
                    else p[0].price + (p[1].price - p[0].price) * t
                }
            }
        }
        else -> null
    }

    /** Fib level prices between the two anchors, highest level first. */
    fun fibPrices(d: Drawing): List<Pair<Double, Double>> {
        if (d.points.size < 2) return emptyList()
        val p0 = d.points[0].price; val p1 = d.points[1].price
        return FIB_LEVELS.map { f -> f to (p0 + (p1 - p0) * f) }
    }
}

/** Snap a price to the nearest OHLC of the bar under the finger when magnet is on. */
fun magnetPrice(series: BarSeries, index: Double, price: Double, st: ChartState, tolPx: Float = 18f): Double {
    val i = index.toInt()
    if (i < 0 || i >= series.size) return price
    val candidates = doubleArrayOf(series.opens[i], series.highs[i], series.lows[i], series.closes[i])
    var best = price; var bestDist = tolPx
    val y = st.yOf(price)
    for (c in candidates) {
        val d = abs(st.yOf(c) - y)
        if (d < bestDist) { bestDist = d; best = c }
    }
    return best
}
