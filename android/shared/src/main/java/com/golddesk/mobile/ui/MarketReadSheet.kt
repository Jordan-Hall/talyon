package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.MarketReading
import kotlinx.coroutines.CancellationException

/**
 * The market reader: what the engine sees on this chart now, one plain line
 * per thing (direction, stops resting above and below, the session range,
 * the last four-hour candle, a sweep, a shape forming). It describes what is
 * there; it never says where price will go.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun MarketReadSheet(session: CoreSession, symbol: String, timeframe: String, label: String,
                             marked: Boolean = false, onMark: (List<com.golddesk.mobile.chart.ChartMark>?) -> Unit = {}, onDismiss: () -> Unit) {
    var reading by remember(symbol, timeframe) { mutableStateOf<MarketReading?>(null) }
    var failed by remember(symbol, timeframe) { mutableStateOf<String?>(null) }
    LaunchedEffect(symbol, timeframe) {
        try { reading = session.client.marketRead(symbol, timeframe); failed = null }
        catch (e: CancellationException) { throw e }
        catch (e: Exception) { failed = "The reader works on M1 to D1 charts with enough candles loaded. Try again in a moment." }
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl).testTag("market-read"),
            verticalArrangement = Arrangement.spacedBy(Space.m)) {
            Text("What ${marketName(label)} $timeframe is showing", style = MaterialTheme.typography.headlineSmall)
            val r = reading
            when {
                failed != null -> Hint(failed!!)
                r == null -> Hint("Reading the chart\u2026")
                r.notes.isEmpty() -> Hint("Not enough candles yet to say anything useful.")
                else -> {
                    for (n in r.notes) Column(verticalArrangement = Arrangement.spacedBy(2.dpSpace())) {
                        Text(MarketReading.heading(n.kind), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                        Text(n.text, style = MaterialTheme.typography.bodyLarge)
                        if (n.watch.isNotBlank()) Text("What traders watch for: " + n.watch, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    val marks = MarketReadWords.marks(r)
                    if (marks.isNotEmpty()) SwitchLine("Mark these on the chart", "A dotted line at each price named above, until you switch it off or change market or timeframe.", marked) { on ->
                        onMark(if (on) marks else null)
                    }
                    // The disclaimer is part of the reading, set apart so it is not skimmed past.
                    androidx.compose.material3.Surface(color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f), shape = androidx.compose.foundation.shape.RoundedCornerShape(10.dpSpace()), modifier = Modifier.fillMaxWidth()) {
                        Text(r.caution, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(Space.m))
                    }
                }
            }
        }
    }
}

internal object MarketReadWords {
    /** The prices the reader named, each with its note's heading, nearest-first duplicates dropped. */
    fun marks(r: MarketReading): List<com.golddesk.mobile.chart.ChartMark> =
        r.notes.flatMap { n -> n.levels.filter { it > 0 }.map { com.golddesk.mobile.chart.ChartMark(MarketReading.heading(n.kind), it, partial = false) } }
            .distinctBy { it.price }
}

private fun Int.dpSpace() = androidx.compose.ui.unit.Dp(this.toFloat())
