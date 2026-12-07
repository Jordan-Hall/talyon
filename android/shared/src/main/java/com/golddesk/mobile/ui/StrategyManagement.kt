package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.data.StrategyExits
import com.golddesk.mobile.data.StrategyPlan
import com.golddesk.mobile.data.LayeringWords
import com.golddesk.mobile.data.WithTrade

/**
 * "Trade management: This strategy's own / The account's". With the
 * account's switched on for every strategy, the choice is shown but locked.
 */
@Composable
internal fun ManagementChoice(management: String?, accountForAll: Boolean, enabled: Boolean = true, onPick: (String?) -> Unit) {
    Text(StrategyPlan.MANAGEMENT_TITLE, style = MaterialTheme.typography.titleMedium, modifier = Modifier.testTag("management-title"))
    val now = if (accountForAll || management == Strategy.MANAGEMENT_ACCOUNT) Strategy.MANAGEMENT_ACCOUNT else Strategy.MANAGEMENT_OWN
    Segments(listOf(Strategy.MANAGEMENT_OWN to StrategyPlan.MANAGEMENT_OWN, Strategy.MANAGEMENT_ACCOUNT to StrategyPlan.MANAGEMENT_ACCOUNT),
        now, enabled = enabled && !accountForAll) { pick ->
        // Its own is the engine's default, which it leaves out.
        onPick(if (pick == Strategy.MANAGEMENT_ACCOUNT) Strategy.MANAGEMENT_ACCOUNT else null)
    }
    if (accountForAll) Hint(StrategyPlan.MANAGEMENT_ALL_LINE)
    if (now == Strategy.MANAGEMENT_ACCOUNT) Hint(StrategyPlan.MANAGEMENT_ACCOUNT_LINE)
}

/** "Take partials": rows of "Close 50% at 1R", each with its own steppers, added and removed, at most four. */
@Composable
internal fun PartialsEditor(exits: StrategyExits?, enabled: Boolean = true, onChange: (StrategyExits?) -> Unit) {
    WorkspaceCard {
        Text(StrategyPlan.PARTIALS_TITLE, style = MaterialTheme.typography.titleMedium, modifier = Modifier.testTag("partials-title"))
        Hint(StrategyPlan.PARTIALS_LINE)
        val steps = exits?.partials.orEmpty()
        steps.forEachIndexed { i, p ->
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                Text(StrategyPlan.partialLine(p), style = MaterialTheme.typography.bodyLarge)
                TextButton(onClick = { onChange(StrategyPlan.withPartialRemoved(exits, i)) }, enabled = enabled,
                    modifier = Modifier.heightIn(min = MinTap).testTag("partial-remove-$i")) { Text("Remove") }
            }
            val before = steps.getOrNull(i - 1)?.atR ?: 0.0
            val after = steps.getOrNull(i + 1)?.atR ?: 20.0
            val othersPct = steps.filterIndexed { k, _ -> k != i }.sumOf { it.closePct }
            // Kept between its neighbours; never a range the stepper cannot hold.
            val lo = (before + 0.25).coerceAtMost(20.0)
            val hi = maxOf(lo, (after - 0.25).coerceAtMost(20.0))
            StepperLine("At", p.atR, 0.25, lo, hi, unit = "R", enabled = enabled) {
                onChange(StrategyPlan.withPartial(exits, i, p.copy(atR = it)))
            }
            StepperLine("Close", p.closePct, 5.0, 5.0, (100.0 - othersPct).coerceAtLeast(5.0), unit = "%", enabled = enabled,
                sentence = "A share of the lots the trade opened with.") {
                onChange(StrategyPlan.withPartial(exits, i, p.copy(closePct = it)))
            }
        }
        val room = steps.size < StrategyPlan.MAX_PARTIALS && steps.sumOf { it.closePct } < 100.0
        if (room) TextButton(onClick = { onChange(StrategyPlan.withPartialAdded(exits)) }, enabled = enabled,
            modifier = Modifier.heightIn(min = MinTap).testTag("partial-add")) { Text(if (steps.isEmpty()) "Add a partial" else "Add another") }
        else if (steps.size >= StrategyPlan.MAX_PARTIALS) Hint("At most ${StrategyPlan.MAX_PARTIALS} steps.")
        StrategyPlan.partialsProblem(steps)?.let { Text("▲ $it", style = MaterialTheme.typography.bodySmall, color = WarnAmber) }
    }
}

/** Partials in one line for a closed section: "Close 50% at 1R · Close 25% at 2R", or "None". */
internal fun partialsSummary(exits: StrategyExits?): String =
    exits?.partials.orEmpty().joinToString(" · ") { StrategyPlan.partialLine(it) }.ifEmpty { "None" }

/**
 * The exits in R, each off by default with its line, and its steppers once
 * on. [live] is false while the account's Trade management runs the
 * strategy: its own rows stay as set but greyed out (kept, not used), except
 * where the target goes, which is chosen at entry. [levelBlocked] says why
 * "Target short of a level" cannot be used here, or null.
 */
@Composable
internal fun ExitRows(x: StrategyExits?, live: Boolean, levelBlocked: String?, onSet: (StrategyExits?) -> Unit) {
    for (e in StrategyPlan.Exit.values()) {
        val on = StrategyPlan.isOn(x, e)
        val blocked = if (e == StrategyPlan.Exit.LEVEL) levelBlocked else null
        // Where the target goes is chosen at entry, so it stays live under the account's Trade management.
        val usable = blocked == null && (live || e == StrategyPlan.Exit.LEVEL)
        WorkspaceCard {
            SwitchLine(e.title, blocked ?: e.line, on && blocked == null, enabled = usable) { onSet(StrategyPlan.switched(x, e, it)) }
            if (on && x != null) when (e) {
                StrategyPlan.Exit.BREAKEVEN -> {
                    StepperLine("At", x.breakevenR, 0.1, 0.1, 20.0, unit = "R", enabled = usable) { onSet(x.copy(breakevenR = it)) }
                    StepperLine("Lock in", x.lockR, 0.05, 0.0, (x.breakevenR - 0.05).coerceAtLeast(0.0), unit = "R", sentence = "Profit kept beyond the entry when the stop moves.", enabled = usable) { onSet(x.copy(lockR = it)) }
                }
                StrategyPlan.Exit.TRAIL -> {
                    StepperLine("After", x.trailAfterR, 0.1, 0.1, 20.0, unit = "R", enabled = usable) { onSet(x.copy(trailAfterR = it)) }
                    StepperLine("By", x.trailAtr, 0.1, 0.1, 20.0, unit = " ATR", enabled = usable) { onSet(x.copy(trailAtr = it)) }
                }
                StrategyPlan.Exit.LEVEL -> {
                    StepperLine("Only levels at least", x.levelMinR, 0.1, 0.0, 20.0, unit = "R", sentence = "A level closer to the entry than this is ignored.", enabled = usable) { onSet(x.copy(levelMinR = it)) }
                    StepperLine("Short of it by", x.levelBufferAtr, 0.05, 0.0, 5.0, unit = " ATR", enabled = usable) { onSet(x.copy(levelBufferAtr = it)) }
                }
                StrategyPlan.Exit.ADD -> x.pyramid?.let { p ->
                    Text(LayeringWords.WHERE, style = MaterialTheme.typography.bodyMedium)
                    Segments(listOf(WithTrade.STEP to LayeringWords.AT_STEP, WithTrade.ZONE to LayeringWords.AT_ZONE), p.at ?: WithTrade.STEP, enabled = usable) { at ->
                        // An add at the next zone is always locked: never below break-even overall.
                        // Every N R is the engine's default, which it leaves out.
                        onSet(x.copy(pyramid = if (at == WithTrade.ZONE) p.copy(at = at, lockR = p.lockR ?: 0.0) else p.copy(at = null)))
                    }
                    if (p.atZone) {
                        Hint(LayeringWords.ZONE_LINE)
                        Hint(LayeringWords.ZONE_LOCK_LINE)
                    } else StepperLine("Add every", p.stepR, 0.1, 0.1, 20.0, unit = "R", enabled = usable) { onSet(x.copy(pyramid = p.copy(stepR = it))) }
                    StepperLine("Up to", p.maxAdds.toDouble(), 1.0, 1.0, 10.0, unit = " adds", enabled = usable) { onSet(x.copy(pyramid = p.copy(maxAdds = it.toInt()))) }
                    // Every add is profit-locked (owner, 22 Nov): no switch, only how much it keeps.
                    if (!p.atZone) Hint(LayeringWords.LOCK_LINE)
                    StepperLine("Keep at least", p.lockR ?: 0.0, 0.25, 0.0, 10.0, unit = "R", sentence = "0 = the whole trade never closes below break-even.", enabled = usable) { onSet(x.copy(pyramid = p.copy(lockR = it))) }
                }
                StrategyPlan.Exit.CANDLES -> StepperLine("Behind the last", x.trailBars.toDouble(), 1.0, StrategyPlan.MIN_EXIT_CANDLES.toDouble(),
                    StrategyPlan.MAX_EXIT_CANDLES.toDouble(), unit = " candles", enabled = usable) { onSet(x.copy(trailBars = it.toInt())) }
                StrategyPlan.Exit.AVERAGE -> StepperLine("Average of the last", x.closePastAverage.toDouble(), 1.0, StrategyPlan.MIN_EXIT_CANDLES.toDouble(),
                    StrategyPlan.MAX_EXIT_CANDLES.toDouble(), unit = " candles", enabled = usable) { onSet(x.copy(closePastAverage = it.toInt())) }
                StrategyPlan.Exit.AFTER -> StepperLine("Close after", x.exitAfterBars.toDouble(), 1.0, 1.0, 250.0,
                    unit = " candles", enabled = usable) { onSet(x.copy(exitAfterBars = it.toInt())) }
            }
        }
    }
}
