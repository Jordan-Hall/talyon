package com.golddesk.mobile.hub

import com.golddesk.mobile.chart.DrawKind
import com.golddesk.mobile.chart.Drawing
import com.golddesk.mobile.chart.Pt
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/*
 * Shared chart markup (docs/HUB.md, "Shared chart markup"): the wire types,
 * and the pure rules the phone follows around them. Nothing here touches the
 * network or Android, so every rule is unit tested.
 *
 * Only markup is ever shared: lines, zones and labels. Nothing in these types
 * can carry a position, an order or a profit.
 */

// ---- wire types ---------------------------------------------------------------

@Serializable
data class HubChartOwner(val id: Long, val name: String = "")

/**
 * A shared chart's settings. In `GET /v1/charts` it also says whether it is
 * [mine], whether I am [copying] it and how many drawings it has; in a
 * stream frame and in `GET /v1/charts/{id}` those three are absent.
 */
@Serializable
data class HubChart(
    val id: Long,
    val owner: HubChartOwner,
    val symbol: String,
    val timeframe: String = "H1",
    /** brand | followers | private */
    val visibility: String = "followers",
    val live: Boolean = false,
    val version: Long = 0,
    @SerialName("created_ms") val createdMs: Long = 0,
    @SerialName("updated_ms") val updatedMs: Long = 0,
    val mine: Boolean = false,
    val copying: Boolean = false,
    @SerialName("drawings") val drawingCount: Int = 0,
)

/** One drawing as the hub stores it and streams it. */
@Serializable
data class HubSharedDrawing(
    val id: String,
    /** level, zone, trend, label or alert */
    val kind: String = "",
    val shape: String,
    /** [[unix seconds, price], ...] */
    val points: List<List<Double>> = emptyList(),
    val text: String = "",
    val colour: String? = null,
    val width: Double = 2.0,
    val alert: Boolean = false,
    val timeframe: String = "",
    /** Read out of a snapshot image; labelled as an estimate wherever it shows. */
    val estimated: Boolean = false,
    @SerialName("created_ms") val createdMs: Long = 0,
    @SerialName("updated_ms") val updatedMs: Long = 0,
) {
    /** The same drawing in the form the phone sends, to compare with what it would send. */
    fun wire(): WireDrawing = WireDrawing(
        shape = shape,
        points = points.filter { it.size >= 2 }.map { it[0].toLong() to it[1] },
        text = text,
        colour = colour?.uppercase().orEmpty(),
        width = width,
        alert = alert,
        timeframe = timeframe,
    )
}

/** `GET /v1/charts/{id}` and the answer to `PUT /v1/charts/{id}/copy`: all of a chart's markup at one version. */
@Serializable
data class HubMarkup(
    val chart: HubChart,
    val version: Long,
    val drawings: List<HubSharedDrawing> = emptyList(),
    val copying: Boolean = false,
)

/** `GET /v1/follows`. */
@Serializable
data class HubFollows(val following: List<HubChartOwner> = emptyList(), val followers: Long = 0)

/** `GET /v1/providers`: a member of my brand who shares charts now. */
@Serializable
data class HubProvider(
    val id: Long,
    val name: String = "",
    /** Marked a provider by staff. */
    val provider: Boolean = false,
    /** How many charts they share beyond private. */
    val charts: Int = 0,
    val following: Boolean = false,
)

/** Who sees a shared chart. The hub's default, and the app's, is [Followers]. */
enum class ChartVisibility(val wire: String) {
    Followers("followers"),
    Brand("brand"),
    Private("private");

    companion object {
        fun of(wire: String): ChartVisibility = entries.firstOrNull { it.wire == wire } ?: Private
    }
}

/** A chart markup frame from `/v1/stream`. Live only: never replayed, never a resume point. */
sealed interface MarkupFrame {
    val chartId: Long
    val version: Long

    /** The chart is new, or its settings changed. */
    data class Settings(override val chartId: Long, override val version: Long, val chart: HubChart) : MarkupFrame
    /** A drawing was added or changed. */
    data class Put(override val chartId: Long, override val version: Long, val drawing: HubSharedDrawing) : MarkupFrame
    /** A drawing was removed. */
    data class Deleted(override val chartId: Long, override val version: Long, val drawingId: String) : MarkupFrame
    /** The chart was deleted, or this member may no longer see it. */
    data class Gone(override val chartId: Long, override val version: Long) : MarkupFrame

    companion object {
        val TYPES = setOf("chart", "markup", "markup_deleted", "chart_gone")

        /** Null when the frame is not one of [TYPES] or is missing what its type needs. */
        fun parse(type: String, obj: JsonObject): MarkupFrame? = runCatching {
            val id = obj["chart_id"]?.jsonPrimitive?.longOrNull ?: return null
            val version = obj["version"]?.jsonPrimitive?.longOrNull ?: return null
            when (type) {
                "chart" -> Settings(id, version, HubJson.decodeFromJsonElement(HubChart.serializer(), obj["chart"] ?: return null))
                "markup" -> Put(id, version, HubJson.decodeFromJsonElement(HubSharedDrawing.serializer(), obj["drawing"] ?: return null))
                "markup_deleted" -> Deleted(id, version, obj["drawing_id"]?.jsonPrimitive?.content ?: return null)
                "chart_gone" -> Gone(id, version)
                else -> null
            }
        }.getOrNull()
    }
}

// ---- drawing kinds and colours --------------------------------------------------

/** Which of the app's drawing kinds the hub takes, and under what name. */
object MarkupShapes {
    /** The hub's `shape` for [kind], or null when the hub does not take that kind. */
    fun shapeOf(kind: DrawKind): String? = when (kind) {
        DrawKind.HLine -> "hline"
        DrawKind.HRay -> "hray"
        DrawKind.TrendLine -> "trend_line"
        DrawKind.Ray -> "ray"
        DrawKind.Rect -> "rect"
        DrawKind.Text -> "text"
        DrawKind.VLine, DrawKind.Fib, DrawKind.FibExt, DrawKind.Channel, DrawKind.Arrow, DrawKind.Ellipse,
        DrawKind.LongPosition, DrawKind.ShortPosition, DrawKind.Measure, DrawKind.AnchoredVwap,
        DrawKind.FixedRangeProfile, DrawKind.PriceRange, DrawKind.PathLine -> null
    }

    fun kindOf(shape: String): DrawKind? = DrawKind.entries.firstOrNull { shapeOf(it) == shape }

    fun shareable(kind: DrawKind): Boolean = shapeOf(kind) != null

    /** Only lines alert; the hub refuses an alert on a zone or a label. */
    fun canAlert(kind: DrawKind): Boolean = kind == DrawKind.HLine || kind == DrawKind.HRay || kind == DrawKind.TrendLine || kind == DrawKind.Ray
}

/** The app keeps colours as ARGB in a Long; the hub keeps `#RRGGBB`. */
object MarkupColour {
    private val HEX = Regex("^#?[0-9A-Fa-f]{6}$")

    /** `#RRGGBB`, upper case. Alpha is dropped: shared lines are always opaque. */
    fun toHex(argb: Long): String = String.format(java.util.Locale.ROOT, "#%06X", argb and 0xFFFFFFL)

    /** Opaque ARGB, or null when [hex] is not a colour. */
    fun fromHex(hex: String?): Long? {
        val h = hex?.trim() ?: return null
        if (!HEX.matches(h)) return null
        return 0xFF000000L or h.removePrefix("#").toLong(16)
    }
}

/** Labels the hub will take: one line, plain characters, at most 200 of them. */
object MarkupText {
    const val MAX_CHARS = 200

    /** Characters that turn the text around them, so a label reads one way and says another. */
    private fun reorders(cp: Int): Boolean =
        cp == 0x200E || cp == 0x200F || cp in 0x202A..0x202E || cp in 0x2066..0x2069

    /**
     * A label as the hub accepts it: line breaks and tabs become spaces,
     * other control characters and the reordering marks are dropped, runs of
     * spaces become one, and it is cut to [max] characters (counted as the
     * hub counts them, so an emoji is never split in half).
     */
    fun sanitise(text: String, max: Int = MAX_CHARS): String {
        val out = StringBuilder()
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            i += Character.charCount(cp)
            val space = cp == '\n'.code || cp == '\r'.code || cp == '\t'.code || cp == 0x2028 || cp == 0x2029
            when {
                space || cp == ' '.code -> if (out.isNotEmpty() && out.last() != ' ') out.append(' ')
                Character.isISOControl(cp) || reorders(cp) -> {}
                Character.getType(cp) == Character.SURROGATE.toInt() -> {}
                else -> out.appendCodePoint(cp)
            }
        }
        val clean = out.toString().trim()
        if (clean.codePointCount(0, clean.length) <= max) return clean
        return clean.substring(0, clean.offsetByCodePoints(0, max)).trimEnd()
    }
}

// ---- a drawing, both ways ------------------------------------------------------

/** A drawing exactly as `PUT /v1/charts/{id}/drawings/{drawing}` takes it. */
data class WireDrawing(
    val shape: String,
    val points: List<Pair<Long, Double>>,
    val text: String,
    val colour: String,
    val width: Double,
    val alert: Boolean,
    val timeframe: String,
) {
    /** The closed body the hub expects: these seven fields and nothing else. */
    fun body(): JsonObject = buildJsonObject {
        put("shape", shape)
        put("points", JsonArray(points.map { (t, p) -> JsonArray(listOf(JsonPrimitive(t), JsonPrimitive(p))) }))
        put("text", text)
        put("colour", colour)
        put("width", width)
        put("alert", alert)
        put("timeframe", timeframe)
    }
}

/** What becomes of one of my drawings on my shared chart. */
sealed interface Outgoing {
    data class Ready(val id: String, val wire: WireDrawing) : Outgoing
    /** Stays on this phone, and why, in words for the owner. */
    data class NotShared(val reason: String) : Outgoing
}

object SharedDrawings {
    /** 2000-01-01 to 2100-01-01, as the hub checks it. */
    val TIME_RANGE = 946_684_800L..4_102_444_800L
    const val MAX_PRICE = 1e9
    val TIMEFRAMES = setOf("M1", "M5", "M15", "M30", "H1", "H4", "D1")
    private val ID = Regex("^[A-Za-z0-9_-]{1,64}$")

    /**
     * Whether a hub chart's symbol is this chart's market. The hub keeps
     * symbols in upper case, so a broker's `XAUUSD.r` comes back `XAUUSD.R`.
     */
    fun sameSymbol(hub: String, local: String): Boolean = hub.equals(local, ignoreCase = true)

    /**
     * The id the hub knows a drawing by: the phone's own when the hub accepts
     * it (drawings made here are UUIDs), otherwise the same id with anything
     * the hub refuses replaced, so it is still the same every time.
     */
    fun hubId(localId: String): String {
        if (ID.matches(localId)) return localId
        return localId.replace(Regex("[^A-Za-z0-9_-]"), "_").take(64).ifEmpty { "d" }
    }

    /** [d] as my shared chart would carry it, or why it stays on this phone. */
    fun outgoing(d: Drawing): Outgoing {
        val shape = MarkupShapes.shapeOf(d.kind)
            ?: return Outgoing.NotShared("${d.kind.label} drawings stay on your phone. Only lines, zones and labels are shared.")
        if (d.keepPrivate) return Outgoing.NotShared("You chose to keep this one to yourself.")
        if (d.points.size != d.kind.points) return Outgoing.NotShared("This drawing is not finished yet.")
        if (d.points.any { it.time !in TIME_RANGE }) return Outgoing.NotShared("This drawing is placed where the chart has no candles, so it cannot be shared.")
        if (d.points.any { !it.price.isFinite() || it.price <= 0.0 || it.price >= MAX_PRICE }) return Outgoing.NotShared("This drawing's price is out of range, so it cannot be shared.")
        val tf = d.timeframe.trim().uppercase().takeIf { it in TIMEFRAMES }.orEmpty()
        val width = (Math.round(d.width.toDouble().coerceIn(0.5, 10.0) * 100) / 100.0)
        return Outgoing.Ready(
            id = hubId(d.id),
            wire = WireDrawing(
                shape = shape,
                points = d.points.map { it.time to it.price },
                text = MarkupText.sanitise(d.text),
                colour = MarkupColour.toHex(d.color),
                width = width,
                alert = d.alert && MarkupShapes.canAlert(d.kind),
                timeframe = tf,
            ),
        )
    }

    /**
     * Someone else's drawing, ready to draw on my chart, or null when this app
     * cannot draw it. Always locked and never an alert of mine.
     */
    fun incoming(d: HubSharedDrawing, symbol: String): Drawing? {
        val kind = MarkupShapes.kindOf(d.shape) ?: return null
        val pts = d.points.filter { it.size >= 2 && it[0].isFinite() && it[1].isFinite() }.map { Pt(it[0].toLong(), it[1]) }
        if (pts.size != kind.points) return null
        return Drawing(
            id = d.id,
            symbol = symbol,
            kind = kind,
            points = pts,
            color = MarkupColour.fromHex(d.colour) ?: 0xFFE0B25C,
            width = d.width.toFloat().coerceIn(0.5f, 10f),
            locked = true,
            alert = false,
            timeframe = d.timeframe.uppercase().takeIf { it in TIMEFRAMES }.orEmpty(),
            text = MarkupText.sanitise(d.text),
            source = "shared",
        )
    }

    /** What to send so my shared chart holds everything [local] shares that it is missing. */
    fun missing(local: List<Drawing>, remote: Collection<HubSharedDrawing>): List<Outgoing.Ready> {
        val have = remote.map { it.id }.toHashSet()
        return local.mapNotNull { outgoing(it) as? Outgoing.Ready }.filter { it.id !in have }
    }
}

// ---- who may do what -----------------------------------------------------------

/**
 * What the signed-in member's brand lets them do with charts now, from
 * `/v1/me` (the brand's switches and their provider flag). The hub checks
 * again on every request; this only decides which controls show.
 */
data class ShareGate(val switches: HubSwitches, val provider: Boolean, val member: Boolean, val orderflowBtc: Boolean = false) {
    /** The chart may show Bitcoin order flow: the hub says it serves this member. */
    val bitcoinOrderFlow: Boolean get() = orderflowBtc || switches.orderflow
    /** May make a chart visible to followers or the brand. */
    val canShare: Boolean get() = member && (switches.membersCanShare || (provider && switches.providersCanShare))
    /** May set a shared chart to live. */
    val canGoLive: Boolean get() = canShare && switches.liveStreaming
    /** May copy someone else's shared chart onto their own. */
    val canCopy: Boolean get() = member && switches.copyMarkup
    /** Anyone in the brand can share, so there may be charts to look at and people to follow. */
    val seesShared: Boolean get() = member && (switches.membersCanShare || switches.providersCanShare)
    /** Whether the chart screen shows its sharing button at all. */
    val anything: Boolean get() = canShare || seesShared

    companion object {
        val OFF = ShareGate(HubSwitches(), provider = false, member = false)

        fun of(me: HubMe): ShareGate = ShareGate(
            switches = me.tenant?.switches ?: HubSwitches(),
            provider = me.user.provider,
            member = me.user.status == "active" && me.user.memberStatus == "active",
            orderflowBtc = me.orderflowBtc,
        )
    }
}

// ---- keeping up with the stream -----------------------------------------------

/** One chart the phone holds, at one version. */
data class SharedChartState(
    val chart: HubChart,
    val version: Long,
    val drawings: Map<String, HubSharedDrawing>,
    val copying: Boolean,
)

/**
 * Follows each chart's version so the phone never shows markup with a change
 * missing. The stream's frames are live only, so:
 * - a frame at the next version is applied;
 * - one at or below the version held is old news and ignored;
 * - one further ahead means frames were missed: fetch the chart again;
 * - a frame for a chart not held means fetch that chart;
 * - `chart_gone` drops the chart whatever its version (a delete does not
 *   add one), and is ignored for a chart not held.
 *
 * While a chart is being fetched its frames are held back, then replayed on
 * top of the answer, so a change made between the read and the reply is not
 * lost. Not thread safe: the caller holds one lock around it.
 */
class MarkupTracker {
    sealed interface Step {
        data class Applied(val chartId: Long) : Step
        data class Fetch(val chartId: Long) : Step
        data class Gone(val chartId: Long, val wasCopying: Boolean, val owner: String) : Step
        data object Ignored : Step
    }

    private val charts = HashMap<Long, SharedChartState>()
    private val fetching = HashMap<Long, MutableList<MarkupFrame>>()

    fun get(chartId: Long): SharedChartState? = charts[chartId]
    fun all(): List<SharedChartState> = charts.values.toList()
    fun known(): Set<Long> = charts.keys.toSet()
    fun isFetching(chartId: Long): Boolean = chartId in fetching

    fun onFrame(f: MarkupFrame): Step {
        fetching[f.chartId]?.let { held -> held += f; return Step.Ignored }
        val state = charts[f.chartId]
            ?: return if (f is MarkupFrame.Gone) Step.Ignored else Step.Fetch(f.chartId)
        if (f is MarkupFrame.Gone) {
            charts.remove(f.chartId)
            return Step.Gone(f.chartId, state.copying, state.chart.owner.name)
        }
        if (f.version <= state.version) return Step.Ignored
        if (f.version != state.version + 1) return Step.Fetch(f.chartId)
        charts[f.chartId] = when (f) {
            is MarkupFrame.Settings -> state.copy(chart = f.chart.copy(mine = state.chart.mine), version = f.version)
            is MarkupFrame.Put -> state.copy(drawings = state.drawings + (f.drawing.id to f.drawing), version = f.version)
            is MarkupFrame.Deleted -> state.copy(drawings = state.drawings - f.drawingId, version = f.version)
            is MarkupFrame.Gone -> error("handled above")
        }
        return Step.Applied(f.chartId)
    }

    /** True when a fetch of [chartId] should start; false when one is already running. */
    fun beginFetch(chartId: Long): Boolean {
        if (chartId in fetching) return false
        fetching[chartId] = ArrayList()
        return true
    }

    /**
     * A full read of a chart (a fetch, or the answer to starting a copy).
     * It replaces what is held unless it is older, then the frames held back
     * during the fetch are replayed. The steps say what changed.
     */
    fun install(m: HubMarkup, mine: Boolean = m.chart.mine): List<Step> {
        val held = fetching.remove(m.chart.id).orEmpty()
        val current = charts[m.chart.id]
        val steps = ArrayList<Step>()
        if (current == null || m.version >= current.version) {
            charts[m.chart.id] = SharedChartState(
                chart = m.chart.copy(mine = mine, version = m.version),
                version = m.version,
                drawings = m.drawings.associateByTo(LinkedHashMap<String, HubSharedDrawing>()) { it.id },
                copying = m.copying,
            )
            steps += Step.Applied(m.chart.id)
        }
        for (f in held) {
            val s = onFrame(f)
            if (s != Step.Ignored) steps += s
        }
        return steps
    }

    /** A fetch that failed. [gone] (the hub said not found) drops the chart. */
    fun fetchFailed(chartId: Long, gone: Boolean): Step {
        fetching.remove(chartId)
        if (!gone) return Step.Ignored
        val was = charts.remove(chartId) ?: return Step.Gone(chartId, wasCopying = false, owner = "")
        return Step.Gone(chartId, was.copying, was.chart.owner.name)
    }

    fun setCopying(chartId: Long, on: Boolean) {
        charts[chartId]?.let { charts[chartId] = it.copy(copying = on) }
    }

    fun setChart(chart: HubChart) {
        charts[chart.id]?.let { s -> if (chart.version >= s.version) charts[chart.id] = s.copy(chart = chart.copy(mine = s.chart.mine)) }
    }

    fun drop(chartId: Long) {
        charts.remove(chartId)
        fetching.remove(chartId)
    }

    fun clear() {
        charts.clear()
        fetching.clear()
    }
}

// ---- writing without flooding the hub -------------------------------------------

/** One drawing change for my shared chart. A later change to the same drawing replaces an unsent one. */
sealed interface MarkupWrite {
    val chartId: Long
    val drawingId: String
    val key: String get() = "$chartId/$drawingId"

    data class Put(override val chartId: Long, override val drawingId: String, val wire: WireDrawing) : MarkupWrite
    data class Delete(override val chartId: Long, override val drawingId: String) : MarkupWrite
}

/**
 * Drawing writes, held until the drawing has been still for [quietMs] (a
 * width slider or a typed label sends one write, not one per step), at most
 * [maxWaitMs] after the first unsent change, and never more than [perWindow]
 * in any [windowMs]. The hub allows 120 chart writes a minute per member;
 * the default keeps well under it and leaves room for sharing, following and
 * copying, which are counted with [record]. Time is passed in, so this is
 * tested without a clock.
 */
class MarkupWriteQueue(
    private val quietMs: Long = 700,
    private val maxWaitMs: Long = 3_000,
    private val perWindow: Int = 90,
    private val windowMs: Long = 60_000,
) {
    private class Entry(val write: MarkupWrite, val firstAt: Long, val dueAt: Long)

    private val pending = LinkedHashMap<String, Entry>()
    private val sent = ArrayDeque<Long>()

    val size: Int get() = pending.size
    fun hasChart(chartId: Long): Boolean = pending.values.any { it.write.chartId == chartId }
    fun pending(key: String): MarkupWrite? = pending[key]?.write

    /** A change to send. A delete replaces an unsent put, so a removed line never comes back. */
    fun offer(w: MarkupWrite, now: Long) {
        val first = pending.remove(w.key)?.firstAt ?: now
        pending[w.key] = Entry(w, first, minOf(now + quietMs, first + maxWaitMs))
    }

    /** Put back a write the hub did not take, to try at [at], unless a newer change is already waiting. */
    fun retry(w: MarkupWrite, at: Long) {
        if (w.key !in pending) pending[w.key] = Entry(w, at, at)
    }

    /** A chart write made outside the queue (share, follow, copy): it counts toward the minute. */
    fun record(now: Long) {
        prune(now)
        sent.addLast(now)
    }

    /** The next write to send now, counted as sent; null when none is due or the minute is used up. */
    fun take(now: Long): MarkupWrite? {
        prune(now)
        if (sent.size >= perWindow) return null
        val next = pending.values.filter { it.dueAt <= now }.minByOrNull { it.dueAt } ?: return null
        pending.remove(next.write.key)
        sent.addLast(now)
        return next.write
    }

    /** When [take] may next have something, or null when nothing is waiting. */
    fun nextAt(now: Long): Long? {
        if (pending.isEmpty()) return null
        prune(now)
        val due = pending.values.minOf { it.dueAt }
        val room = if (sent.size >= perWindow) sent.first() + windowMs else now
        return maxOf(due, room, now)
    }

    /** Forget unsent changes to one chart (it was deleted). What was sent still counts. */
    fun dropChart(chartId: Long) {
        pending.entries.removeAll { it.value.write.chartId == chartId }
    }

    fun clear() {
        pending.clear()
        sent.clear()
    }

    private fun prune(now: Long) {
        while (sent.isNotEmpty() && sent.first() <= now - windowMs) sent.removeFirst()
    }
}
