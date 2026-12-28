package com.golddesk.mobile.ui

import com.golddesk.mobile.data.RunMode

import androidx.compose.ui.platform.LocalDensity
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.text.drawText
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.Backtest
import com.golddesk.mobile.data.StrategyBuilder

/*
 * The pieces the Strategy lab is built from: the one row per strategy, the
 * sheet before one trades real money, the ticked segmented choice, the
 * pictures on the entry templates and the stop-and-target step, and the
 * Test it result.
 */

/** The colour for a status tone; always drawn with its shape and word. */
@Composable
internal fun toneColour(t: StrategyLabWords.Tone): Color = when (t) {
    StrategyLabWords.Tone.OK -> ProfitGreen
    StrategyLabWords.Tone.CAUTION -> WarnAmber
    StrategyLabWords.Tone.OFF -> MaterialTheme.colorScheme.onSurfaceVariant
}

/** The small amber "Unverified edge" badge when out-of-sample walk-forward did not pass. */
@Composable
internal fun NoEdgeBadge() {
    Surface(shape = RoundedCornerShape(Radius.chip), color = Color.Transparent, border = BorderStroke(1.dp, WarnAmber)) {
        Text("▲ Unverified edge", style = MaterialTheme.typography.labelSmall, color = WarnAmber, modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
    }
}

/** "Bars only", "M1 path" or "Real ticks": what a replay's exits were read from. */
@Composable
internal fun QualityBadge(b: Backtest) {
    Surface(shape = RoundedCornerShape(Radius.chip), color = Color.Transparent, border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
        modifier = Modifier.testTag("data-quality")) {
        Text(BacktestWords.quality(b), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
    }
}

/**
 * One strategy: its name, where it trades, its status, what is open and what
 * closed today, and one switch. Tapping the row opens it.
 */
@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
internal fun StrategyRowCard(
    row: StrategyLabWords.Row,
    armed: Boolean,
    currency: String,
    label: (String) -> String,
    busy: Boolean,
    onMode: (RunMode) -> Unit,
    onOpen: () -> Unit,
    onMenu: (() -> Unit)? = null,
) {
    val scheme = MaterialTheme.colorScheme
    val status = StrategyLabWords.status(row.on, armed, row.stats, row.mode == RunMode.ALERT)
    Surface(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.card))
            .combinedClickable(onClick = onOpen, onLongClick = onMenu, onLongClickLabel = onMenu?.let { "More for ${row.name}" })
            .testTag("strategy-row-${row.id}"),
        shape = RoundedCornerShape(Radius.card), color = scheme.surface, border = BorderStroke(1.dp, scheme.outline),
    ) {
      Column {
        Row(Modifier.padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(row.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                    row.stats?.health?.let { RegimeHealthPill(it) }
                    if (row.unproven) NoEdgeBadge()
                }
                Text(StrategyLabWords.where(row, label), style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1)
                Text(status.text, style = MaterialTheme.typography.labelMedium, color = toneColour(status.tone))
                StrategyLabWords.notice(row.stats)?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, modifier = Modifier.testTag("strategy-notice-${row.id}")) }
                val amounts = StrategyLabWords.rowAmounts(row.stats, currency)
                if (amounts.isNotEmpty()) WrapRow {
                    for (a in amounts) Text(a.text, style = MaterialTheme.typography.labelMedium, color = moneyColour(a.value))
                }
            }
        }
        ModeChoice(row.mode, enabled = !busy, tag = "strategy-mode-${row.id}", onMode = onMode,
            modifier = Modifier.padding(start = 12.dp, end = 12.dp, bottom = 12.dp), name = row.name)
      }
    }
}

/**
 * What a swipe or a long press on a strategy offers: open it, edit it, make a
 * copy, switch it off, or delete it (which asks first). Edit and copy only
 * for the owner's own strategies.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun StrategyActionsSheet(
    row: StrategyLabWords.Row,
    busy: Boolean,
    onOpen: () -> Unit,
    onEdit: (() -> Unit)?,
    onDuplicate: (() -> Unit)?,
    onTurnOff: (() -> Unit)?,
    onDelete: () -> Unit,
    onDismiss: () -> Unit,
) {
    var deleting by remember(row.id) { mutableStateOf(false) }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        if (deleting) {
            DestructiveConfirmBody(
                title = StrategyLabWords.removeWords(row).title,
                body = StrategyLabWords.removeWords(row).body,
                confirm = StrategyLabWords.removeWords(row).confirm, onConfirm = onDelete, onDismiss = { deleting = false },
            )
            return@ModalBottomSheet
        }
        Column(Modifier.fillMaxWidth().padding(horizontal = Space.l).padding(bottom = Space.xl).testTag("strategy-actions-${row.id}"),
            verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Text(row.name, style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(if (row.on) "On: " + row.mode.label else "Off", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.height(Space.s))
            SheetItem("Open", "strategy-action-open", busy, onClick = onOpen)
            if (onEdit != null) SheetItem("Edit", "strategy-action-edit", busy, onClick = onEdit)
            if (onDuplicate != null) SheetItem("Duplicate", "strategy-action-duplicate", busy, onClick = onDuplicate)
            if (onTurnOff != null) SheetItem("Turn off", "strategy-action-off", busy, onClick = onTurnOff)
            SheetItem(StrategyLabWords.removeWords(row).action, "strategy-action-delete", busy, danger = true) { deleting = true }
        }
    }
}

/** One full-width choice in an actions sheet; [danger] in the loss colour. */
@Composable
private fun SheetItem(label: String, tag: String, busy: Boolean, danger: Boolean = false, onClick: () -> Unit) {
    TextButton(onClick = onClick, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag(tag),
        colors = ButtonDefaults.textButtonColors(contentColor = if (danger) LossRed else MaterialTheme.colorScheme.onSurface)) {
        Text(label, style = MaterialTheme.typography.titleMedium, modifier = Modifier.fillMaxWidth())
    }
}

/** Short items side by side that move to the next line instead of squeezing. */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
internal fun WrapRow(content: @Composable () -> Unit) {
    androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) { content() }
}

/**
 * Off · Alert · Auto, one tap. Runs on this phone's engine. Auto asks once
 * (real money); Alert and Off never ask.
 */
@Composable
internal fun ModeChoice(mode: RunMode, enabled: Boolean, tag: String, onMode: (RunMode) -> Unit, modifier: Modifier = Modifier, name: String? = null,
                        modes: List<RunMode> = RunMode.values().toList()) {
    PillChoice(modes.map { it.key to it.label }, mode.key, enabled, { onMode(RunMode.of(it)) }, modifier.testTag(tag),
        describe = name?.let { n -> { label: String -> "$n $label" } })
}

/** The sheet before a strategy trades real money: what it will do, then "Turn on · real money" or "Keep it off". */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun TurnOnSheet(words: StrategyLabWords.TurnOn, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = Space.l).padding(bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.m)) {
            Text(words.title, style = MaterialTheme.typography.headlineMedium)
            words.warning?.let { Text("▲ $it", style = MaterialTheme.typography.bodyMedium, color = WarnAmber) }
            for (line in words.lines) Text(line, style = MaterialTheme.typography.bodyMedium)
            Button(onClick = onConfirm, shape = RoundedCornerShape(Radius.control),
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("turn-on-confirm")) { Text("Auto · real money") }
            TextButton(onClick = onDismiss, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Not now") }
        }
    }
}

/** A choice of up to four, full width, the chosen one ticked (DESIGN.md, Choices). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun <T> Segments(options: List<Pair<T, String>>, selected: T?, enabled: Boolean = true, onSelect: (T) -> Unit) {
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().height(IntrinsicSize.Max)) {
        options.forEachIndexed { i, (value, label) ->
            SegmentedButton(
                selected = value == selected, onClick = { onSelect(value) }, enabled = enabled,
                shape = SegmentedButtonDefaults.itemShape(i, options.size), modifier = Modifier.heightIn(min = MinTap).fillMaxHeight(),
                // Two lines: at large text one cut "Stop limit" to "Stop", the name of another order.
            ) { WholeWords(label) }
        }
    }
}

/** Up to two lines, broken only between words: a word too wide for its place is drawn smaller, not split or cut. */
@Composable
private fun WholeWords(label: String) {
    val style = MaterialTheme.typography.labelMedium
    val fontScale = LocalDensity.current.fontScale
    var share by remember(label, fontScale) { mutableFloatStateOf(1f) }
    Text(label, maxLines = 2, textAlign = TextAlign.Center, style = style.copy(fontSize = style.fontSize * share, lineHeight = style.lineHeight * share),
        onTextLayout = { if (share > 0.5f && (it.hasVisualOverflow || splitsAWord(label, (0 until it.lineCount - 1).map { n -> it.getLineEnd(n) }))) share -= 0.1f })
}

/** Whether any of the line [ends] falls inside a word of [text]. */
internal fun splitsAWord(text: String, ends: List<Int>): Boolean =
    ends.any { it in 1 until text.length && !text[it - 1].isWhitespace() && !text[it].isWhitespace() && text[it - 1] != '-' && text[it - 1] != '/' }

/** Step n of [count]: a dot per step, the current one in the accent and wider, done ones filled. */
@Composable
internal fun StepDots(current: Int, count: Int) {
    val scheme = MaterialTheme.colorScheme
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.semantics { contentDescription = "Step ${current + 1} of $count" }) {
        for (i in 0 until count) {
            val w = if (i == current) 20.dp else 8.dp
            Box(Modifier.height(8.dp).width(w).clip(CircleShape).background(
                when { i == current -> scheme.primary; i < current -> scheme.onSurfaceVariant; else -> scheme.outline }))
        }
    }
}

// ---- pictures ---------------------------------------------------------------

private data class Candle(val o: Float, val h: Float, val l: Float, val c: Float)

/** Prices 0 (bottom) to 1 (top) for each template's little chart. */
private fun candlesFor(p: StrategyBuilder.Picture): Pair<List<Candle>, List<Float>> {
    fun cs(vararg v: Float) = v.toList().chunked(4).map { Candle(it[0], it[1], it[2], it[3]) }
    return when (p) {
        StrategyBuilder.Picture.BREAKOUT -> cs(.45f,.6f,.35f,.5f, .5f,.62f,.4f,.42f, .42f,.58f,.36f,.55f, .55f,.62f,.4f,.45f, .45f,.6f,.38f,.52f, .52f,.9f,.5f,.86f) to listOf(.62f, .36f)
        StrategyBuilder.Picture.PULLBACK -> cs(.2f,.32f,.15f,.3f, .3f,.45f,.28f,.43f, .43f,.6f,.4f,.57f, .57f,.6f,.42f,.45f, .45f,.5f,.38f,.48f, .48f,.75f,.46f,.72f) to emptyList()
        StrategyBuilder.Picture.RANGE -> cs(.6f,.72f,.55f,.68f, .68f,.74f,.4f,.45f, .45f,.5f,.3f,.35f, .35f,.42f,.24f,.3f, .3f,.5f,.2f,.46f, .46f,.62f,.42f,.6f) to listOf(.75f, .24f)
        StrategyBuilder.Picture.SWEEP -> cs(.55f,.65f,.45f,.5f, .5f,.55f,.38f,.42f, .42f,.5f,.36f,.47f, .47f,.52f,.37f,.4f, .4f,.44f,.2f,.43f, .43f,.7f,.42f,.66f) to listOf(.36f)
        StrategyBuilder.Picture.GAP -> cs(.3f,.38f,.25f,.35f, .35f,.7f,.34f,.66f, .66f,.8f,.6f,.76f, .76f,.78f,.55f,.58f, .58f,.62f,.47f,.55f, .55f,.82f,.52f,.8f) to listOf(.6f, .38f)
        StrategyBuilder.Picture.SESSION -> cs(.45f,.58f,.4f,.55f, .55f,.6f,.42f,.47f, .47f,.75f,.45f,.72f, .72f,.76f,.58f,.62f, .62f,.7f,.58f,.68f, .68f,.85f,.65f,.82f) to listOf(.6f)
        StrategyBuilder.Picture.STRUCTURE -> cs(.3f,.45f,.25f,.42f, .42f,.6f,.4f,.55f, .55f,.58f,.4f,.44f, .44f,.52f,.38f,.5f, .5f,.62f,.48f,.58f, .58f,.82f,.56f,.8f) to listOf(.6f)
        StrategyBuilder.Picture.LEVEL -> cs(.7f,.75f,.55f,.58f, .58f,.62f,.4f,.44f, .44f,.48f,.3f,.38f, .38f,.45f,.31f,.42f, .42f,.58f,.4f,.55f, .55f,.7f,.52f,.66f) to listOf(.31f)
        StrategyBuilder.Picture.TRENDLINE -> cs(.8f,.85f,.7f,.72f, .72f,.75f,.6f,.62f, .62f,.66f,.52f,.55f, .55f,.58f,.45f,.5f, .5f,.62f,.48f,.6f, .6f,.75f,.58f,.72f) to emptyList()
        // Up to last week's high, a poke above it, the next candle fails and closes back under: sell towards the low.
        StrategyBuilder.Picture.FAILED_BREAK -> cs(.4f,.5f,.36f,.48f, .48f,.6f,.46f,.58f, .58f,.68f,.55f,.66f, .66f,.82f,.64f,.72f, .72f,.8f,.6f,.62f, .62f,.64f,.42f,.45f) to listOf(.7f, .3f)
        // Three lines bunched together; price climbs into them and is pushed back.
        StrategyBuilder.Picture.CLUSTER -> cs(.3f,.4f,.28f,.38f, .38f,.5f,.36f,.48f, .48f,.6f,.46f,.58f, .58f,.68f,.56f,.66f, .66f,.7f,.62f,.69f, .69f,.8f,.58f,.6f) to listOf(.73f, .76f, .79f)
        // Rising above a VWAP line, a dip that touches it, then away again.
        StrategyBuilder.Picture.VWAP -> cs(.3f,.42f,.28f,.4f, .4f,.55f,.38f,.52f, .52f,.62f,.5f,.6f, .6f,.62f,.47f,.5f, .5f,.53f,.44f,.51f, .51f,.74f,.5f,.72f) to listOf(.46f)
        // A down candle, a break up, and the first return into that candle's range.
        StrategyBuilder.Picture.ORDER_BLOCK -> cs(.5f,.52f,.36f,.38f, .38f,.62f,.37f,.6f, .6f,.78f,.58f,.76f, .76f,.78f,.6f,.62f, .62f,.64f,.46f,.5f, .5f,.7f,.44f,.68f) to listOf(.5f, .38f)
        // Up to a top, down to the middle line, up to a matching top, then down through the line.
        StrategyBuilder.Picture.DOUBLE -> cs(.4f,.75f,.38f,.72f, .72f,.74f,.5f,.52f, .52f,.76f,.5f,.73f, .73f,.75f,.55f,.57f, .57f,.6f,.44f,.46f, .46f,.5f,.3f,.33f) to listOf(.75f, .5f)
        // Falling, then turning up: the fast average crosses above the slow one on the last candle.
        StrategyBuilder.Picture.CROSS -> cs(.7f,.74f,.6f,.62f, .62f,.64f,.48f,.5f, .5f,.52f,.38f,.42f, .42f,.5f,.36f,.48f, .48f,.6f,.46f,.58f, .58f,.76f,.56f,.74f) to emptyList()
    }
}

/** A template's little chart: six candles scaled to fill it, its level lines dashed, the entry candle in the accent. */
@Composable
internal fun TemplatePicture(p: StrategyBuilder.Picture, modifier: Modifier = Modifier) {
    val (candles, levels) = candlesFor(p)
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val line = MaterialTheme.colorScheme.outline
    val accent = MaterialTheme.colorScheme.primary
    Canvas(modifier.size(width = 84.dp, height = 64.dp)) {
        val lo = (candles.minOf { it.l } - 0.04f); val hi = (candles.maxOf { it.h } + 0.04f)
        val step = size.width / candles.size
        val stroke = 1.6.dp.toPx()
        fun y(v: Float) = size.height * (1f - (v - lo) / (hi - lo))
        val dash = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 3.dp.toPx()))
        for (lv in levels) drawLine(line, Offset(0f, y(lv)), Offset(size.width, y(lv)), stroke, pathEffect = dash)
        if (p == StrategyBuilder.Picture.TRENDLINE) drawLine(line, Offset(0f, y(.9f)), Offset(size.width, y(.42f)), stroke, pathEffect = dash)
        if (p == StrategyBuilder.Picture.PULLBACK) drawLine(line, Offset(0f, y(.18f)), Offset(size.width, y(.62f)), stroke, pathEffect = dash)
        if (p == StrategyBuilder.Picture.CROSS) {
            // The slow average drifting down, the fast one dipping under it and back up through it.
            drawLine(line, Offset(0f, y(.68f)), Offset(size.width, y(.5f)), stroke, pathEffect = dash)
            drawLine(line, Offset(0f, y(.72f)), Offset(size.width * .45f, y(.42f)), stroke)
            drawLine(line, Offset(size.width * .45f, y(.42f)), Offset(size.width, y(.66f)), stroke)
        }
        candles.forEachIndexed { i, c ->
            val colour = if (i == candles.lastIndex) accent else muted
            val x = step * i + step / 2
            drawLine(colour, Offset(x, y(c.h)), Offset(x, y(c.l)), stroke)
            val top = y(maxOf(c.o, c.c)); val bottom = y(minOf(c.o, c.c))
            val w = step * 0.6f
            if (c.c >= c.o) drawRect(colour, Offset(x - w / 2, top), Size(w, maxOf(stroke, bottom - top)))
            else drawRect(colour, Offset(x - w / 2, top), Size(w, maxOf(stroke, bottom - top)), style = androidx.compose.ui.graphics.drawscope.Stroke(stroke))
        }
    }
}

/**
 * The stop and target as they will sit around an entry: the stop one unit
 * below, the target [tpR] units above, drawn to scale with each line named
 * beside it, so the picture changes as the numbers do.
 */
@Composable
internal fun StopTargetPicture(stopWords: String, tpR: Double, modifier: Modifier = Modifier, ownAim: String? = null) {
    val up = ProfitGreen
    val down = LossRed
    val ink = MaterialTheme.colorScheme.onSurface
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val measurer = androidx.compose.ui.text.rememberTextMeasurer()
    val style = MaterialTheme.typography.labelMedium
    val targetText = if (tpR > 0) "▲ Target · ${StrategyLabWords.num(tpR)}R" else if (ownAim != null) "▲ Target · $ownAim" else "▲ Target · ${StrategyLabWords.num(com.golddesk.mobile.data.StrategyBuilder.FALLBACK_TARGET_R)}R"
    Canvas(modifier.fillMaxWidth().height(170.dp).semantics { contentDescription = "$stopWords, " + (ownAim?.let { "target $it" } ?: StrategyLabWords.targetWords(tpR)) }) {
        val r = tpR.coerceIn(0.0, 6.0).toFloat()
        val unit = size.height / (1f + maxOf(r, 0.6f) + 0.5f)
        val entryY = size.height - unit * 1.25f
        val chartW = size.width * 0.55f
        val stroke = 2.dp.toPx()
        drawRect(down.copy(alpha = 0.16f), Offset(0f, entryY), Size(chartW, unit))
        if (r > 0) drawRect(up.copy(alpha = 0.16f), Offset(0f, entryY - unit * r), Size(chartW, unit * r))
        drawLine(ink, Offset(0f, entryY), Offset(chartW, entryY), stroke)
        drawLine(down, Offset(0f, entryY + unit), Offset(chartW, entryY + unit), stroke)
        if (r > 0) drawLine(up, Offset(0f, entryY - unit * r), Offset(chartW, entryY - unit * r), stroke)
        // A few candles walking from the entry towards the target.
        val path = listOf(0.25f, -0.05f, 0.3f, 0.55f, 0.9f)
        path.forEachIndexed { i, f ->
            val x = chartW * (0.12f + i * 0.19f)
            val c = entryY - unit * maxOf(r, 0.6f) * f
            val o = c + unit * 0.22f
            drawLine(muted, Offset(x, minOf(o, c) - unit * 0.12f), Offset(x, maxOf(o, c) + unit * 0.12f), stroke * 0.7f)
            drawRect(muted, Offset(x - 5.dp.toPx(), minOf(o, c)), Size(10.dp.toPx(), kotlin.math.abs(o - c)))
        }
        fun label(text: String, y: Float, colour: Color) {
            val m = measurer.measure(text, style.copy(color = colour))
            drawText(m, topLeft = Offset(chartW + 12.dp.toPx(), (y - m.size.height / 2f).coerceIn(0f, size.height - m.size.height)))
        }
        if (r > 0) label(targetText, entryY - unit * r, up) else label(targetText, entryY - unit * 0.6f, muted)
        label("Entry", entryY, ink)
        label("▼ $stopWords", entryY + unit, down)
    }
}


// ---- Test it ------------------------------------------------------------------

/**
 * The replay's verdict first, then four numbers, then its trades newest
 * first; tap one to see it on the chart ([loadBars] gives the prices). In a
 * group test, [all] names the copy that took each trade.
 */
@Composable
internal fun TestResult(
    b: Backtest, digits: Int = 2, onTradeHours: ((List<Int>) -> Unit)? = null,
    loadBars: ReviewBarLoader? = null, all: List<com.golddesk.mobile.data.Strategy> = emptyList(),
) {
    val v = StrategyLabWords.verdict(b)
    val fmt = androidx.compose.runtime.remember { java.text.SimpleDateFormat("d MMM HH:mm", java.util.Locale.UK) }
    var shown by remember(b.id, b.from, b.to, b.trades) { mutableStateOf(BacktestDepthWords.TRADES_PAGE) }
    var viewing by remember(b.id, b.from, b.to, b.trades) { mutableStateOf<com.golddesk.mobile.data.BacktestTrade?>(null) }
    viewing?.let { t -> TestTradeDialog(t, b, digits, all, loadBars) { viewing = null } }
    WorkspaceCard {
        Text((if (v.tone == StrategyLabWords.Tone.OK) "● " else "▲ ") + v.headline, style = MaterialTheme.typography.titleMedium, color = toneColour(v.tone))
        Text(v.detail, style = MaterialTheme.typography.bodyMedium)
        QualityBadge(b)
        BacktestDepthWords.dataNote(b)?.let { Hint(it) }
        BacktestDepthWords.flowNote(b)?.let { Hint(it) }
        if (b.trades > 0) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                WorkspaceMetric("Trades", b.trades.toString(), Modifier.weight(1f))
                WorkspaceMetric("Won", StrategyLabWords.winRate(b), Modifier.weight(1f))
                WorkspaceMetric("Result", StrategyLabWords.r(b.totalR), Modifier.weight(1f), moneyColour(b.totalR))
                WorkspaceMetric("Worst run", StrategyLabWords.worstRun(b), Modifier.weight(1f))
            }
            if (b.firstHalfTrades + b.secondHalfTrades > 0) {
                HalvesLine(b.firstHalfR, b.firstHalfTrades, b.secondHalfR, b.secondHalfTrades)
                if (b.profitFactor > 0) Hint("Profit factor ${"%.2f".format(java.util.Locale.UK, b.profitFactor)}: R won for each R lost.")
            }
            if (b.sample.isNotEmpty()) Text("Trades, newest first. Tap one to see it on the chart.", style = MaterialTheme.typography.labelLarge)
            for (t in BacktestDepthWords.tradesShown(b, shown)) {
                Row(Modifier.fillMaxWidth().clickable { viewing = t }.heightIn(min = MinTap).testTag("test-trade"), verticalAlignment = Alignment.CenterVertically) {
                    Text("${BacktestDepthWords.tradeTitle(t, all)} · ${fmt.format(java.util.Date(t.time * 1000))}", style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                    Text(StrategyLabWords.r(t.r), style = MaterialTheme.typography.labelMedium, color = moneyColour(t.r))
                }
            }
            val left = b.sample.size - shown
            if (left > 0) TextButton(onClick = { shown += BacktestDepthWords.TRADES_PAGE }, modifier = Modifier.heightIn(min = MinTap).testTag("test-trades-more")) {
                Text("Show ${minOf(left, BacktestDepthWords.TRADES_PAGE)} more")
            }
        }
        Hint("${b.bars} candles of ${b.symbol} ${b.timeframe}, after costs. ${BacktestWords.qualityHint(b)}")
    }
    b.robustness?.let { RobustnessCard(it) }
    if (b.trades > 0 && b.money.tradesSized + b.money.tradesTooSmall > 0) MoneyCard(b)
    if (b.trades > 0 && b.bySession.blocks.isNotEmpty()) SessionTable(b, onTradeHours)
}

/**
 * The closed trades on a starting balance at the strategy's risk %: the end
 * balance, the largest drop, the ratios, the balance and drop curves, the
 * months, and the trade list to share as CSV.
 */
@Composable
internal fun MoneyCard(b: Backtest) {
    val m = b.money
    val context = androidx.compose.ui.platform.LocalContext.current
    WorkspaceCard {
        Text("In money", style = MaterialTheme.typography.titleSmall, modifier = Modifier.testTag("backtest-money"))
        Hint(BacktestWords.moneyTitle(m))
        Text(BacktestWords.moneyHeadline(m), style = MaterialTheme.typography.titleMedium, color = moneyColour(m.netProfit))
        Text(BacktestWords.drawdownLine(m), style = MaterialTheme.typography.bodyMedium)
        Hint(BacktestWords.staminaLine(m))
        Hint(BacktestWords.ratiosLine(m))
        BacktestWords.tooSmallLine(m)?.let { Hint(it) }
        if (m.equity.size >= 2) {
            Text("Balance", style = MaterialTheme.typography.labelLarge)
            MoneyLine(listOf(m.startBalance) + m.equity.map { it.balance }, moneyColour(m.netProfit), Modifier.fillMaxWidth().height(56.dp))
            Text("Below the high, %", style = MaterialTheme.typography.labelLarge)
            MoneyLine(listOf(0.0) + m.equity.map { -it.drawdownPct }, MaterialTheme.colorScheme.onSurfaceVariant, Modifier.fillMaxWidth().height(36.dp))
        }
        if (m.monthly.isNotEmpty()) {
            Text("By month", style = MaterialTheme.typography.labelLarge)
            for (month in m.monthly.takeLast(12).reversed()) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(BacktestWords.monthLabel(month), style = MaterialTheme.typography.labelMedium, modifier = Modifier.weight(1f))
                    Text("${month.trades} · ${BacktestWords.signedMoney(month.profit, m.currency)}", style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(end = 12.dp))
                    Text(BacktestWords.signedPct(month.returnPct), style = MaterialTheme.typography.labelMedium, color = moneyColour(month.profit))
                }
            }
            if (m.monthly.size > 12) Hint("The last 12 of ${m.monthly.size} months.")
        }
        BacktestWords.csvNote(b)?.let { Hint(it) }
        androidx.compose.material3.OutlinedButton(onClick = {
            val send = android.content.Intent(android.content.Intent.ACTION_SEND).apply {
                type = "text/csv"
                putExtra(android.content.Intent.EXTRA_SUBJECT, "Backtest trades ${b.symbol} ${b.timeframe}")
                putExtra(android.content.Intent.EXTRA_TEXT, BacktestWords.csv(b))
            }
            context.startActivity(android.content.Intent.createChooser(send, "Export trades"))
        }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("export-trades")) { Text("Export trades as CSV") }
    }
}

/** A plain line through [values], scaled to its own range. */
@Composable
private fun MoneyLine(values: List<Double>, colour: Color, modifier: Modifier) {
    Canvas(modifier) {
        if (values.size < 2) return@Canvas
        val lo = values.min(); val hi = values.max(); val span = (hi - lo).takeIf { it > 0 } ?: 1.0
        val p = androidx.compose.ui.graphics.Path()
        values.forEachIndexed { i, v ->
            val x = i * size.width / (values.size - 1)
            val y = size.height - ((v - lo) / span).toFloat() * size.height
            if (i == 0) p.moveTo(x, y) else p.lineTo(x, y)
        }
        drawPath(p, colour, style = androidx.compose.ui.graphics.drawscope.Stroke(1.6.dp.toPx()))
    }
}

/**
 * When the trades opened, UK time: the market sessions, the hours blocks and
 * the weekdays, each with its trades, win rate, average and total R. Rows that
 * lost are marked ▼ and named underneath. "Trade only these hours" saves a
 * switched-off copy that keeps the hours that made money.
 */
@Composable
internal fun SessionTable(b: Backtest, onTradeHours: ((List<Int>) -> Unit)?) {
    var open by androidx.compose.runtime.remember(b) { androidx.compose.runtime.mutableStateOf(false) }
    WorkspaceCard {
        Text("By session, UK time", style = MaterialTheme.typography.titleSmall)
        BacktestWords.losersLine(b)?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = toneColour(StrategyLabWords.Tone.CAUTION)) }
            ?: Hint("● Every session made money or broke even.")
        for (row in b.bySession.sessions) SessionRow(row)
        androidx.compose.material3.TextButton(onClick = { open = !open }, modifier = Modifier.testTag("session-more")) {
            Text(if (open) "Hide hours and days" else "Show hours and days")
        }
        if (open) {
            Text("Hours", style = MaterialTheme.typography.labelLarge)
            for (row in b.bySession.blocks) SessionRow(row)
            Text("Days", style = MaterialTheme.typography.labelLarge)
            for (row in b.bySession.days.filter { it.trades > 0 }) SessionRow(row)
        }
        Hint("London and New York overlap, so the sessions do not add up to the total.")
        if (onTradeHours != null) {
            val mask = b.bySession.suggestedUkHours
            Hint(BacktestWords.hoursOffer(b))
            if (mask != null) androidx.compose.material3.OutlinedButton(onClick = { onTradeHours(mask) },
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("trade-these-hours")) { Text("Trade only these hours") }
        }
    }
}

@Composable
private fun SessionRow(row: com.golddesk.mobile.data.BucketStats) {
    Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(row.label, style = MaterialTheme.typography.bodyMedium)
            Text(BacktestWords.detail(row), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Text(if (row.trades > 0) BacktestWords.r(row.totalR) else "—", style = MaterialTheme.typography.labelLarge, color = moneyColour(row.totalR))
    }
}

/**
 * "Earlier half +4.5R (20) · later half +25.8R (26)": an edge that holds
 * shows in both, so a result made in one lucky stretch is easy to spot.
 */
@Composable
internal fun HalvesLine(firstR: Double, firstN: Int, secondR: Double, secondN: Int) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        WorkspaceMetric("Earlier half", "${StrategyLabWords.r(firstR)} · $firstN", Modifier.weight(1f), moneyColour(firstR))
        WorkspaceMetric("Later half", "${StrategyLabWords.r(secondR)} · $secondN", Modifier.weight(1f), moneyColour(secondR))
    }
    Hint(when {
        firstR > 0 && secondR > 0 -> "● Made money in both halves."
        firstR > 0 || secondR > 0 -> "▲ Made money in only one half: it may not last."
        else -> "▲ Lost in both halves."
    })
}

/** The primary action at the bottom of a page, full width (UX guide, layout rule 2). */
@Composable
internal fun BottomPrimary(label: String, enabled: Boolean = true, tag: String = label, onClick: () -> Unit) {
    Button(onClick = onClick, enabled = enabled, shape = RoundedCornerShape(Radius.control),
        colors = ButtonDefaults.buttonColors(),
        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag(tag)) { Text(label, style = MaterialTheme.typography.labelLarge) }
}

/**
 * What "Find the best settings" found: the strategy as it is, then the
 * variations best on the earlier half, each with the later half it was not
 * picked on. Only one that held in both may be applied; the recommended one
 * is marked.
 */
@Composable
internal fun OptimiseResult(o: com.golddesk.mobile.data.Optimised, onApply: (com.golddesk.mobile.data.Strategy) -> Unit) {
    WorkspaceCard {
        Text(o.summary, style = MaterialTheme.typography.titleSmall, color = if (o.best != null) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface)
        ScoredRow("As it is", o.current, recommended = false, onApply = null)
        o.ranked.forEachIndexed { i, s ->
            ScoredRow(s.label, s, recommended = o.best == i, onApply = if (s.holds) ({ onApply(s.strategy) }) else null)
        }
        if (o.ranked.isEmpty()) Hint("No variation had enough trades on the earlier half to judge.")
        Hint("Before spread and costs. Applying one changes the draft; you still save it.")
    }
}

@Composable
private fun ScoredRow(label: String, s: com.golddesk.mobile.data.Scored, recommended: Boolean, onApply: (() -> Unit)?) {
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text((if (recommended) "★ " else "") + label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
            if (onApply != null) androidx.compose.material3.TextButton(onClick = onApply, modifier = Modifier.testTag("apply-$label")) { Text(if (recommended) "Apply" else "Use") }
        }
        Text("${s.trades} trades · ${StrategyLabWords.r(s.totalR)} · earlier ${StrategyLabWords.r(s.firstHalfR)} · later ${StrategyLabWords.r(s.secondHalfR)}",
            style = MaterialTheme.typography.labelMedium, color = moneyColour(s.secondHalfR))
    }
}

/**
 * The money a test starts from: a start balance in the account's currency
 * and Compounding on or off. [onChange] gets the settings to test with and
 * whether the typed balance is one the engine would use (Test waits until it is).
 */
@Composable
internal fun MoneyControls(money: com.golddesk.mobile.data.BacktestMoneySettings, currency: String, enabled: Boolean = true,
                           onChange: (com.golddesk.mobile.data.BacktestMoneySettings, Boolean) -> Unit) {
    var typed by remember { mutableStateOf(plainNumber(money.startBalance)) }
    val issue = com.golddesk.mobile.data.BacktestMoneySettings.problem(typed)
    androidx.compose.material3.OutlinedTextField(typed, { t ->
            typed = t
            val v = com.golddesk.mobile.data.BacktestMoneySettings.parse(t)
            onChange(if (v != null) money.copy(startBalance = v) else money, v != null)
        },
        label = { Text(if (currency.isBlank()) "Start balance" else "Start balance ($currency)") },
        supportingText = { Text(issue ?: "Your account's balance when connected, else 10,000.") },
        singleLine = true, enabled = enabled, isError = issue != null,
        keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = androidx.compose.ui.text.input.KeyboardType.Decimal),
        modifier = Modifier.fillMaxWidth().testTag("test-start-balance"))
    SwitchLine("Compounding", if (money.compounding) "Each trade risks its share of the balance at the time, so wins and losses grow or shrink the next trade."
        else "Off: every trade risks its share of the start balance.", money.compounding, enabled = enabled) { on ->
        onChange(money.copy(compounding = on), issue == null)
    }
}
