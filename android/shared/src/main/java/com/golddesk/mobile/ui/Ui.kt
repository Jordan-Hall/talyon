package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.ui.platform.testTag
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/**
 * The few shapes every screen is built from, so the app reads as one surface
 * with sections rather than a stack of boxes.
 */

/** Section heading: sentence case in the accent, generous space above. */
@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier, trailing: (@Composable RowScope.() -> Unit)? = null) {
    Row(modifier.fillMaxWidth().padding(top = 18.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(text, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary, modifier = Modifier.weight(1f))
        trailing?.invoke(this)
    }
}

/** Muted explanatory copy under a title. */
@Composable
fun Hint(text: String, modifier: Modifier = Modifier) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = modifier)
}

/** A thin rule between groups. */
@Composable
fun Rule() = HorizontalDivider(Modifier.padding(vertical = 10.dp), color = MaterialTheme.colorScheme.outline.copy(alpha = 0.5f))

/** Label on the left, value on the right — the standard status line. */
@Composable
fun KeyValue(label: String, value: String, valueColor: Color = MaterialTheme.colorScheme.onSurface) {
    // Both sides are weighted: an unweighted child is measured first and takes
    // what it likes, which let a long value squeeze the label to one character
    // per line.
    Row(Modifier.fillMaxWidth().padding(vertical = 3.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
        Text(value, style = MaterialTheme.typography.bodyMedium, color = valueColor, textAlign = TextAlign.End, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1.6f, fill = false).padding(start = 12.dp))
    }
}

/**
 * A mark + word, for connection / armed state. With [shape] ("●", "○", "◆")
 * the state is told by the shape and the word, so colour is never the only
 * signal; without it, a plain coloured dot.
 */
@Composable
fun StatusDot(color: Color, text: String, shape: String? = null) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (shape != null) Text(shape, style = MaterialTheme.typography.bodyMedium, color = color)
        else Box(Modifier.size(9.dp).clip(CircleShape).background(color))
        Text(text, style = MaterialTheme.typography.bodyMedium)
    }
}

/**
 * One big selectable choice (used for "where does the engine run"). A single
 * outlined tile with a title and one line of explanation; the selected one is
 * tinted rather than boxed twice.
 */
@Composable
fun ChoiceTile(title: String, detail: String, selected: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        modifier = modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.card)).clickable(onClick = onClick),
        shape = RoundedCornerShape(Radius.card),
        color = if (selected) scheme.primary.copy(alpha = 0.12f) else scheme.surface,
        border = BorderStroke(1.dp, if (selected) scheme.primary else scheme.outline.copy(alpha = 0.6f)),
    ) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium, color = if (selected) scheme.primary else scheme.onSurface)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
        }
    }
}

@Composable
fun Gap(height: Int = 8) = Spacer(Modifier.height(height.dp))

/**
 * The way one level down to a group of detailed settings: its name, and one
 * plain line saying what those settings do right now. Every "more controls"
 * entry in the app is this one component, so it always looks and reads the same.
 */
@Composable
fun SettingsLink(title: String, summary: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.panel)).clickable(onClick = onClick).heightIn(min = MinTap),
        shape = RoundedCornerShape(Radius.panel), color = scheme.surface, border = BorderStroke(1.dp, scheme.outline),
    ) {
        Row(Modifier.padding(horizontal = 14.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleSmall, color = scheme.onSurface)
                Text(summary, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            Text("›", style = MaterialTheme.typography.headlineSmall, color = scheme.primary, modifier = Modifier.padding(start = 8.dp))
        }
    }
}

/**
 * A full-height action (DESIGN.md, Actions and confirmation): tonal for an
 * ordinary action, outlined in the loss colour for a destructive one, whose
 * label ends in an ellipsis because it only opens [DestructiveConfirmSheet].
 */
@Composable
fun ActionButton(label: String, modifier: Modifier, enabled: Boolean = true, danger: Boolean = false, tag: String = label, onClick: () -> Unit) {
    val pad = PaddingValues(horizontal = 4.dp, vertical = 0.dp)
    val m = modifier.heightIn(min = MinTap).testTag(tag)
    if (danger) {
        OutlinedButton(
            onClick = onClick, enabled = enabled, modifier = m, contentPadding = pad, shape = RoundedCornerShape(Radius.control),
            border = BorderStroke(1.dp, if (enabled) LossRed else MaterialTheme.colorScheme.outline),
            colors = ButtonDefaults.outlinedButtonColors(contentColor = LossRed),
        ) { Text(label, maxLines = 1, style = MaterialTheme.typography.labelLarge) }
    } else {
        FilledTonalButton(onClick = onClick, enabled = enabled, modifier = m, contentPadding = pad, shape = RoundedCornerShape(Radius.control)) {
            Text(label, maxLines = 1, style = MaterialTheme.typography.labelLarge)
        }
    }
}

/**
 * The confirming sheet for a step that cannot be taken back: a title naming
 * the thing, what happens and what does not, a button filled in the loss
 * colour that says exactly what it does, and "Keep it as it is".
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DestructiveConfirmSheet(title: String, body: String, confirm: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        DestructiveConfirmBody(title, body, confirm, onConfirm, onDismiss)
    }
}

@Composable
fun DestructiveConfirmBody(title: String, body: String, confirm: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.l).padding(bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.m)) {
        Text(title, style = MaterialTheme.typography.headlineMedium)
        Text(body, style = MaterialTheme.typography.bodyLarge)
        Button(
            onClick = onConfirm,
            colors = ButtonDefaults.buttonColors(containerColor = LossRed, contentColor = readableOn(LossRed)),
            shape = RoundedCornerShape(Radius.control),
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("destructive-confirm"),
        ) { Text(confirm, style = MaterialTheme.typography.labelLarge, maxLines = 2, textAlign = TextAlign.Center) }
        TextButton(onClick = onDismiss, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Keep it as it is") }
    }
}
