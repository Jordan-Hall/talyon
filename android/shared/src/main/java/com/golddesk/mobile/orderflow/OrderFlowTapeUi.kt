package com.golddesk.mobile.orderflow

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.ui.LossRed
import com.golddesk.mobile.ui.ProfitGreen
import com.golddesk.mobile.ui.WarnAmber

private const val TAPE_SHOWN = 12

/** The latest trades, newest first: ▲ buyers green, ▼ sellers red, big ones bold. */
@Composable
fun OrderFlowTape(of: OrderFlowChart, modifier: Modifier = Modifier) {
    val store = of.link?.store ?: return
    val info by store.info.collectAsState()
    val meta = info.meta ?: return
    @Suppress("UNUSED_VARIABLE") val t = of.tick.value
    val label = MaterialTheme.typography.labelSmall
    val rows = TapeRows.of(
        store.read { List(tape.size) { tape[it] } },
        of.prefs.tapeMinCoins, of.prefs.largeLotCoins, of.offset(), meta.lot, meta.qd, meta.pd, TAPE_SHOWN,
    )
    Column(modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text("Tape · ${OrderFlowWords.unit(meta)}", style = label, color = MaterialTheme.colorScheme.onSurfaceVariant)
            info.status?.pace?.let { p ->
                Text(
                    OrderFlowWords.pace(p),
                    style = label,
                    color = if (p.pace == "fast") WarnAmber else MaterialTheme.colorScheme.onSurfaceVariant,
                    fontWeight = if (p.pace == "fast") FontWeight.Bold else FontWeight.Normal,
                    maxLines = 1,
                )
            }
        }
        if (rows.isEmpty()) {
            Text("No trades yet", style = label, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(vertical = 4.dp))
        }
        for (r in rows) {
            Text(
                r.text,
                style = label,
                color = if (r.buy) ProfitGreen else LossRed,
                fontWeight = if (r.big) FontWeight.Bold else FontWeight.Normal,
                maxLines = 1,
            )
        }
    }
}
