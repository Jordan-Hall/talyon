package com.golddesk.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** One short, named part of the chart's menu. */
internal data class ChartMenuGroup(val title: String, val items: List<ToolbarAction>,
    /** What is inside, in a few words. With it the group is one row that opens; without it its items are on the menu itself. */
    val line: String? = null)

/** On is a tick, a filled ground and a stronger edge: never a colour alone. */
@Composable
private fun ChartToggle(s: ChartSwitch, tick: Boolean = true) {
    val scheme = MaterialTheme.colorScheme
    val on = s.on == true
    Surface(
        shape = RoundedCornerShape(Radius.control), color = if (on) scheme.primary.copy(alpha = 0.16f) else scheme.surface,
        border = BorderStroke(if (on) 2.dp else 1.dp, if (on) scheme.primary else scheme.outline),
        modifier = Modifier.clip(RoundedCornerShape(Radius.control)).clickable(role = Role.Switch, onClick = s.onPress)
            .semantics { stateDescription = if (on) "On" else "Off" },
    ) {
        Box(Modifier.heightIn(min = MinTap).padding(horizontal = 12.dp), contentAlignment = Alignment.Center) {
            Text((if (tick && on) "✓ " else "") + s.label, style = MaterialTheme.typography.labelLarge, color = scheme.onSurface, maxLines = 1, softWrap = false)
        }
    }
}

/**
 * Everything the ⋮ button holds, short enough to see at once: what the chart
 * shows, switched in place, then what you trade with, then one row for each
 * other group, which opens in the same sheet with a way back.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
internal fun ChartMenuSheet(shows: List<ChartSwitch>, groups: List<ChartMenuGroup>, onDismiss: () -> Unit) {
    var opened by remember { mutableStateOf<String?>(null) }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        BackHandler(opened != null) { opened = null }
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 24.dp).testTag("chart-menu"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            groups.firstOrNull { it.title == opened }?.let { group ->
                Row(
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.control)).clickable(role = Role.Button, onClickLabel = "Back to the chart menu") { opened = null }.heightIn(min = MinTap),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back")
                    Text(group.title, style = MaterialTheme.typography.titleLarge)
                }
                for (item in group.items) MenuRow(item.label, null) { if (!item.stays) onDismiss(); item.onClick() }
                return@Column
            }
            if (shows.isNotEmpty()) {
                SectionTitle("Show on the chart")
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (s in shows) ChartToggle(s)
                }
            }
            for (group in groups) if (group.items.isNotEmpty() && group.line == null) {
                SectionTitle(group.title)
                for (pair in group.items.chunked(2)) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (item in pair) MenuTile(item, Modifier.weight(1f)) { if (!item.stays) onDismiss(); item.onClick() }
                    if (pair.size == 1) Spacer(Modifier.weight(1f))
                }
            }
            val folded = groups.filter { it.items.isNotEmpty() && it.line != null }
            if (folded.isNotEmpty()) Column(Modifier.fillMaxWidth().padding(top = 8.dp)) {
                for (group in folded) {
                    HorizontalDivider(color = MaterialTheme.colorScheme.outline)
                    MenuRow(group.title, group.line, opens = true) { opened = group.title }
                }
            }
        }
    }
}

/** One line of the menu; [opens] adds the mark that says more is inside. */
@Composable
private fun MenuRow(title: String, line: String?, opens: Boolean = false, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.control)).clickable(role = Role.Button, onClick = onClick).heightIn(min = MinTap).padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleSmall, color = scheme.onSurface)
            if (line != null) Text(line, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (opens) Text("›", style = MaterialTheme.typography.titleLarge, color = scheme.onSurfaceVariant)
    }
}

@Composable
private fun MenuTile(item: ToolbarAction, modifier: Modifier, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        shape = RoundedCornerShape(Radius.control), color = scheme.surface, border = BorderStroke(1.dp, scheme.outline),
        modifier = modifier.clip(RoundedCornerShape(Radius.control)).clickable(role = Role.Button, onClick = onClick),
    ) {
        Box(Modifier.heightIn(min = MinTap).padding(horizontal = 12.dp, vertical = 6.dp), contentAlignment = Alignment.CenterStart) {
            Text(item.label, style = MaterialTheme.typography.labelLarge, color = scheme.onSurface, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}
