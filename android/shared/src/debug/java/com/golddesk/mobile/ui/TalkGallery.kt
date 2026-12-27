package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.engine.EdgeAiEngine

/**
 * Talking to the chart, stacked as ChartScreen stacks it: the old-price badge, then the bar shown while the mic is
 * open in place of the list. [state] is "listening", "heard", "working" or "sheet"; [asked] is what the sheet was asked.
 */
@Composable
internal fun TalkGallery(state: String, asked: String?) {
    Box {
        ChartGallery(script = false, handles = null)
        Column(Modifier.fillMaxWidth().padding(start = 6.dp, top = 4.dp, end = 76.dp)) {
            ChartStatusRow(staleWords = "Price 12h old", pill = null)
            when (state) {
                "list" -> OnChartList(emptyList(), open = false, onOpen = {}, onAdd = {}, modifier = Modifier.padding(top = 4.dp))
                "sheet" -> Unit
                else -> ChartVoiceBar(
                    heard = if (state == "heard") "where would you put support and resistance on bitcoin for the rest of today" else "",
                    working = state == "working", market = "BTCUSD", onCancel = {}, onStop = {}, modifier = Modifier.padding(top = 4.dp),
                )
            }
        }
        if (state == "sheet") {
            val now = System.currentTimeMillis() / 1000L / 900L * 900L
            val bars = (0 until 120).map { i ->
                val p = 49_340.0 + 90 * kotlin.math.sin(i / 7.0)
                EdgeAiEngine.BarInput(now - (119 - i) * 900L, p, p + 30, p - 30, p + 8, 12.0)
            }
            ChartLocalAiSheet("BTCUSD", "M15", bars, 2, 300.0, 280.0, initialPrompt = asked, spokenStart = asked != null, onChartActions = {}, onDismiss = {})
        }
    }
}
