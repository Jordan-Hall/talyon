package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.OrderPlans
import com.golddesk.mobile.data.UnfinishedOrder
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** What an order that stopped half-way has in place and what it has not. Nothing more is sent until a button is pressed. */
@Composable
internal fun UnfinishedWords(order: UnfinishedOrder) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (order.inPlace.isNotEmpty()) {
            Text("In place", fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.labelLarge)
            order.inPlace.forEach { Text("$it.") }
        }
        Text("Not in place", fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.labelLarge)
        order.missing.forEach { Text(it.trimEnd('.') + ".") }
        order.finish?.let { Text("$it: ${order.finishNote}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            ?: order.finishNote.takeIf { it.isNotBlank() }?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        order.cancel?.let { Text("$it: ${order.cancelNote}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
    }
}

/** The two answers, worked out by the engine. [said] gets the outcome in words. */
private suspend fun answer(session: CoreSession, order: UnfinishedOrder, finish: Boolean, said: (String, Boolean) -> Unit) {
    try {
        if (finish) {
            val a = session.client.finishPlan(order.id)
            said(if (a.ok) "Done. Everything is in place." else "Still not finished: ${OrderPlans.left(a, 1)}.", a.ok)
        } else {
            session.client.cancelPlan(order.id)
            said("Done. Nothing more is sent.", true)
        }
    } catch (e: CancellationException) { throw e }
    catch (e: Exception) { said((e as? CoreError)?.detail?.ifBlank { null } ?: e.message ?: "No answer from the engine. Try again.", false) }
    session.refresh()
}

/** Shown over whatever is open when the app starts or reconnects. "Later" puts it on Home. */
@Composable
internal fun UnfinishedHost(session: CoreSession?, onInfo: (String) -> Unit, onError: (Throwable) -> Unit) {
    val orders = session?.state?.unfinished.orEmpty()
    var later by remember(session?.accountKey) { mutableStateOf(emptySet<String>()) }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val order = orders.firstOrNull { it.id !in later } ?: return
    val go = { finish: Boolean ->
        busy = true
        scope.launch {
            answer(session!!, order, finish) { words, ok -> if (ok) onInfo(words) else { later = later + order.id; onError(IllegalStateException(words)) } }
            busy = false
        }
        Unit
    }
    AlertDialog(
        onDismissRequest = { if (!busy) later = later + order.id },
        modifier = Modifier.testTag("unfinished-order"),
        title = { Text(order.title) },
        // The buttons come after the words, in one page: on a short screen they would sit over what is missing.
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                UnfinishedWords(order)
                order.finish?.let { Button(onClick = { go(true) }, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(if (busy) "Working…" else it) } }
                order.cancel?.let { OutlinedButton(onClick = { go(false) }, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(it) } }
            }
        },
        confirmButton = { TextButton(onClick = { later = later + order.id }, enabled = !busy, modifier = Modifier.heightIn(min = MinTap)) { Text("Later") } },
    )
}

/** The same on Home, for as long as it stands. */
@Composable
internal fun UnfinishedCard(session: CoreSession, order: UnfinishedOrder, onInfo: (String) -> Unit, onError: (Throwable) -> Unit) {
    var busy by remember(order.id) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val go = { finish: Boolean ->
        busy = true
        scope.launch { answer(session, order, finish) { words, ok -> if (ok) onInfo(words) else onError(IllegalStateException(words)) }; busy = false }
        Unit
    }
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(order.title, style = MaterialTheme.typography.titleMedium)
            UnfinishedWords(order)
            order.finish?.let { Button(onClick = { go(true) }, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(if (busy) "Working…" else it) } }
            order.cancel?.let { OutlinedButton(onClick = { go(false) }, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(it) } }
        }
    }
}
