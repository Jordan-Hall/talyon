package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.util.Calendar
import java.util.Locale
import java.util.TimeZone
import kotlin.math.abs

private const val J_MINUS = "\u2212"

/**
 * Pure read-only journal analytics engine over closed [LedgerRow]s:
 *   - Cumulative equity curve points
 *   - Monthly Calendar P&L grid
 *   - Trading session breakdown (Asia, London, Overlap, New York)
 *   - Weekday & market attribution
 *   - Plain-English takeaway summary
 */
object JournalAnalytics {

    data class Summary(
        val trades: Int,
        val wins: Int,
        val losses: Int,
        val breakeven: Int,
        val netPnl: Double,
        val grossWin: Double,
        val grossLoss: Double,
        val profitFactor: Double,
        val winRatePct: Double,
        val avgWin: Double,
        val avgLoss: Double,
        val payoffRatio: Double,
        val expectancy: Double,
        val maxDrawdown: Double,
        val maxWinStreak: Int,
        val maxLossStreak: Int,
        val currentStreak: Int,
        val equityCurve: List<Double> = emptyList(),
    )

    data class BucketStats(
        val key: String,
        val label: String,
        val trades: Int,
        val wins: Int,
        val netPnl: Double,
    ) {
        val winRatePct: Double get() = if (trades > 0) wins * 100.0 / trades else 0.0
    }

    data class DayBucket(
        val year: Int,
        val month: Int,
        val dayOfMonth: Int,
        val trades: Int,
        val wins: Int,
        val netPnl: Double,
        val rows: List<LedgerRow>,
    )

    fun summarize(rows: List<LedgerRow>): Summary {
        if (rows.isEmpty()) {
            return Summary(0, 0, 0, 0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0, 0, 0, emptyList())
        }
        val chrono = rows.sortedBy { it.closeMs }
        var wins = 0
        var losses = 0
        var be = 0
        var grossWin = 0.0
        var grossLoss = 0.0
        var equity = 0.0
        var peak = 0.0
        var maxDd = 0.0
        var winStreak = 0
        var lossStreak = 0
        var maxWinStreak = 0
        var maxLossStreak = 0
        val curve = ArrayList<Double>(chrono.size + 1).apply { add(0.0) }

        for (r in chrono) {
            val n = r.net
            when {
                n > 1e-6 -> {
                    wins++
                    grossWin += n
                    winStreak++
                    lossStreak = 0
                    if (winStreak > maxWinStreak) maxWinStreak = winStreak
                }
                n < -1e-6 -> {
                    losses++
                    grossLoss += -n
                    lossStreak++
                    winStreak = 0
                    if (lossStreak > maxLossStreak) maxLossStreak = lossStreak
                }
                else -> {
                    be++
                    winStreak = 0
                    lossStreak = 0
                }
            }
            equity += n
            curve += equity
            if (equity > peak) peak = equity
            val dd = peak - equity
            if (dd > maxDd) maxDd = dd
        }
        val total = chrono.size
        val net = grossWin - grossLoss
        val pf = if (grossLoss > 0) grossWin / grossLoss else if (grossWin > 0) 99.9 else 0.0
        val winRate = wins * 100.0 / total
        val avgWin = if (wins > 0) grossWin / wins else 0.0
        val avgLoss = if (losses > 0) grossLoss / losses else 0.0
        val payoff = if (avgLoss > 0) avgWin / avgLoss else if (avgWin > 0) 99.9 else 0.0
        val expectancy = net / total
        val currentStreak = if (winStreak > 0) winStreak else -lossStreak

        return Summary(
            trades = total,
            wins = wins,
            losses = losses,
            breakeven = be,
            netPnl = net,
            grossWin = grossWin,
            grossLoss = grossLoss,
            profitFactor = pf,
            winRatePct = winRate,
            avgWin = avgWin,
            avgLoss = avgLoss,
            payoffRatio = payoff,
            expectancy = expectancy,
            maxDrawdown = maxDd,
            maxWinStreak = maxWinStreak,
            maxLossStreak = maxLossStreak,
            currentStreak = currentStreak,
            equityCurve = curve,
        )
    }

    fun bySession(rows: List<LedgerRow>): List<BucketStats> {
        val utc = TimeZone.getTimeZone("UTC")
        val cal = Calendar.getInstance(utc)
        val defs = listOf(
            // Each trade lands in exactly one session, so the rows add up to net P&L.
            Triple("asia", "Asia (00:00–07:00 UTC)") { m: Int -> m in 0 until 420 },
            Triple("london", "London (07:00–13:00 UTC)") { m: Int -> m in 420 until 780 },
            Triple("overlap", "London / NY overlap (13:00–16:30)") { m: Int -> m in 780 until 990 },
            Triple("ny", "New York (16:30–21:00 UTC)") { m: Int -> m in 990 until 1260 },
            Triple("after", "Late / rollover (21:00–00:00)") { m: Int -> m >= 1260 },
        )
        return defs.map { (key, label, pred) ->
            val matched = rows.filter { r ->
                val ts = if (r.openMs > 0L) r.openMs else r.closeMs
                cal.timeInMillis = ts
                val mins = cal.get(Calendar.HOUR_OF_DAY) * 60 + cal.get(Calendar.MINUTE)
                pred(mins)
            }
            BucketStats(key, label, matched.size, matched.count { it.net > 1e-6 }, matched.sumOf { it.net })
        }.filter { it.trades > 0 }
    }

    fun byWeekday(rows: List<LedgerRow>, zone: TimeZone = TimeZone.getTimeZone("UTC")): List<BucketStats> {
        val cal = Calendar.getInstance(zone)
        val days = listOf(
            Calendar.MONDAY to "Mon",
            Calendar.TUESDAY to "Tue",
            Calendar.WEDNESDAY to "Wed",
            Calendar.THURSDAY to "Thu",
            Calendar.FRIDAY to "Fri",
            Calendar.SATURDAY to "Sat",
            Calendar.SUNDAY to "Sun",
        )
        val grouped = rows.groupBy { r ->
            cal.timeInMillis = r.closeMs
            cal.get(Calendar.DAY_OF_WEEK)
        }
        return days.mapNotNull { (dow, label) ->
            val list = grouped[dow].orEmpty()
            if (list.isEmpty() && (dow == Calendar.SATURDAY || dow == Calendar.SUNDAY)) return@mapNotNull null
            BucketStats(label.lowercase(Locale.ROOT), label, list.size, list.count { it.net > 1e-6 }, list.sumOf { it.net })
        }
    }

    fun bySymbol(rows: List<LedgerRow>): List<BucketStats> =
        rows.groupBy { it.symbol.ifBlank { "Other" } }
            .map { (sym, list) ->
                BucketStats(sym, sym, list.size, list.count { it.net > 1e-6 }, list.sumOf { it.net })
            }
            .sortedByDescending { it.netPnl }

    fun byDay(rows: List<LedgerRow>, zone: TimeZone = TimeZone.getTimeZone("UTC")): Map<Triple<Int, Int, Int>, DayBucket> {
        val cal = Calendar.getInstance(zone)
        return rows.groupBy { r ->
            cal.timeInMillis = r.closeMs
            Triple(cal.get(Calendar.YEAR), cal.get(Calendar.MONTH), cal.get(Calendar.DAY_OF_MONTH))
        }.mapValues { (k, list) ->
            DayBucket(k.first, k.second, k.third, list.size, list.count { it.net > 1e-6 }, list.sumOf { it.net }, list)
        }
    }

    /** Plain-English takeaway sentence built from session & weekday performance. */
    fun takeaway(sessions: List<BucketStats>, weekdays: List<BucketStats>, currency: String): String? {
        val bestSession = sessions.filter { it.trades >= 2 }.maxByOrNull { it.netPnl }?.takeIf { it.netPnl > 0 }
        val worstDay = weekdays.filter { it.trades >= 2 }.minByOrNull { it.netPnl }?.takeIf { it.netPnl < 0 }
        val parts = ArrayList<String>()
        bestSession?.let {
            parts += "Strongest session: ${it.label.substringBefore(" (")} (${signedMoney(it.netPnl, currency)}, ${String.format(Locale.UK, "%.0f%%", it.winRatePct)} won)"
        }
        worstDay?.let {
            parts += "Most losses on ${it.label} (${signedMoney(it.netPnl, currency)})"
        }
        return parts.takeIf { it.isNotEmpty() }?.joinToString(" · ")
    }
}

/**
 * Calm, visual-first Performance & Calendar panel for HistoryScreen:
 *   - Hero cumulative P&L equity curve + key stats
 *   - Plain-English takeaway line
 *   - Monthly Calendar P&L grid (tap any day to inspect its trades)
 *   - Session, weekday & market breakdowns
 */
@Composable
fun JournalAnalyticsPanel(
    rows: List<LedgerRow>,
    currency: String,
    serverZone: TimeZone,
    onSelectRow: (LedgerRow) -> Unit = {},
    multiDayRows: List<LedgerRow> = rows,
    multiDayScopeLabel: String? = null,
) {
    val spanRows = if (multiDayRows.isNotEmpty()) multiDayRows else rows
    val summary = remember(rows) { JournalAnalytics.summarize(rows) }
    val sessions = remember(rows) { JournalAnalytics.bySession(rows) }
    val weekdays = remember(spanRows, serverZone) { JournalAnalytics.byWeekday(spanRows, serverZone) }
    val symbols = remember(rows) { JournalAnalytics.bySymbol(rows) }
    val dayMap = remember(spanRows, serverZone) { JournalAnalytics.byDay(spanRows, serverZone) }
    val takeaway = remember(sessions, weekdays, currency) { JournalAnalytics.takeaway(sessions, weekdays, currency) }

    val initialCal = remember(spanRows, serverZone) {
        Calendar.getInstance(serverZone).apply {
            val latest = spanRows.maxOfOrNull { it.closeMs }
            if (latest != null && latest > 0L) timeInMillis = latest
        }
    }
    var viewYear by remember(initialCal) { mutableIntStateOf(initialCal.get(Calendar.YEAR)) }
    var viewMonth by remember(initialCal) { mutableIntStateOf(initialCal.get(Calendar.MONTH)) }
    var selectedDay by remember { mutableStateOf<JournalAnalytics.DayBucket?>(null) }

    if (rows.isEmpty() && spanRows.isEmpty()) {
        Surface(
            modifier = Modifier.fillMaxWidth(),
            color = MaterialTheme.colorScheme.surfaceContainerLow,
            shape = RoundedCornerShape(Radius.card),
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        ) {
            Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("No closed trades in this range", style = MaterialTheme.typography.titleMedium)
                Text(
                    "Choose Week, Month, or Year above to view your equity curve, daily calendar, and session results.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        return
    }

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        // 1. Hero Scorecard + Cumulative Equity Curve (strictly for the selected top period)
        if (rows.isNotEmpty()) {
            ScorecardWithCurve(summary, takeaway, currency)
        } else {
            Surface(
                modifier = Modifier.fillMaxWidth(),
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                shape = RoundedCornerShape(Radius.card),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
            ) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("No closed trades today yet", style = MaterialTheme.typography.titleSmall)
                    Text(
                        "Your 30-day calendar, hour-of-day heatmap, and weekday breakdown are shown below.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }

        // 2. Monthly Calendar P&L Grid (uses full multi-day span even when Today is selected)
        CalendarPnlCard(
            year = viewYear,
            month = viewMonth,
            dayMap = dayMap,
            currency = currency,
            selectedDay = selectedDay,
            scopeLabel = multiDayScopeLabel,
            onPrevMonth = {
                if (viewMonth == Calendar.JANUARY) { viewMonth = Calendar.DECEMBER; viewYear-- } else viewMonth--
                selectedDay = null
            },
            onNextMonth = {
                if (viewMonth == Calendar.DECEMBER) { viewMonth = Calendar.JANUARY; viewYear++ } else viewMonth++
                selectedDay = null
            },
            onSelectDay = { selectedDay = if (selectedDay == it) null else it },
        )

        selectedDay?.let { bucket ->
            Surface(
                modifier = Modifier.fillMaxWidth(),
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                shape = RoundedCornerShape(Radius.card),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
            ) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    val monthName = monthLabel(bucket.month)
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text("${bucket.dayOfMonth} $monthName ${bucket.year} · ${bucket.trades} trades", style = MaterialTheme.typography.titleSmall)
                        Text(
                            signedArrowMoney(bucket.netPnl, currency),
                            style = MaterialTheme.typography.titleSmall,
                            color = moneyColor(bucket.netPnl),
                        )
                    }
                    HorizontalDivider()
                    bucket.rows.forEach { r ->
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(Radius.chip))
                                .clickable { onSelectRow(r) }
                                .padding(vertical = 8.dp, horizontal = 4.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                "${r.symbol} · ${if (r.side.equals("buy", true)) "▲ Buy" else "▼ Sell"} ${String.format(Locale.UK, "%.2f", r.lots)}",
                                style = MaterialTheme.typography.bodySmall,
                            )
                            Text(
                                signedArrowMoney(r.net, currency),
                                style = MaterialTheme.typography.labelMedium,
                                color = moneyColor(r.net),
                            )
                        }
                    }
                }
            }
        }

        // 3. 2D Hour-of-Day Heatmap + Session, Weekday & Market Attribution
        SessionHourHeatmapCard(rows = spanRows, currency = currency, scopeLabel = multiDayScopeLabel)
        if (sessions.isNotEmpty()) {
            BreakdownCard("By trading session", "Grouped by UTC entry time", sessions, currency)
        }
        if (weekdays.isNotEmpty()) {
            val wdSub = if (multiDayScopeLabel != null) "$multiDayScopeLabel · net result and win rate by closing day" else "Net result and win rate by closing day"
            BreakdownCard("By day of week", wdSub, weekdays, currency)
        }
        if (symbols.isNotEmpty()) {
            BreakdownCard("By market", "Best and worst markets in this range", symbols.take(10), currency)
        }
    }
}

@Composable
private fun ScorecardWithCurve(s: JournalAnalytics.Summary, takeaway: String?, currency: String) {
    val lineTint = if (s.netPnl >= 0) ProfitGreen else LossRed
    val gridColor = MaterialTheme.colorScheme.outline

    Surface(
        modifier = Modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = RoundedCornerShape(Radius.card),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.Bottom) {
                Column {
                    Text("Net result", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(
                        signedArrowMoney(s.netPnl, currency),
                        style = MaterialTheme.typography.headlineSmall,
                        fontWeight = FontWeight.SemiBold,
                        color = moneyColor(s.netPnl),
                    )
                }
                Surface(shape = RoundedCornerShape(Radius.chip), color = MaterialTheme.colorScheme.surfaceContainerHigh) {
                    Text(
                        "${s.trades} trades · ${s.wins} won / ${s.losses} lost",
                        style = MaterialTheme.typography.labelSmall,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                    )
                }
            }

            // Cumulative equity curve sparkline
            if (s.equityCurve.size >= 2) {
                Canvas(modifier = Modifier.fillMaxWidth().height(84.dp)) {
                    val pts = s.equityCurve
                    val minV = minOf(0.0, pts.min())
                    val maxV = maxOf(0.0, pts.max())
                    val span = (maxV - minV).takeIf { it > 1e-6 } ?: 1.0
                    val w = size.width
                    val h = size.height
                    val padY = 6f
                    val drawH = h - padY * 2

                    fun yOf(v: Double): Float = padY + drawH * (1.0 - (v - minV) / span).toFloat()

                    val zeroY = yOf(0.0)
                    drawLine(
                        color = gridColor.copy(alpha = 0.55f),
                        start = Offset(0f, zeroY),
                        end = Offset(w, zeroY),
                        strokeWidth = 1.5f,
                        pathEffect = PathEffect.dashPathEffect(floatArrayOf(6f, 6f)),
                    )

                    val stroke = Path()
                    val fill = Path()
                    pts.forEachIndexed { i, v ->
                        val x = if (pts.size == 1) 0f else w * i.toFloat() / (pts.size - 1).toFloat()
                        val y = yOf(v)
                        if (i == 0) {
                            stroke.moveTo(x, y)
                            fill.moveTo(x, zeroY)
                            fill.lineTo(x, y)
                        } else {
                            stroke.lineTo(x, y)
                            fill.lineTo(x, y)
                        }
                    }
                    fill.lineTo(w, zeroY)
                    fill.close()

                    drawPath(
                        path = fill,
                        brush = Brush.verticalGradient(listOf(lineTint.copy(alpha = 0.24f), Color.Transparent)),
                    )
                    drawPath(
                        path = stroke,
                        color = lineTint,
                        style = Stroke(width = 2.5.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round),
                    )
                    drawCircle(color = lineTint, radius = 4.dp.toPx(), center = Offset(w, yOf(pts.last())))
                }
            }

            takeaway?.let { note ->
                Surface(
                    shape = RoundedCornerShape(Radius.control),
                    color = MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.7f),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        note,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurface,
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp),
                    )
                }
            }

            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                MetricTile("Profit factor", String.format(Locale.UK, "%.2f", s.profitFactor), if (s.profitFactor >= 1.2) ProfitGreen else if (s.profitFactor < 1.0) LossRed else MaterialTheme.colorScheme.onSurface, Modifier.weight(1f))
                MetricTile("Win rate", String.format(Locale.UK, "%.1f%%", s.winRatePct), MaterialTheme.colorScheme.onSurface, Modifier.weight(1f))
                MetricTile("Average trade", signedMoney(s.expectancy, currency), moneyColor(s.expectancy), Modifier.weight(1f))
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                MetricTile("Avg win / loss", "${String.format(Locale.UK, "%.2f", s.payoffRatio)}x", MaterialTheme.colorScheme.onSurface, Modifier.weight(1f))
                MetricTile("Max drawdown", "$J_MINUS${moneyAbs(s.maxDrawdown, currency)}", LossRed, Modifier.weight(1f))
                MetricTile("Streaks", "${s.maxWinStreak}W / ${s.maxLossStreak}L", MaterialTheme.colorScheme.onSurface, Modifier.weight(1f))
            }
        }
    }
}

@Composable
private fun MetricTile(label: String, value: String, valueColor: Color, modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(Radius.control))
            .background(MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.65f))
            .padding(horizontal = 10.dp, vertical = 8.dp),
    ) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Spacer(Modifier.height(2.dp))
        Text(value, style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold, color = valueColor, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun CalendarPnlCard(
    year: Int,
    month: Int,
    dayMap: Map<Triple<Int, Int, Int>, JournalAnalytics.DayBucket>,
    currency: String,
    selectedDay: JournalAnalytics.DayBucket?,
    scopeLabel: String? = null,
    onPrevMonth: () -> Unit,
    onNextMonth: () -> Unit,
    onSelectDay: (JournalAnalytics.DayBucket) -> Unit,
) {
    val cal = remember(year, month) {
        Calendar.getInstance(TimeZone.getTimeZone("UTC")).apply {
            set(Calendar.YEAR, year); set(Calendar.MONTH, month); set(Calendar.DAY_OF_MONTH, 1)
        }
    }
    val daysInMonth = cal.getActualMaximum(Calendar.DAY_OF_MONTH)
    val firstOffset = (cal.get(Calendar.DAY_OF_WEEK) + 5) % 7
    val monthBuckets = (1..daysInMonth).mapNotNull { d -> dayMap[Triple(year, month, d)] }
    val monthNet = monthBuckets.sumOf { it.netPnl }
    val winDays = monthBuckets.count { it.netPnl > 1e-6 }
    val lossDays = monthBuckets.count { it.netPnl < -1e-6 }
    val maxAbsDay = monthBuckets.maxOfOrNull { abs(it.netPnl) }?.coerceAtLeast(1.0) ?: 1.0

    Surface(
        modifier = Modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = RoundedCornerShape(Radius.card),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = onPrevMonth) { Text("‹") }
                Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text("${monthLabel(month)} $year", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    Text(
                        "${signedArrowMoney(monthNet, currency)} · $winDays up / $lossDays down" + (if (scopeLabel != null) " · $scopeLabel" else ""),
                        style = MaterialTheme.typography.labelSmall,
                        color = moneyColor(monthNet),
                    )
                }
                TextButton(onClick = onNextMonth) { Text("›") }
            }

            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                listOf("M", "T", "W", "T", "F", "S", "S").forEach { d ->
                    Text(d, modifier = Modifier.weight(1f), textAlign = TextAlign.Center, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }

            val totalCells = firstOffset + daysInMonth
            val rowsCount = (totalCells + 6) / 7
            for (row in 0 until rowsCount) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    for (col in 0 until 7) {
                        val dayNum = row * 7 + col - firstOffset + 1
                        if (dayNum !in 1..daysInMonth) {
                            Spacer(Modifier.weight(1f).aspectRatio(1f))
                        } else {
                            val bucket = dayMap[Triple(year, month, dayNum)]
                            val isSelected = selectedDay?.year == year && selectedDay.month == month && selectedDay.dayOfMonth == dayNum
                            val bg = when {
                                bucket == null -> MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.22f)
                                bucket.netPnl > 1e-6 -> ProfitGreen.copy(alpha = (0.14f + 0.30f * (abs(bucket.netPnl) / maxAbsDay).toFloat()).coerceIn(0.14f, 0.44f))
                                bucket.netPnl < -1e-6 -> LossRed.copy(alpha = (0.14f + 0.30f * (abs(bucket.netPnl) / maxAbsDay).toFloat()).coerceIn(0.14f, 0.44f))
                                else -> MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.5f)
                            }
                            Box(
                                modifier = Modifier
                                    .weight(1f)
                                    .aspectRatio(1f)
                                    .clip(RoundedCornerShape(Radius.chip))
                                    .background(bg)
                                    .then(
                                        if (isSelected) Modifier.border(1.5.dp, MaterialTheme.colorScheme.primary, RoundedCornerShape(Radius.chip))
                                        else Modifier
                                    )
                                    .clickable(enabled = bucket != null) { bucket?.let(onSelectDay) }
                                    .padding(3.dp),
                            ) {
                                Text("$dayNum", fontSize = 9.sp, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.align(Alignment.TopStart))
                                if (bucket != null) {
                                    Column(modifier = Modifier.align(Alignment.BottomCenter), horizontalAlignment = Alignment.CenterHorizontally) {
                                        Text(
                                            compactPnl(bucket.netPnl),
                                            fontSize = 9.sp,
                                            fontWeight = FontWeight.Bold,
                                            maxLines = 1,
                                            color = moneyColor(bucket.netPnl),
                                        )
                                        Text("${bucket.trades}t", fontSize = 8.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun BreakdownCard(
    title: String,
    subtitle: String,
    buckets: List<JournalAnalytics.BucketStats>,
    currency: String,
) {
    val maxAbs = buckets.maxOfOrNull { abs(it.netPnl) }?.coerceAtLeast(1.0) ?: 1.0
    Surface(
        modifier = Modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = RoundedCornerShape(Radius.card),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Column {
                Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            buckets.forEach { b ->
                val tint = moneyColor(b.netPnl)
                val frac = (abs(b.netPnl) / maxAbs).toFloat().coerceIn(0.04f, 1f)
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(
                            "${b.label} · ${b.trades}t (${String.format(Locale.UK, "%.0f%%", b.winRatePct)} won)",
                            style = MaterialTheme.typography.bodySmall,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f),
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(
                            signedArrowMoney(b.netPnl, currency),
                            style = MaterialTheme.typography.labelMedium,
                            fontWeight = FontWeight.SemiBold,
                            color = tint,
                        )
                    }
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(6.dp)
                            .clip(RoundedCornerShape(3.dp))
                            .background(MaterialTheme.colorScheme.surfaceContainerHigh),
                    ) {
                        Box(
                            modifier = Modifier
                                .fillMaxWidth(frac)
                                .fillMaxHeight()
                                .clip(RoundedCornerShape(3.dp))
                                .background(tint.copy(alpha = 0.85f)),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun moneyColor(v: Double): Color = when {
    v > 1e-6 -> ProfitGreen
    v < -1e-6 -> LossRed
    else -> MaterialTheme.colorScheme.onSurface
}

private fun monthLabel(month: Int): String = when (month) {
    Calendar.JANUARY -> "January"
    Calendar.FEBRUARY -> "February"
    Calendar.MARCH -> "March"
    Calendar.APRIL -> "April"
    Calendar.MAY -> "May"
    Calendar.JUNE -> "June"
    Calendar.JULY -> "July"
    Calendar.AUGUST -> "August"
    Calendar.SEPTEMBER -> "September"
    Calendar.OCTOBER -> "October"
    Calendar.NOVEMBER -> "November"
    else -> "December"
}

private fun signedMoney(v: Double, currency: String): String = when {
    v > 1e-6 -> "+${moneyAbs(v, currency)}"
    v < -1e-6 -> "$J_MINUS${moneyAbs(abs(v), currency)}"
    else -> moneyAbs(0.0, currency)
}

private fun signedArrowMoney(v: Double, currency: String): String = when {
    v > 1e-6 -> "▲ +${moneyAbs(v, currency)}"
    v < -1e-6 -> "▼ $J_MINUS${moneyAbs(abs(v), currency)}"
    else -> moneyAbs(0.0, currency)
}

private fun moneyAbs(v: Double, currency: String): String {
    val sym = when (currency.uppercase(Locale.ROOT)) {
        "USD" -> "$"
        "GBP" -> "£"
        "EUR" -> "€"
        else -> ""
    }
    val suffix = if (sym.isEmpty() && currency.isNotBlank()) " $currency" else ""
    return "$sym${String.format(Locale.UK, "%,.2f", v)}$suffix"
}

private fun compactPnl(v: Double): String {
    val sign = if (v > 1e-6) "+" else if (v < -1e-6) J_MINUS else ""
    val a = abs(v)
    return when {
        a >= 1000.0 -> String.format(Locale.UK, "%s%.1fk", sign, a / 1000.0)
        a >= 100.0 -> String.format(Locale.UK, "%s%.0f", sign, a)
        else -> String.format(Locale.UK, "%s%.1f", sign, a)
    }
}
