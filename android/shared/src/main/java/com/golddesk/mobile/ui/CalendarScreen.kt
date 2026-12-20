package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.clickable
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.material3.TextButton
import androidx.compose.ui.text.style.TextAlign
import com.golddesk.mobile.data.CalendarRange
import com.golddesk.mobile.data.CalendarReading
import com.golddesk.mobile.data.CalendarSpan
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import com.golddesk.mobile.data.CalendarView
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.NewsFilter
import kotlinx.coroutines.delay
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import kotlin.math.abs

/**
 * The macro calendar, read the way a desk reads it: before a print, what the
 * forecast says against the previous — what the market has already put in the
 * price. After it, the surprise — actual against forecast — because that, not
 * the number itself, is what moves the candle.
 *
 * This is the data behind the candles: not "NFP is Friday", but "NFP came in
 * 80k over forecast, and here is the candle that made".
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CalendarScreen(session: CoreSession, contentPadding: PaddingValues, onError: (Throwable) -> Unit) {
    var view by remember(session) { mutableStateOf(CalendarView()) }
    var loaded by remember(session) { mutableStateOf(false) }
    // Why the last read of the calendar failed, in words; null once one works.
    var loadError by remember(session) { mutableStateOf<String?>(null) }
    // Most of a calendar is noise on any given day; the filter is what makes
    // it readable. High is the one that stops trading.
    var importance by remember(session) { mutableStateOf("All") }
    // Day, week or month, and the day the span is drawn around.
    var span by remember(session) { mutableStateOf(CalendarSpan.Week) }
    var anchor by remember(session) { mutableStateOf(CalendarRange.today()) }
    val time = remember { SimpleDateFormat("EEE d MMM  HH:mm", Locale.UK).apply { timeZone = TimeZone.getTimeZone("UTC") } }

    LaunchedEffect(session) {
        while (true) {
            runCatching { session.client.calendar() }
                .onSuccess { view = it; loaded = true; loadError = null }
                .onFailure {
                    loadError = "Could not reach the engine for news: ${it.message ?: it.javaClass.simpleName}. Retrying every minute."
                    onError(it)
                }
            com.golddesk.mobile.engine.visibleDelay(60_000)
        }
    }

    LazyColumn(
        Modifier.fillMaxSize().padding(contentPadding),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item {
            Text("Calendar & news", style = MaterialTheme.typography.headlineMedium)
            Gap(6)
            val blackout = view.blackout
            if (view.blackoutEnabled && blackout != null) {
                Surface(
                    Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.medium,
                    color = WarnAmber.copy(alpha = 0.18f),
                ) {
                    Text(
                        "▲ Paused for big news: $blackout. A high-impact release is close.",
                        Modifier.padding(12.dp),
                        style = MaterialTheme.typography.bodyMedium,
                        color = WarnAmber,
                    )
                }
                Gap(8)
            }
            // Always say something about the data itself: an empty list with
            // no reason reads as a quiet week.
            val err = loadError
            when {
                err != null -> Hint(err)
                !loaded -> Hint("Loading the calendar…")
                else -> {
                    Hint(NewsFilter.status(view))
                    if (view.ok && view.events.isEmpty()) {
                        Hint("The calendar has no events this week.")
                    } else if (view.events.isNotEmpty()) {
                        val upcoming = view.events.count(NewsFilter::isUpcoming)
                        Text(
                            "${view.events.size} events · $upcoming still to come",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
            Gap(8)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (f in listOf("All", "High", "Medium+")) {
                    FilterChip(
                        selected = importance == f,
                        onClick = { importance = f },
                        label = { Text(f, maxLines = 1, softWrap = false) },
                    )
                }
            }
        }

        fun keep(e: CalendarReading): Boolean = when (importance) {
            "High" -> e.importance.equals("high", true)
            "Medium+" -> e.importance.equals("high", true) || e.importance.equals("medium", true)
            else -> true
        }
        val byDay = CalendarRange.byDay(view.events.filter(::keep))
        val actuals = view.hasActuals

        item {
            Gap(4)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (s in CalendarSpan.entries) {
                    FilterChip(selected = span == s, onClick = { span = s }, label = { Text(s.name, maxLines = 1, softWrap = false) })
                }
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { anchor = CalendarRange.step(span, anchor, -1) }) { Text("‹ Back") }
                Text(spanTitle(span, anchor), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
                TextButton(onClick = { anchor = CalendarRange.step(span, anchor, 1) }) { Text("Next ›") }
            }
            if (anchor != CalendarRange.today()) {
                TextButton(onClick = { anchor = CalendarRange.today() }) { Text("Back to today") }
            }
            if (!actuals && view.events.isNotEmpty()) {
                Hint("This feed gives forecast and previous only; it does not publish the actual figures.")
            }
        }

        when (span) {
            CalendarSpan.Month -> item {
                MonthGrid(anchor, byDay) { day -> anchor = day; span = CalendarSpan.Day }
                Gap(6)
                Hint("Tap a day to see its releases. Past weeks are kept for about three months; the feed only publishes the current week ahead.")
            }
            else -> for (day in CalendarRange.days(span, anchor)) {
                val list = byDay[day].orEmpty()
                item(key = "h$day") { Gap(4); SectionTitle(day.format(DAY_TITLE) + if (day == CalendarRange.today()) "  ·  today" else "") }
                if (list.isEmpty()) {
                    item(key = "e$day") { Hint(if (day.isAfter(CalendarRange.today().plusDays(7 - CalendarRange.today().dayOfWeek.value.toLong()))) "Not published yet: the feed covers the current week only." else "No releases.") }
                } else {
                    itemsIndexed(list, key = { idx, e -> "r-$day-${e.name}-${e.timestamp}-${e.currency}-$idx" }) { _, e -> EventRow(e, time, actuals) }
                }
            }
        }
    }
}

private val DAY_TITLE = DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.UK)
private val MONTH_TITLE = DateTimeFormatter.ofPattern("MMMM yyyy", Locale.UK)
private val SHORT = DateTimeFormatter.ofPattern("d MMM", Locale.UK)

private fun spanTitle(span: CalendarSpan, anchor: LocalDate): String = when (span) {
    CalendarSpan.Day -> anchor.format(DAY_TITLE)
    CalendarSpan.Week -> CalendarRange.days(span, anchor).let { it.first().format(SHORT) + " – " + it.last().format(SHORT) }
    CalendarSpan.Month -> anchor.format(MONTH_TITLE)
}

/** The month on a Monday-first grid; each day shows how many high and medium releases it has. */
@Composable
private fun MonthGrid(anchor: LocalDate, byDay: Map<LocalDate, List<CalendarReading>>, onDay: (LocalDate) -> Unit) {
    val today = CalendarRange.today()
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth()) {
            for (d in listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")) {
                Text(d, Modifier.weight(1f), style = MaterialTheme.typography.labelSmall, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        for (week in CalendarRange.monthGrid(anchor)) {
            Row(Modifier.fillMaxWidth()) {
                for (day in week) {
                    Box(Modifier.weight(1f).aspectRatio(0.8f).padding(2.dp)) {
                        if (day != null) {
                            val list = byDay[day].orEmpty()
                            val high = list.count { it.importance.equals("high", true) }
                            val medium = list.count { it.importance.equals("medium", true) }
                            Surface(
                                Modifier.fillMaxSize().clickable { onDay(day) },
                                shape = MaterialTheme.shapes.small,
                                color = if (day == today) MaterialTheme.colorScheme.primary.copy(alpha = 0.18f) else MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.4f),
                            ) {
                                Column(Modifier.padding(4.dp)) {
                                    Text(day.dayOfMonth.toString(), style = MaterialTheme.typography.labelMedium)
                                    if (high > 0) Text("◆$high", style = MaterialTheme.typography.labelSmall, color = LossRed)
                                    if (medium > 0) Text("▲$medium", style = MaterialTheme.typography.labelSmall, color = WarnAmber)
                                    val low = list.size - high - medium
                                    if (low > 0) Text("●$low", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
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
private fun EventRow(e: CalendarReading, time: SimpleDateFormat, actuals: Boolean = true) {
    // Tap for the whole reading: the row is a summary, this is the detail a
    // desk actually argues about before a print.
    var open by remember(e.name, e.timestamp) { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().clickable { open = !open }.padding(vertical = 6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            // Importance as a coloured dot; high is the one that stops trading.
            val dot = when (e.importance.lowercase()) {
                "high" -> LossRed
                "medium" -> WarnAmber
                else -> MaterialTheme.colorScheme.onSurfaceVariant
            }
            // ...and a shape, so it never rests on the dot's colour alone:
            // ◆ high, ▲ medium, ● low (the status shapes' order of weight).
            val mark = when (e.importance.lowercase()) { "high" -> "◆"; "medium" -> "▲"; else -> "●" }
            Text("$mark  ", color = dot, style = MaterialTheme.typography.bodyMedium)
            Column(Modifier.weight(1f)) {
                Text(
                    "${e.currency}  ${e.name}",
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 2,
                )
                Text(
                    time.format(Date((e.timestamp * 1000).toLong())) + "  ·  " + countdown(e),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            // The headline number, on the right, big.
            if (e.released && e.actual != null) {
                Column(horizontalAlignment = Alignment.End) {
                    Text(
                        num(e.actual),
                        style = MaterialTheme.typography.titleMedium,
                        color = surpriseColor(e),
                        fontFamily = FontFamily.Monospace,
                    )
                    e.surprise?.let {
                        Text(
                            (if (it >= 0) "+" else "") + num(it) + " vs f'cast",
                            style = MaterialTheme.typography.labelSmall,
                            color = surpriseColor(e),
                        )
                    }
                }
            }
        }
        // The three numbers a desk reads, on one line, monospace so they align.
        val f = e.forecast?.let(::num) ?: "—"
        val p = e.previous?.let(::num) ?: "—"
        val a = if (!actuals) "n/a" else if (e.released) e.actual?.let(::num) ?: "—" else "•"
        Text(
            "forecast $f     prev $p     actual $a" +
                (e.expectedChange?.let { "     (priced ${if (it >= 0) "+" else ""}${num(it)})" } ?: ""),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            fontFamily = FontFamily.Monospace,
        )
        if (open) {
            Gap(6)
            CalRow("Importance", e.importance.replaceFirstChar { it.uppercase() })
            CalRow("Currency", e.currency)
            CalRow("Release time", time.format(Date((e.timestamp * 1000).toLong())) + " UTC")
            CalRow("Status", if (e.released) "Released " + countdown(e) else "Due " + countdown(e))
            CalRow("Forecast", e.forecast?.let(::num) ?: "not given")
            CalRow("Previous", e.previous?.let(::num) ?: "not given")
            CalRow("Actual", if (!actuals) "not published by this feed" else if (e.released) e.actual?.let(::num) ?: "not in yet" else "—")
            e.surprise?.let {
                CalRow("Surprise vs forecast", (if (it >= 0) "+" else "") + num(it), surpriseColor(e))
            }
            e.expectedChange?.let { CalRow("Already priced", (if (it >= 0) "+" else "") + num(it)) }
            if (!e.released) Hint("Before a print the forecast against the previous is what the market has already put in the price.")
        }
        HorizontalDivider(Modifier.padding(top = 8.dp), color = MaterialTheme.colorScheme.outline.copy(alpha = 0.25f))
    }
}

/** A tidy number: no trailing zeros, so 3.20 reads 3.2 and 250000 reads 250000. */
private fun num(v: Double): String {
    if (v == v.toLong().toDouble()) return v.toLong().toString()
    return String.format(Locale.UK, "%.2f", v).trimEnd('0').trimEnd('.')
}

/** Green when the surprise beat forecast, red when it missed; neutral if flat. */
@Composable
private fun surpriseColor(e: CalendarReading) = when {
    e.surprise == null -> MaterialTheme.colorScheme.onSurface
    e.surprise > 0 -> ProfitGreen
    e.surprise < 0 -> LossRed
    else -> MaterialTheme.colorScheme.onSurface
}

private fun countdown(e: CalendarReading): String {
    val s = e.secondsAway
    if (e.released || s <= 0) {
        val ago = abs(s)
        return when {
            ago < 3600 -> "${ago / 60}m ago"
            ago < 86400 -> "${ago / 3600}h ago"
            else -> "${ago / 86400}d ago"
        }
    }
    return when {
        s < 3600 -> "in ${s / 60}m"
        s < 86400 -> "in ${s / 3600}h"
        else -> "in ${s / 86400}d"
    }
}

/** One label/value line inside an expanded calendar event. */
@Composable
private fun CalRow(label: String, value: String, valueColor: androidx.compose.ui.graphics.Color? = null) {
    Row(Modifier.fillMaxWidth().padding(vertical = 1.dp)) {
        Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
        Text(value, style = MaterialTheme.typography.bodySmall, color = valueColor ?: MaterialTheme.colorScheme.onSurface, fontFamily = FontFamily.Monospace)
    }
}
