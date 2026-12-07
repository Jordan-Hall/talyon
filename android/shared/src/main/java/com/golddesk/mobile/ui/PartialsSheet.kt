package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.ManagedTrade
import com.golddesk.mobile.data.PartialPoint
import com.golddesk.mobile.data.PartialPointsRequest
import com.golddesk.mobile.data.PartialWords
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * Take-partial points for one trade: up to four prices, each closing a share
 * of the trade by itself when price gets there, with the money each one
 * banks. The engine takes them; the phone need not be open.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PartialsSheet(session: CoreSession, trade: ManagedTrade, spec: CoreSpec?, onDismiss: () -> Unit, onInfo: (String) -> Unit, onError: (Throwable) -> Unit) {
    val scope = rememberCoroutineScope()
    val pip = spec?.pipSize?.takeIf { it > 0 } ?: 0.1
    val digits = spec?.digits ?: 2
    var points by remember(trade.ticket) { mutableStateOf(PartialWords.suggest(trade.buy, trade.entry, trade.sl, trade.tp, pip, trade.volume, spec)) }
    var breakeven by remember(trade.ticket) { mutableStateOf(true) }
    var saved by remember(trade.ticket) { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var saveError by remember(trade.ticket) { mutableStateOf<String?>(null) }
    LaunchedEffect(trade.ticket) {
        try { session.client.tradePartials(trade.ticket, trade.pending)?.let { p -> points = p.points.filter { !it.done }.ifEmpty { points }; breakeven = p.breakevenAfterFirst; saved = true } }
        catch (e: CancellationException) { throw e } catch (_: Exception) { }
    }
    val problem = PartialWords.problem(trade.buy, trade.entry, points, trade.volume, spec)
    fun roundPrice(v: Double): Double = if (spec != null && spec.tickSize > 0) kotlin.math.round(v / spec.tickSize) * spec.tickSize else v
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl).testTag("partials-sheet"),
            verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Text("Take partials by itself", style = MaterialTheme.typography.headlineSmall)
            Hint(if (trade.pending) "Set now, used once the order fills: when price reaches a point, that share closes on its own and the rest runs on. Shares are of the ${trade.volume} lots ordered."
                else "When price reaches a point, that share of the trade closes on its own and the rest runs on. Shares are of the ${trade.volume} lots it has now.")
            points.forEachIndexed { i, pt ->
                val lotsText = spec?.let {
                    val lots = PartialWords.roundLots(trade.volume * pt.closePct / 100.0, it)
                    " · ${com.golddesk.mobile.trading.TradeMath.format(lots)} lots"
                }.orEmpty()
                val cash = TradeView.cashAt(trade.buy, trade.entry, pt.price, trade.volume * pt.closePct / 100, spec)
                SectionTitle("Point ${i + 1}$lotsText" + (cash?.let { " · banks ${signed(it)}" } ?: ""))
                StepperLine("Price", pt.price, pip * 10, 0.0, 10_000_000.0, sentence = TradeView.pipText(TradeView.pips(trade.buy, trade.entry, pt.price, pip)) + " from the entry ${tradePrice(trade.entry, digits)}") { v ->
                    saveError = null
                    points = points.mapIndexed { j, x -> if (j == i) x.copy(price = roundPrice(v)) else x }
                }
                StepperLine("Close", pt.closePct, 5.0, 5.0, 90.0, unit = "%") { v ->
                    saveError = null
                    points = points.mapIndexed { j, x -> if (j == i) x.copy(closePct = v) else x }
                }
                if (points.size > 1) TextButton(onClick = { saveError = null; points = points.filterIndexed { j, _ -> j != i } }) { Text("Remove point ${i + 1}") }
            }
            if (points.size < 4) TextButton(onClick = {
                saveError = null
                val last = points.lastOrNull()?.price ?: trade.entry
                val defaultPct = if (spec != null && spec.volumeMin > 0 && trade.volume > 0) {
                    ((spec.volumeMin / trade.volume) * 100.0).let { kotlin.math.ceil(it / 5.0) * 5.0 }.coerceIn(5.0, 50.0)
                } else 10.0
                points = points + PartialPoint(roundPrice(last + (if (trade.buy) 1 else -1) * pip * 100), defaultPct)
            }) { Text("+ Add a point") }
            SwitchLine("Stop to entry after the first", "Once the first partial is taken, the rest of the trade cannot lose.", breakeven) { saveError = null; breakeven = it }
            Hint(com.golddesk.mobile.chart.PartialLines.NOTE)
            problem?.let { Text(Glyph.UP + " " + it, style = MaterialTheme.typography.bodySmall, color = WarnAmber) }
            saveError?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
            BottomPrimary(if (busy) "Saving…" else "Save partial points", enabled = problem == null && !busy, tag = "partials-save") {
                busy = true
                saveError = null
                scope.launch {
                    try {
                        session.client.putTradePartials(trade.ticket, PartialPointsRequest(points, breakeven), trade.pending)
                        session.notifyPartialsChanged()
                        onInfo(if (trade.pending) "Partial points saved: they start when the order fills" else "Partial points saved: visible on chart & managed by engine")
                        onDismiss()
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        saveError = e.message ?: "Could not save partial points"
                        onError(e)
                    } finally {
                        busy = false
                    }
                }
            }
            if (saved) TextButton(onClick = {
                scope.launch {
                    runCatching { session.client.clearTradePartials(trade.ticket, trade.pending) }
                        .onSuccess { session.notifyPartialsChanged(); onInfo("Partial points removed"); onDismiss() }
                        .onFailure { e -> saveError = e.message ?: "Could not remove partial points"; onError(e) }
                }
            }, modifier = Modifier.fillMaxWidth()) { Text("Remove partial points") }
        }
    }
}
