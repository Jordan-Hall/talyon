package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.Row
import androidx.compose.ui.Alignment
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.DeskTransport
import com.golddesk.mobile.data.DeskTransportMode
import com.golddesk.mobile.data.deskTransportMode
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private fun shortLabel(mode: String) = when (mode) {
    "bridge" -> "Bridge"
    "webterm" -> "MT5 web terminal"
    "native" -> "MT5 emulator"
    else -> mode
}

/**
 * How the desk reaches the broker: its MT5 bridge, the MT5 web terminal, or
 * native MT5. A switch restarts the desk's engine on the new connection; the
 * desk refuses it while armed, with an unconfirmed command, or with a position
 * that has no stop at the broker. Shown only for a desk that offers it.
 */
@Composable
internal fun DeskConnectionSection(session: CoreSession, onInfo: (String) -> Unit, onError: (Throwable) -> Unit) {
    val scope = rememberCoroutineScope()
    var desk by remember { mutableStateOf<DeskTransport?>(null) }
    var pending by remember { mutableStateOf<DeskTransportMode?>(null) }
    var switching by remember { mutableStateOf<String?>(null) }
    var refusal by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(session, session.connected) {
        if (session.connected) desk = runCatching { session.client.deskTransport() }.getOrNull()
    }
    val status = desk ?: return
    val engine = session.state?.engine
    val current = engine?.transport?.let(::deskTransportMode)?.takeIf { it.isNotBlank() } ?: status.current

    SectionTitle("How the desk reaches the broker")
    // Which one is in use, said as a sentence before the switch, so the
    // switch never has to be decoded to find out.
    val up = engine?.transportUp == true
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        ToneMark(if (up) Tone.OK else Tone.ALARM, if (up) MaterialTheme.colorScheme.onSurfaceVariant else Tone.ALARM.colors().second, 12.dp)
        Text(
            switching?.let { "Switching to ${shortLabel(it)}…" } ?: "Using ${shortLabel(current)} · link ${if (up) "up" else "down"}",
            style = MaterialTheme.typography.titleMedium,
        )
    }
    Gap(6)
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        status.modes.forEachIndexed { index, mode ->
            SegmentedButton(
                selected = mode.mode == current,
                enabled = switching == null && (mode.ready || mode.mode == current),
                onClick = {
                    refusal = null
                    when {
                        mode.mode == current -> Unit
                        engine?.armed == true -> refusal = "Disarm the account before changing how it reaches the broker."
                        else -> pending = mode
                    }
                },
                shape = SegmentedButtonDefaults.itemShape(index, status.modes.size),
                modifier = Modifier.heightIn(min = MinTap),
            ) { Text(shortLabel(mode.mode), maxLines = 1) }
        }
    }
    Hint(
        switching?.let { "Reconnecting the desk on ${shortLabel(it)}…" }
            ?: "Tap another to switch. The desk restarts on it, disarmed; the bridge keeps running, so switching back is instant."
    )
    for (mode in status.modes.filter { !it.ready && it.detail.isNotBlank() }) Hint("${shortLabel(mode.mode)}: ${mode.detail}")
    status.last?.note?.takeIf { it.isNotBlank() && switching == null }?.let { Hint("Last change: $it") }
    refusal?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }

    pending?.let { target ->
        AlertDialog(
            onDismissRequest = { pending = null },
            title = { Text("Switch to ${target.label.ifBlank { shortLabel(target.mode) }}?") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("The desk reconnects on the new connection. It stays disarmed; arm it again once the account and positions look right.")
                    Text("The desk refuses if any position has no stop at the broker or a command is still unconfirmed. If the new connection does not reach the same account within a minute, it goes back.", style = MaterialTheme.typography.bodySmall)
                }
            },
            confirmButton = {
                Button(onClick = {
                    pending = null
                    switching = target.mode
                    scope.launch {
                        runCatching {
                            session.client.switchTransport(target.mode)
                            // The engine restarts behind the same address; wait
                            // until it answers on the new connection with the account.
                            val want = target.mode
                            var seen: String? = null
                            for (i in 0 until 90) {
                                delay(1_000)
                                val st = runCatching { session.client.state() }.getOrNull() ?: continue
                                if (deskTransportMode(st.engine.transport) == want && st.engine.transportUp && st.login > 0) {
                                    seen = "${shortLabel(want)}: account ${st.login}, ${st.positions.size} position(s), ${st.orders.size} order(s)"
                                    break
                                }
                                if (i > 5 && deskTransportMode(st.engine.transport) != want && st.engine.transportUp) {
                                    // It went back: the note says why.
                                    break
                                }
                            }
                            session.refresh()
                            desk = runCatching { session.client.deskTransport() }.getOrNull()
                            seen ?: error(desk?.last?.note?.takeIf { it.isNotBlank() } ?: "${shortLabel(want)} did not come up; the desk stays on ${shortLabel(current)}")
                        }.onSuccess { onInfo(it) }.onFailure {
                            if (it is CoreError) refusal = it.detail else onError(it)
                        }
                        switching = null
                    }
                }) { Text("Switch connection") }
            },
            dismissButton = { TextButton(onClick = { pending = null }) { Text("Cancel") } },
        )
    }
}
