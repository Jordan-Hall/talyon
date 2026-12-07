package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.*
import com.golddesk.mobile.trading.TradeMath
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.util.UUID

/** Why these cannot be one trade, or null when they can. */
internal fun mergeProblem(trades: List<ManagedTrade>): String? {
    val first = trades.firstOrNull() ?: return "Choose at least two trades."
    return when {
        trades.size < 2 -> "Choose at least two trades."
        trades.any { it.symbol != first.symbol } -> "Choose trades on one market."
        trades.any { it.buy != first.buy } -> "Choose all buys or all sells."
        else -> null
    }
}

/** At least two of these could be one trade. */
internal fun canMerge(trades: List<ManagedTrade>) = trades.groupBy { it.symbol to it.buy }.any { it.value.size > 1 }

/** The open trades merged with this one, itself included; empty when it is on its own. */
internal fun mergedTrades(state: CoreState?, ticket: Long): List<ManagedTrade> {
    if (state == null) return emptyList()
    val all = state.positions.map { ManagedTrade.from(it) } + state.orders.map { ManagedTrade.from(it) }
    return tradeGroups(all, emptyList(), state.tradeGroups)
        .firstOrNull { g -> g.id.startsWith("merged:") && g.trades.any { it.ticket == ticket } }?.trades.orEmpty()
}

/** The tickets to merge: a trade already merged brings the rest of its group with it. */
internal fun mergeTickets(chosen: List<ManagedTrade>, merged: List<List<Long>>, all: List<ManagedTrade>): List<Long> {
    val groups = tradeGroups(all, emptyList(), merged).filter { it.id.startsWith("merged:") }
    return chosen.flatMap { t ->
        groups.firstOrNull { g -> g.trades.any { it.ticket == t.ticket } }?.trades?.map { it.ticket } ?: listOf(t.ticket)
    }.distinct()
}

/** One change to one ticket, as it was when the question was asked. */
internal data class GroupStep(val trade: ManagedTrade, val operation: JsonObject)

/** A question over several trades. Confirming sends these steps and nothing else. */
internal data class GroupAsk(val title: String, val text: String, val confirm: String, val steps: List<GroupStep>)

internal object GroupPlans {
    private fun op(action: String) = buildJsonObject { put("action", action) }
    private fun n(count: Int, word: String) = "$count $word" + if (count == 1) "" else "s"
    private fun tickets(steps: List<GroupStep>) =
        steps.joinToString { "#${it.trade.ticket}" } + "\nNothing else is touched."

    fun close(trades: List<ManagedTrade>): GroupAsk {
        val steps = trades.map { GroupStep(it, op(if (it.pending) "cancel" else "close")) }
        val open = trades.count { !it.pending }
        val waiting = trades.size - open
        val words = listOfNotNull(
            "Close ${n(open, "position")}".takeIf { open > 0 },
            ((if (open > 0) "cancel " else "Cancel ") + n(waiting, "pending order")).takeIf { waiting > 0 },
        ).joinToString(" and ")
        val sides = trades.map { it.symbol to it.buy }.distinct()
            .joinToString { (s, buy) -> "${marketName(s)} ${if (buy) "buys" else "sells"}" }
        return GroupAsk("$words?", "$sides: ${tickets(steps)}", words, steps)
    }

    /** Half of each position big enough to split; null when none is. */
    fun half(trades: List<ManagedTrade>, spec: CoreSpec?): GroupAsk? {
        val limits = spec?.tradeLimits() ?: return null
        val steps = trades.filter { !it.pending }.mapNotNull { t ->
            TradeMath.fraction(t.volume, 50, limits)
                ?.let { GroupStep(t, buildJsonObject { put("action", "partial"); put("volume", it.close) }) }
        }
        if (steps.isEmpty()) return null
        val small = trades.count { !it.pending } - steps.size
        return GroupAsk("Close half of ${n(steps.size, "position")}?", tickets(steps) +
            if (small > 0) "\n$small too small to split, left open." else "", "Close half", steps)
    }

    /** A null level leaves that level as each trade has it. Null when no trade can take the change. */
    fun levels(trades: List<ManagedTrade>, sl: Double?, tp: Double?): GroupAsk? {
        val steps = trades.mapNotNull { t ->
            val stop = sl ?: t.sl
            val target = tp ?: t.tp
            // A position always keeps both at the broker.
            if (!t.pending && (stop <= 0 || target <= 0)) null
            else GroupStep(t, buildJsonObject {
                put("action", "edit"); put("sl", stop); put("tp", target)
                if (t.pending) put("entry", t.entry)
            })
        }
        if (steps.isEmpty()) return null
        val left = trades.size - steps.size
        return GroupAsk("Change ${n(steps.size, "trade")}?", listOfNotNull(
            sl?.let { "Stop ${TradeMath.format(it)}" }, tp?.let { "Target ${TradeMath.format(it)}" }, tickets(steps),
            "$left left unchanged: a position needs both a stop and a target.".takeIf { left > 0 },
        ).joinToString("\n"), "Save on ${n(steps.size, "trade")}", steps)
    }

    fun breakeven(plan: PositionsWords.OverallBePlan, specs: Map<String, CoreSpec>): GroupAsk {
        val steps = plan.moves.map { m ->
            GroupStep(m.trade, if (m.useBreakevenAction) buildJsonObject { put("action", "breakeven"); put("price", m.price) }
            else buildJsonObject { put("action", "edit"); put("sl", m.price); put("tp", m.trade.tp) })
        }
        val where = plan.moves.groupBy { it.trade.symbol to it.price }.entries.joinToString("\n") { (k, ms) ->
            "${marketName(k.first)}: ${n(ms.size, "position")}, stop ${tradePrice(k.second, specs[k.first]?.digits ?: 2)}"
        }
        return GroupAsk("Move ${n(steps.size, "stop")} to overall breakeven?",
            "$where\n${tickets(steps)}\n\nThe stop goes to the group's average entry. Fees, financing and slippage can still cost a little.",
            "Set overall breakeven", steps)
    }
}

internal data class GroupResult(val done: Int, val refused: List<String>, val unconfirmed: Long?) {
    val clean get() = refused.isEmpty() && unconfirmed == null
    fun words(total: Int): String = listOfNotNull(
        "$done of $total confirmed by the broker.",
        refused.takeIf { it.isNotEmpty() }?.joinToString("; ", "Refused: ", "."),
        unconfirmed?.let { "#$it is not confirmed yet, so the rest were not sent. Check your trades before trying again." },
    ).joinToString(" ")
}

/** The engine said no before anything reached the broker. Anything else may have been sent. */
internal fun definiteRefusal(e: Throwable): Boolean = e is CoreError && when (e.code) {
    400 -> e.error == "invalid"
    422 -> e.error == "review_required"
    409 -> e.error in setOf("not_armed", "lease_held_by", "stale_state", "stale_quote", "risk_cap_exceeded")
    else -> false
}

/**
 * One request per step. A clear refusal is noted and the rest carry on; an
 * answer that never came stops it, since sending more without knowing is how
 * a trade is changed twice.
 */
internal suspend fun runGroup(steps: List<GroupStep>, send: suspend (GroupStep) -> BrokerResult): GroupResult {
    var done = 0
    val refused = mutableListOf<String>()
    for (s in steps) {
        try {
            val r = send(s)
            if (r.ok) done++ else refused += "#${s.trade.ticket}: ${r.error.ifBlank { "the broker gave no reason" }}"
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (!definiteRefusal(e)) return GroupResult(done, refused, s.trade.ticket)
            refused += "#${s.trade.ticket}: changed since you looked, or no longer open"
        }
    }
    return GroupResult(done, refused, null)
}

/** What a screen is asking about a group: one question at a time, shared by Trades and the chart. */
@Stable
internal class GroupActions(val session: CoreSession, private val onInfo: (String) -> Unit, val onError: (Throwable) -> Unit) {
    var ask by mutableStateOf<GroupAsk?>(null)
    var levels by mutableStateOf<List<ManagedTrade>?>(null)
    var picking by mutableStateOf<List<ManagedTrade>?>(null)
    var busy by mutableStateOf(false)

    fun close(trades: List<ManagedTrade>) { if (!busy && trades.isNotEmpty()) ask = GroupPlans.close(trades) }

    fun breakeven(trades: List<ManagedTrade>) {
        val state = session.state ?: return
        val plan = PositionsWords.overallBreakevenPlan(trades, state.specs, session.quotes)
        if (plan.moves.isEmpty()) onInfo(plan.reason) else ask = GroupPlans.breakeven(plan, state.specs)
    }

    /** An action chosen on a group card. */
    fun run(trades: List<ManagedTrade>, action: String) {
        if (busy || trades.isEmpty()) return
        when (action) {
            "close" -> close(trades)
            "breakeven" -> breakeven(trades)
            "half" -> GroupPlans.half(trades, session.state?.specs?.get(trades.first().symbol))?.let { ask = it }
                ?: onInfo("These are too small for your broker to split")
            "levels" -> levels = trades
        }
    }

    suspend fun confirm(reviewed: GroupAsk, account: MobileAccount) {
        if (busy) return
        busy = true
        try {
            val result = runGroup(reviewed.steps) { s ->
                session.client.manageTrade(s.trade.request(account, "mobile:${UUID.randomUUID()}", s.operation))
            }
            val words = result.words(reviewed.steps.size)
            if (result.clean) onInfo(words) else onError(IllegalStateException(words))
        } finally {
            ask = null
            busy = false
        }
        refresh()
    }

    suspend fun setMerged(tickets: List<Long>, merge: Boolean) {
        if (busy) return
        busy = true
        try {
            if (merge) session.client.mergeTrades(tickets) else session.client.splitTrades(tickets)
            onInfo(if (merge) "${tickets.size} trades now act as one. Nothing changed at your broker." else "Split. Each trade is on its own again.")
            picking = null
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            onError(e)
        } finally {
            busy = false
        }
        refresh()
    }

    private suspend fun refresh() {
        try { session.refresh() } catch (e: CancellationException) { throw e } catch (_: Exception) {}
    }
}

@Composable
internal fun GroupDialogs(a: GroupActions, account: MobileAccount?) {
    val scope = rememberCoroutineScope()
    val armed = a.session.connected && a.session.state?.engine?.armed == true
    a.ask?.let { q ->
        AlertDialog(
            onDismissRequest = { if (!a.busy) a.ask = null },
            title = { Text(q.title) },
            text = { Text(q.text, Modifier.verticalScroll(rememberScrollState())) },
            confirmButton = {
                Button(
                    enabled = !a.busy && armed && account != null,
                    modifier = Modifier.testTag("group-confirm"),
                    onClick = { account?.let { acc -> scope.launch { a.confirm(q, acc) } } },
                ) { Text(if (a.busy) "Sending…" else q.confirm) }
            },
            dismissButton = { TextButton(enabled = !a.busy, onClick = { a.ask = null }) { Text("Cancel") } },
        )
    }
    a.levels?.let { trades -> GroupLevelsDialog(a, trades) }
    a.picking?.let { all -> MergePicker(a, all) { t -> scope.launch { a.setMerged(t, true) } } }
}

@Composable
private fun GroupLevelsDialog(a: GroupActions, trades: List<ManagedTrade>) {
    var sl by remember(trades) { mutableStateOf("") }
    var tp by remember(trades) { mutableStateOf("") }
    var problem by remember(trades) { mutableStateOf<String?>(null) }
    AlertDialog(
        onDismissRequest = { a.levels = null },
        title = { Text("Stop and target for ${trades.size} trades") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(sl, { sl = it; problem = null }, label = { Text("Stop") }, placeholder = { Text("Leave as is") },
                    singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth())
                OutlinedTextField(tp, { tp = it; problem = null }, label = { Text("Target") }, placeholder = { Text("Leave as is") },
                    singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.fillMaxWidth())
                problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = {
            TextButton(enabled = sl.isNotBlank() || tp.isNotBlank(), onClick = {
                val tick = a.session.state?.specs?.get(trades.first().symbol)?.tickSize ?: 0.0
                runCatching {
                    GroupPlans.levels(
                        trades,
                        sl.takeIf { it.isNotBlank() }?.let { TradeMath.price(it, tick, false) },
                        tp.takeIf { it.isNotBlank() }?.let { TradeMath.price(it, tick, false) },
                    )
                }.onSuccess { q ->
                    if (q == null) problem = "Set both: a position needs a stop and a target."
                    else { a.levels = null; a.ask = q }
                }.onFailure { problem = it.message ?: "Check these prices." }
            }) { Text("Review") }
        },
        dismissButton = { TextButton(onClick = { a.levels = null }) { Text("Cancel") } },
    )
}

@Composable
private fun MergePicker(a: GroupActions, all: List<ManagedTrade>, onMerge: (List<Long>) -> Unit) {
    var picked by remember(all) { mutableStateOf(emptySet<Long>()) }
    val chosen = all.filter { it.ticket in picked }
    val first = chosen.firstOrNull()
    val problem = mergeProblem(chosen)
    AlertDialog(
        onDismissRequest = { if (!a.busy) a.picking = null },
        title = { Text("Merge into one trade") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text(
                    if (chosen.isNotEmpty() && problem != null) problem
                    else "Same market, same direction. Your broker keeps separate tickets, and each channel still manages its own.",
                    style = MaterialTheme.typography.bodyMedium,
                )
                for (t in all) {
                    val fits = !a.busy && (first == null || (t.symbol == first.symbol && t.buy == first.buy))
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 48.dp).testTag("merge-${t.ticket}")
                            .toggleable(t.ticket in picked, enabled = fits, role = Role.Checkbox) {
                                picked = if (it) picked + t.ticket else picked - t.ticket
                            },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Checkbox(t.ticket in picked, onCheckedChange = null, enabled = fits)
                        Spacer(Modifier.width(12.dp))
                        Column {
                            Text("${if (t.buy) "▲ Buy" else "▼ Sell"} ${marketName(t.symbol)}, ${TradeMath.format(t.volume)} lots")
                            Text("at ${tradePrice(t.entry, a.session.state?.specs?.get(t.symbol)?.digits ?: 2)}${if (t.pending) ", pending" else ""} #${t.ticket}",
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            }
        },
        confirmButton = {
            Button(
                enabled = !a.busy && problem == null,
                modifier = Modifier.testTag("merge-confirm"),
                onClick = {
                    val s = a.session.state
                    val open = s?.let { st -> st.positions.map { ManagedTrade.from(it) } + st.orders.map { ManagedTrade.from(it) } } ?: all
                    onMerge(mergeTickets(chosen, s?.tradeGroups.orEmpty(), open))
                },
            ) { Text(if (chosen.isEmpty()) "Merge" else "Merge ${chosen.size}") }
        },
        dismissButton = { TextButton(enabled = !a.busy, onClick = { a.picking = null }) { Text("Cancel") } },
    )
}
