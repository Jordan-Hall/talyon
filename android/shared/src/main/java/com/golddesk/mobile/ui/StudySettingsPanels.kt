package com.golddesk.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.BandMode
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.Indicator
import com.golddesk.mobile.chart.LabelSize
import com.golddesk.mobile.chart.LabelStyle
import com.golddesk.mobile.chart.LevelChoice
import com.golddesk.mobile.chart.LineStyle
import com.golddesk.mobile.chart.OltgSettings
import com.golddesk.mobile.chart.Orb
import com.golddesk.mobile.chart.OrbSettings
import com.golddesk.mobile.chart.Overlay
import com.golddesk.mobile.chart.PeriodLevels
import com.golddesk.mobile.chart.StudyKeys
import com.golddesk.mobile.chart.StudySettings
import com.golddesk.mobile.chart.Thickness
import com.golddesk.mobile.chart.ZoneOpacity
import com.golddesk.mobile.data.Prefs

/**
 * The settings sheet of one study: opening range, zones, averages, VWAP, the
 * previous month, week and day, and the OLTG study. Every control here changes
 * what the chart draws, and each sheet ends with a way back to the standard.
 */
@Composable
fun StudySettingsPanel(key: String, model: ChartModel, prefs: Prefs, onBack: () -> Unit) {
    fun save(next: StudySettings) { model.studies = next; prefs.studySettings = next; model.touch() }
    fun setLevels(next: LevelChoice) { model.levels = next; prefs.chartLevels = next; model.touch() }
    val lengths = com.golddesk.mobile.chart.StudyTarget.parse(key)
    if (lengths != null) { LengthsPanel(lengths, model, prefs, onBack); return }
    Column(Modifier.fillMaxWidth()) {
        TextButton(onClick = onBack) { Text("‹ Back to studies") }
        Text(StudyKeys.titleOf(key), style = MaterialTheme.typography.titleMedium)
        when (key) {
            StudyKeys.ORB -> OrbPanel(model, ::save)
            StudyKeys.ZONES -> ZonesPanel(model, prefs, ::save)
            StudyKeys.EMA -> EmaPanel(model, prefs, ::save)
            StudyKeys.VWAP -> VwapPanel(model, prefs, ::save)
            StudyKeys.OLTG -> OltgPanel(model, ::save)
            else -> LevelsPanel(key, model.levels, ::setLevels)
        }
    }
}

// ---- shared pieces ------------------------------------------------------

@Composable
private fun SettingSwitch(label: String, checked: Boolean, onChange: (Boolean) -> Unit, hint: String? = null) {
    Row(Modifier.fillMaxWidth().clickable { onChange(!checked) }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(label, style = MaterialTheme.typography.bodyLarge)
            if (hint != null) Text(hint, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(checked = checked, onCheckedChange = onChange)
    }
}

@Composable
private fun SectionLabel(text: String) {
    Text(text, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 12.dp, bottom = 2.dp))
}

@Composable
private fun <T> Choices(options: List<Pair<T, String>>, selected: T, onPick: (T) -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for ((value, title) in options) FilterChip(selected = value == selected, onClick = { onPick(value) }, label = { Text((if (value == selected) "✓ " else "") + title, maxLines = 1) })
    }
}

/** Swatches to pick a colour from; the standard colour is always among them, and so is the one set now. */
@Composable
private fun ColourPick(label: String, current: Long, standard: Long, onPick: (Long) -> Unit) {
    val swatches = remember(current, standard) {
        val base = PeriodLevels.SWATCHES.map { it.first to it.second }.toMutableList()
        if (base.none { it.first == standard }) base.add(0, standard to "Standard")
        if (base.none { it.first == current }) base.add(0, current to "Chosen")
        base
    }
    Text(label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(top = 6.dp))
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        for ((argb, name) in swatches) {
            val chosen = argb == current
            Box(Modifier.size(if (chosen) 28.dp else 24.dp).clip(CircleShape).background(Color(argb))
                .clickable { onPick(argb) }
                .semantics { contentDescription = "$name for $label" + if (chosen) ", chosen" else "" }) {
                if (chosen) Text("✓", color = Color.White, style = MaterialTheme.typography.labelSmall, modifier = Modifier.align(Alignment.Center))
            }
        }
    }
}

/** A colour that may be left standard (null): the standard is picked by its own swatch. */
@Composable
private fun OptionalColour(label: String, current: Long?, standard: Long, onPick: (Long?) -> Unit) =
    ColourPick(label, current ?: standard, standard) { onPick(if (it == standard) null else it) }

@Composable
private fun NumberField(label: String, value: Int, range: IntRange, modifier: Modifier = Modifier, onValue: (Int) -> Unit) {
    var text by remember(value) { mutableStateOf(value.toString()) }
    OutlinedTextField(
        value = text, onValueChange = { v ->
            text = v.filter(Char::isDigit).take(4)
            text.toIntOrNull()?.takeIf { it in range }?.let(onValue)
        },
        label = { Text(label) }, singleLine = true, isError = text.toIntOrNull()?.let { it !in range } ?: true,
        supportingText = { Text("${range.first} to ${range.last}") },
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), modifier = modifier,
    )
}

@Composable
private fun ResetButton(show: Boolean = true, onClick: () -> Unit) {
    HorizontalDivider(Modifier.padding(top = 12.dp), color = MaterialTheme.colorScheme.outline.copy(alpha = 0.4f))
    TextButton(onClick = onClick, enabled = show) { Text("Reset to standard") }
}

private val THICKNESS = Thickness.STEPS.map { it.first to it.second }

@Composable
private fun LookControls(label: String, ind: Indicator, model: ChartModel, save: (StudySettings) -> Unit) {
    val look = model.studies.lookOf(ind.id)
    val standard = standardArgb(ind.color)
    Text(label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(start = 12.dp, top = 4.dp))
    Column(Modifier.padding(start = 12.dp)) {
        ColourPick("Colour", look.colour ?: standard, standard) { c ->
            save(model.studies.withLook(ind.id, look.copy(colour = if (c == standard) null else c)))
        }
        // "Normal" is the standard thickness and is stored as nothing set.
        Choices(THICKNESS, look.width ?: 1.6f) { w -> save(model.studies.withLook(ind.id, look.copy(width = if (w == 1.6f) null else w))) }
    }
}

// ---- ORB ------------------------------------------------------------------

@Composable
private fun OrbPanel(model: ChartModel, save: (StudySettings) -> Unit) {
    val o = model.studies.orb
    fun set(n: OrbSettings) = save(model.studies.copy(orb = n))
    SettingSwitch("Show the opening range", o.enabled, { set(o.copy(enabled = it)) },
        "The high and low of the first minutes of a session, a box with lines that run on.")
    val place = OrbSettings.PLACES.firstOrNull { it.second == o.zone }?.first ?: "Other"
    SectionLabel("Session")
    Choices(OrbSettings.PLACES.map { it.first } .plus("Other").map { it to it }, place) { name ->
        val p = OrbSettings.PLACES.firstOrNull { it.first == name }
        if (p != null) set(o.copy(zone = p.second, startHour = p.third.first, startMinute = p.third.second))
        else if (o.zone in OrbSettings.PLACES.map { it.second }) set(o.copy(zone = ""))
    }
    if (place == "Other") {
        var zone by remember { mutableStateOf(o.zone) }
        OutlinedTextField(zone, { zone = it.take(40); if (Orb.zoneOf(it) != null) set(o.copy(zone = it.trim())) },
            label = { Text("Time zone name") }, placeholder = { Text("Asia/Dubai") }, singleLine = true,
            isError = Orb.zoneOf(zone) == null, supportingText = { Text(if (Orb.zoneOf(zone) == null) "Not a known time zone. Use a name like Europe/Paris." else "Daylight saving follows this place.") },
            modifier = Modifier.fillMaxWidth().padding(top = 6.dp))
    }
    Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        NumberField("Start hour", o.startHour, 0..23, Modifier.weight(1f)) { set(o.copy(startHour = it)) }
        NumberField("Start minute", o.startMinute, 0..59, Modifier.weight(1f)) { set(o.copy(startMinute = it)) }
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        NumberField("Range (minutes)", o.minutes, 1..720, Modifier.weight(1f)) { set(o.copy(minutes = it)) }
        NumberField("Lines run on (minutes)", o.extendMinutes, 0..1440, Modifier.weight(1f)) { set(o.copy(extendMinutes = it)) }
    }
    if (model.series.tfSeconds > Orb.longestTimeframe(o.minutes)) {
        Text("This chart's candles are longer than the range, so no box can be read. Use a shorter timeframe.", style = MaterialTheme.typography.bodySmall, color = LossRed)
    }
    SectionLabel("Lines")
    SettingSwitch("High", o.showHigh, { set(o.copy(showHigh = it)) })
    SettingSwitch("Low", o.showLow, { set(o.copy(showLow = it)) })
    SettingSwitch("Middle", o.showMid, { set(o.copy(showMid = it)) })
    OptionalColour("Colour", o.colour, Orb.DEFAULT_COLOUR) { set(o.copy(colour = it)) }
    ResetButton(o != OrbSettings(enabled = o.enabled)) { set(o.reset()) }
}

// ---- zones ------------------------------------------------------------------

@Composable
private fun ZonesPanel(model: ChartModel, prefs: Prefs, save: (StudySettings) -> Unit) {
    val z = model.studies.zones
    fun toggle(key: String) {
        model.overlays = if (key in model.overlays) model.overlays - key else model.overlays + key
        prefs.overlays = model.overlays; model.touch()
    }
    SectionLabel("Which zones")
    SettingSwitch("Support and resistance zones", Overlay.LEVELS in model.overlays, { toggle(Overlay.LEVELS) }, "Prices that turned the market at least twice.")
    SettingSwitch("Fair value gaps", Overlay.FVG in model.overlays, { toggle(Overlay.FVG) }, "Gaps a fast candle left behind.")
    SettingSwitch("Inverse gaps", Overlay.IFVG in model.overlays, { toggle(Overlay.IFVG) }, "Gaps price closed through, now working the other way.")
    SectionLabel("Shading")
    Choices(ZoneOpacity.values().map { it to it.title }, z.opacity) { save(model.studies.copy(zones = z.copy(opacity = it))) }
    SectionLabel("Colours")
    OptionalColour("Support zones", z.supportColour, standardArgb(Palette.up)) { save(model.studies.copy(zones = z.copy(supportColour = it))) }
    OptionalColour("Resistance zones", z.resistanceColour, standardArgb(Palette.down)) { save(model.studies.copy(zones = z.copy(resistanceColour = it))) }
    OptionalColour("Fair value gaps", z.gapColour, standardArgb(Overlay.colorOf(Overlay.FVG))) { save(model.studies.copy(zones = z.copy(gapColour = it))) }
    OptionalColour("Inverse gaps", z.inverseGapColour, standardArgb(Overlay.colorOf(Overlay.IFVG))) { save(model.studies.copy(zones = z.copy(inverseGapColour = it))) }
    ResetButton(z != com.golddesk.mobile.chart.ZoneSettings()) { save(model.studies.copy(zones = z.reset())) }
}

private fun standardArgb(c: Color): Long =
    (0xFFL shl 24) or ((c.red * 255 + 0.5f).toInt().toLong() shl 16) or ((c.green * 255 + 0.5f).toInt().toLong() shl 8) or (c.blue * 255 + 0.5f).toInt().toLong()

// ---- lengths, the same on every device ---

@Composable
private fun LengthsPanel(start: com.golddesk.mobile.chart.StudyTarget, model: ChartModel, prefs: Prefs, onBack: () -> Unit) {
    val values = com.golddesk.mobile.chart.StudyValues
    // Its length can be part of its name, so the name changes with it.
    var target by remember(start) { mutableStateOf(start) }
    val spec = values.specOf(target.key, model.studyCatalogue)
    fun save(next: com.golddesk.mobile.chart.StudyValues.Shown) {
        model.indicators = next.indicators; prefs.indicators = Indicator.serialise(next.indicators)
        model.subCharts = next.subCharts; prefs.subCharts = com.golddesk.mobile.chart.SubChart.serialise(next.subCharts)
        model.studyValues = next.values; prefs.chartStudyValues = if (next.values.isEmpty()) "" else next.values.toString()
        model.touch()
    }
    fun now() = com.golddesk.mobile.chart.StudyValues.Shown(model.indicators, model.subCharts, model.studyValues)
    Column(Modifier.fillMaxWidth()) {
        TextButton(onClick = onBack) { Text("‹ Back to studies") }
        Text(when (target.key) {
            values.BOLLINGER -> "Bollinger bands"
            else -> model.studyCatalogue.firstOrNull { it.key == target.key }?.name ?: target.key.uppercase()
        }, style = MaterialTheme.typography.titleMedium)
        if (spec == null) { Text("Its settings can be changed once the engine has answered.", style = MaterialTheme.typography.bodyMedium); return@Column }
        Text("Saved with your chart, so your other devices draw it the same.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        fun set(name: String, v: kotlinx.serialization.json.JsonPrimitive): Boolean {
            val next = values.change(now(), target, spec, name, v) ?: return false
            save(next)
            if (name == "period" && target.period != null) target = target.copy(period = values.plain(v).toIntOrNull())
            return true
        }
        for (f in values.fields(spec, values.own(model.studyValues, target))) when {
            f.onOff -> SettingSwitch(f.label, f.value.content == "true", { set(f.name, kotlinx.serialization.json.JsonPrimitive(it)) })
            f.options.isNotEmpty() -> { SectionLabel(f.label); Choices(f.options.map { it to it.replaceFirstChar { c -> c.uppercase() } }, f.value.content) { set(f.name, kotlinx.serialization.json.JsonPrimitive(it)) } }
            else -> LengthField(f, Modifier.fillMaxWidth().padding(top = 6.dp)) { set(f.name, it) }
        }
        ResetButton { save(values.reset(now(), target, spec)); if (target.period != null) target = target.copy(period = (spec["period"] as? kotlinx.serialization.json.JsonPrimitive)?.content?.toIntOrNull()) }
    }
}

/** Takes what the study can use as it is typed; anything else is marked and changes nothing. */
@Composable
private fun LengthField(f: com.golddesk.mobile.chart.StudyField, modifier: Modifier, onValue: (kotlinx.serialization.json.JsonPrimitive) -> Boolean) {
    val shown = com.golddesk.mobile.chart.StudyValues.plain(f.value)
    var text by remember(f.name) { mutableStateOf(shown) }
    var bad by remember(f.name) { mutableStateOf(false) }
    fun read(s: String): Number? = if (f.fraction) com.golddesk.mobile.data.TypedNumber.read(s) else s.toIntOrNull()
    // Set from elsewhere, as by the reset or another device: that is what it is now.
    androidx.compose.runtime.LaunchedEffect(shown) { if (read(text)?.toDouble() != shown.toDoubleOrNull()) { text = shown; bad = false } }
    OutlinedTextField(
        value = text,
        onValueChange = { v ->
            text = v.filter { it.isDigit() || f.fraction && it in ".," }.take(6)
            bad = read(text)?.let { !onValue(kotlinx.serialization.json.JsonPrimitive(it)) } ?: true
        },
        label = { Text(f.label) }, singleLine = true, isError = bad,
        supportingText = { Text(if (f.fraction) "Above 0, up to 100" else "A whole number up to 500") },
        keyboardOptions = KeyboardOptions(keyboardType = if (f.fraction) KeyboardType.Decimal else KeyboardType.Number), modifier = modifier,
    )
}

// ---- averages ------------------------------------------------------------

@Composable
private fun EmaPanel(model: ChartModel, prefs: Prefs, save: (StudySettings) -> Unit) {
    fun put(list: List<Indicator>) { model.indicators = list; prefs.indicators = Indicator.serialise(list); model.touch() }
    val averages = (Indicator.PRESETS.filter { it.kind == Indicator.EMA || it.kind == Indicator.SMA } + model.indicators.filter { it.kind == Indicator.EMA || it.kind == Indicator.SMA }).distinctBy { it.id }
    Text("Lines are worked out on the closing price.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    for (ind in averages) {
        val on = model.indicators.any { it.id == ind.id }
        SettingSwitch(ind.label, on, { put(if (on) model.indicators.filterNot { x -> x.id == ind.id } else model.indicators + ind) })
        if (on) LookControls(ind.label, ind, model, save)
    }
    SectionLabel("Another period")
    CustomIndicator { kind, period -> val ind = Indicator(kind, period); if (model.indicators.none { it.id == ind.id }) put(model.indicators + ind) }
    ResetButton(model.studies.looks.keys.any { it.startsWith("ema:") || it.startsWith("sma:") }) { save(model.studies.withoutLooks("ema", "sma")) }
}

// ---- VWAP -----------------------------------------------------------------

@Composable
private fun VwapPanel(model: ChartModel, prefs: Prefs, save: (StudySettings) -> Unit) {
    fun put(list: List<Indicator>) { model.indicators = list; prefs.indicators = Indicator.serialise(list); model.touch() }
    SectionLabel("Starts again each")
    for (ind in Indicator.PRESETS.filter { it.kind == Indicator.VWAP }) {
        val on = model.indicators.any { it.id == ind.id }
        SettingSwitch(if (ind.period >= 7) "Week (from Monday)" else "Day (from the broker's midnight)", on,
            { put(if (on) model.indicators.filterNot { x -> x.id == ind.id } else model.indicators + ind) })
        if (on) LookControls(ind.label, ind, model, save)
    }
    SectionLabel("Bands")
    Choices(BandMode.values().map { it to it.title }, model.studies.vwap.bands) { save(model.studies.copy(vwap = model.studies.vwap.copy(bands = it))) }
    Text("Bands sit at the volume-weighted standard deviation either side of the line.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    ResetButton(model.studies.vwap.bands != BandMode.TWO || model.studies.looks.keys.any { it.startsWith("vwap:") }) {
        save(model.studies.withoutLooks("vwap").copy(vwap = com.golddesk.mobile.chart.VwapSettings()))
    }
}

// ---- previous day, week, month -----------------------------------------------

@Composable
private fun LevelsPanel(period: String, lv: LevelChoice, setLevels: (LevelChoice) -> Unit) {
    val P = PeriodLevels
    val noun = when (period) { "week" -> "week"; "month" -> "month"; else -> "day" }
    val look = lv.lookOf(period)
    SettingSwitch("Show the previous $noun", lv.shows(period), { setLevels(lv.withOn(period, it)) },
        "Last $noun's levels, never the one still running.")
    SectionLabel("Lines")
    SettingSwitch("High", look.high, { setLevels(lv.withLook(period, look.copy(high = it))) })
    SettingSwitch("Low", look.low, { setLevels(lv.withLook(period, look.copy(low = it))) })
    SettingSwitch("Middle (50%)", look.mid ?: lv.mids, { setLevels(lv.withLook(period, look.copy(mid = it))) })
    Text("Open and close are not drawn: the engine gives each period its high, low and middle.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    val standard = standardArgb(P.colorOf(period, LevelChoice()))
    ColourPick("Colour", standardArgb(P.colorOf(period, lv)), standard) { setLevels(lv.withColour(period, if (it == standard) null else it)) }
    SectionLabel("Line style")
    Choices(LineStyle.values().map { it to it.title }, look.style) { setLevels(lv.withLook(period, look.copy(style = it))) }
    SectionLabel("Label")
    var name by remember(period) { mutableStateOf(lv.nameOf(period)) }
    OutlinedTextField(name, { v -> name = v.take(14); setLevels(lv.withName(period, name)) },
        label = { Text("Own name (optional)") }, placeholder = { Text(P.label(period, 'H', lv.copy(dayName = "", weekName = "", monthName = ""))) },
        singleLine = true, modifier = Modifier.fillMaxWidth())
    Text("How labels read, for all three periods", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(top = 6.dp))
    Choices(LabelStyle.values().map { it to it.title }, lv.labels) { setLevels(lv.copy(labels = it)) }
    ResetButton(lv.resetPeriod(period) != lv) { setLevels(lv.resetPeriod(period)) }
}

// ---- OLTG ---------------------------------------------------------------------

@Composable
private fun OltgPanel(model: ChartModel, save: (StudySettings) -> Unit) {
    val o = model.studies.oltg
    val d = OltgSettings()
    fun set(n: OltgSettings) = save(model.studies.copy(oltg = n))
    SettingSwitch("Show OLTG Previous Candle Levels", o.enabled, { set(o.copy(enabled = it)) },
        "The One-Legged Trader Group's study: previous day, week and month levels, Asia and London opening ranges, averages, VWAP and gaps.")
    Text("Levels are always the previous calendar day, week and month, never the one still running. The weekly line has no middle, as in the original. Retest signals are not drawn.",
        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

    SectionLabel("Line colours")
    ColourPick("Monthly high", o.monthlyHigh, d.monthlyHigh) { set(o.copy(monthlyHigh = it)) }
    ColourPick("Monthly low", o.monthlyLow, d.monthlyLow) { set(o.copy(monthlyLow = it)) }
    ColourPick("Monthly 50%", o.monthlyMid, d.monthlyMid) { set(o.copy(monthlyMid = it)) }
    ColourPick("Weekly high", o.weeklyHigh, d.weeklyHigh) { set(o.copy(weeklyHigh = it)) }
    ColourPick("Weekly low", o.weeklyLow, d.weeklyLow) { set(o.copy(weeklyLow = it)) }
    ColourPick("Daily high", o.dailyHigh, d.dailyHigh) { set(o.copy(dailyHigh = it)) }
    ColourPick("Daily low", o.dailyLow, d.dailyLow) { set(o.copy(dailyLow = it)) }
    ColourPick("Daily 50%", o.dailyMid, d.dailyMid) { set(o.copy(dailyMid = it)) }

    SectionLabel("Labels")
    SettingSwitch("Show line labels", o.showLabels, { set(o.copy(showLabels = it)) })
    Choices(LabelSize.values().map { it to it.title }, o.labelSize) { set(o.copy(labelSize = it)) }

    SectionLabel("Opening ranges")
    SettingSwitch("Show opening ranges (Asia and London)", o.showOrb, { set(o.copy(showOrb = it)) })
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        NumberField("Range (minutes)", o.orbMinutes, 1..720, Modifier.weight(1f)) { set(o.copy(orbMinutes = it)) }
        NumberField("Lines run on (hours)", o.orbExtendHours, 0..24, Modifier.weight(1f)) { set(o.copy(orbExtendHours = it)) }
    }
    var zone by remember { mutableStateOf(o.orbZone) }
    OutlinedTextField(zone, { zone = it.take(40); if (Orb.zoneOf(it) != null) set(o.copy(orbZone = it.trim())) },
        label = { Text("Time zone") }, singleLine = true, isError = Orb.zoneOf(zone) == null,
        supportingText = { Text(if (Orb.zoneOf(zone) == null) "Not a known time zone. Use a name like America/New_York." else "Both starts are read on this clock.") },
        modifier = Modifier.fillMaxWidth())
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        NumberField("Asia hour", o.asiaHour, 0..23, Modifier.weight(1f)) { set(o.copy(asiaHour = it)) }
        NumberField("Asia minute", o.asiaMinute, 0..59, Modifier.weight(1f)) { set(o.copy(asiaMinute = it)) }
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        NumberField("London hour", o.londonHour, 0..23, Modifier.weight(1f)) { set(o.copy(londonHour = it)) }
        NumberField("London minute", o.londonMinute, 0..59, Modifier.weight(1f)) { set(o.copy(londonMinute = it)) }
    }
    Text("The study's page gives the Asia start (20:00 New York) but not London's. 03:00 New York is London's morning, set here because the page does not say.",
        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    if (o.showOrb && model.series.tfSeconds > o.orbMinutes * 60L) {
        Text("This chart's candles are longer than the range, so no box can be read. Use a shorter timeframe.", style = MaterialTheme.typography.bodySmall, color = LossRed)
    }

    SectionLabel("Moving averages")
    for ((n, on, colour, width) in listOf(
        Quad4(50, o.showEma50, o.ema50Colour, o.ema50Width), Quad4(100, o.showEma100, o.ema100Colour, o.ema100Width), Quad4(200, o.showEma200, o.ema200Colour, o.ema200Width),
    )) {
        SettingSwitch("EMA $n", on, { set(when (n) { 50 -> o.copy(showEma50 = it); 100 -> o.copy(showEma100 = it); else -> o.copy(showEma200 = it) }) })
        if (on) Column(Modifier.padding(start = 12.dp)) {
            val std = when (n) { 50 -> d.ema50Colour; 100 -> d.ema100Colour; else -> d.ema200Colour }
            ColourPick("EMA $n colour", colour, std) { set(when (n) { 50 -> o.copy(ema50Colour = it); 100 -> o.copy(ema100Colour = it); else -> o.copy(ema200Colour = it) }) }
            Choices((1..5).map { it to "$it" }, width) { set(when (n) { 50 -> o.copy(ema50Width = it); 100 -> o.copy(ema100Width = it); else -> o.copy(ema200Width = it) }) }
        }
    }

    SectionLabel("VWAP")
    SettingSwitch("Show VWAP", o.showVwap, { set(o.copy(showVwap = it)) }, "From the broker's midnight each day.")
    if (o.showVwap) Column(Modifier.padding(start = 12.dp)) {
        ColourPick("VWAP colour", o.vwapColour, d.vwapColour) { set(o.copy(vwapColour = it)) }
        Choices((1..5).map { it to "$it" }, o.vwapWidth) { set(o.copy(vwapWidth = it)) }
    }

    SectionLabel("Fair value gaps")
    SettingSwitch("Show fair value gaps", o.showFvg, { set(o.copy(showFvg = it)) })
    if (o.showFvg) {
        SettingSwitch("Bullish gaps", o.showBullFvg, { set(o.copy(showBullFvg = it)) })
        SettingSwitch("Bearish gaps", o.showBearFvg, { set(o.copy(showBearFvg = it)) })
        SettingSwitch("Gap text", o.fvgText, { set(o.copy(fvgText = it)) })
        SettingSwitch("50% midpoint", o.fvgMid, { set(o.copy(fvgMid = it)) })
        SettingSwitch("Remove when a candle closes beyond the gap", o.fvgRemoveOnClose, { set(o.copy(fvgRemoveOnClose = it)) })
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            NumberField("Box length (candles)", o.fvgLength, 3..200, Modifier.weight(1f)) { set(o.copy(fvgLength = it)) }
            NumberField("Most gaps shown", o.fvgMax, 1..500, Modifier.weight(1f)) { set(o.copy(fvgMax = it)) }
        }
        Text("Zone transparency", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(top = 6.dp))
        Choices(listOf(50, 70, 85, 95).map { it to "$it%" }, o.fvgTransparency) { set(o.copy(fvgTransparency = it)) }
        ColourPick("Bullish gap", o.bullFvgColour, d.bullFvgColour) { set(o.copy(bullFvgColour = it)) }
        ColourPick("Bearish gap", o.bearFvgColour, d.bearFvgColour) { set(o.copy(bearFvgColour = it)) }
        ColourPick("Bullish 50% line", o.bullMidColour, d.bullMidColour) { set(o.copy(bullMidColour = it)) }
        ColourPick("Bearish 50% line", o.bearMidColour, d.bearMidColour) { set(o.copy(bearMidColour = it)) }
    }
    ResetButton(o != OltgSettings(enabled = o.enabled)) { set(o.reset()) }
}

private data class Quad4(val n: Int, val on: Boolean, val colour: Long, val width: Int)
