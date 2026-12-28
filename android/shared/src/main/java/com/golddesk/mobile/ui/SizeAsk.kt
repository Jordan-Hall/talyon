package com.golddesk.mobile.ui

import android.os.SystemClock
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import com.golddesk.mobile.chart.ChartShown
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.OrderSize
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.SizeAnswer
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeoutOrNull

/**
 * One more question before an order far larger than usual goes, from every place that sends one. The engine decides
 * whether to ask, and a trader can turn it off. It never changes a size and never refuses one.
 */
internal object SizeAsk {
    private class Asked(val lots: Double, val question: String, val answer: CompletableDeferred<Boolean>)
    private var asked by mutableStateOf<Asked?>(null)
    /** Whether to ask, read at the moment of the order. Null while no screen can show the question. */
    private var wanted: (() -> Boolean)? = null

    /** Answers looked up ahead of a tap, and when. */
    private val ready = HashMap<String, Pair<Long, SizeAnswer>>()
    private fun key(session: CoreSession, symbol: String, lots: Double) = "${session.accountKey}|$symbol|$lots"

    private suspend fun look(session: CoreSession, symbol: String, lots: Double): SizeAnswer =
        (withTimeoutOrNull(3_000) { session.client.sizeQuestion(symbol, lots) } ?: SizeAnswer.UNKNOWN).also {
            if (ready.size > 200) ready.clear()
            if (it !== SizeAnswer.UNKNOWN) ready[key(session, symbol, lots)] = SystemClock.elapsedRealtime() to it
        }

    /** Asks the engine before the tap, so one tap is neither slowed nor sent unchecked. */
    suspend fun prepare(session: CoreSession, symbol: String, lots: Double) {
        if (session.paper == null && lots > 0 && wanted?.invoke() == true) look(session, symbol, lots)
    }

    /**
     * True when the order may go: nothing to ask, or the trader said yes. [oneTap] is an order nobody has reviewed:
     * it uses the answer looked up before, and asks when the engine gave none.
     */
    suspend fun ok(session: CoreSession, symbol: String, lots: Double, oneTap: Boolean = false): Boolean {
        if (session.paper != null || wanted?.invoke() != true) return true
        val before = ready[key(session, symbol, lots)]?.takeIf { oneTap && SystemClock.elapsedRealtime() - it.first < FRESH_MS }?.second
        val answer = before ?: look(session, symbol, lots)
        if (answer === SizeAnswer.UNKNOWN && !oneTap) return true
        return put(lots, answer.question ?: return true)
    }

    /** Looked up again this often while the size stands. */
    const val AGAIN_MS = 45_000L
    private const val FRESH_MS = 120_000L

    internal suspend fun put(lots: Double, question: String): Boolean {
        val mine = Asked(lots, question, CompletableDeferred())
        asked?.answer?.complete(false)
        asked = mine
        try { return mine.answer.await() } finally { if (asked === mine) asked = null }
    }

    @Composable
    fun Host() {
        val prefs = Prefs(LocalContext.current.applicationContext)
        DisposableEffect(Unit) {
            val mine = { ChartShown.WARN_SIZE !in ChartShown.off(prefs.chartShow) }
            wanted = mine
            onDispose { if (wanted === mine) wanted = null; asked?.answer?.complete(false) }
        }
        asked?.let { a ->
            AlertDialog(
                onDismissRequest = { a.answer.complete(false) },
                title = { Text("Send ${OrderSize.words(a.lots)}?") },
                text = { Text(a.question) },
                confirmButton = { Button(onClick = { a.answer.complete(true) }, modifier = Modifier.heightIn(min = MinTap)) { Text("Yes, send it") } },
                dismissButton = { TextButton(onClick = { a.answer.complete(false) }, modifier = Modifier.heightIn(min = MinTap)) { Text("Go back") } },
            )
        }
    }
}
