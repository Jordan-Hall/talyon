package com.golddesk.mobile.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.widget.WatchRow
import com.golddesk.mobile.widget.WidgetData
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import java.util.Locale

/** A market the chart should show next: set by a tap elsewhere (Today's watchlist), read once by the chart. */
object ChartRequest {
    var symbol by mutableStateOf<String?>(null)
}

/** A watchlist row's numbers. */
internal data class MarketLine(val closes: List<Double>, val dayOpen: Double)

internal object WatchWords {
    /** Change since the day's open, in percent; null without an open or a price. */
    fun change(price: Double, dayOpen: Double): Double? = if (price > 0 && dayOpen > 0) (price - dayOpen) / dayOpen * 100 else null
    fun changeText(pct: Double?): String = pct?.let { (if (it > 0.0005) "+" else if (it < -0.0005) Glyph.MINUS else "") + String.format(Locale.UK, "%.2f%%", kotlin.math.abs(it)) } ?: "—"
}

/**
 * The markets you trade, one row each: name, the last two days as a line,
 * the price and today's change. Tapping a row opens it on the chart.
 */
@Composable
internal fun WatchlistCard(session: CoreSession?, symbols: List<String>, label: (String) -> String, onOpenChart: () -> Unit) {
    val shown = LocalPageShown.current
    var lines by remember(session, symbols) { mutableStateOf<Map<String, MarketLine>>(emptyMap()) }
    LaunchedEffect(session, symbols, shown) {
        val s = session ?: return@LaunchedEffect
        if (!shown) return@LaunchedEffect
        while (true) {
            val next = HashMap(lines)
            for (sym in symbols) {
                try {
                    val h1 = s.client.bars(sym, "H1", 48)
                    val d1 = s.client.bars(sym, "D1", 2)
                    next[sym] = MarketLine(h1.map { it.close }, d1.lastOrNull()?.open ?: 0.0)
                } catch (e: CancellationException) { throw e } catch (_: Exception) { }
            }
            lines = next
            com.golddesk.mobile.engine.visibleDelay(5 * 60_000L)
        }
    }
    val scheme = MaterialTheme.colorScheme
    // The same numbers the rows show, for the watchlist widget.
    val context = LocalContext.current
    val watchRows = symbols.map { sym ->
        val q = session?.quotes?.get(sym)
        WatchRow(sym, marketName(label(sym)), q?.bid ?: 0.0, q?.let { WatchWords.change(it.bid, lines[sym]?.dayOpen ?: 0.0) }, session?.state?.specs?.get(sym)?.digits ?: 2)
    }
    LaunchedEffect(watchRows) { if (session != null) WidgetData.publishWatch(context, watchRows) }
    WorkspaceCard {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Markets", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
            Text("Today", style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant)
        }
        if (session == null || symbols.isEmpty()) { Hint("Live prices for the markets you trade."); return@WorkspaceCard }
        symbols.forEachIndexed { i, sym ->
            if (i > 0) HorizontalDivider(color = scheme.outline.copy(alpha = 0.5f))
            val q = session.quotes[sym]
            val digits = session.state?.specs?.get(sym)?.digits ?: 2
            val line = lines[sym]
            val pct = q?.let { WatchWords.change(it.bid, line?.dayOpen ?: 0.0) }
            val tone = when { pct == null -> scheme.onSurfaceVariant; pct > 0 -> ProfitGreen; pct < 0 -> LossRed; else -> scheme.onSurfaceVariant }
            Row(Modifier.fillMaxWidth().heightIn(min = MinTap).clickable { ChartRequest.symbol = sym; onOpenChart() }.padding(vertical = 6.dp).testTag("watch-$sym")
                .semantics { contentDescription = "${marketName(label(sym))} ${q?.bid ?: ""} ${WatchWords.changeText(pct)} today" },
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                Column(Modifier.weight(1f)) {
                    Text(marketName(label(sym)), style = MaterialTheme.typography.titleSmall, maxLines = 1)
                    Text(sym, style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant, maxLines = 1)
                }
                Sparkline(line?.closes.orEmpty(), tone)
                Column(horizontalAlignment = Alignment.End) {
                    Text(q?.let { String.format(Locale.UK, "%,.${digits.coerceIn(0, 8)}f", it.bid) } ?: "—", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, maxLines = 1)
                    Text(WatchWords.changeText(pct), style = MaterialTheme.typography.labelMedium, color = tone, maxLines = 1)
                }
            }
        }
    }
}

/** The last closes as a small line, in the day's colour. */
@Composable
private fun Sparkline(closes: List<Double>, colour: androidx.compose.ui.graphics.Color) {
    Canvas(Modifier.size(width = 72.dp, height = 28.dp)) {
        if (closes.size < 2) return@Canvas
        val lo = closes.min(); val hi = closes.max(); val span = (hi - lo).takeIf { it > 0 } ?: 1.0
        val p = Path()
        closes.forEachIndexed { i, c ->
            val x = i * size.width / (closes.size - 1)
            val y = size.height - ((c - lo) / span).toFloat() * size.height
            if (i == 0) p.moveTo(x, y) else p.lineTo(x, y)
        }
        drawPath(p, colour, style = Stroke(1.6.dp.toPx()))
        val last = closes.last()
        drawCircle(colour, 2.5.dp.toPx(), Offset(size.width, size.height - ((last - lo) / span).toFloat() * size.height))
    }
}
