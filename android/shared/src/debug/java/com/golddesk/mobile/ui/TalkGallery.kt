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
 * Talking to the chart, stacked as ChartScreen stacks it: the bar shown while the mic is open in its own row, then the
 * chart with its list. Not talking, the row has the old-price badge, Talk and AI. [state] is "listening", "heard", "working" or "sheet"; [asked] is what the sheet was asked.
 */
@Composable
internal fun TalkGallery(state: String, asked: String?) {
    Column { if (state == "listening" || state == "heard" || state == "working") ChartVoiceBar(
        heard = if (state == "heard") "where would you put support and resistance on bitcoin for the rest of today" else "",
        working = state == "working", market = "BTCUSD", onCancel = {}, onStop = {},
    ) else ChartTalkRow(onTalk = {}, onAi = {}, onClearAi = {}) { ChartStatusRow(staleWords = "Price 12h old", pill = null) }
    Box(Modifier.weight(1f)) {
        ChartGallery(script = false, handles = null)
        Column(Modifier.fillMaxWidth().padding(start = 6.dp, top = 4.dp, end = 76.dp)) {
            OnChartList(emptyList(), open = false, onOpen = {}, onAdd = {}, modifier = Modifier.padding(top = 4.dp))
        }
        if (state == "sheet") {
            val now = System.currentTimeMillis() / 1000L / 900L * 900L
            val bars = (0 until 120).map { i ->
                val p = 49_340.0 + 90 * kotlin.math.sin(i / 7.0)
                EdgeAiEngine.BarInput(now - (119 - i) * 900L, p, p + 30, p - 30, p + 8, 12.0)
            }
            ChartLocalAiSheet("BTCUSD", "M15", bars, 2, 300.0, 280.0, priceAgeMs = { 12 * 3_600_000L }, initialPrompt = asked, spokenStart = asked != null, onChartActions = {}, onDismiss = {})
        }
    } }
}
