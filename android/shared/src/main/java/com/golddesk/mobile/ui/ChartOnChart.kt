package com.golddesk.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.material.icons.filled.AutoAwesome
import androidx.compose.material.icons.filled.Mic
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.OpenInFull
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.filled.Visibility
import androidx.compose.material.icons.filled.VisibilityOff
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.ChartShown

/** One thing on the chart, as its list shows it. A control that is null does not apply to it. */
internal class OnChart(
    /** Its name in `chart_hidden`, which is also what tells two rows apart. */
    val key: String,
    val name: String,
    val hidden: Boolean,
    /** Null for one that is only on or off. */
    val onHide: (() -> Unit)?,
    val onRemove: () -> Unit,
    val script: Boolean = false,
    val colour: Color? = null,
    /** Why it is not drawn, in a few words, when it should be. */
    val problem: String? = null,
    /** It has been put on the chart, out of its own pane. */
    val placed: Boolean = false,
    val onPlace: (() -> Unit)? = null,
    val placedWords: String = "Back to its own pane",
    val onSettings: (() -> Unit)? = null,
)

internal object OnChartWords {
    /** "3 on the chart", "Nothing added", and how many of them could not be drawn. */
    fun title(rows: List<OnChart>): String {
        val failed = rows.count { it.problem != null }
        return (if (rows.isEmpty()) "Nothing added" else "${rows.size} on the chart") + if (failed > 0) ", ▲ $failed not drawn" else ""
    }
}

/** "N on the chart ▾": everything added, each with its own controls, and the way to add more. */
@Composable
internal fun OnChartList(rows: List<OnChart>, open: Boolean, onOpen: (Boolean) -> Unit, onAdd: () -> Unit, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    Surface(modifier.testTag("on-chart"), color = scheme.background.copy(alpha = if (open) 0.94f else 0.8f), shape = RoundedCornerShape(Radius.control),
        border = if (open) BorderStroke(1.dp, scheme.outline) else null) {
        Column(if (open) Modifier.widthIn(max = 330.dp) else Modifier) {
            Text(
                OnChartWords.title(rows) + if (open) " ▴" else " ▾", style = MaterialTheme.typography.labelLarge, color = scheme.onSurface, maxLines = 1,
                modifier = Modifier.clickable(onClickLabel = if (open) "Close the list" else "Show what is on the chart", role = Role.Button) { onOpen(!open) }
                    .heightIn(min = 32.dp).padding(horizontal = 8.dp, vertical = 7.dp).testTag("on-chart-title"),
            )
            if (open) {
                Column(Modifier.heightIn(max = 260.dp).verticalScroll(rememberScrollState())) {
                    for (r in rows) Row(Modifier.fillMaxWidth().padding(start = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                r.name, style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                                color = if (r.hidden) scheme.onSurfaceVariant else r.colour ?: scheme.onSurface,
                            )
                            val under = listOfNotNull(if (r.script) "script" else null, if (r.hidden) "hidden" else null, r.problem?.let { "▲ $it" }).joinToString(", ")
                            if (under.isNotEmpty()) Text(under, style = MaterialTheme.typography.labelSmall, color = if (r.problem != null) WarnAmber else scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        r.onPlace?.takeIf { !r.hidden }?.let { place ->
                            IconButton(onClick = place) { Icon(Icons.Filled.OpenInFull, (if (r.placed) r.placedWords else "Place on the chart") + ": ${r.name}", tint = if (r.placed) scheme.primary else scheme.onSurfaceVariant) }
                        }
                        r.onHide?.let { hide -> IconButton(onClick = hide) { Icon(if (r.hidden) Icons.Filled.VisibilityOff else Icons.Filled.Visibility, (if (r.hidden) "Show " else "Hide ") + r.name) } }
                        r.onSettings?.let { IconButton(onClick = it) { Icon(Icons.Filled.Settings, "${r.name} settings") } }
                        IconButton(onClick = r.onRemove) { Icon(Icons.Filled.Close, "Remove ${r.name}") }
                    }
                }
                TextButton(onClick = onAdd, modifier = Modifier.heightIn(min = MinTap)) { Text("+ Add a script or study") }
            }
        }
    }
}

/**
 * While you talk to the chart: what has been heard, Cancel to drop it and Stop to send it. A row above the chart,
 * never over it, so no price, level or warning is hidden at any text size.
 */
@Composable
internal fun ChartVoiceBar(heard: String, working: Boolean, market: String, onCancel: () -> Unit, onStop: () -> Unit, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    Surface(modifier.fillMaxWidth().testTag("chart-voice-banner"), color = scheme.surfaceVariant) {
        Row(Modifier.padding(start = 12.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                when {
                    working -> "Working out what you said…"
                    heard.isNotBlank() -> heard
                    else -> "Listening. Ask about $market"
                },
                style = MaterialTheme.typography.bodyMedium, color = scheme.onSurface, maxLines = 2, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).padding(vertical = 8.dp),
            )
            TextButton(onClick = onCancel, modifier = Modifier.heightIn(min = MinTap).testTag("chart-voice-cancel")) { Text("Cancel") }
            if (!working) TextButton(onClick = onStop, modifier = Modifier.heightIn(min = MinTap).testTag("chart-voice-stop")) {
                Icon(Icons.Filled.Stop, null, tint = scheme.error)
                Text("Stop", color = scheme.error)
            }
        }
    }
}

/**
 * The row above the chart: [status] on the left, which slides sideways when there is not room for it, then Talk and AI,
 * which always keep their size. [onTalk] is null where the phone cannot listen; [onClearAi] where the AI has drawn nothing.
 */
@Composable
internal fun ChartTalkRow(onTalk: (() -> Unit)?, onAi: () -> Unit, onClearAi: (() -> Unit)?, modifier: Modifier = Modifier, status: @Composable () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Row(modifier.fillMaxWidth().heightIn(min = MinTap).padding(start = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            status()
            onClearAi?.let { TextButton(onClick = it, modifier = Modifier.heightIn(min = MinTap).testTag("chart-clear-ai-lines-button")) { Text("Clear AI lines", maxLines = 1, softWrap = false) } }
        }
        onTalk?.let {
            TextButton(onClick = it, modifier = Modifier.heightIn(min = MinTap).testTag("chart-talk-ai-button")) {
                Icon(Icons.Filled.Mic, null, tint = scheme.primary)
                Text("Talk", maxLines = 1, softWrap = false)
            }
        }
        TextButton(onClick = onAi, modifier = Modifier.heightIn(min = MinTap).testTag("chart-fast-ai-button")) {
            Icon(Icons.Filled.AutoAwesome, null, tint = scheme.primary)
            Text("AI", maxLines = 1, softWrap = false)
        }
    }
}

/** A switch on the row over the chart. [on] null: it does something once, and is never on. */
internal class ChartSwitch(val label: String, val on: Boolean?, val onPress: () -> Unit)

/** What shows on the chart and where. Nothing here removes anything. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ChartLayout(
    /** "top", "bottom", "chart" or "hidden". */
    barPlace: String,
    onBarPlace: (String) -> Unit,
    oneClick: Boolean,
    onOneClick: () -> Unit,
    charts: Int,
    maxCharts: Int,
    onCharts: (Int) -> Unit,
    onEqualHeights: () -> Unit,
    shows: (String) -> Boolean,
    onShow: (String, Boolean) -> Unit,
    volume: Boolean,
    onVolume: () -> Unit,
    onStandard: () -> Unit,
) {
    SectionTitle("Buy and Sell bar")
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for ((key, label) in listOf("top" to "Top", "bottom" to "Bottom", "chart" to "On the chart", "hidden" to "Hidden"))
            FilterChip(selected = barPlace == key, onClick = { onBarPlace(key) }, label = { Text((if (barPlace == key) "✓ " else "") + label) }, modifier = Modifier.heightIn(min = MinTap))
    }
    Hint(when (barPlace) {
        "top" -> "A bar under the chart toolbar, as in MT5."
        "bottom" -> "A bar above the tabs, in the thumb zone."
        "chart" -> "Two prices over the bottom left of the chart, so the candles keep the screen. Tap the size between them to change it."
        else -> "No Buy and Sell on the chart. Limit and stop orders and the full ticket still work."
    })
    if (barPlace != "hidden") Hint("Drag Buy or Sell onto the chart and let go at your price. Nothing is sent until you place it.")
    SwitchLine("1-click trading", "Buy and Sell send at once, with no confirmation", oneClick) { onOneClick() }
    SectionTitle("Charts")
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for (n in 1..maxCharts) FilterChip(
            selected = charts == n, onClick = { onCharts(n) },
            label = { Text((if (charts == n) "✓ " else "") + when (n) { 1 -> "One chart"; 4 -> "4, 2×2 grid"; else -> "$n, stacked" }) },
            modifier = Modifier.heightIn(min = MinTap),
        )
        if (charts > 1) TextButton(onClick = onEqualHeights, modifier = Modifier.heightIn(min = MinTap)) { Text("Equal heights") }
    }
    SectionTitle("Show on the chart")
    for ((key, title, line) in ChartShown.WORDS) SwitchLine(title, line ?: "", shows(key)) { onShow(key, it) }
    SwitchLine("Volume", "Drag its name to move it. Press the name to change its size.", volume) { onVolume() }
    TextButton(onClick = onStandard, modifier = Modifier.heightIn(min = MinTap)) { Text("Back to standard") }
}

/**
 * The quick panel: a tap on the chart puts what you reach for mid-trade beside
 * your finger, in words. It opens away from the tap, so the candle you pressed
 * stays in view. A tap outside it, or back, puts it away.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun QuickPanel(at: Offset, timeframes: List<String>, current: String, onTimeframe: (String) -> Unit, actions: List<ChartSwitch>, onDismiss: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    BackHandler(onBack = onDismiss)
    Box(Modifier.fillMaxSize().clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClickLabel = "Close", onClick = onDismiss))
    Layout(content = {
        Surface(Modifier.width(236.dp).testTag("quick-panel"), color = scheme.surface, shape = RoundedCornerShape(Radius.panel), border = BorderStroke(1.dp, scheme.outline), tonalElevation = 6.dp) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(6.dp)) {
                FlowRow {
                    for (tf in timeframes) QuickChoice(tf, tf == current) { onTimeframe(tf); onDismiss() }
                }
                FlowRow { for (a in actions) QuickChoice(a.label, a.on == true) { a.onPress(); onDismiss() } }
            }
        }
    }) { measurables, constraints ->
        val gap = 18.dp.roundToPx()
        val panel = measurables.single().measure(constraints.copy(minWidth = 0, minHeight = 0))
        val (x, y) = beside(at, panel.width, panel.height, constraints.maxWidth, constraints.maxHeight, gap)
        layout(constraints.maxWidth, constraints.maxHeight) { panel.place(x, y) }
    }
}

/** Right of the finger when it fits, else left, else whatever keeps it whole. */
internal fun beside(at: Offset, w: Int, h: Int, maxW: Int, maxH: Int, gap: Int): Pair<Int, Int> {
    val right = at.x.toInt() + gap
    val left = at.x.toInt() - gap - w
    val x = if (right + w <= maxW) right else if (left >= 0) left else (maxW - w) / 2
    // No room at either side: above or below, never on top of the price that was pressed.
    val y = if (right + w <= maxW || left >= 0) at.y.toInt() - h / 2
        else if (at.y.toInt() - gap - h >= 0) at.y.toInt() - gap - h else at.y.toInt() + gap
    return x.coerceIn(0, (maxW - w).coerceAtLeast(0)) to y.coerceIn(0, (maxH - h).coerceAtLeast(0))
}

@Composable
private fun QuickChoice(label: String, on: Boolean, onClick: () -> Unit) = Text(
    label, style = MaterialTheme.typography.labelLarge, maxLines = 1,
    color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
    textDecoration = if (on) TextDecoration.Underline else null,
    modifier = Modifier.clickable(role = Role.Button, onClick = onClick).semantics { role = Role.Button; if (on) stateDescription = "On" }
        .heightIn(min = MinTap).padding(horizontal = 10.dp, vertical = 12.dp),
)
