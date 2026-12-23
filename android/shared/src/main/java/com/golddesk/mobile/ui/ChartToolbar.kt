package com.golddesk.mobile.ui

import androidx.compose.material.icons.filled.Menu
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.KeyboardDoubleArrowRight
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.Draw
import androidx.compose.material.icons.outlined.GpsNotFixed
import androidx.compose.material.icons.outlined.Insights
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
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
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.Timeframes

/** One overflow entry on the chart toolbar: its words and what it does. */
internal data class ToolbarAction(val label: String, /** Changes something in place: the menu stays open. */ val stays: Boolean = false, val onClick: () -> Unit)

/** The menu group that holds how the chart looks; Chart settings leads it. */
internal const val LOOK_GROUP = "Look"

/** The chart toolbar's icon buttons that may move into the ⋮ menu on a narrow phone. */
internal enum class ToolbarIconKind { CROSSHAIR, STUDIES, DRAW, ASSISTANT, ORDER }

/**
 * How the chart toolbar shares its width. The market and the timeframe come
 * first: the timeframe drop-down is how the member changes candles, so it is
 * never squeezed off the row. Icon buttons fill what is left, and the ones that
 * do not fit move into the ⋮ menu as words. The redesign's menu button and the
 * assistant pushed the timeframe off ordinary phones because nothing did this.
 *
 * Every button on the row goes through [plan], the menu button included.
 * Widths are the app's dp (the whole app is drawn at [DENSITY_SCALE]).
 */
internal object ChartToolbarLayout {
    /** Start padding of the row. */
    const val START = 4f
    /** The market button at its narrowest; a longer name ends in "…". */
    const val MARKET_MIN = 100f
    /** The timeframe button: "MN1 ▾" with the candle countdown under it, with a margin. */
    const val TIMEFRAME = 84f
    /** An icon button's width: 44 dp on the screen, so three fit beside the market on an ordinary phone. Its height stays [MinTap]. */
    const val ICON = 44f / DENSITY_SCALE

    /** The order icons leave the row in: the crosshair first (it is on the quick panel too), placing an order last. */
    val LEAVE_ORDER = listOf(ToolbarIconKind.CROSSHAIR, ToolbarIconKind.ASSISTANT, ToolbarIconKind.DRAW, ToolbarIconKind.STUDIES, ToolbarIconKind.ORDER)

    /** The icons on the row, the ones moved into ⋮, and the width left for market and timeframe. */
    data class Plan(val shown: List<ToolbarIconKind>, val inMenu: List<ToolbarIconKind>, val marketAndTimeframe: Float)

    /**
     * Which of [wanted] (in row order) stay on a row [width] wide, where each
     * icon and the ⋮ button are [tap] wide and the menu button, when there is
     * one, is [menu].
     */
    fun plan(width: Float, tap: Float, menu: Float?, wanted: List<ToolbarIconKind>): Plan {
        val fixed = START + (menu ?: 0f) + tap
        val left = width - fixed - (MARKET_MIN + TIMEFRAME)
        val room = if (left <= 0f) 0 else (left / tap).toInt()
        val leaving = LEAVE_ORDER.filter { it in wanted }.take((wanted.size - room).coerceAtLeast(0)).toSet()
        val shown = wanted.filter { it !in leaving }
        return Plan(shown, wanted.filter { it in leaving }, width - fixed - shown.size * tap)
    }
}

/**
 * The chart's one toolbar, and with the Buy and Sell bar all there is above the
 * candles: the market with the account it trades on under it, the timeframe
 * with its countdown under it, then studies, drawing, placing a limit or stop
 * order, and ⋮ for the rest. Nothing here has a row of its own.
 * The timeframe is one button that opens the picker, not a row of chips, and
 * it always keeps its place ([ChartToolbarLayout]).
 */
@Composable
internal fun ChartToolbar(
    marketLabel: String,
    symbols: List<String>,
    labelOf: (String) -> String,
    onSymbol: (String) -> Unit,
    crosshairOn: Boolean,
    onCrosshair: () -> Unit,
    onStudies: () -> Unit,
    timeframe: String,
    /** The short drop-down under the timeframe: the member's favourites, then More…. */
    favourites: List<String>,
    onPickTimeframe: (String) -> Unit,
    onMoreTimeframes: () -> Unit,
    /** Time left on the forming candle ("12:04"), MT5-style; null with no candles. */
    countdown: String?,
    onDraw: () -> Unit,
    onSettings: () -> Unit,
    /** What the ⋮ menu switches on the chart, then its groups. */
    shows: List<ChartSwitch>,
    groups: List<ChartMenuGroup>,
    /** Opens the app's menu; the chart draws no top bar of its own. */
    onMenu: (() -> Unit)? = null,
    /** Opens the assistant; null while the engine has none. */
    onAssistant: (() -> Unit)? = null,
    /** Under the market list: search the broker's markets and add one. */
    onAddMarket: (() -> Unit)? = null,
    /** Under the market list: remove markets from it. */
    onEditMarkets: (() -> Unit)? = null,
    /** The account orders go to, under the market's name; null hides it. */
    account: AccountWords.Chip? = null,
    onAccounts: () -> Unit = {},
    /** Limit and stop orders; null while no order can be placed. */
    onOrder: (() -> Unit)? = null,
) = BoxWithConstraints(Modifier.fillMaxWidth()) {
    val wanted = listOfNotNull(ToolbarIconKind.CROSSHAIR, ToolbarIconKind.STUDIES, ToolbarIconKind.DRAW, onAssistant?.let { ToolbarIconKind.ASSISTANT }, onOrder?.let { ToolbarIconKind.ORDER })
    val plan = ChartToolbarLayout.plan(maxWidth.value, ChartToolbarLayout.ICON, if (onMenu != null) ChartToolbarLayout.ICON else null, wanted)
    val crosshairWords = if (crosshairOn) "Hide the crosshair" else "Crosshair"
    Row(Modifier.fillMaxWidth().heightIn(min = MinTap).padding(start = ChartToolbarLayout.START.dp), verticalAlignment = Alignment.CenterVertically) {
        onMenu?.let { IconButton(onClick = it, modifier = Modifier.size(ChartToolbarLayout.ICON.dp, MinTap)) { Icon(Icons.Filled.Menu, "Menu") } }
        // "XAUUSD ▾ / ● live usd" and "M15 ▾ / 12:04": two controls, each with its second line.
        var symMenu by remember { mutableStateOf(false) }
        var tfMenu by remember { mutableStateOf(false) }
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
            // The timeframe is measured first and keeps its width; the market
            // takes what is left and a long name ends in "…".
            Box(Modifier.weight(1f, fill = false)) {
                TextButton(onClick = { symMenu = true }, contentPadding = PaddingValues(start = 6.dp, end = 0.dp), modifier = Modifier.heightIn(min = MinTap)) {
                    Column(Modifier.weight(1f, fill = false)) {
                        Text(marketLabel, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurface, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                        account?.let {
                            Text(it.short, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.testTag("chart-account").semantics { contentDescription = it.spoken })
                        }
                    }
                    Icon(Icons.Filled.ArrowDropDown, "Choose market", tint = MaterialTheme.colorScheme.primary)
                }
                DropdownMenu(expanded = symMenu, onDismissRequest = { symMenu = false }) {
                    account?.let { a ->
                        DropdownMenuItem(text = {
                            Column {
                                Text(a.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(a.state + ", switch account", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }, onClick = { symMenu = false; onAccounts() })
                        androidx.compose.material3.HorizontalDivider()
                    }
                    symbols.forEach { sym -> DropdownMenuItem(text = { Text(labelOf(sym)) }, onClick = { symMenu = false; onSymbol(sym) }) }
                    // Add or remove markets, as strategies are added and deleted.
                    onAddMarket?.let { add -> DropdownMenuItem(text = { Text("+ Add a market…", color = MaterialTheme.colorScheme.primary) }, onClick = { symMenu = false; add() }) }
                    onEditMarkets?.let { edit -> DropdownMenuItem(text = { Text("Edit your markets…") }, onClick = { symMenu = false; edit() }) }
                }
            }
            Box {
                TextButton(
                    onClick = { tfMenu = true },
                    contentPadding = PaddingValues(horizontal = 6.dp),
                    modifier = Modifier.sizeIn(minWidth = MinTap, minHeight = MinTap)
                        .semantics { contentDescription = "Timeframe ${Timeframes.words(timeframe)}. Change timeframe" },
                ) {
                    // The candle countdown sits under the timeframe, so the row stays narrow.
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        Text(timeframe, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurface, maxLines = 1, softWrap = false)
                        countdown?.let {
                            Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, softWrap = false,
                                modifier = Modifier.semantics { contentDescription = "Candle closes in $it" })
                        }
                    }
                    Icon(Icons.Filled.ArrowDropDown, null, tint = MaterialTheme.colorScheme.primary)
                }
                DropdownMenu(expanded = tfMenu, onDismissRequest = { tfMenu = false }) {
                    for (tf in favourites) DropdownMenuItem(
                        text = { Text((if (tf == timeframe) "✓ " else "") + tf + " ★") },
                        onClick = { tfMenu = false; onPickTimeframe(tf) },
                        modifier = Modifier.semantics { contentDescription = Timeframes.words(tf) + if (tf == timeframe) ", showing" else "" },
                    )
                    if (timeframe !in favourites) DropdownMenuItem(text = { Text("✓ $timeframe") }, onClick = { tfMenu = false })
                    DropdownMenuItem(text = { Text("More…") }, onClick = { tfMenu = false; onMoreTimeframes() })
                }
            }
        }
        for (icon in plan.shown) when (icon) {
            ToolbarIconKind.CROSSHAIR -> ToolbarIcon(crosshairOn, crosshairWords, onCrosshair) { Icon(Icons.Outlined.GpsNotFixed, null) }
            ToolbarIconKind.STUDIES -> ToolbarIcon(false, "Studies", onStudies) { Icon(Icons.Outlined.Insights, null) }
            ToolbarIconKind.DRAW -> ToolbarIcon(false, "Draw", onDraw) { Icon(Icons.Outlined.Draw, null) }
            ToolbarIconKind.ASSISTANT -> onAssistant?.let { open -> ToolbarIcon(false, "Assistant", open) { Icon(Icons.Outlined.AutoAwesome, null) } }
            ToolbarIconKind.ORDER -> onOrder?.let { open -> ToolbarIcon(false, "Limit or stop order", open) { PendingOrderIcon() } }
        }
        // Icons with no room on this phone lead the menu, in words. The crosshair goes under Look: holding the chart brings it up too.
        val moved = plan.inMenu.filter { it != ToolbarIconKind.CROSSHAIR }.mapNotNull { icon ->
            when (icon) {
                ToolbarIconKind.CROSSHAIR -> ToolbarAction(crosshairWords, onClick = onCrosshair)
                ToolbarIconKind.STUDIES -> ToolbarAction("Studies", onClick = onStudies)
                ToolbarIconKind.DRAW -> ToolbarAction("Draw", onClick = onDraw)
                ToolbarIconKind.ASSISTANT -> onAssistant?.let { ToolbarAction("Assistant", onClick = it) }
                ToolbarIconKind.ORDER -> onOrder?.let { ToolbarAction("Limit or stop order", onClick = it) }
            }
        }
        val menu = groups.map { if (it.title == LOOK_GROUP) it.copy(items = listOf(ToolbarAction("Chart settings", onClick = onSettings)) + it.items +
            (if (ToolbarIconKind.CROSSHAIR in plan.inMenu) listOf(ToolbarAction(if (crosshairOn) crosshairWords else "Put the crosshair on the chart", onClick = onCrosshair)) else emptyList())) else it }
        run {
            var more by remember { mutableStateOf(false) }
            ToolbarIcon(false, "Chart settings and more", { more = true }) { Icon(Icons.Filled.MoreVert, null) }
            if (more) ChartMenuSheet(shows, listOf(ChartMenuGroup("On this chart", moved)) + menu, onDismiss = { more = false })
        }
    }
}

@Composable
private fun ToolbarIcon(selected: Boolean, description: String, onClick: () -> Unit, icon: @Composable () -> Unit) {
    val tint = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
    IconButton(
        onClick = onClick,
        modifier = Modifier.size(ChartToolbarLayout.ICON.dp, MinTap)
            .then(if (selected) Modifier.clip(CircleShape).background(MaterialTheme.colorScheme.primary.copy(alpha = 0.16f)) else Modifier)
            .semantics { contentDescription = description; this.selected = selected },
    ) {
        androidx.compose.runtime.CompositionLocalProvider(androidx.compose.material3.LocalContentColor provides tint) { icon() }
    }
}

/** An order that waits for its price: the price line with an order placed above it and one below. */
@Composable
private fun PendingOrderIcon() {
    val up = ProfitGreen
    val down = LossRed
    val line = androidx.compose.material3.LocalContentColor.current
    androidx.compose.foundation.Canvas(Modifier.size(24.dp)) {
        val u = size.width / 24f
        val dash = androidx.compose.ui.graphics.PathEffect.dashPathEffect(floatArrayOf(3f * u, 2.4f * u))
        drawLine(line, androidx.compose.ui.geometry.Offset(2f * u, 12f * u), androidx.compose.ui.geometry.Offset(22f * u, 12f * u), 1.8f * u, pathEffect = dash)
        fun triangle(tipY: Float, baseY: Float, cx: Float, colour: Color) = drawPath(androidx.compose.ui.graphics.Path().apply {
            moveTo(cx * u, tipY * u); lineTo((cx - 4.5f) * u, baseY * u); lineTo((cx + 4.5f) * u, baseY * u); close()
        }, colour)
        triangle(15f, 21.5f, 7.5f, up)
        triangle(9f, 2.5f, 16.5f, down)
    }
}

/**
 * Every timeframe the engine draws, grouped Minutes / Hours / Days, with the
 * member's favourites at the top. Long-press a timeframe, or use the star
 * button under the grid, to pin or unpin it.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
internal fun TimeframePickerSheet(
    current: String,
    favourites: List<String>,
    onPick: (String) -> Unit,
    onToggleFavourite: (String) -> Unit,
    onDismiss: () -> Unit,
    onMoveFavourite: (String, Int) -> Unit = { _, _ -> },
    /** The member's own timeframes ("Add your own"). */
    custom: List<String> = emptyList(),
    /** Adds what was typed; answers its canonical name, or null when it is not a timeframe. */
    onAddCustom: (String) -> String? = { null },
    onRemoveCustom: (String) -> Unit = {},
) {
    var reordering by remember { mutableStateOf(false) }
    var typed by remember { mutableStateOf("") }
    var typedProblem by remember { mutableStateOf<String?>(null) }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = androidx.compose.material3.rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Timeframe", style = MaterialTheme.typography.titleLarge)
            SectionTitle("Favourites")
            if (favourites.isEmpty()) Hint("Long-press a timeframe below to pin it here.")
            else if (reordering) {
                favourites.forEachIndexed { i, tf ->
                    Row(Modifier.fillMaxWidth().heightIn(min = MinTap), verticalAlignment = Alignment.CenterVertically) {
                        Text("★ $tf", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                        TextButton(enabled = i > 0, onClick = { onMoveFavourite(tf, -1) }, modifier = Modifier.semantics { contentDescription = "Move $tf earlier" }) { Text("▲") }
                        TextButton(enabled = i < favourites.lastIndex, onClick = { onMoveFavourite(tf, 1) }, modifier = Modifier.semantics { contentDescription = "Move $tf later" }) { Text("▼") }
                    }
                }
            } else FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for (tf in favourites) TimeframeCell(tf, tf == current, favourite = true, onClick = { onPick(tf) }, onLongClick = { onToggleFavourite(tf) })
            }
            if (favourites.size > 1) TextButton(onClick = { reordering = !reordering }, modifier = Modifier.heightIn(min = MinTap)) {
                Text(if (reordering) "Done reordering" else "Reorder favourites")
            }
            for ((title, list) in listOf("Seconds (live)" to Timeframes.SUB_MINUTE) + Timeframes.GROUPS + listOfNotNull(custom.takeIf { it.isNotEmpty() }?.let { "Your own" to it })) {
                SectionTitle(title)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (tf in list) TimeframeCell(tf, tf == current, favourite = tf in favourites, onClick = { onPick(tf) }, onLongClick = { onToggleFavourite(tf) })
                }
            }
            val pinned = current in favourites
            TextButton(onClick = { onToggleFavourite(current) }, modifier = Modifier.heightIn(min = MinTap)) {
                Text(if (pinned) "★ Remove $current from favourites" else "☆ Add $current to favourites")
            }
            Hint("Long-press any timeframe to add it to your favourites or remove it.")
            SectionTitle("Add your own")
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                androidx.compose.material3.OutlinedTextField(typed, { typed = it; typedProblem = null }, label = { Text("Any minutes, hours, days, weeks or months") },
                    placeholder = { Text("90m, 2h, 2D, 1W, 3M") }, singleLine = true, isError = typedProblem != null, modifier = Modifier.weight(1f))
                TextButton(enabled = typed.isNotBlank(), onClick = {
                    val added = onAddCustom(typed)
                    if (added == null) typedProblem = "Type a number and a unit: 90m, 2h, 2D, 1W or 3M (m is minutes, M months)."
                    else { typed = ""; onPick(added) }
                }, modifier = Modifier.heightIn(min = MinTap)) { Text("Add") }
            }
            Hint(typedProblem ?: "Built from the broker's own candles on its server clock. Up to 23 hours, 365 days, 52 weeks or 12 months.")
            if (current in custom) TextButton(onClick = { onRemoveCustom(current) }, modifier = Modifier.heightIn(min = MinTap)) { Text("Remove $current from your own") }
        }
    }
}

/** A timeframe in the picker: ✓ and a fill when chosen, ★ when a favourite. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun TimeframeCell(tf: String, selected: Boolean, favourite: Boolean, onClick: () -> Unit, onLongClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        shape = RoundedCornerShape(Radius.control),
        color = if (selected) scheme.primary else scheme.surfaceVariant,
        contentColor = if (selected) scheme.onPrimary else scheme.onSurface,
        border = if (favourite && !selected) BorderStroke(1.dp, scheme.primary) else null,
        modifier = Modifier.sizeIn(minWidth = 64.dp, minHeight = MinTap)
            .clip(RoundedCornerShape(Radius.control))
            .combinedClickable(onClick = onClick, onLongClick = onLongClick)
            .semantics {
                contentDescription = Timeframes.words(tf) + (if (favourite) ", favourite" else "")
                this.selected = selected
                onLongClick(label = if (favourite) "Remove from favourites" else "Add to favourites") { onLongClick(); true }
            },
    ) {
        Box(Modifier.sizeIn(minHeight = MinTap).padding(horizontal = 12.dp), contentAlignment = Alignment.Center) {
            Text(
                (if (selected) "✓ " else "") + tf + (if (favourite) " ★" else ""),
                style = MaterialTheme.typography.titleSmall, maxLines = 1, softWrap = false,
            )
        }
    }
}


/** MT5's "back to now": one small arrow at the chart's bottom right, only while scrolled back. */
@Composable
internal fun JumpToLatestButton(onClick: () -> Unit, modifier: Modifier = Modifier) {
    Surface(
        shape = CircleShape,
        color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.92f),
        tonalElevation = 3.dp,
        modifier = modifier.size(MinTap),
    ) {
        IconButton(onClick = onClick, modifier = Modifier.semantics { contentDescription = "Jump to the latest candle" }) {
            Icon(Icons.Filled.KeyboardDoubleArrowRight, null, tint = MaterialTheme.colorScheme.onSurface)
        }
    }
}

/**
 * Earlier candles on their way: a soft band pulsing at the chart's left edge.
 * The broker can take half a minute for history, so it says so without a
 * spinner over the candles.
 */
@Composable
internal fun HistoryLoadingEdge(modifier: Modifier = Modifier) {
    val pulse by rememberInfiniteTransition(label = "older").animateFloat(
        initialValue = 0.15f, targetValue = 0.45f,
        animationSpec = infiniteRepeatable(tween(900, easing = LinearEasing), RepeatMode.Reverse), label = "older-alpha",
    )
    val accent = MaterialTheme.colorScheme.primary
    Box(
        modifier.fillMaxHeight().width(24.dp)
            .background(Brush.horizontalGradient(listOf(accent.copy(alpha = pulse), Color.Transparent)))
            .semantics { contentDescription = "Loading earlier candles" },
    )
}

/**
 * The chart's state in one small pill at the top left: the market structure,
 * order flow, a study that failed. Tap it for the detail. A price that has
 * stopped is a separate amber badge with a triangle, never colour alone.
 */
@Composable
internal fun ChartStatusRow(
    staleWords: String?,
    pill: String?,
    modifier: Modifier = Modifier,
    detail: (@Composable (close: () -> Unit) -> Unit)? = null,
) {
    if (staleWords == null && pill == null) return
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        staleWords?.let {
            Surface(shape = RoundedCornerShape(12.dp), color = WarnAmber.copy(alpha = 0.18f), border = BorderStroke(1.dp, WarnAmber.copy(alpha = 0.6f))) {
                Text("▲ $it", style = MaterialTheme.typography.labelSmall, color = WarnAmber, maxLines = 1, softWrap = false,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp))
            }
        }
        pill?.let {
            var open by remember { mutableStateOf(false) }
            Box {
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.85f),
                    modifier = Modifier.clip(RoundedCornerShape(12.dp))
                        .clickable(enabled = detail != null) { open = true },
                ) {
                    Text(it + if (detail != null) " ⌄" else "", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp))
                }
                if (detail != null) DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                    Column(Modifier.padding(horizontal = 12.dp, vertical = 4.dp).sizeIn(maxWidth = 320.dp)) { detail { open = false } }
                }
            }
        }
    }
}
