package com.golddesk.mobile.chart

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
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

val DRAW_COLORS = listOf(0xFFE0B25C, 0xFF4ECB8D, 0xFFE5484D, 0xFF7FA8D9, 0xFFFFFFFF, 0xFFB57BEE)

/** Horizontal strip of drawing tools plus undo/redo/magnet/clear. */
@Composable
fun DrawingToolbar(
    model: ChartModel,
    onClearAll: () -> Unit,
    onUndo: (() -> Unit)? = null,
    onRedo: (() -> Unit)? = null,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState())
            .padding(horizontal = 8.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        FilterChip(selected = model.tool == null, onClick = { model.tool = null; model.pendingPoints = emptyList() }, label = { Text("Move") })
        for (k in DrawKind.entries) {
            FilterChip(
                selected = model.tool == k,
                onClick = {
                    model.tool = if (model.tool == k) null else k
                    model.pendingPoints = emptyList()
                    model.selectedId = null
                },
                label = { Text(k.label) },
            )
        }
        FilterChip(selected = model.magnet, onClick = { model.magnet = !model.magnet }, label = { Text("Magnet") })
        if (onUndo != null) {
            OutlinedButton(onClick = onUndo, enabled = model.undoStack.canUndo) { Text("Undo") }
        }
        if (onRedo != null) {
            OutlinedButton(onClick = onRedo, enabled = model.undoStack.canRedo) { Text("Redo") }
        }
        OutlinedButton(onClick = onClearAll) { Text("Clear") }
    }
}

/** Whether a drawing goes on my shared chart. Null in the editor when the chart is not shared. */
enum class DrawingShare {
    /** A kind the hub takes, and the chart is shared: the owner chooses. */
    Choosable,
    /** A kind that never leaves the phone (fibs, channels, arrows, ellipses, vertical lines). */
    PhoneOnly,
}

/** Edits for the selected drawing: colour, width, lock, text, delete. */
@Composable
fun DrawingEditor(
    drawing: Drawing,
    currentTimeframe: String,
    onChange: (Drawing) -> Unit,
    onDelete: () -> Unit,
    onKeepLabel: (() -> Unit)? = null,
    onPlaceFromPosition: ((Boolean, Double, Double, Double) -> Unit)? = null,
    share: DrawingShare? = null,
) {
    var text by remember(drawing.id) { mutableStateOf(drawing.text) }
    Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("${drawing.kind.label}${if (drawing.source != "manual") " (kept from auto)" else ""}", style = MaterialTheme.typography.titleSmall)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            for (c in DRAW_COLORS) {
                Box(
                    Modifier
                        .size(if (c == drawing.color) 28.dp else 22.dp)
                        .clip(CircleShape)
                        .background(Color(c))
                        .clickable { onChange(drawing.copy(color = c)) },
                )
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Width", modifier = Modifier.padding(end = 8.dp))
            Slider(value = drawing.width, onValueChange = { onChange(drawing.copy(width = it)) }, valueRange = 1f..6f, modifier = Modifier.weight(1f))
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Locked")
            Switch(checked = drawing.locked, onCheckedChange = { onChange(drawing.copy(locked = it)) })
            Text("Alert on cross", modifier = Modifier.padding(start = 12.dp))
            Switch(checked = drawing.alert, onCheckedChange = { onChange(drawing.copy(alert = it)) })
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Show on")
            // blank = every timeframe, which is what most lines want
            for (tf in listOf("", currentTimeframe)) {
                val label = if (tf.isBlank()) "All" else tf
                val on = drawing.timeframe.equals(tf, ignoreCase = true)
                androidx.compose.material3.FilterChip(selected = on, onClick = { onChange(drawing.copy(timeframe = tf)) }, label = { Text(label) })
            }
        }
        when (share) {
            DrawingShare.Choosable -> Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Show on my shared chart")
                    Text(
                        if (drawing.keepPrivate) "Only you see this line." else "People who can see your chart see this line.",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Switch(checked = !drawing.keepPrivate, onCheckedChange = { onChange(drawing.copy(keepPrivate = !it)) })
            }
            DrawingShare.PhoneOnly -> Text(
                "Only you see this. ${drawing.kind.label} drawings are not shared.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            null -> {}
        }
        if (drawing.kind == DrawKind.Text) {
            OutlinedTextField(value = text, onValueChange = { text = it; onChange(drawing.copy(text = it)) }, label = { Text("Label") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if ((drawing.kind == DrawKind.LongPosition || drawing.kind == DrawKind.ShortPosition) && drawing.points.size == 3 && onPlaceFromPosition != null) {
                val isLong = drawing.kind == DrawKind.LongPosition
                Button(onClick = { onPlaceFromPosition(isLong, drawing.points[0].price, drawing.points[1].price, drawing.points[2].price) }) {
                    Text(if (isLong) "Place Buy" else "Place Sell")
                }
            }
            Button(onClick = onDelete, colors = androidx.compose.material3.ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error)) { Text("Delete") }
            if (onKeepLabel != null) OutlinedButton(onClick = onKeepLabel) { Text("Mark as good line") }
        }
    }
}
