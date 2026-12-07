package com.golddesk.mobile.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ShowChart
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.Pause
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.outlined.PowerSettingsNew
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/**
 * One circular action button revealed when a row is swiped left (T3-style tray:
 * crisp circular icon badge with a compact caption beneath it).
 */
data class SwipeRevealAction(
    val label: String,
    val icon: ImageVector,
    val containerColor: Color,
    val contentColor: Color = Color.White,
    val borderColor: Color? = null,
    val onClick: () -> Unit,
) {
    companion object {
        @Composable
        fun edit(label: String = "Edit", onClick: () -> Unit) = SwipeRevealAction(
            label = label,
            icon = Icons.Outlined.Edit,
            containerColor = MaterialTheme.colorScheme.primary,
            contentColor = MaterialTheme.colorScheme.onPrimary,
            onClick = onClick,
        )

        @Composable
        fun tune(label: String = "Tune", onClick: () -> Unit) = SwipeRevealAction(
            label = label,
            icon = Icons.Outlined.Tune,
            containerColor = MaterialTheme.colorScheme.primary,
            contentColor = MaterialTheme.colorScheme.onPrimary,
            onClick = onClick,
        )

        @Composable
        fun chart(label: String = "Chart", onClick: () -> Unit) = SwipeRevealAction(
            label = label,
            icon = Icons.AutoMirrored.Outlined.ShowChart,
            containerColor = MaterialTheme.colorScheme.primary,
            contentColor = MaterialTheme.colorScheme.onPrimary,
            onClick = onClick,
        )

        @Composable
        fun copy(label: String = "Copy", onClick: () -> Unit) = SwipeRevealAction(
            label = label,
            icon = Icons.Outlined.ContentCopy,
            containerColor = MaterialTheme.colorScheme.surfaceContainerHighest,
            contentColor = MaterialTheme.colorScheme.onSurface,
            borderColor = MaterialTheme.colorScheme.outlineVariant,
            onClick = onClick,
        )

        @Composable
        fun turnOff(label: String = "Off", onClick: () -> Unit) = SwipeRevealAction(
            label = label,
            icon = Icons.Outlined.PowerSettingsNew,
            containerColor = MaterialTheme.colorScheme.surfaceContainerHighest,
            contentColor = MaterialTheme.colorScheme.onSurface,
            borderColor = MaterialTheme.colorScheme.outlineVariant,
            onClick = onClick,
        )

        @Composable
        fun pauseToggle(paused: Boolean, onClick: () -> Unit) = SwipeRevealAction(
            label = if (paused) "Resume" else "Pause",
            icon = if (paused) Icons.Outlined.PlayArrow else Icons.Outlined.Pause,
            containerColor = MaterialTheme.colorScheme.surfaceContainerHighest,
            contentColor = MaterialTheme.colorScheme.onSurface,
            borderColor = MaterialTheme.colorScheme.outlineVariant,
            onClick = onClick,
        )

        @Composable
        fun delete(label: String = "Delete", onClick: () -> Unit) = SwipeRevealAction(
            label = label,
            icon = Icons.Outlined.Delete,
            containerColor = LossRed,
            contentColor = Color.White,
            onClick = onClick,
        )
    }
}

/** Pure math for swipe-to-reveal clamping, snap decisions, and button pop-in progress. */
internal object SwipeSnapMath {
    const val OVERDRAG_FACTOR = 1.18f
    const val OPEN_THRESHOLD_FRACTION = 0.42f
    const val FLING_OPEN_VELOCITY = -600f
    const val FLING_CLOSE_VELOCITY = 600f

    fun clampDrag(currentOffsetPx: Float, deltaPx: Float, revealWidthPx: Float): Float {
        if (revealWidthPx <= 0f) return 0f
        val raw = currentOffsetPx + deltaPx
        if (raw >= 0f) return 0f
        val maxOver = -revealWidthPx * OVERDRAG_FACTOR
        if (raw >= -revealWidthPx) return raw
        // Apply rubber-band resistance past the open snap point.
        val excess = raw + revealWidthPx // negative
        val resisted = -revealWidthPx + excess * 0.25f
        return resisted.coerceAtLeast(maxOver)
    }

    fun shouldSnapOpen(offsetPx: Float, velocityPxPerSec: Float, revealWidthPx: Float): Boolean {
        if (revealWidthPx <= 0f) return false
        if (velocityPxPerSec <= FLING_OPEN_VELOCITY) return true
        if (velocityPxPerSec >= FLING_CLOSE_VELOCITY) return false
        return offsetPx <= -revealWidthPx * OPEN_THRESHOLD_FRACTION
    }

    fun revealProgress(offsetPx: Float, revealWidthPx: Float): Float {
        if (revealWidthPx <= 0f) return 0f
        return (-offsetPx / revealWidthPx).coerceIn(0f, 1f)
    }
}

/**
 * Swipe-left-to-reveal action tray with floating circular icon buttons and captions,
 * modelled on clean native mobile swipe trays (e.g. Settle / Snooze).
 *
 * Swiping left slides the row open and snaps to reveal the circular actions; tapping
 * the shifted row or swiping right smoothly closes it. Tapping an action circle
 * closes the tray and executes the action.
 */
@Composable
fun SwipeRevealRow(
    actions: List<SwipeRevealAction>,
    enabled: Boolean = true,
    content: @Composable () -> Unit,
) {
    if (!enabled || actions.isEmpty()) {
        content()
        return
    }
    val density = LocalDensity.current
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val slotWidth = 68.dp
    val trailingPad = 8.dp
    val revealWidthDp = slotWidth * actions.size + trailingPad
    val revealWidthPx = with(density) { revealWidthDp.toPx() }
    val offsetX = remember { Animatable(0f) }
    var isOpen by remember { mutableStateOf(false) }

    val progress = SwipeSnapMath.revealProgress(offsetX.value, revealWidthPx)
    val snapSpring = remember {
        spring<Float>(
            dampingRatio = Spring.DampingRatioNoBouncy,
            stiffness = Spring.StiffnessMediumLow,
        )
    }

    fun closeTray() {
        isOpen = false
        scope.launch { offsetX.animateTo(0f, snapSpring) }
    }

    Box(
        modifier = Modifier.fillMaxWidth(),
    ) {
        // Right-aligned floating circular action buttons revealed as the row slides left.
        if (progress > 0.02f) {
            Row(
                modifier = Modifier
                    .align(Alignment.CenterEnd)
                    .padding(end = trailingPad),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                for (action in actions) {
                    val scale = 0.68f + 0.32f * progress
                    Column(
                        modifier = Modifier
                            .width(slotWidth)
                            .graphicsLayer {
                                alpha = progress
                                scaleX = scale
                                scaleY = scale
                            }
                            .clickable(
                                role = Role.Button,
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                                onClick = {
                                    Haptics.play(view, Haptic.Tick)
                                    closeTray()
                                    action.onClick()
                                },
                            ),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.Center,
                    ) {
                        Surface(
                            modifier = Modifier
                                .size(44.dp)
                                .clip(CircleShape),
                            shape = CircleShape,
                            color = action.containerColor,
                            border = action.borderColor?.let { BorderStroke(1.dp, it) },
                            shadowElevation = 1.dp,
                        ) {
                            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                Icon(
                                    imageVector = action.icon,
                                    contentDescription = action.label,
                                    tint = action.contentColor,
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                        }
                        Spacer(Modifier.height(5.dp))
                        Text(
                            text = action.label,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }

        // Foreground row content: drags horizontally only so vertical list scroll stays smooth.
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .offset { IntOffset(offsetX.value.roundToInt(), 0) }
                .background(MaterialTheme.colorScheme.background)
                .draggable(
                    orientation = Orientation.Horizontal,
                    state = rememberDraggableState { delta ->
                        scope.launch {
                            offsetX.snapTo(SwipeSnapMath.clampDrag(offsetX.value, delta, revealWidthPx))
                        }
                    },
                    onDragStopped = { velocity ->
                        val open = SwipeSnapMath.shouldSnapOpen(offsetX.value, velocity, revealWidthPx)
                        if (open && !isOpen) Haptics.play(view, Haptic.Tick)
                        isOpen = open
                        scope.launch {
                            offsetX.animateTo(if (open) -revealWidthPx else 0f, snapSpring)
                        }
                    },
                ),
        ) {
            content()
            // While open, tapping the shifted foreground closes the tray cleanly instead of firing row clicks.
            if (isOpen) {
                Box(
                    modifier = Modifier
                        .matchParentSize()
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            onClick = { closeTray() },
                        ),
                )
            }
        }
    }
}

/**
 * Convenience single-action swipe-to-reveal wrapper (keeps existing callers consistent
 * with the circular icon action tray).
 */
@Composable
fun SwipeAction(
    label: String,
    color: Color = LossRed,
    enabled: Boolean = true,
    icon: ImageVector = Icons.Outlined.Delete,
    onAction: () -> Unit,
    content: @Composable () -> Unit,
) {
    SwipeRevealRow(
        actions = listOf(
            SwipeRevealAction(
                label = label,
                icon = icon,
                containerColor = color,
                contentColor = Color.White,
                onClick = onAction,
            ),
        ),
        enabled = enabled,
        content = content,
    )
}
