package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.ChartStyle
import com.golddesk.mobile.chart.ScaleMode
import com.golddesk.mobile.chart.WorkspacePreset

/** Reachable controls outside the plot; no gesture knowledge is required. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ChartControls(
    model: ChartModel,
    onStyle: (Boolean) -> Unit,
    onInspect: () -> Unit = {},
    onPreset: ((WorkspacePreset) -> Unit)? = null,
    onToggleReplay: (() -> Unit)? = null,
    onOpenPineStudio: (() -> Unit)? = null,
    onTogglePineScript: ((String) -> Unit)? = null,
    onRemovePineScript: ((String) -> Unit)? = null,
    onOpenMarketplace: (() -> Unit)? = null,
) {
    @Suppress("UNUSED_VARIABLE") val version = model.version
    FlowRow(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        FilterChip(
            selected = model.state.isFollowing, modifier = Modifier.heightIn(min = 48.dp),
            onClick = { model.state.unlockPrice(); model.state.snapToLatest(); model.touch() },
            label = { Text("Live") },
        )
        FilterChip(
            selected = model.crosshair != null, modifier = Modifier.heightIn(min = 48.dp),
            onClick = {
                model.tool = null; model.pendingPoints = emptyList(); model.crosshairAnchor = null
                model.crosshair = if (model.crosshair != null) null
                    else model.state.plotWidth / 2 to model.state.plotHeight / 2
                onInspect()
            }, label = { Text("Inspect") },
        )
        TextButton(
            modifier = Modifier.heightIn(min = 48.dp),
            onClick = { model.state.zoom(1.4f, model.state.plotWidth / 2); model.touch() },
        ) { Text("Zoom +") }
        TextButton(
            modifier = Modifier.heightIn(min = 48.dp),
            onClick = { model.state.zoom(1 / 1.4f, model.state.plotWidth / 2); model.touch() },
        ) { Text("Zoom −") }
        FilterChip(
            selected = !model.state.priceLocked, modifier = Modifier.heightIn(min = 48.dp),
            onClick = { model.state.unlockPrice(); model.touch() }, label = { Text("Auto fit") },
        )
        for (mode in ScaleMode.entries) {
            FilterChip(
                selected = model.state.scaleMode == mode, modifier = Modifier.heightIn(min = 48.dp),
                onClick = { model.state.scaleMode = mode; model.touch() },
                label = { Text(mode.label) },
            )
        }
        for (style in ChartStyle.entries) {
            FilterChip(
                selected = model.chartStyle == style, modifier = Modifier.heightIn(min = 48.dp),
                onClick = {
                    model.chartStyle = style
                    onStyle(style == ChartStyle.LINE)
                    model.touch()
                },
                label = { Text(style.label) },
            )
        }
        if (onToggleReplay != null) {
            FilterChip(
                selected = model.replay.active, modifier = Modifier.heightIn(min = 48.dp),
                onClick = onToggleReplay,
                label = { Text(if (model.replay.active) "Exit replay" else "Bar replay") },
            )
        }
        if (onPreset != null) {
            for (preset in WorkspacePreset.entries) {
                FilterChip(
                    selected = model.workspacePreset == preset, modifier = Modifier.heightIn(min = 48.dp),
                    onClick = { model.workspacePreset = preset; onPreset(preset) },
                    label = { Text(preset.label) },
                )
            }
        }
        if (onOpenPineStudio != null) {
            FilterChip(
                selected = model.pineOverlays.isNotEmpty(), modifier = Modifier.heightIn(min = 48.dp),
                onClick = onOpenPineStudio,
                label = { Text("+ Pine chart") },
            )
        }
        val savedPine = com.golddesk.mobile.chart.PineChartBus.active.toList()
        if (savedPine.isNotEmpty() && onTogglePineScript != null) {
            for (sc in savedPine) {
                FilterChip(
                    selected = sc.enabled,
                    modifier = Modifier.heightIn(min = 48.dp),
                    onClick = { onTogglePineScript(sc.id) },
                    label = { Text((if (sc.enabled) "● " else "○ ") + sc.title + if (sc.overlayFlag) "" else " (pane)") },
                )
                if (onRemovePineScript != null) {
                    TextButton(
                        modifier = Modifier.heightIn(min = 48.dp),
                        onClick = { onRemovePineScript(sc.id) },
                    ) { Text("× ${sc.title.take(12)}") }
                }
            }
        }
        if (onOpenMarketplace != null) {
            TextButton(modifier = Modifier.heightIn(min = 48.dp), onClick = onOpenMarketplace) { Text("Marketplace") }
        }
    }
}
