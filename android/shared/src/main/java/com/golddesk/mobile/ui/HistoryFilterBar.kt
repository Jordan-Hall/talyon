package com.golddesk.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.outlined.DateRange
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

// The History screen's controls: two tabs, one period row and one slim line
// of drop-downs. Every control is CompactControl tall and grows with
// the font; anything that can outgrow the width scrolls sideways.

/**
 * Filter controls are 40 real dp tall: the app draws at [DENSITY_SCALE], so
 * this is 40 / 0.78 here. Filters are not primary actions (those keep MinTap).
 */
private val CompactControl = (40f / DENSITY_SCALE).dp

/** Full-width tabs with an indicator under the chosen one. */
@Composable
internal fun HistoryTabs(labels: List<String>, selected: Int, onSelect: (Int) -> Unit, modifier: Modifier = Modifier) {
    Column(modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().selectableGroup()) {
            labels.forEachIndexed { i, label ->
                val on = i == selected
                Column(
                    Modifier.weight(1f).heightIn(min = CompactControl)
                        .selectable(selected = on, role = Role.Tab, onClick = { onSelect(i) }),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.Bottom,
                ) {
                    Text(
                        label,
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal,
                        color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 8.dp),
                    )
                    Box(
                        Modifier.fillMaxWidth(0.6f).height(3.dp)
                            .clip(RoundedCornerShape(topStart = 3.dp, topEnd = 3.dp))
                            .background(if (on) MaterialTheme.colorScheme.primary else Color.Transparent),
                    )
                }
            }
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
    }
}

/**
 * The period as one segmented control, with a small date button pinned at the
 * end. The button names the range only once one is set. The segments share the
 * width; with a large font they keep their size and the control scrolls.
 */
@Composable
internal fun PeriodControl(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    rangeLabel: String?,
    rangeSelected: Boolean,
    onPickDates: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val shape = RoundedCornerShape(Radius.control)
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        BoxWithConstraints(Modifier.weight(1f)) {
            val segment = maxWidth / options.size
            Row(
                Modifier.clip(shape)
                    .border(1.dp, MaterialTheme.colorScheme.outline, shape)
                    .horizontalScroll(rememberScrollState())
                    .selectableGroup(),
            ) {
                for ((key, label) in options) {
                    val on = key == selected
                    Box(
                        Modifier.widthIn(min = segment).heightIn(min = CompactControl)
                            .background(if (on) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent)
                            .selectable(selected = on, role = Role.RadioButton, onClick = { onSelect(key) })
                            .padding(horizontal = 8.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            if (on) "✓ $label" else label,
                            style = MaterialTheme.typography.labelLarge,
                            color = if (on) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurface,
                            maxLines = 1, softWrap = false,
                        )
                    }
                }
            }
        }
        Row(
            Modifier.padding(start = 8.dp).heightIn(min = CompactControl).widthIn(min = CompactControl)
                .clip(shape)
                .border(1.dp, if (rangeSelected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline, shape)
                .background(if (rangeSelected) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent)
                .clickable(onClickLabel = "Pick dates", role = Role.Button, onClick = onPickDates)
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.Center,
        ) {
            Icon(
                Icons.Outlined.DateRange,
                contentDescription = if (rangeLabel == null) "Pick dates" else null,
                tint = if (rangeSelected) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(18.dp),
            )
            if (rangeLabel != null) Text(
                rangeLabel,
                style = MaterialTheme.typography.labelLarge,
                color = if (rangeSelected) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurface,
                maxLines = 1, softWrap = false,
                modifier = Modifier.padding(start = 6.dp),
            )
        }
    }
}

/** A slim "Source: All ▾" button that opens a short list, the choice ticked. */
@Composable
internal fun FilterDropdown(
    label: String,
    value: String,
    options: List<Pair<String, String>>,
    selected: String,
    active: Boolean,
    onSelect: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(Radius.control)
    Box {
        Row(
            Modifier.heightIn(min = CompactControl)
                .clip(shape)
                .border(1.dp, if (active) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline, shape)
                .background(if (active) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent)
                .clickable(onClickLabel = "Choose ${label.lowercase()}", role = Role.Button) { open = true }
                .padding(start = 12.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("$label: ", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, softWrap = false)
            Text(
                value,
                style = MaterialTheme.typography.labelLarge,
                color = if (active) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurface,
                maxLines = 1, softWrap = false,
            )
            Icon(Icons.Filled.ArrowDropDown, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for ((key, text) in options) {
                DropdownMenuItem(
                    text = { Text(text) },
                    onClick = { open = false; onSelect(key) },
                    leadingIcon = {
                        if (key == selected) Icon(Icons.Filled.Check, contentDescription = "Chosen")
                        else Spacer(Modifier.size(24.dp))
                    },
                )
            }
        }
    }
}

/** A small one-line chip, ticked when chosen. */
@Composable
internal fun SmallChip(label: String, selected: Boolean, onClick: () -> Unit) {
    val shape = RoundedCornerShape(Radius.control)
    Box(
        Modifier.heightIn(min = CompactControl)
            .clip(shape)
            .border(1.dp, if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline, shape)
            .background(if (selected) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent)
            .selectable(selected = selected, role = Role.Checkbox, onClick = onClick)
            .padding(horizontal = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            if (selected) "✓ $label" else label,
            style = MaterialTheme.typography.labelLarge,
            color = if (selected) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurface,
            maxLines = 1, softWrap = false,
        )
    }
}
