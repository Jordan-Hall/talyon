package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import com.golddesk.mobile.chart.ChartBoxStore
import com.golddesk.mobile.chart.ChartCanvas
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.PineChartOverlay
import com.golddesk.mobile.chart.PineHLine
import com.golddesk.mobile.chart.PinePlotLine
import com.golddesk.mobile.chart.SeriesCache
import com.golddesk.mobile.chart.SubChart
import com.golddesk.mobile.chart.VolumePlacement
import com.golddesk.mobile.chart.macd
import com.golddesk.mobile.chart.rsi
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreSpec
import java.util.Locale
import kotlin.math.abs
import kotlin.math.sin

/**
 * The price chart on made-up candles, with volume, RSI and MACD to place on it
 * and a stop to miss. The line at the foot says what the chart's own gestures
 * have changed, so a box that also moved the chart gives itself away.
 */
@Composable
internal fun ChartGallery(script: Boolean, handles: String?) {
    var last by remember { mutableStateOf("nothing yet") }
    val model = remember {
        ChartModel(900).apply {
            symbol = "XAUUSD"
            spec = CoreSpec("XAUUSD", digits = 2, point = 0.01, tickSize = 0.01, tickValue = 0.74, volumeMin = 0.01, volumeStep = 0.01, referencePrice = 2_350.0)
            fun mid(i: Int) = 2_350.0 + 9 * sin(i / 9.0) + 4 * sin(i / 3.1)
            val bars = (0 until 400).map { i ->
                val o = mid(i); val c = mid(i + 1)
                CoreBar(1_790_000_100L + i * 900L, o, maxOf(o, c) + 1.2, minOf(o, c) - 1.2, c, 400.0 + 300 * abs(sin(i / 5.0)))
            }
            setBars(bars)
            subCharts = SubChart.parse("rsi:14,macd:14")
            volumePlacement = VolumePlacement.BOTTOM
            positions = listOf(CorePosition(1, "XAUUSD", "buy", 0.04, 2_352.0, 2_346.0, 2_361.0, profit = 12.0))
            // Worked out here, so a build without the engine draws them too.
            installStudies(series, series.version, SeriesCache().apply {
                get("rsi:14", series.version) { rsi(series.closes, series.size, 14) }
                getTriple("macd", series.version) { macd(series.closes, series.size) }
            })
            selectedBox = handles
            if (script) pineOverlays = listOf(PineChartOverlay("My script", overlay = false,
                plots = listOf(PinePlotLine("line", null, 1.6f, "line", false, bars.mapIndexed { i, b -> b.time to 50 + 40 * sin(i / 7.0) })),
                hlines = listOf(PineHLine(50.0, "Middle", null))))
        }
    }
    Column(Modifier.fillMaxSize()) {
        ChartCanvas(
            model = model, modifier = Modifier.weight(1f).fillMaxWidth(),
            onDrawingChanged = {}, onDrawingCreated = {}, onNeedOlder = {},
            onTradeLineDragged = { line, price -> last = "${line.role} to $price" },
            onQuickMenu = { last = "quick menu" },
            onStudyBox = { id, box ->
                if (id == ChartBoxStore.DOCKED_VOLUME) model.volumeBox = box
                else model.studyBoxes = if (box == null) model.studyBoxes - id else model.studyBoxes + (id to box)
                last = "$id ${box?.words() ?: "put back"}"
            },
            onStudyOff = { id ->
                if (id == ChartBoxStore.DOCKED_VOLUME) model.volumePlacement = VolumePlacement.OFF
                else if (id == ChartBoxStore.PINE) model.pineOverlays = emptyList()
                else { model.subCharts = model.subCharts.filterNot { it.kind == id }; model.studyBoxes = model.studyBoxes - id }
                last = "$id off"
            },
        )
        @Suppress("UNUSED_VARIABLE") val drawn = model.version
        Text(String.format(Locale.UK, "bar %.1f · %.1f bars · %s · last: %s", model.state.firstVisible, model.state.barsVisible, model.pendingEdit?.let { "LEVEL MOVED" } ?: "levels not moved", last),
            style = androidx.compose.material3.MaterialTheme.typography.bodySmall)
    }
}
