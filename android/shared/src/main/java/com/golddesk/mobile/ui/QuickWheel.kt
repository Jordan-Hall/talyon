package com.golddesk.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Create
import androidx.compose.material.icons.filled.Layers
import androidx.compose.material.icons.filled.PushPin
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlin.math.sin

/** One thing the wheel can do: a timeframe, or an action with an icon. */
private class Spoke(val label: String?, val icon: ImageVector?, val on: Boolean, val act: () -> Unit)

/**
 * The quick wheel: a tap on the chart puts everything you reach for mid-trade
 * within a thumb's travel of where you tapped — the timeframes first, because
 * that is the thing you change most.
 *
 * MT5 and cTrader both do this, and for the same reason: on a phone the top
 * toolbar is the furthest point from your thumb. Tapping outside it, or the
 * back gesture, puts it away.
 */
@Composable
fun QuickWheel(
    at: Offset,
    timeframes: List<String>,
    current: String,
    magnet: Boolean,
    onTimeframe: (String) -> Unit,
    onCrosshair: () -> Unit,
    onLayers: () -> Unit,
    onDraw: () -> Unit,
    onMagnet: () -> Unit,
    onLatest: () -> Unit,
    onAutoFit: () -> Unit,
    onDismiss: () -> Unit,
) {
    // Two rings instead of one crammed circle: the timeframes on the outside,
    // where the eye lands, and the tools on a tighter ring inside. One ring of a
    // dozen spokes overlaps itself and runs under the price axis; split in two,
    // each ring has room to breathe.
    val tfSpokes = timeframes.map { tf -> Spoke(tf, null, tf == current) { onTimeframe(tf) } }
    val toolSpokes = listOf(
        Spoke(null, Icons.Filled.Add, false, onCrosshair),
        Spoke(null, Icons.Filled.Layers, false, onLayers),
        Spoke(null, Icons.Filled.Create, false, onDraw),
        Spoke(null, Icons.Filled.PushPin, magnet, onMagnet),
        Spoke(null, Icons.AutoMirrored.Filled.KeyboardArrowRight, false, onLatest),
        Spoke("Fit", null, false, onAutoFit),
    )
    BackHandler(onBack = onDismiss)
    BoxWithConstraints(
        Modifier.fillMaxSize().tap(onDismiss),
    ) {
        val d = androidx.compose.ui.platform.LocalDensity.current
        val item = 40.dp
        val outer = 100.dp
        val inner = 56.dp
        val itemPx = with(d) { item.toPx() }
        val outerPx = with(d) { outer.toPx() }
        val innerPx = with(d) { inner.toPx() }
        val pad = itemPx / 2 + with(d) { 4.dp.toPx() }
        // Centre it on the tap, but never so close to an edge that the outer
        // ring falls off the screen.
        val cx = at.x.coerceIn(outerPx + pad, (constraints.maxWidth - outerPx - pad).coerceAtLeast(outerPx + pad))
        val cy = at.y.coerceIn(outerPx + pad, (constraints.maxHeight - outerPx - pad).coerceAtLeast(outerPx + pad))

        @Composable
        fun placeRing(spokes: List<Spoke>, rPx: Float) {
            spokes.forEachIndexed { i, spoke ->
                // Clockwise from the top, so the first item sits where the eye lands.
                val angle = -PI / 2 + 2 * PI * i / spokes.size
                val x = cx + rPx * cos(angle).toFloat() - itemPx / 2
                val y = cy + rPx * sin(angle).toFloat() - itemPx / 2
                Surface(
                    color = if (spoke.on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceVariant,
                    contentColor = if (spoke.on) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface,
                    modifier = Modifier
                        .offset { androidx.compose.ui.unit.IntOffset(x.roundToInt(), y.roundToInt()) }
                        .size(item)
                        .clip(CircleShape)
                        .tap { spoke.act(); onDismiss() },
                ) {
                    Box(Modifier.size(item), contentAlignment = Alignment.Center) {
                        if (spoke.label != null) {
                            Text(spoke.label, style = MaterialTheme.typography.labelMedium, maxLines = 1)
                        } else if (spoke.icon != null) {
                            Icon(spoke.icon, null, modifier = Modifier.size(20.dp))
                        }
                    }
                }
            }
        }
        placeRing(tfSpokes, outerPx)
        placeRing(toolSpokes, innerPx)

        // The hole in the very middle is the way out, the way it is in MT5.
        Box(
            Modifier
                .offset { androidx.compose.ui.unit.IntOffset((cx - innerPx / 2 + itemPx / 2).roundToInt(), (cy - innerPx / 2 + itemPx / 2).roundToInt()) }
                .size(inner - item)
                .clip(CircleShape)
                .background(MaterialTheme.colorScheme.scrim.copy(alpha = 0.001f))
                .tap(onDismiss),
        )
    }
}

/** A tap target with no ripple: the wheel is thumb-sized already. */
@Composable
private fun Modifier.tap(onClick: () -> Unit): Modifier = this.clickable(
    interactionSource = remember { MutableInteractionSource() },
    indication = null,
    onClick = onClick,
)
