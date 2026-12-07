package com.golddesk.mobile.orderflow

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.CrosshairLink
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.ui.LossRed
import com.golddesk.mobile.ui.ProfitGreen
import kotlinx.coroutines.CancellationException

/** What the sheet has to say: still working, or a result, or why there is none. */
private sealed interface InspectorState {
    data object Loading : InspectorState
    data class Done(val model: FootprintModel, val meta: OfMeta?, val whenSec: Long) : InspectorState
    data class Empty(val why: String) : InspectorState
}

/**
 * The footprint of one bar: price, sold × bought, delta, imbalances and stacks. The bar is the one under
 * the chart's crosshair, or the latest bar when there is no crosshair. Opens only from the order-flow
 * bar's "Footprint" button.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BarInspectorSheet(model: ChartModel, of: OrderFlowChart, onDismiss: () -> Unit) {
    // Read once, when the sheet opens: the bar does not move under the reader.
    val target = remember {
        val s = model.series
        val fromCrosshair = model.crosshair?.let { CrosshairLink.timeAt(model, it.first) }
        val t = fromCrosshair ?: if (s.size > 0) s.times[s.size - 1] else null
        t?.let { it to s.tfSeconds.coerceAtLeast(1) }
    }
    var state by remember { mutableStateOf<InspectorState>(InspectorState.Loading) }
    LaunchedEffect(target) {
        state = load(of, target)
    }
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 16.dp)) {
            when (val st = state) {
                InspectorState.Loading -> Text("Loading this bar…", style = MaterialTheme.typography.bodyMedium)
                is InspectorState.Empty -> Text(st.why, style = MaterialTheme.typography.bodyMedium)
                is InspectorState.Done -> Ladder(st.model, st.meta, st.whenSec)
            }
        }
    }
}

private suspend fun load(of: OrderFlowChart, target: Pair<Long, Long>?): InspectorState {
    val store = of.link?.store ?: return InspectorState.Empty("Order flow is not showing on this chart.")
    if (target == null) return InspectorState.Empty("There is no bar on the chart yet.")
    val (startSec, tfSec) = target
    val meta = store.latestMeta() ?: return InspectorState.Empty("Order flow is still connecting.")
    val bars = store.read { List(barCount) { bar(it) } }
    val inside = FootprintRequests.inChartBar(bars, startSec, tfSec)
    if (inside.isEmpty()) return InspectorState.Empty("No order flow was kept for this bar. Order flow covers only the last day or so.")
    return try {
        val request = if (inside.size == 1) {
            FootprintRequests.footprint(inside[0])
        } else {
            val merged = FootprintRequests.mergedBars(
                OrderFlowEngine.evaluate(FootprintRequests.merge(inside, tfSec * 1000, inside.maxOf { it.tick })),
            ) ?: return InspectorState.Empty("Order flow for this bar could not be worked out.")
            FootprintRequests.footprint(merged)
        }
        val tick = if (inside.size == 1) inside[0].tick else inside.maxOf { it.tick }
        val m = FootprintModel.parse(OrderFlowEngine.evaluate(request), meta, tick)
        if (m.isEmpty) InspectorState.Empty("Nothing traded in this bar.") else InspectorState.Done(m, meta, startSec)
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        InspectorState.Empty("Order flow for this bar is not available just now.")
    }
}

@Composable
private fun Ladder(m: FootprintModel, meta: OfMeta?, startSec: Long) {
    val summary = m.summary
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val mono = FontFamily.Monospace
    val whenText = remember(startSec) {
        java.text.SimpleDateFormat("d MMM HH:mm", java.util.Locale.UK).apply { timeZone = java.util.TimeZone.getTimeZone("UTC") }
            .format(java.util.Date(startSec * 1000)) + " UTC"
    }
    Text("Footprint · $whenText", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
    if (summary != null) {
        val unit = OrderFlowWords.unit(meta)
        Text(
            "Delta ${OrderFlowWords.delta(summary.delta, meta)} · Volume ${OrderFlowWords.amount(summary.volume, meta)}" + if (unit.isNotEmpty()) " $unit" else "",
            style = MaterialTheme.typography.bodyMedium,
        )
        summary.notes().forEach { Text("▲ $it", style = MaterialTheme.typography.labelMedium, color = muted) }
    }
    Text("Price · sold × bought · delta. Highest price first.", style = MaterialTheme.typography.labelSmall, color = muted, modifier = Modifier.padding(top = 4.dp, bottom = 4.dp))
    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 420.dp)) {
        items(m.cells) { c ->
            val tint = when (c.imbalance) {
                Imbalance.BUY -> ProfitGreen.copy(alpha = 0.22f)
                Imbalance.SELL -> LossRed.copy(alpha = 0.22f)
                null -> Color.Transparent
            }
            val mark = when (c.imbalance) {
                Imbalance.BUY -> "▲ buyers"
                Imbalance.SELL -> "▼ sellers"
                null -> ""
            } + (if (c.stacked) (if (c.imbalance == null) "" else " ") + "[stacked]" else "")
            Row(
                Modifier.fillMaxWidth().background(tint).padding(horizontal = 6.dp, vertical = 3.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                val weight = if (c.poc) FontWeight.Bold else FontWeight.Normal
                Text(
                    OrderFlowWords.price(Math.round(c.price * OrderFlowAlign.scale(meta?.pd ?: 0)), meta?.pd ?: 0, m.digits) +
                        " · ${OrderFlowWords.amount(c.sold, meta)} × ${OrderFlowWords.amount(c.bought, meta)} · ${OrderFlowWords.delta(c.delta, meta)}" +
                        if (c.poc) " · most traded" else "",
                    style = MaterialTheme.typography.bodySmall, fontFamily = mono, fontWeight = weight,
                )
                if (mark.isNotEmpty()) Text(mark, style = MaterialTheme.typography.labelSmall, fontWeight = weight)
            }
        }
    }
}
