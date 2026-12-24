package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.hub.AiRecord
import com.golddesk.mobile.hub.HubClient
import kotlinx.coroutines.CancellationException

/** The AI's own calls and how each turned out. Shows nothing on a hub from before it kept them. */
@Composable
internal fun AiRecordCard(client: HubClient?) {
    var record by remember { mutableStateOf<AiRecord?>(null) }
    var problem by remember { mutableStateOf(false) }
    var again by remember { mutableIntStateOf(0) }
    var showCalls by remember { mutableStateOf(false) }

    LaunchedEffect(client, again) {
        val c = client ?: return@LaunchedEffect
        try {
            record = c.aiRecord()
            problem = false
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            problem = true
        }
    }
    val shown = record
    if (shown == null && !problem) return
    Surface(shape = RoundedCornerShape(12.dp), tonalElevation = 2.dp, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("How its calls turned out", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            if (shown == null) {
                Text("The track record could not be loaded.", style = MaterialTheme.typography.bodySmall)
                OutlinedButton(onClick = { again++ }) { Text("Try again") }
                return@Column
            }
            Text(shown.total.verdict, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
            Text(
                "The AI is asked about ${shown.sweptMarkets.size} markets every ${shown.sweepMinutes} minutes, and whenever somebody asks it. " +
                    "Every buy or sell it gives is followed on live prices to its target, its stop or its time limit; the same call again while it is open counts once. " +
                    "The spread is counted; commission and overnight fees are not. 1R is what the call risked.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (shown.total.calls > 0) {
                shown.total.figures().forEach { (name, value) ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(name, style = MaterialTheme.typography.bodySmall)
                        Text(value, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.SemiBold)
                    }
                }
            }
            shown.groups.forEach { g ->
                Line("${g.symbol}, called by ${if (g.madeBy == "rule") "a tested rule" else g.madeBy}", g.words)
            }
            val calls = shown.open + shown.finished
            if (calls.isNotEmpty()) {
                OutlinedButton(onClick = { showCalls = !showCalls }) {
                    Text(if (showCalls) "Hide the calls" else "Show the calls (${shown.open.size} open, ${shown.finished.size} finished)")
                }
                if (showCalls) {
                    calls.forEach { c ->
                        Line(c.title, "${c.ended}. In at ${fmtPx(c.entry)}, stop ${fmtPx(c.stop)}, target ${fmtPx(c.target)}.")
                    }
                }
            }
        }
    }
}

@Composable
private fun Line(title: String, detail: String) {
    Column {
        Text(title, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold)
        Text(detail, style = MaterialTheme.typography.bodySmall)
    }
}
