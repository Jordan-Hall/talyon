package com.golddesk.mobile.ui

import androidx.compose.material3.FilterChip
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.Indicator
import com.golddesk.mobile.chart.Overlay
import com.golddesk.mobile.chart.SubChart
import com.golddesk.mobile.data.Prefs

/**
 * Adding to the chart, laid out like TradingView's indicator picker: a search
 * box, a row of categories, then one row per study with its colour, its name,
 * a line on what it shows and a mark saying whether it is on. A tap on the
 * row adds it or takes it off. What is on sits first, under "On the chart".
 * Explanations and the fine settings open only when asked for.
 */
@Composable
fun ChartLayersSheet(
    model: ChartModel,
    prefs: Prefs,
    onDone: () -> Unit,
    onPastTrades: (Boolean) -> Unit = {},
    onNewsChanged: () -> Unit = {},
    onPlace: (com.golddesk.mobile.chart.StudyPlace) -> Unit = {},
    /** A study whose settings open at once, e.g. from its legend on the chart ([com.golddesk.mobile.chart.StudyKeys]). */
    openSettings: String? = null,
    onSettingsClosed: () -> Unit = {},
) {
    var settings by remember { mutableStateOf(openSettings) }
    val key = settings
    if (key != null) StudySettingsPanel(key, model, prefs) { settings = null; onSettingsClosed() }
    else ChartLayersList(model, prefs, onDone, onPastTrades, onNewsChanged, onPlace) { settings = it }
}

@Composable
private fun ChartLayersList(
    model: ChartModel,
    prefs: Prefs,
    onDone: () -> Unit,
    onPastTrades: (Boolean) -> Unit,
    onNewsChanged: () -> Unit,
    /** Show the handles of a study that can be moved, on the chart. */
    onPlace: (com.golddesk.mobile.chart.StudyPlace) -> Unit,
    onOpen: (String) -> Unit,
) {
    val studies = model.studies
    fun saveStudies(next: com.golddesk.mobile.chart.StudySettings) { model.studies = next; prefs.studySettings = next; model.touch() }
    fun toggle(ind: Indicator) {
        val on = model.indicators.any { it.id == ind.id }
        model.indicators = if (on) model.indicators.filterNot { it.id == ind.id } else model.indicators + ind
        prefs.indicators = Indicator.serialise(model.indicators); model.touch()
    }
    fun toggle(sub: SubChart) {
        val on = model.subCharts.any { it.id == sub.id }
        model.subCharts = if (on) model.subCharts.filterNot { it.id == sub.id } else model.subCharts + sub
        prefs.subCharts = SubChart.serialise(model.subCharts); model.touch()
    }
    fun toggleOverlay(key: String) {
        model.overlays = if (key in model.overlays) model.overlays - key else model.overlays + key
        prefs.overlays = model.overlays; model.touch()
    }
    fun setLevels(next: com.golddesk.mobile.chart.LevelChoice) { model.levels = next; prefs.chartLevels = next; model.touch() }
    fun toggleStudy(key: String) {
        model.activeRustStudies = if (key in model.activeRustStudies) model.activeRustStudies - key else model.activeRustStudies + key
        prefs.rustStudies = model.activeRustStudies; model.touch()
    }
    val lv = model.levels
    val P = com.golddesk.mobile.chart.PeriodLevels
    var newsOn by remember { mutableStateOf(prefs.newsOnChart) }
    var pastTrades by remember { mutableStateOf(prefs.pastTradesOnChart) }
    var query by remember { mutableStateOf("") }
    var category by remember { mutableStateOf(ChartAddWords.ALL) }

    // Every study that can be on the chart, once, with its category.
    val periods = listOf("day" to "Previous day", "week" to "Previous week", "month" to "Previous month")
    val items = buildList {
        for (ind in (Indicator.PRESETS + model.indicators).distinctBy { it.id })
            add(Study(com.golddesk.mobile.chart.StudyValues.name(ind, model.studyValues), ChartAddWords.describe(ind.kind, ind.period), ChartAddWords.AVERAGES, model.colorOf(ind), model.indicators.any { it.id == ind.id },
                if (ind.kind == Indicator.BB) com.golddesk.mobile.chart.StudyTarget(com.golddesk.mobile.chart.StudyValues.BOLLINGER, ind.period).id else com.golddesk.mobile.chart.StudyKeys.of(ind)) { toggle(ind) })
        // One set to another length here or elsewhere takes its usual one's row: it is the same study.
        for (sub in SubChart.PRESETS.filter { p -> model.subCharts.none { it.kind == p.kind } } + model.subCharts)
            add(Study(model.nameOf(sub), ChartAddWords.describePane(sub.kind), ChartAddWords.PANES, subColor(sub.kind), model.subCharts.any { it.id == sub.id },
                gearOf(model, com.golddesk.mobile.chart.StudyValues.targetOf(sub))) { toggle(sub) })
        for (info in model.studyCatalogue.filter { i -> i.listed && SubChart.PRESETS.none { it.kind == i.key } }.sortedBy { ChartAddWords.CATEGORIES.indexOf(ChartAddWords.categoryOf(it)) }) {
            val line = if (info.key in model.failedStudies) "Could not be drawn on this chart" else if (info.volume) info.about + ". Uses tick volume" else info.about
            add(Study(info.name + com.golddesk.mobile.chart.StudyValues.suffix(info.key, model.studyCatalogue, model.studyValues), line, ChartAddWords.categoryOf(info), Color(0xFF4DA3FF), info.key in model.activeRustStudies,
                gearOf(model, com.golddesk.mobile.chart.StudyTarget(info.key))) { toggleStudy(info.key) })
        }
        add(Study("TPO profile", "How long price spent at each level", ChartAddWords.LEVELS, Color(0xFFE0B25C),
            com.golddesk.mobile.chart.StudyDrawing.TPO in model.activeRustStudies) { toggleStudy(com.golddesk.mobile.chart.StudyDrawing.TPO) })
        for ((key, label) in Overlay.ALL)
            add(Study(label, ChartAddWords.describeOverlay(key), ChartAddWords.AUTO, Overlay.colorOf(key), key in model.overlays,
                if (key == Overlay.LEVELS || key == Overlay.FVG || key == Overlay.IFVG) com.golddesk.mobile.chart.StudyKeys.ZONES else null) { toggleOverlay(key) })
        add(Study("Opening range (ORB)", "The high and low of the first minutes of a session, as a box with lines", ChartAddWords.AUTO, Color(studies.orb.colour ?: com.golddesk.mobile.chart.Orb.DEFAULT_COLOUR),
            studies.orb.enabled, com.golddesk.mobile.chart.StudyKeys.ORB) { saveStudies(studies.copy(orb = studies.orb.copy(enabled = !studies.orb.enabled))) })
        for ((period, title) in periods) add(Study("$title high and low", "Last $period's high, low and middle, never the one still running", ChartAddWords.LEVELS,
            P.colorOf(period, lv), lv.shows(period), period) {
            setLevels(when (period) { "day" -> lv.copy(day = !lv.day); "week" -> lv.copy(week = !lv.week); else -> lv.copy(month = !lv.month) })
        })
        add(Study("OLTG Previous Candle Levels", "The One-Legged Trader Group's study: day, week and month levels, Asia and London ranges, averages, VWAP, gaps", ChartAddWords.LEVELS,
            Color(studies.oltg.dailyHigh), studies.oltg.enabled, com.golddesk.mobile.chart.StudyKeys.OLTG) { saveStudies(studies.copy(oltg = studies.oltg.copy(enabled = !studies.oltg.enabled))) })
        add(Study("Your past trades", "Each closed trade: an arrow at the entry, a ring at the exit, a dotted line between", ChartAddWords.LEVELS,
            Color(0xFF7FA8D9), pastTrades) { pastTrades = !pastTrades; prefs.pastTradesOnChart = pastTrades; onPastTrades(pastTrades) })
        add(Study("High-impact news", "A dashed line at each release, on the candle it lands on", ChartAddWords.NEWS, LossRed, newsOn) { newsOn = !newsOn; prefs.newsOnChart = newsOn; onNewsChanged() })
    }
    val on = items.filter { it.on }
    val shown = items.sortedBy { ChartAddWords.CATEGORIES.indexOf(it.category) }.filter { (category == ChartAddWords.ALL || it.category == category) && ChartAddWords.matches(it.name + " " + it.line, query) }

    Column(Modifier.fillMaxWidth()) {
        OutlinedTextField(
            value = query, onValueChange = { query = it.take(30) }, singleLine = true,
            placeholder = { Text("Search") },
            leadingIcon = { Icon(Icons.Filled.Search, null) },
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
        )
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (c in ChartAddWords.CATEGORIES) FilterChip(selected = category == c, onClick = { category = c }, label = { Text(c, maxLines = 1) })
        }

        if (query.isBlank() && category == ChartAddWords.ALL) {
            Text("Indicator settings", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 2.dp))
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((k, title) in com.golddesk.mobile.chart.StudyKeys.ALL) {
                    val isOn = when (k) {
                        com.golddesk.mobile.chart.StudyKeys.ORB -> studies.orb.enabled
                        com.golddesk.mobile.chart.StudyKeys.ZONES -> Overlay.LEVELS in model.overlays || Overlay.FVG in model.overlays || Overlay.IFVG in model.overlays
                        com.golddesk.mobile.chart.StudyKeys.EMA -> model.indicators.any { it.kind == Indicator.EMA || it.kind == Indicator.SMA }
                        com.golddesk.mobile.chart.StudyKeys.VWAP -> model.indicators.any { it.kind == Indicator.VWAP }
                        com.golddesk.mobile.chart.StudyKeys.OLTG -> studies.oltg.enabled
                        else -> lv.shows(k)
                    }
                    FilterChip(selected = isOn, onClick = { onOpen(k) }, label = { Text(title, maxLines = 1) })
                }
            }
        }

        // Dockable Volume Placement (Off / Bottom / Left profile / Right profile)
        if (query.isBlank() && category == ChartAddWords.ALL) {
            Text("Volume placement", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 4.dp))
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(vertical = 2.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                for (vp in com.golddesk.mobile.chart.VolumePlacement.entries) {
                    FilterChip(
                        selected = model.volumePlacement == vp,
                        onClick = {
                            model.volumePlacement = vp
                            prefs.chartVolumePlacement = vp.name.lowercase()
                            model.touch()
                        },
                        label = { Text(vp.label) },
                    )
                }
            }
            if (model.studyPlaces.isNotEmpty()) {
                Text("Move or resize on the chart", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 4.dp))
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(vertical = 2.dp),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    for (place in model.studyPlaces) androidx.compose.material3.OutlinedButton(
                        onClick = { onPlace(place) },
                        modifier = Modifier.heightIn(min = MinTap).semantics { stateDescription = place.state },
                    ) { Text(place.name, maxLines = 1) }
                }
                Hint("Drag its name to move it. Pull an edge or a corner to change its size.")
            }
            HorizontalDivider(Modifier.padding(vertical = 6.dp), color = MaterialTheme.colorScheme.outline.copy(alpha = 0.4f))
        }

        if (on.isNotEmpty() && query.isBlank() && category == ChartAddWords.ALL) {
            Row(Modifier.fillMaxWidth().padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("On the chart", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                // Two taps: the first asks, the second clears. There is no undo for this.
                var sure by remember { mutableStateOf(false) }
                TextButton(onClick = {
                    if (!sure) { sure = true; return@TextButton }
                    model.indicators = emptyList(); prefs.indicators = ""
                    model.overlays = emptySet(); prefs.overlays = emptySet()
                    model.subCharts = emptyList(); prefs.subCharts = ""
                    model.activeRustStudies = emptySet(); prefs.rustStudies = emptySet()
                    model.volumePlacement = com.golddesk.mobile.chart.VolumePlacement.OFF
                    prefs.chartVolumePlacement = "off"
                    model.touch(); sure = false
                }) { Text(if (sure) "Tap again to remove all" else "Remove all", color = LossRed) }
            }
            for (st in on) StudyRow(st, removable = true, onOpen = onOpen)
            HorizontalDivider(Modifier.padding(vertical = 6.dp), color = MaterialTheme.colorScheme.outline.copy(alpha = 0.4f))
        }

        if (shown.isEmpty()) Hint("Nothing called \"$query\". Try another word.")
        var lastCategory = ""
        for (st in shown) {
            if (category == ChartAddWords.ALL && st.category != lastCategory) {
                lastCategory = st.category
                Text(st.category, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 10.dp, bottom = 2.dp))
            }
            StudyRow(st, removable = false, onOpen = onOpen)
        }

        // The settings that go with what is shown, opened only when wanted.
        if (query.isBlank() && (category == ChartAddWords.ALL || category == ChartAddWords.AVERAGES)) Explain("Another period of average") {
            CustomIndicator { kind, period -> val ind = Indicator(kind, period); if (model.indicators.none { it.id == ind.id }) toggle(ind) }
        }
        if (query.isBlank() && lv.any && (category == ChartAddWords.ALL || category == ChartAddWords.LEVELS)) Explain("Colours, names and labels for highs and lows") {
            LevelsEditor(lv) { setLevels(it) }
        }
        if (query.isBlank() && newsOn && (category == ChartAddWords.ALL || category == ChartAddWords.NEWS)) Explain("Which news") {
            var imp by remember { mutableStateOf(prefs.newsMinImportance) }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((k, l) in listOf("high" to "High", "medium" to "+ Medium", "low" to "+ Low")) {
                    FilterChip(selected = imp == k, onClick = { imp = k; prefs.newsMinImportance = k; onNewsChanged() }, label = { Text(l) })
                }
            }
        }
        if (query.isBlank() && (category == ChartAddWords.ALL || category == ChartAddWords.AUTO)) Explain("What BOS, CHoCH and FVG mean") {
            Hint("Confirmed candles only. Trend lines need 3 separate pivot touches; S/R zones need 2.")
            Hint("Swings: the turning points. HH and HL are higher highs and lows (rising); LH and LL are lower ones (falling).")
            Hint("BOS (break of structure): price closes past the last swing the way it was already going. CHoCH (change of character): the first close past a swing against that way. MSS: a shift confirmed by a second break.")
            Hint("FVG: a gap between the first and third candle's wicks. iFVG: a close through its far edge reverses its direction. Filled FVGs disappear; inverse gaps remain until an opposite close invalidates them.")
        }

        // ---- your drawings ----------------------------------------------------
        if (query.isBlank() && category == ChartAddWords.ALL && model.drawings.isNotEmpty()) {
            Text("Your drawings", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 10.dp))
            for (d in model.drawings) {
                Row(
                    Modifier.fillMaxWidth().clickable { model.selectedId = d.id; onDone() }.padding(vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.size(12.dp).clip(CircleShape).background(Color(d.color)))
                    Text(
                        "  ${d.kind.label}${if (d.source != "manual") "  (kept)" else ""}",
                        style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f),
                    )
                    Text("Edit", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                }
            }
        }
    }
}

/** One study as the picker lists it. */
private class Study(val name: String, val line: String, val category: String, val color: Color, val on: Boolean, val settingsKey: String? = null, val toggle: () -> Unit)

/**
 * A study's row: colour, name, what it shows, and a mark that says whether it is on.
 * Under "On the chart" a tap opens the study's settings and the cross takes it off.
 */
@Composable
private fun StudyRow(st: Study, removable: Boolean, onOpen: (String) -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val key = st.settingsKey
    val opens = removable && key != null
    Row(
        Modifier.fillMaxWidth().clickable(
            onClickLabel = when { opens -> "Open ${st.name} settings"; st.on -> "Take ${st.name} off the chart"; else -> "Add ${st.name}" },
            onClick = { if (opens) onOpen(key!!) else st.toggle() },
        ).padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(10.dp).clip(CircleShape).background(if (st.on) st.color else st.color.copy(alpha = 0.4f)))
        Column(Modifier.weight(1f).padding(start = 12.dp)) {
            Text(st.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1)
            if (!removable) Text(st.line, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
        }
        if (key != null && st.on) IconButton(onClick = { onOpen(key) }) { Icon(Icons.Filled.Settings, "${st.name} settings", tint = scheme.onSurfaceVariant) }
        when {
            removable && key != null -> IconButton(onClick = st.toggle) { Icon(Icons.Filled.Close, "Take ${st.name} off the chart", tint = scheme.onSurfaceVariant) }
            removable -> Icon(Icons.Filled.Close, null, tint = scheme.onSurfaceVariant)
            st.on -> Text("Added", style = MaterialTheme.typography.labelLarge, color = scheme.primary)
            else -> Icon(Icons.Filled.Add, null, tint = scheme.primary)
        }
    }
}

/** Words, categories and matching for the add-to-chart picker. */
internal object ChartAddWords {
    const val ALL = "All"
    const val AVERAGES = "Averages and VWAP"
    const val TREND = "Trend and bands"
    const val PANES = "Under the chart"
    const val AUTO = "Drawn for you"
    const val LEVELS = "Highs and lows"
    const val NEWS = "News"
    val CATEGORIES = listOf(ALL, AVERAGES, TREND, PANES, AUTO, LEVELS, NEWS)

    fun categoryOf(info: com.golddesk.mobile.data.StudyInfoDto): String = when {
        info.pane == "sub" -> PANES
        info.group == "Levels" -> LEVELS
        info.group == "Trend" || info.group == "Bands" -> TREND
        else -> AUTO
    }

    fun onNow(count: Int): String = if (count == 0) "On the chart now" else "On the chart now · $count"

    /** Every word typed appears somewhere in the label, whatever the case. Nothing typed matches everything. */
    fun matches(label: String, query: String): Boolean =
        query.trim().split(' ').filter { it.isNotBlank() }.all { label.contains(it, ignoreCase = true) }

    fun describe(kind: String, period: Int): String = when (kind) {
        Indicator.EMA -> "Average of the last $period closes, quick to turn"
        Indicator.SMA -> "Plain average of the last $period closes"
        Indicator.BB -> "Bands two deviations either side of the $period average"
        Indicator.VWAP -> if (period >= 7) "Average price by volume since the week began" else "Average price by volume since the day began"
        else -> ""
    }

    fun describePane(kind: String): String = when (kind) {
        SubChart.MACD -> "Two averages and the gap between them"
        SubChart.VOLUME -> "How much traded in each candle"
        SubChart.ATR -> "How far price moves in a candle"
        SubChart.STOCH -> "Where price closed in its recent range"
        SubChart.ADX -> "How strong the trend is, whichever way it goes"
        SubChart.CVD -> "Buying less selling, estimated from candles"
        else -> "Momentum from 0 to 100; over 70 stretched up, under 30 down"
    }

    fun describeOverlay(key: String): String = when (key) {
        Overlay.SWINGS -> "Marks each turning point: higher or lower highs and lows"
        Overlay.TREND_LINES -> "Lines through three or more turning points"
        Overlay.LEVELS -> "Prices that turned the market at least twice"
        Overlay.STRUCTURE -> "Where price broke the last swing, and which way"
        Overlay.FVG -> "Gaps a fast candle left behind"
        Overlay.IFVG -> "Gaps price closed through, now working the other way"
        Overlay.FIB -> "Retracement levels of the last big swing"
        Overlay.SESSIONS -> "Asia, London and New York highs and lows"
        else -> ""
    }
}

/** Detail that opens only when asked for. */
@Composable
private fun Explain(title: String, content: @Composable () -> Unit) {
    var open by remember { mutableStateOf(false) }
    TextButton(onClick = { open = !open }) { Text(title + if (open) "  ▴" else "  ▾") }
    if (open) content()
}

@Composable
private fun LayerRow(label: String, color: Color, checked: Boolean, onToggle: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onToggle).padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(12.dp).clip(CircleShape).background(if (checked) color else color.copy(alpha = 0.25f)))
        Text("  $label", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = { onToggle() })
    }
}

/** Add a moving average of any period, rather than only the presets. */
@Composable
internal fun CustomIndicator(onAdd: (String, Int) -> Unit) {
    var kind by remember { mutableStateOf(Indicator.EMA) }
    var period by remember { mutableStateOf("") }
    Row(Modifier.fillMaxWidth().padding(top = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        TextButton(onClick = { kind = if (kind == Indicator.EMA) Indicator.SMA else Indicator.EMA }) {
            Text(kind.replaceFirstChar { it.uppercase() }, style = MaterialTheme.typography.labelLarge)
        }
        OutlinedTextField(
            value = period, onValueChange = { period = it.filter(Char::isDigit).take(3) },
            label = { Text("period") }, singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            modifier = Modifier.weight(1f),
        )
        IconButton(
            onClick = { period.toIntOrNull()?.takeIf { it in 2..500 }?.let { onAdd(kind, it); period = "" } },
            enabled = period.toIntOrNull()?.let { it in 2..500 } == true,
        ) { Icon(Icons.Filled.Add, "Add this indicator") }
    }
}

/** The settings sheet of a study that has lengths to set, or null when there is nothing to set or the engine has not said. */
internal fun gearOf(model: ChartModel, t: com.golddesk.mobile.chart.StudyTarget): String? {
    val values = com.golddesk.mobile.chart.StudyValues
    return values.specOf(t.key, model.studyCatalogue)?.takeIf { values.fields(it, values.own(model.studyValues, t)).isNotEmpty() }?.let { t.id }
}

private fun subColor(kind: String): Color = when (kind) {
    SubChart.RSI -> Color(0xFFB07CE8)
    SubChart.MACD -> Color(0xFF4DA3FF)
    else -> Color(0xFF3FBF7F)
}

/**
 * Day, week and month levels: each on or off with its colour and an optional
 * name of your own, how lines are labelled, and whether the 50% lines show.
 * Each period shows a sample of its line so the colours are easy to follow.
 */
@Composable
private fun LevelsEditor(lv: com.golddesk.mobile.chart.LevelChoice, onChange: (com.golddesk.mobile.chart.LevelChoice) -> Unit) {
    val P = com.golddesk.mobile.chart.PeriodLevels
    for ((period, title) in listOf("day" to "Previous day", "week" to "Previous week", "month" to "Previous month")) {
        val on = lv.shows(period)
        val colour = P.colorOf(period, lv)
        LayerRow(label = title, color = colour, checked = on) {
            onChange(when (period) { "day" -> lv.copy(day = !on); "week" -> lv.copy(week = !on); else -> lv.copy(month = !on) })
        }
        if (on) {
            // The swatches: tap one to colour this period's lines.
            Row(Modifier.fillMaxWidth().padding(start = 20.dp, bottom = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                for ((argb, name) in P.SWATCHES) {
                    val chosen = colour.toArgb().toLong() and 0xFFFFFFFFL == argb
                    Box(Modifier.size(if (chosen) 26.dp else 22.dp).clip(CircleShape).background(Color(argb))
                        .clickable { onChange(when (period) { "day" -> lv.copy(dayColour = argb); "week" -> lv.copy(weekColour = argb); else -> lv.copy(monthColour = argb) }) }
                        .semantics { contentDescription = "$name for $title" + if (chosen) ", chosen" else "" }) {
                        if (chosen) Text("✓", color = Color.White, style = MaterialTheme.typography.labelSmall, modifier = Modifier.align(Alignment.Center))
                    }
                }
            }
            var name by remember(period) { mutableStateOf(lv.nameOf(period)) }
            OutlinedTextField(name, { v ->
                name = v.take(14)
                onChange(when (period) { "day" -> lv.copy(dayName = name); "week" -> lv.copy(weekName = name); else -> lv.copy(monthName = name) })
            }, label = { Text("Own name (optional)") }, placeholder = { Text(P.label(period, 'H', lv.copy(dayName = "", weekName = "", monthName = ""))) },
                singleLine = true, modifier = Modifier.fillMaxWidth().padding(start = 20.dp, bottom = 8.dp))
        }
    }
    Text("Labels", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(top = 4.dp))
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for (style in com.golddesk.mobile.chart.LabelStyle.values()) {
            FilterChip(selected = lv.labels == style, onClick = { onChange(lv.copy(labels = style)) }, label = { Text((if (lv.labels == style) "✓ " else "") + style.title) })
        }
    }
    LayerRow(label = "Middle (50%) lines", color = P.colorOf("day", lv), checked = lv.mids) { onChange(lv.copy(mids = !lv.mids)) }
    if (lv.dayColour != null || lv.weekColour != null || lv.monthColour != null || lv.dayName.isNotEmpty() || lv.weekName.isNotEmpty() || lv.monthName.isNotEmpty() || lv.labels != com.golddesk.mobile.chart.LabelStyle.SHORT) {
        TextButton(onClick = { onChange(com.golddesk.mobile.chart.LevelChoice(day = lv.day, week = lv.week, month = lv.month, mids = lv.mids)) }) { Text("Back to the standard colours and labels") }
    }
}
