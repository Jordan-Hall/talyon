package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.golddesk.mobile.data.SendState
import kotlin.math.abs

/*
 * The parts of the trade manage sheet. One rule runs through them: a number
 * the trader acts on is large, high-contrast and tabular; words around it are
 * short. Every colour is read from the theme, so the sheet holds AA contrast
 * on light and dark alike.
 */

/** A small caps-free label above a figure. Muted, but never below 4.5 : 1 on its ground. */
@Composable
internal fun SheetLabel(text: String, modifier: Modifier = Modifier) {
    Text(text, modifier, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
}

/**
 * The strip across the top of the sheet: stop, entry, the live price and the
 * target on one line, with the loss and profit zones shaded. Stop and target
 * are handles: drag one and its field follows, snapped to the broker's tick.
 * The scale is frozen while a finger is down so the line does not slide away
 * under it.
 */
@Composable
internal fun LevelLadder(
    buy: Boolean, entry: Double, now: Double, stop: Double, target: Double, digits: Int,
    enabled: Boolean, onStop: (Double) -> Unit, onTarget: (Double) -> Unit, modifier: Modifier = Modifier,
) {
    val lossColour = LossRed
    val profitColour = ProfitGreen
    val ink = MaterialTheme.colorScheme.onSurface
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val track = MaterialTheme.colorScheme.outline
    val surface = MaterialTheme.colorScheme.surface
    val measurer = rememberTextMeasurer()
    val labelStyle = MaterialTheme.typography.labelSmall
    val levels = listOf(entry, now, stop, target).filter { it > 0 && it.isFinite() }
    var frozen by remember { mutableStateOf<Pair<Double, Double>?>(null) }
    val (lo, hi) = frozen ?: run {
        val min = levels.minOrNull() ?: 0.0
        val max = levels.maxOrNull() ?: 1.0
        val pad = ((max - min).takeIf { it > 0 } ?: (abs(entry) * 0.001).coerceAtLeast(1e-6)) * 0.12
        (min - pad) to (max + pad)
    }
    var dragging by remember { mutableStateOf<String?>(null) }
    val latest by rememberUpdatedState(Triple(stop, target, lo to hi))
    val onStopNow by rememberUpdatedState(onStop)
    val onTargetNow by rememberUpdatedState(onTarget)
    Canvas(
        modifier
            .fillMaxWidth()
            .height(76.dp)
            .semantics { contentDescription = "Stop, entry, price and target on one line. Drag the stop or target handle to move it." }
            .pointerInput(enabled) {
                if (!enabled) return@pointerInput
                val inset = 14.dp.toPx()
                fun priceAt(x: Float): Double {
                    val (l, h) = latest.third
                    val f = ((x - inset) / (size.width - 2 * inset)).coerceIn(0f, 1f)
                    return l + (h - l) * f
                }
                fun xOf(p: Double): Float {
                    val (l, h) = latest.third
                    return inset + ((p - l) / (h - l)).toFloat() * (size.width - 2 * inset)
                }
                detectHorizontalDragGestures(
                    onDragStart = { at ->
                        val (s, t, range) = latest
                        val ds = if (s > 0) abs(at.x - xOf(s)) else Float.MAX_VALUE
                        val dt = if (t > 0) abs(at.x - xOf(t)) else Float.MAX_VALUE
                        val reach = 40.dp.toPx()
                        dragging = when { ds <= dt && ds < reach -> "stop"; dt < reach -> "target"; else -> null }
                        if (dragging != null) frozen = range
                    },
                    onDragEnd = { dragging = null; frozen = null },
                    onDragCancel = { dragging = null; frozen = null },
                    onHorizontalDrag = { change, _ ->
                        val p = priceAt(change.position.x)
                        when (dragging) { "stop" -> onStopNow(p); "target" -> onTargetNow(p) }
                        if (dragging != null) change.consume()
                    },
                )
            },
    ) {
        val inset = 14.dp.toPx()
        val w = size.width - 2 * inset
        fun x(p: Double) = inset + ((p - lo) / (hi - lo)).toFloat().coerceIn(0f, 1f) * w
        val mid = size.height * 0.55f
        val bar = 6.dp.toPx()
        drawRoundRect(track.copy(alpha = 0.6f), Offset(inset, mid - bar / 2), Size(w, bar), CornerRadius(bar / 2))
        if (stop > 0) {
            val a = x(stop); val b = x(entry)
            val onLoss = (entry - stop) * (if (buy) 1 else -1) > 0
            drawRect((if (onLoss) lossColour else profitColour).copy(alpha = 0.55f), Offset(minOf(a, b), mid - bar / 2), Size(abs(a - b), bar))
        }
        if (target > 0) {
            val a = x(entry); val b = x(target)
            drawRect(profitColour.copy(alpha = 0.55f), Offset(minOf(a, b), mid - bar / 2), Size(abs(a - b), bar))
        }
        // Entry: a tall tick in the ink colour.
        val ex = x(entry)
        drawLine(ink, Offset(ex, mid - 12.dp.toPx()), Offset(ex, mid + 12.dp.toPx()), strokeWidth = 2.dp.toPx())
        fun label(text: String, at: Float, top: Boolean, colour: Color) {
            val m = measurer.measure(text, labelStyle.copy(color = colour, fontWeight = FontWeight.SemiBold))
            val left = (at - m.size.width / 2f).coerceIn(0f, size.width - m.size.width)
            drawText(m, topLeft = Offset(left, if (top) 0f else size.height - m.size.height))
        }
        label("Entry", ex, top = false, colour = muted)
        // The live price: a downward triangle above the line.
        if (now > 0) {
            val nx = x(now)
            val t = 6.dp.toPx()
            val path = Path().apply { moveTo(nx - t, mid - 16.dp.toPx()); lineTo(nx + t, mid - 16.dp.toPx()); lineTo(nx, mid - 8.dp.toPx()); close() }
            drawPath(path, ink)
            label("Now", nx, top = true, colour = ink)
        }
        fun handle(p: Double, colour: Color, name: String, active: Boolean) {
            val hx = x(p)
            val r = (if (active) 11 else 9).dp.toPx()
            drawCircle(surface, r + 2.dp.toPx(), Offset(hx, mid))
            drawCircle(colour, r, Offset(hx, mid))
            label(name, hx, top = false, colour = colour)
        }
        if (stop > 0) handle(stop, lossColour, "Stop", dragging == "stop")
        if (target > 0) handle(target, profitColour, "Target", dragging == "target")
    }
}

/**
 * One level the trader sets: the label and what it means on the left, the
 * price with − and + either side. Typing never jumps: the text is the
 * trader's until they leave it; steps and drags write a snapped price.
 */
@Composable
internal fun LevelField(
    label: String, text: String, onText: (String) -> Unit, onStep: (Int) -> Unit, readout: String, readoutColour: Color,
    enabled: Boolean, tag: String, modifier: Modifier = Modifier,
) {
    val outline = MaterialTheme.colorScheme.outline
    Surface(modifier.fillMaxWidth(), shape = RoundedCornerShape(Radius.card), color = MaterialTheme.colorScheme.surfaceContainerHigh,
        contentColor = MaterialTheme.colorScheme.onSurface) {
        Column(Modifier.padding(horizontal = Space.m, vertical = Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(label, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                Text(readout, style = MaterialTheme.typography.labelLarge, color = readoutColour, maxLines = 1)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                StepButton("−", "$label down one step", enabled) { onStep(-1) }
                BasicTextField(
                    value = text, onValueChange = onText, enabled = enabled, singleLine = true,
                    textStyle = MaterialTheme.typography.headlineSmall.copy(color = MaterialTheme.colorScheme.onSurface, textAlign = TextAlign.Center),
                    cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.weight(1f).heightIn(min = MinTap).testTag(tag)
                        .semantics { contentDescription = "$label price" },
                    decorationBox = { inner ->
                        Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.control))
                            .background(MaterialTheme.colorScheme.surface)
                            .padding(horizontal = Space.s, vertical = Space.s), contentAlignment = Alignment.Center) {
                            if (text.isEmpty()) {
                                Text("Tap to set", style = MaterialTheme.typography.titleMedium,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.6f))
                            }
                            inner()
                        }
                    },
                )
                StepButton("+", "$label up one step", enabled) { onStep(1) }
            }
        }
    }
}

@Composable
private fun StepButton(glyph: String, description: String, enabled: Boolean, onClick: () -> Unit) {
    OutlinedButton(onClick = onClick, enabled = enabled, shape = RoundedCornerShape(Radius.control),
        contentPadding = PaddingValues(0.dp), border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
        colors = ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.onSurface),
        modifier = Modifier.size(MinTap).semantics { contentDescription = description }) {
        Text(glyph, style = MaterialTheme.typography.titleLarge)
    }
}

/** A labelled figure in its own tile: "Loss if stop hit / −718.47 GBP / −356 pips · 1.0R". */
@Composable
internal fun FigureTile(label: String, value: String, colour: Color, sub: String, modifier: Modifier = Modifier) {
    Surface(modifier, shape = RoundedCornerShape(Radius.card), color = MaterialTheme.colorScheme.surfaceContainerHigh,
        contentColor = MaterialTheme.colorScheme.onSurface) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            SheetLabel(label)
            Text(value, style = MaterialTheme.typography.titleLarge, color = colour, maxLines = 1)
            Text(sub, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        }
    }
}

/** A collapsed row that opens in place: "Trailing · Off  ›". */
@Composable
internal fun FoldRow(title: String, value: String, open: Boolean, tag: String, onToggle: () -> Unit) {
    Surface(Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.card)).clickable(onClick = onToggle).testTag(tag),
        shape = RoundedCornerShape(Radius.card), color = MaterialTheme.colorScheme.surfaceContainerHigh, contentColor = MaterialTheme.colorScheme.onSurface) {
        Row(Modifier.heightIn(min = 52.dp).padding(horizontal = Space.m), verticalAlignment = Alignment.CenterVertically) {
            Text(title, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
            Text(value, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
            Text(if (open) "  ⌃" else "  ›", style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/**
 * Where the last request stands, from [SendState] and nothing else: no line
 * reads "confirmed" until the broker has said so.
 */
@Composable
internal fun SendStatusLine(state: SendState, modifier: Modifier = Modifier) {
    if (state == SendState.Idle) return
    val (mark, colour) = when (state) {
        SendState.Sending -> "○" to MaterialTheme.colorScheme.onSurface
        is SendState.Confirmed, is SendState.Saved -> "✓" to ProfitGreen
        is SendState.Refused -> "✕" to MaterialTheme.colorScheme.error
        is SendState.Unknown -> "▲" to WarnAmber
        SendState.Idle -> "" to Color.Unspecified
    }
    Surface(modifier.fillMaxWidth().testTag("send-status"), shape = RoundedCornerShape(Radius.control),
        color = colour.copy(alpha = 0.12f), border = BorderStroke(1.dp, colour.copy(alpha = 0.5f))) {
        Row(Modifier.padding(horizontal = Space.m, vertical = Space.s), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            if (state.busy) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp, color = colour)
            else Text(mark, color = colour, style = MaterialTheme.typography.titleSmall)
            Text(state.words(LocalOnPaper.current), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface)
        }
    }
}

/** A row of mutually exclusive choices as pills, the selected one filled. */
@Composable
internal fun PillChoice(options: List<Pair<String, String>>, selected: String, enabled: Boolean, onSelect: (String) -> Unit, modifier: Modifier = Modifier,
                        describe: ((String) -> String)? = null) {
    Row(modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.control)).background(MaterialTheme.colorScheme.surfaceContainerHigh).padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        options.forEach { (key, label) ->
            val on = key == selected
            Surface(
                Modifier.weight(label.length.coerceIn(5, 16).toFloat()).heightIn(min = 40.dp).clip(RoundedCornerShape(Radius.control - 2.dp))
                    .clickable(enabled = enabled && !on) { onSelect(key) }.testTag("pill-$key")
                    .then(if (describe != null) Modifier.semantics { contentDescription = describe(label) } else Modifier),
                shape = RoundedCornerShape(Radius.control - 2.dp),
                color = if (on) MaterialTheme.colorScheme.surface else Color.Transparent,
                border = if (on) BorderStroke(1.dp, MaterialTheme.colorScheme.outline) else null,
            ) {
                Box(contentAlignment = Alignment.Center) {
                    Text(label, style = MaterialTheme.typography.labelLarge, maxLines = 1,
                        fontWeight = if (on) FontWeight.SemiBold else FontWeight.Medium,
                        color = if (on) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}
