package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.util.Calendar
import java.util.Locale
import java.util.TimeZone
import kotlin.math.abs

private const val HM_MINUS = "\u2212"

data class HeatmapQuoteItem(
    val symbol: String,
    val label: String,
    val changePct: Double,
    val spreadText: String,
)

data class CurrencyStrengthItem(
    val currency: String,
    val score: Double,
    val pairs: Int,
)

object MarketHeatmapMath {
    private val KNOWN = setOf("XAU", "XAG", "BTC", "USD", "EUR", "GBP", "JPY", "AUD", "CAD", "CHF", "NZD")

    fun currencyStrength(items: List<HeatmapQuoteItem>): List<CurrencyStrengthItem> {
        val sum = LinkedHashMap<String, Double>()
        val cnt = LinkedHashMap<String, Int>()
        fun add(c: String, v: Double) {
            sum[c] = (sum[c] ?: 0.0) + v
            cnt[c] = (cnt[c] ?: 0) + 1
        }
        for (q in items) {
            val clean = q.symbol.uppercase(Locale.ROOT).filter { it in 'A'..'Z' }
            if (clean.length < 6) continue
            val base = clean.substring(0, 3)
            val term = clean.substring(3, 6)
            if (base in KNOWN && term in KNOWN) {
                add(base, q.changePct)
                add(term, -q.changePct)
            }
        }
        return sum.map { (c, total) ->
            val n = cnt[c] ?: 1
            CurrencyStrengthItem(c, total / n, n)
        }.sortedByDescending { it.score }
    }
}

/**
 * Calm, cool-ink Market Tile Heatmap + Currency & Asset Strength panel for MarketsScreen.
 */
@Composable
fun MarketHeatmapPanel(
    items: List<HeatmapQuoteItem>,
    onSelectSymbol: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val maxAbs = remember(items) { items.maxOfOrNull { abs(it.changePct) }?.coerceAtLeast(0.25) ?: 0.25 }
    val strength = remember(items) { MarketHeatmapMath.currencyStrength(items) }

    Column(modifier = modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Surface(
            modifier = Modifier.fillMaxWidth(),
            color = MaterialTheme.colorScheme.surfaceContainerLow,
            shape = RoundedCornerShape(Radius.card),
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        ) {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("Market heatmap", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Text("Tap any tile to open its chart", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Text("${items.size} markets", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }

                items.chunked(3).forEach { rowItems ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        rowItems.forEach { q ->
                            val pos = q.changePct > 1e-4
                            val neg = q.changePct < -1e-4
                            val alpha = (0.14f + 0.30f * (abs(q.changePct) / maxAbs).toFloat()).coerceIn(0.14f, 0.44f)
                            val bg = when {
                                pos -> ProfitGreen.copy(alpha = alpha)
                                neg -> LossRed.copy(alpha = alpha)
                                else -> MaterialTheme.colorScheme.surfaceContainerHigh
                            }
                            val fg = when {
                                pos -> ProfitGreen
                                neg -> LossRed
                                else -> MaterialTheme.colorScheme.onSurface
                            }
                            Surface(
                                modifier = Modifier
                                    .weight(1f)
                                    .clip(RoundedCornerShape(Radius.control))
                                    .clickable { onSelectSymbol(q.symbol) },
                                color = bg,
                                shape = RoundedCornerShape(Radius.control),
                                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                            ) {
                                Column(Modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                        Text(q.symbol, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                        Text(q.spreadText, fontSize = 9.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                    Text(
                                        when {
                                            pos -> String.format(Locale.UK, "▲ +%.2f%%", q.changePct)
                                            neg -> String.format(Locale.UK, "▼ $HM_MINUS%.2f%%", abs(q.changePct))
                                            else -> "0.00%"
                                        },
                                        style = MaterialTheme.typography.labelMedium,
                                        fontWeight = FontWeight.SemiBold,
                                        color = fg,
                                        maxLines = 1,
                                    )
                                    Text(q.label, fontSize = 9.sp, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                            }
                        }
                        repeat(3 - rowItems.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
            }
        }

        if (strength.size >= 2) {
            val peak = strength.maxOf { abs(it.score) }.coerceAtLeast(0.1)
            Surface(
                modifier = Modifier.fillMaxWidth(),
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                shape = RoundedCornerShape(Radius.card),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
            ) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Currency & asset strength", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    strength.forEach { s ->
                        val pos = s.score >= 0.0
                        val tint = if (pos) ProfitGreen else LossRed
                        val frac = (abs(s.score) / peak).toFloat().coerceIn(0.05f, 1f)
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(s.currency, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, modifier = Modifier.width(38.dp))
                            Box(
                                modifier = Modifier
                                    .weight(1f)
                                    .height(8.dp)
                                    .clip(RoundedCornerShape(4.dp))
                                    .background(MaterialTheme.colorScheme.surfaceContainerHigh),
                            ) {
                                Box(Modifier.fillMaxWidth(frac).fillMaxHeight().clip(RoundedCornerShape(4.dp)).background(tint))
                            }
                            Text(
                                when {
                                    s.score > 1e-4 -> String.format(Locale.UK, "▲ +%.2f%%", s.score)
                                    s.score < -1e-4 -> String.format(Locale.UK, "▼ $HM_MINUS%.2f%%", abs(s.score))
                                    else -> "0.00%"
                                },
                                style = MaterialTheme.typography.labelSmall,
                                fontWeight = FontWeight.SemiBold,
                                color = tint,
                                textAlign = TextAlign.End,
                                modifier = Modifier.width(64.dp),
                            )
                        }
                    }
                }
            }
        }
    }
}

/**
 * 2D Weekday × 3-Hour UTC Block P&L Heatmap for JournalAnalyticsPanel.
 */
@Composable
fun SessionHourHeatmapCard(
    rows: List<LedgerRow>,
    currency: String,
    modifier: Modifier = Modifier,
    scopeLabel: String? = null,
) {
    if (rows.isEmpty()) return
    val days = listOf(
        Calendar.MONDAY to "Mon",
        Calendar.TUESDAY to "Tue",
        Calendar.WEDNESDAY to "Wed",
        Calendar.THURSDAY to "Thu",
        Calendar.FRIDAY to "Fri",
    )
    val blocks = listOf(0, 3, 6, 9, 12, 15, 18, 21)

    val (grid, maxAbs) = remember(rows) {
        val cal = Calendar.getInstance(TimeZone.getTimeZone("UTC"))
        val map = HashMap<Pair<Int, Int>, Pair<Double, Int>>()
        var peak = 1.0
        for (r in rows) {
            cal.timeInMillis = if (r.openMs > 0L) r.openMs else r.closeMs
            val dow = cal.get(Calendar.DAY_OF_WEEK)
            val blk = (cal.get(Calendar.HOUR_OF_DAY) / 3) * 3
            val key = dow to blk
            val cur = map[key] ?: (0.0 to 0)
            val next = (cur.first + r.net) to (cur.second + 1)
            map[key] = next
            if (abs(next.first) > peak) peak = abs(next.first)
        }
        map to peak
    }

    val sym = when (currency.uppercase(Locale.ROOT)) {
        "USD" -> "$"
        "GBP" -> "£"
        "EUR" -> "€"
        else -> ""
    }

    Surface(
        modifier = modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = RoundedCornerShape(Radius.card),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Hour-of-day heatmap (UTC)", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            Text(
                if (scopeLabel != null) "$scopeLabel · net result across weekday and 3-hour UTC entry windows"
                else "Net result across weekday and 3-hour UTC entry windows",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )

            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                Spacer(Modifier.width(30.dp))
                blocks.forEach { h ->
                    Text(String.format(Locale.UK, "%02dh", h), modifier = Modifier.weight(1f), textAlign = TextAlign.Center, fontSize = 9.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            days.forEach { (dow, label) ->
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(label, modifier = Modifier.width(30.dp), fontSize = 10.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    blocks.forEach { h ->
                        val cell = grid[dow to h]
                        val net = cell?.first ?: 0.0
                        val alpha = if (cell != null) (0.16f + 0.34f * (abs(net) / maxAbs).toFloat()).coerceIn(0.16f, 0.50f) else 0f
                        val bg = when {
                            cell == null -> MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.25f)
                            net > 1e-6 -> ProfitGreen.copy(alpha = alpha)
                            net < -1e-6 -> LossRed.copy(alpha = alpha)
                            else -> MaterialTheme.colorScheme.surfaceContainerHigh
                        }
                        val txt = if (cell == null) "" else {
                            val sign = if (net >= 0) "+" else HM_MINUS
                            val a = abs(net)
                            if (a >= 100.0) "$sign$sym${a.toInt()}" else String.format(Locale.UK, "%s%s%.0f", sign, sym, a)
                        }
                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .height(26.dp)
                                .clip(RoundedCornerShape(4.dp))
                                .background(bg),
                            contentAlignment = Alignment.Center,
                        ) {
                            if (cell != null) {
                                Text(
                                    txt,
                                    fontSize = 8.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    color = if (net >= 0) ProfitGreen else LossRed,
                                    maxLines = 1,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}
