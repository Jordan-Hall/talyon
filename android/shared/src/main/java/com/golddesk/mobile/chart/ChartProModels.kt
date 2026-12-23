package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreSpec
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import com.golddesk.mobile.data.DefaultMarkets

/** All pro chart rendering styles supported on mobile and web. */
enum class ChartStyle(val wire: String, val label: String) {
    CANDLES("candles", "Candles"),
    HOLLOW("hollow", "Hollow"),
    HEIKIN_ASHI("heikin_ashi", "Heikin Ashi"),
    BARS("bars", "OHLC bars"),
    LINE("line", "Line"),
    AREA("area", "Area"),
    RENKO("renko", "Renko"),
    RANGE("range", "Range");

    companion object {
        fun fromWire(w: String): ChartStyle = entries.firstOrNull { it.wire == w } ?: CANDLES
    }
}

/** Price Y-axis scaling mode. */
enum class ScaleMode(val wire: String, val label: String) {
    LINEAR("linear", "Lin"),
    LOG("log", "Log"),
    PERCENT("percent", "%");

    companion object {
        fun fromWire(w: String): ScaleMode = entries.firstOrNull { it.wire == w } ?: LINEAR
    }
}

/** 1-tap workspace presets so mobile traders switch cleanly without navigating 6 menus. */
enum class WorkspacePreset(val key: String, val label: String, val subtitle: String) {
    CLEAN("clean", "Clean", "Price action only"),
    SMC("smc", "Smart Money", "Swings, BOS/CHoCH, FVG, S/R"),
    BOOKMAP("bookmap", "Orderflow", "Heatmap, bubbles, DOM & volume"),
    PINE_QUANT("pine_quant", "Pine Quant", "EMAs, RSI/MACD & Pine overlay");
}

/** Pure Heikin Ashi transform over a bar series. */
data class OhlcBar(val time: Long, val open: Double, val high: Double, val low: Double, val close: Double, val volume: Double)

fun computeHeikinAshi(s: BarSeries): List<OhlcBar> {
    if (s.size == 0) return emptyList()
    val out = ArrayList<OhlcBar>(s.size)
    var prevOpen = (s.opens[0] + s.closes[0]) * 0.5
    var prevClose = (s.opens[0] + s.highs[0] + s.lows[0] + s.closes[0]) * 0.25
    for (i in 0 until s.size) {
        val c = (s.opens[i] + s.highs[i] + s.lows[i] + s.closes[i]) * 0.25
        val o = if (i == 0) prevOpen else (prevOpen + prevClose) * 0.5
        val h = max(s.highs[i], max(o, c))
        val l = min(s.lows[i], min(o, c))
        out.add(OhlcBar(s.times[i], o, h, l, c, s.volumes[i]))
        prevOpen = o
        prevClose = c
    }
    return out
}

/** Pure Renko brick generator; auto-sizes brick to ~0.75 * median bar range when brickSize <= 0. */
fun computeRenko(s: BarSeries, brickSize: Double = 0.0): List<OhlcBar> {
    if (s.size == 0) return emptyList()
    val brick = if (brickSize > 0.0 && brickSize.isFinite()) brickSize else autoBrickSize(s)
    if (brick <= 0.0) return emptyList()
    val out = ArrayList<OhlcBar>(s.size)
    var ref = floor(s.closes[0] / brick) * brick
    for (i in 0 until s.size) {
        val c = s.closes[i]
        var guard = 0
        while (c >= ref + brick && guard < 200) {
            val next = ref + brick
            out.add(OhlcBar(s.times[i], ref, next, ref, next, s.volumes[i]))
            ref = next
            guard++
        }
        while (c <= ref - brick && guard < 200) {
            val next = ref - brick
            out.add(OhlcBar(s.times[i], ref, ref, next, next, s.volumes[i]))
            ref = next
            guard++
        }
    }
    return out
}

/** Pure Range bar generator; each bar spans exactly `rangeSize` from low to high. */
fun computeRangeBars(s: BarSeries, rangeSize: Double = 0.0): List<OhlcBar> {
    if (s.size == 0) return emptyList()
    val span = if (rangeSize > 0.0 && rangeSize.isFinite()) rangeSize else autoBrickSize(s) * 1.5
    if (span <= 0.0) return emptyList()
    val out = ArrayList<OhlcBar>(s.size)
    var o = s.opens[0]; var h = s.highs[0]; var l = s.lows[0]; var t = s.times[0]; var v = 0.0
    for (i in 0 until s.size) {
        h = max(h, s.highs[i]); l = min(l, s.lows[i]); v += s.volumes[i]
        if (h - l >= span) {
            out.add(OhlcBar(t, o, h, l, s.closes[i], v))
            o = s.closes[i]; h = o; l = o; t = s.times[i]; v = 0.0
        }
    }
    if (out.isEmpty() || h > l) out.add(OhlcBar(t, o, h, l, s.closes[s.size - 1], v))
    return out
}

private fun autoBrickSize(s: BarSeries): Double {
    val n = min(s.size, 100)
    val start = s.size - n
    val ranges = DoubleArray(n) { s.highs[start + it] - s.lows[start + it] }.sorted()
    val med = ranges.getOrElse(ranges.size / 2) { 1.0 }
    return (med * 0.75).coerceAtLeast(1e-6)
}

/** Live Risk-Reward & auto lot-sizing math for LongPosition / ShortPosition drawing boxes. */
data class RiskRewardMetrics(
    val isLong: Boolean,
    val entry: Double,
    val stop: Double,
    val target: Double,
    val riskPrice: Double,
    val rewardPrice: Double,
    val riskPips: Double,
    val rewardPips: Double,
    val rrRatio: Double,
    val suggestedLots: Double,
) {
    companion object {
        fun compute(isLong: Boolean, entry: Double, stop: Double, target: Double, spec: CoreSpec, balance: Double = 10_000.0, riskPct: Double = 1.0): RiskRewardMetrics {
            val riskP = abs(entry - stop)
            val rewardP = abs(target - entry)
            val pip = spec.pipSize.takeIf { it > 0.0 } ?: 0.1
            val rr = if (riskP > 1e-9) rewardP / riskP else 0.0
            val tickVal = spec.tickValue.takeIf { it > 0.0 } ?: 1.0
            val tickSize = spec.tickSize.takeIf { it > 0.0 } ?: 0.01
            val lossPerLot = if (tickSize > 0.0) (riskP / tickSize) * tickVal else 0.0
            val riskCash = (balance * riskPct / 100.0).coerceAtLeast(0.0)
            val rawLots = if (lossPerLot > 1e-9) riskCash / lossPerLot else spec.volumeMin.coerceAtLeast(0.01)
            val step = spec.volumeStep.takeIf { it > 0.0 } ?: 0.01
            val minV = spec.volumeMin.takeIf { it > 0.0 } ?: 0.01
            val maxV = spec.volumeMax.takeIf { it > 0.0 } ?: 100.0
            val lots = (floor(rawLots / step) * step).coerceIn(minV, maxV)
            return RiskRewardMetrics(isLong, entry, stop, target, riskP, rewardP, riskP / pip, rewardP / pip, rr, lots)
        }
    }
}

/** Bounded Undo / Redo history for chart drawings. */
class ChartUndoStack(private val maxDepth: Int = 50) {
    private val undoStack = ArrayDeque<List<Drawing>>()
    private val redoStack = ArrayDeque<List<Drawing>>()

    val canUndo: Boolean get() = undoStack.isNotEmpty()
    val canRedo: Boolean get() = redoStack.isNotEmpty()

    fun record(snapshot: List<Drawing>) {
        if (undoStack.lastOrNull() == snapshot) return
        undoStack.addLast(snapshot)
        while (undoStack.size > maxDepth) undoStack.removeFirst()
        redoStack.clear()
    }

    fun undo(current: List<Drawing>): List<Drawing>? {
        if (undoStack.isEmpty()) return null
        redoStack.addLast(current)
        return undoStack.removeLast()
    }

    fun redo(current: List<Drawing>): List<Drawing>? {
        if (redoStack.isEmpty()) return null
        undoStack.addLast(current)
        return redoStack.removeLast()
    }

    fun clear() {
        undoStack.clear()
        redoStack.clear()
    }
}

/** Universal Bar Replay state: replay any symbol/timeframe bar-by-bar with paper trading. */
data class ReplayTrade(val isBuy: Boolean, val entry: Double, val exit: Double, val pnlPoints: Double, val openTime: Long, val closeTime: Long)

data class ChartReplayState(
    val active: Boolean = false,
    val playing: Boolean = false,
    val fullBars: List<CoreBar> = emptyList(),
    val cursor: Int = 0,
    val speedMs: Long = 600L,
    val openSideBuy: Boolean? = null,
    val openEntry: Double = 0.0,
    val openTime: Long = 0L,
    val closedTrades: List<ReplayTrade> = emptyList(),
) {
    val visibleBars: List<CoreBar> get() = if (!active || fullBars.isEmpty()) fullBars else fullBars.take(cursor.coerceIn(1, fullBars.size))
    val currentPrice: Double get() = visibleBars.lastOrNull()?.close ?: 0.0
    val floatingPnl: Double get() = when (openSideBuy) {
        true -> currentPrice - openEntry
        false -> openEntry - currentPrice
        null -> 0.0
    }
    val realizedPnl: Double get() = closedTrades.sumOf { it.pnlPoints }
    val totalPnl: Double get() = realizedPnl + floatingPnl
    val atEnd: Boolean get() = active && cursor >= fullBars.size

    fun step(delta: Int = 1): ChartReplayState = copy(cursor = (cursor + delta).coerceIn(1, fullBars.size.coerceAtLeast(1)))
    fun openPaper(buy: Boolean): ChartReplayState {
        val bar = visibleBars.lastOrNull() ?: return this
        val closed = if (openSideBuy != null) closePaper() else this
        return closed.copy(openSideBuy = buy, openEntry = bar.close, openTime = bar.time)
    }
    fun closePaper(): ChartReplayState {
        val side = openSideBuy ?: return this
        val bar = visibleBars.lastOrNull() ?: return this
        val pnl = if (side) bar.close - openEntry else openEntry - bar.close
        return copy(
            openSideBuy = null, openEntry = 0.0, openTime = 0L,
            closedTrades = closedTrades + ReplayTrade(side, openEntry, bar.close, pnl, openTime, bar.time),
        )
    }
}

/** Parsed Pine Script visual outputs rendered directly on ChartCanvas. */
data class PinePlotLine(val title: String, val colorHex: String?, val width: Float, val style: String, val overlay: Boolean, val points: List<Pair<Long, Double>>)
data class PineShapeMark(val time: Long, val price: Double, val shape: String, val location: String, val colorHex: String?, val text: String)
data class PineHLine(val price: Double, val title: String, val colorHex: String?)
data class PineBgMark(val time: Long, val colorHex: String)
data class PineBarColor(val time: Long, val colorHex: String)
data class PineLineMark(val t1: Long, val p1: Double, val t2: Long, val p2: Double, val colorHex: String?, val width: Float)
data class PineBoxMark(val t1: Long, val top: Double, val t2: Long, val bottom: Double, val borderHex: String?, val bgHex: String?, val text: String)
data class PineLabelMark(val time: Long, val price: Double, val text: String, val colorHex: String?)
/** One square of a script's table; [groundHex] null leaves the chart's own ground. */
data class PineTableSquare(val text: String = "", val groundHex: String? = null)
/** A table a script puts in a corner. [across] and [down]: 0 left or top, 0.5 the middle, 1 right or bottom. */
data class PineTableMark(val across: Float, val down: Float, val rows: List<List<PineTableSquare>>) {
    companion object {
        /** Null for a table with no words in it. */
        fun read(o: kotlinx.serialization.json.JsonObject): PineTableMark? {
            fun kotlinx.serialization.json.JsonElement?.words() = (this as? kotlinx.serialization.json.JsonPrimitive)?.takeIf { it.isString }?.content
            val squares = HashMap<Pair<Int, Int>, PineTableSquare>()
            for (el in o["cells"]?.jsonArray.orEmpty()) {
                val c = el.jsonObject
                val row = c["row"]?.jsonPrimitive?.longOrNull ?: continue
                val col = c["col"]?.jsonPrimitive?.longOrNull ?: continue
                if (row !in 0L until 40L || col !in 0L until 12L) continue
                val text = c["text"].words().orEmpty().replace('\n', ' ').trim()
                squares[row.toInt() to col.toInt()] = PineTableSquare(if (text.length > 60) text.take(59) + "…" else text, c["bg_color"].words())
            }
            if (squares.values.none { it.text.isNotEmpty() }) return null
            val place = o["position"].words().orEmpty().lowercase()
            return PineTableMark(
                across = if ("left" in place) 0f else if ("center" in place) 0.5f else 1f,
                down = if ("bottom" in place) 1f else if ("middle" in place) 0.5f else 0f,
                rows = List(squares.keys.maxOf { it.first } + 1) { r -> List(squares.keys.maxOf { it.second } + 1) { c -> squares[r to c] ?: PineTableSquare() } },
            )
        }
    }
}

/** Saved custom Pine chart script so ChartScreen auto-recomputes, toggles ON/OFF, and syncs across devices. */
data class ActivePineChartScript(
    val id: String,
    val title: String,
    val source: String,
    val inputsJson: String = "{}",
    val enabled: Boolean = true,
    val overlayFlag: Boolean = true,
    val overlay: PineChartOverlay? = null,
)

/** Process-wide + persisted bus syncing multiple custom Pine chart scripts between PineStudio, ChartScreen, and Hub cloud sync. */
object PineChartBus {
    val active = androidx.compose.runtime.mutableStateListOf<ActivePineChartScript>()
    @Volatile var lastChartBars: List<com.golddesk.mobile.data.CoreBar> = emptyList()
    @Volatile var lastChartSymbol: String = DefaultMarkets.FIRST
    @Volatile var lastChartTf: String = "M15"
    private var hydrated = false

    fun updateChartContext(symbol: String, tf: String, bars: List<com.golddesk.mobile.data.CoreBar>) {
        if (bars.isNotEmpty()) {
            lastChartSymbol = symbol
            lastChartTf = tf
            lastChartBars = bars
        }
    }

    fun snapshotSynced(): List<com.golddesk.mobile.hub.SyncedPineChartScript> =
        active.map { sc ->
            val inputsObj = runCatching {
                Json.parseToJsonElement(sc.inputsJson).jsonObject
            }.getOrDefault(kotlinx.serialization.json.JsonObject(emptyMap()))
            com.golddesk.mobile.hub.SyncedPineChartScript(
                id = sc.id,
                title = sc.title,
                source = sc.source,
                inputs = inputsObj,
                enabled = sc.enabled,
                overlay = sc.overlayFlag,
            )
        }

    fun hydrateFromPrefs(prefs: com.golddesk.mobile.data.Prefs, force: Boolean = false) {
        if (hydrated && !force) return
        hydrated = true
        shelf.clear(); shelf.addAll(com.golddesk.mobile.hub.PineShelf.read(prefs.pineOffJson))
        val saved = com.golddesk.mobile.hub.ChartWorkspaceSync.decodePineScripts(prefs.pineChartScriptsJson)
        val existingOverlays = active.associateBy { it.id }
        active.clear()
        for (sc in saved) {
            active.add(
                ActivePineChartScript(
                    id = sc.id,
                    title = sc.title,
                    source = sc.source,
                    inputsJson = sc.inputs.toString(),
                    enabled = sc.enabled,
                    overlayFlag = sc.overlay,
                    overlay = existingOverlays[sc.id]?.overlay,
                ),
            )
        }
    }

    fun replaceAll(
        scripts: List<com.golddesk.mobile.hub.SyncedPineChartScript>,
        prefs: com.golddesk.mobile.data.Prefs? = null,
    ) {
        hydrated = true
        val existingOverlays = active.associateBy { it.id }
        val kept = scripts.take(24).map { it.id }.toSet()
        val takenOff = snapshotSynced().filter { it.id !in kept }
        active.clear()
        for (sc in scripts.take(24)) {
            active.add(
                ActivePineChartScript(
                    id = sc.id,
                    title = sc.title,
                    source = sc.source,
                    inputsJson = sc.inputs.toString(),
                    enabled = sc.enabled,
                    overlayFlag = sc.overlay,
                    overlay = existingOverlays[sc.id]?.overlay,
                ),
            )
        }
        persist(prefs, takenOff)
    }

    private fun persist(prefs: com.golddesk.mobile.data.Prefs?, takenOff: List<com.golddesk.mobile.hub.SyncedPineChartScript> = emptyList()) {
        if (prefs == null) return
        prefs.pineChartScriptsJson = com.golddesk.mobile.hub.ChartWorkspaceSync.encodePineScripts(snapshotSynced())
        // Taken off the chart is not deleted: it waits in My scripts, and leaves there once it is back on.
        prefs.pineOffJson = com.golddesk.mobile.hub.PineShelf.shelve(prefs.pineOffJson, takenOff, active.map { it.id })
        shelf.clear(); shelf.addAll(com.golddesk.mobile.hub.PineShelf.read(prefs.pineOffJson))
    }

    /** The member's own scripts that are not on the chart, newest first. */
    val shelf = androidx.compose.runtime.mutableStateListOf<com.golddesk.mobile.hub.SyncedPineChartScript>()

    /** Puts a script from the shelf back on the chart, drawn. False when it is no longer there or the chart is full. */
    fun putBack(id: String, prefs: com.golddesk.mobile.data.Prefs): Boolean {
        val sc = shelf.firstOrNull { it.id == id } ?: return false
        if (active.size >= com.golddesk.mobile.hub.PineShelf.MAX || active.any { it.id == id }) return false
        active.add(ActivePineChartScript(id = sc.id, title = sc.title, source = sc.source, inputsJson = sc.inputs.toString(), enabled = true, overlayFlag = sc.overlay, overlay = null))
        persist(prefs)
        return true
    }

    /** Off the shelf for good. The caller has asked first. */
    fun deleteForGood(id: String, prefs: com.golddesk.mobile.data.Prefs) {
        prefs.pineOffJson = com.golddesk.mobile.hub.PineShelf.shelve(prefs.pineOffJson, emptyList(), listOf(id))
        shelf.removeAll { it.id == id }
    }

    fun apply(
        title: String,
        source: String,
        inputsJson: String,
        overlay: PineChartOverlay,
        prefs: com.golddesk.mobile.data.Prefs? = null,
        existingId: String? = null,
    ): String {
        val cleanTitle = title.ifBlank { overlay.title }.ifBlank { "Pine Script" }
        val id = existingId?.takeIf { it.isNotBlank() }
            ?: ("pine-" + cleanTitle.lowercase().replace(Regex("[^a-z0-9]+"), "-").trim('-').ifBlank { System.currentTimeMillis().toString(36) })
        val item = ActivePineChartScript(
            id = id,
            title = cleanTitle,
            source = source,
            inputsJson = inputsJson,
            enabled = true,
            overlayFlag = overlay.overlay,
            overlay = overlay,
        )
        val byId = active.indexOfFirst { it.id == id }
        val idx = if (byId >= 0) byId else active.indexOfFirst { it.title.equals(cleanTitle, ignoreCase = true) }
        if (idx >= 0) active[idx] = item else active.add(item)
        persist(prefs)
        return id
    }

    fun toggle(id: String, prefs: com.golddesk.mobile.data.Prefs? = null) {
        val idx = active.indexOfFirst { it.id == id }
        if (idx >= 0) {
            active[idx] = active[idx].copy(enabled = !active[idx].enabled)
            persist(prefs)
        }
    }

    fun remove(id: String, prefs: com.golddesk.mobile.data.Prefs? = null) {
        val takenOff = snapshotSynced().filter { it.id == id }
        if (active.removeAll { it.id == id }) persist(prefs, takenOff)
    }

    fun clear(prefs: com.golddesk.mobile.data.Prefs? = null) {
        val takenOff = snapshotSynced()
        active.clear()
        persist(prefs, takenOff)
    }
}

data class PineChartOverlay(
    val title: String,
    val overlay: Boolean,
    val plots: List<PinePlotLine> = emptyList(),
    val shapes: List<PineShapeMark> = emptyList(),
    val hlines: List<PineHLine> = emptyList(),
    val bgcolors: List<PineBgMark> = emptyList(),
    val barcolors: List<PineBarColor> = emptyList(),
    val lines: List<PineLineMark> = emptyList(),
    val boxes: List<PineBoxMark> = emptyList(),
    val labels: List<PineLabelMark> = emptyList(),
    val tables: List<PineTableMark> = emptyList(),
) {
    companion object {
        private val json = Json { ignoreUnknownKeys = true; isLenient = true }

        fun parseFromRunOutputJson(raw: String): PineChartOverlay? = runCatching {
            val root = json.parseToJsonElement(raw).jsonObject
            val chart = root["chart"]?.jsonObject ?: root["result"]?.jsonObject ?: root
            val title = chart["title"]?.jsonPrimitive?.content ?: "Pine script"
            val overlay = chart["overlay"]?.jsonPrimitive?.content?.toBooleanStrictOrNull() ?: true
            val plots = chart["plots"]?.jsonArray?.mapNotNull { el ->
                val o = el.jsonObject
                val pts = o["points"]?.jsonArray?.mapNotNull { pt ->
                    val arr = pt.jsonArray
                    val t = arr.getOrNull(0)?.jsonPrimitive?.longOrNull ?: return@mapNotNull null
                    val v = arr.getOrNull(1)?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null
                    if (v.isFinite()) t to v else null
                } ?: emptyList()
                PinePlotLine(
                    title = o["title"]?.jsonPrimitive?.content ?: "",
                    colorHex = o["color"]?.jsonPrimitive?.content,
                    width = o["width"]?.jsonPrimitive?.doubleOrNull?.toFloat() ?: 1.8f,
                    style = o["style"]?.jsonPrimitive?.content ?: "line",
                    overlay = o["overlay"]?.jsonPrimitive?.content?.toBooleanStrictOrNull() ?: overlay,
                    points = pts,
                )
            } ?: emptyList()
            val shapes = chart["shapes"]?.jsonArray?.mapNotNull { el ->
                val o = el.jsonObject
                val t = o["time"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null
                val p = o["price"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null
                PineShapeMark(t, p, o["shape"]?.jsonPrimitive?.content ?: "triangleup", o["location"]?.jsonPrimitive?.content ?: "belowbar", o["color"]?.jsonPrimitive?.content, o["text"]?.jsonPrimitive?.content ?: "")
            } ?: emptyList()
            val hlines = chart["hlines"]?.jsonArray?.mapNotNull { el ->
                val o = el.jsonObject
                val p = o["price"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null
                PineHLine(p, o["title"]?.jsonPrimitive?.content ?: "", o["color"]?.jsonPrimitive?.content)
            } ?: emptyList()
            val bgcolors = chart["bgcolors"]?.jsonArray?.mapNotNull { el ->
                val o = el.jsonObject
                val t = o["time"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null
                val c = o["color"]?.jsonPrimitive?.content ?: return@mapNotNull null
                PineBgMark(t, c)
            } ?: emptyList()
            val barcolors = chart["barcolors"]?.jsonArray?.mapNotNull { el ->
                val o = el.jsonObject
                val t = o["time"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null
                val c = o["color"]?.jsonPrimitive?.content ?: return@mapNotNull null
                PineBarColor(t, c)
            } ?: emptyList()
            val lines = chart["lines"]?.jsonArray?.mapNotNull { el ->
                val o = el.jsonObject
                PineLineMark(
                    o["t1"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null,
                    o["p1"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null,
                    o["t2"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null,
                    o["p2"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null,
                    o["color"]?.jsonPrimitive?.content,
                    o["width"]?.jsonPrimitive?.doubleOrNull?.toFloat() ?: 1.5f,
                )
            } ?: emptyList()
            val boxes = chart["boxes"]?.jsonArray?.mapNotNull { el ->
                val o = el.jsonObject
                PineBoxMark(
                    o["t1"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null,
                    o["top"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null,
                    o["t2"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null,
                    o["bottom"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null,
                    o["border_color"]?.jsonPrimitive?.content,
                    o["bg_color"]?.jsonPrimitive?.content,
                    o["text"]?.jsonPrimitive?.content ?: "",
                )
            } ?: emptyList()
            val labels = chart["labels"]?.jsonArray?.mapNotNull { el ->
                val o = el.jsonObject
                PineLabelMark(
                    o["time"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null,
                    o["price"]?.jsonPrimitive?.doubleOrNull ?: return@mapNotNull null,
                    o["text"]?.jsonPrimitive?.content ?: "",
                    o["color"]?.jsonPrimitive?.content,
                )
            } ?: emptyList()
            PineChartOverlay(title, overlay, plots, shapes, hlines, bgcolors, barcolors, lines, boxes, labels,
                chart["tables"]?.jsonArray?.take(8)?.mapNotNull { PineTableMark.read(it.jsonObject) } ?: emptyList())
        }.getOrNull()
    }
}

/** Parse hex color like "#2196F3" or "#2196F380" to ARGB Long safely. */
fun parsePineColor(hex: String?, fallback: Long = 0xFF4DA3FF): Long {
    val clean = hex?.trim()?.removePrefix("#") ?: return fallback
    return when (clean.length) {
        6 -> clean.toLongOrNull(16)?.let { 0xFF000000L or it } ?: fallback
        8 -> {
            // Pine uses #RRGGBBAA; Android Color uses 0xAARRGGBB
            val rgba = clean.toLongOrNull(16) ?: return fallback
            val rgb = (rgba shr 8) and 0xFFFFFFL
            val alpha = rgba and 0xFFL
            (alpha shl 24) or rgb
        }
        else -> fallback
    }
}
