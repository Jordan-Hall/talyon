package com.golddesk.mobile.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.BreakevenRule
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.CoreSettings
import com.golddesk.mobile.data.DailyTargetRule
import com.golddesk.mobile.data.LayerMode
import com.golddesk.mobile.data.LayeringWords
import com.golddesk.mobile.data.LayeringRule
import com.golddesk.mobile.data.LotRule
import com.golddesk.mobile.data.SlMode
import com.golddesk.mobile.data.SymbolRules
import com.golddesk.mobile.data.TrailingRule
import com.golddesk.mobile.data.Trigger
import java.util.Locale
import kotlinx.coroutines.launch

/** Auto-breakeven, trailing stop and layering — per symbol, with a default. */
@Composable
fun RulesScreen(session: CoreSession, contentPadding: PaddingValues, onError: (Throwable) -> Unit, onInfo: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    var settings by remember { mutableStateOf<CoreSettings?>(null) }
    var tab by remember { mutableStateOf("default") }
    var dirty by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) { runCatching { session.client.settings() }.onSuccess { settings = it }.onFailure(onError) }
    val s = settings ?: run { Text("Loading trade management…", Modifier.padding(contentPadding).padding(16.dp)); return }
    val markets = rememberMarkets(session)
    val symbols = listOf("default") + markets.offer(s.symbols)
    val rules = if (tab == "default") s.defaultRules else (s.rules[tab] ?: s.defaultRules)
    val inherits = tab != "default" && tab !in s.rules

    fun update(r: SymbolRules) {
        settings = if (tab == "default") s.copy(defaultRules = r) else s.copy(rules = s.rules + (tab to r))
        dirty = true
    }

    Column(Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, top = 4.dp, bottom = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SettingsSearch(SettingsIndex.page("Rules and trade management"), spacing = 8.dp) {
        // Your own rules over every trade, by hand or automatic: tighter now, looser after 24 hours.
        RulebookSection(session, onError, onInfo)
        Hint("These run on every tick, even with the app closed. Each market follows the default unless you give it its own.")
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (sym in symbols) FilterChip(selected = tab == sym, onClick = { tab = sym }, label = { Text(if (sym == "default") "Default" else markets.label(sym)) })
        }
        if (inherits) Hint("${markets.label(tab)} follows the default. Change anything below to give it its own rules.")

        Section("Auto breakeven", rules.breakeven.enabled, { update(rules.copy(breakeven = rules.breakeven.copy(enabled = it))) }) {
            TriggerRow("Move stop to entry after", rules.breakeven.trigger) { update(rules.copy(breakeven = rules.breakeven.copy(trigger = it))) }
            NumberField("Lock in (pips beyond entry)", rules.breakeven.lockPips) { update(rules.copy(breakeven = rules.breakeven.copy(lockPips = it))) }
        }
        Section("Trailing stop", rules.trailing.enabled, { update(rules.copy(trailing = rules.trailing.copy(enabled = it))) }) {
            TriggerRow("Start trailing after", rules.trailing.activateAfter) { update(rules.copy(trailing = rules.trailing.copy(activateAfter = it))) }
            NumberField("Distance behind price (pips)", rules.trailing.distancePips) { update(rules.copy(trailing = rules.trailing.copy(distancePips = it))) }
            NumberField("Step (pips)", rules.trailing.stepPips) { update(rules.copy(trailing = rules.trailing.copy(stepPips = it))) }
            Hint("Only ever tightens. To change it for one trade, use Move stop on that trade in Trades.")
        }
        Section("Layering", rules.layering.enabled, { update(rules.copy(layering = rules.layering.copy(enabled = it))) }) {
            val l = rules.layering
            fun mode(m: LayerMode) = update(rules.copy(layering = l.copy(mode = m)))
            val withTrade = l.mode.mode == "with_trade"
            ChoiceTile(title = (if (withTrade) "✓ " else "") + LayeringWords.WITH_TRADE, detail = LayeringWords.WITH_TRADE_LINE, selected = withTrade,
                onClick = { if (!withTrade) mode(LayeringWords.switchedTo(l.mode, "with_trade")) })
            ChoiceTile(title = (if (!withTrade) "✓ " else "") + LayeringWords.PULLBACKS, detail = LayeringWords.PULLBACK_LINE, selected = !withTrade,
                onClick = { if (withTrade) mode(LayeringWords.switchedTo(l.mode, "pips")) })
            if (!withTrade) Segments(listOf("pips" to "Evenly spaced", "levels" to "At support and resistance"), l.mode.mode) { picked ->
                if (picked != l.mode.mode) mode(LayeringWords.switchedTo(l.mode, picked))
            }
            if (l.mode.mode == "with_trade") {
                NumberField("Add every (× the first trade's risk)", l.mode.stepR ?: 1.0) { mode(l.mode.copy(stepR = it.coerceIn(0.1, 20.0))) }
                NumberField("Most adds", (l.mode.maxAdds ?: 2).toDouble()) { mode(l.mode.copy(maxAdds = it.toInt().coerceIn(1, 10))) }
                // Every add is profit-locked (owner, 22 Nov): no switch, only how much it keeps.
                Hint(LayeringWords.LOCK_LINE)
                NumberField("Keep at least (× the first trade's risk, 0 = break-even)", l.mode.lockR ?: 0.0) { mode(l.mode.copy(lockR = it.coerceIn(0.0, 10.0))) }
            } else {
                NumberField("Layers", l.count.toDouble()) { update(rules.copy(layering = l.copy(count = it.toInt().coerceIn(1, 20)))) }
                if (l.mode.mode == "pips") NumberField("Spacing (pips)", l.mode.spacingPips ?: 20.0) { mode(LayerMode("pips", spacingPips = it)) }
                else NumberField("Smallest gap between levels, and from price (pips)", l.mode.minGapPips ?: 10.0) { mode(LayerMode("levels", minGapPips = it)) }
            }
            MoreOptions {
                Text("Which trades auto-layering applies to", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    FilterChip(
                        selected = l.scope == "signals_and_strategies" || l.scope.isBlank(),
                        onClick = { update(rules.copy(layering = l.copy(scope = "signals_and_strategies"))) },
                        label = { Text("Signals & strategies") },
                    )
                    FilterChip(
                        selected = l.scope == "manual_and_auto",
                        onClick = { update(rules.copy(layering = l.copy(scope = "manual_and_auto"))) },
                        label = { Text("Include manual trades") },
                    )
                }
                Hint("By default, manual chart & ticket trades are never auto-layered unless you opt in above.")
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    FilterChip(selected = l.lotRule.rule == "same", onClick = { update(rules.copy(layering = l.copy(lotRule = LotRule("same")))) }, label = { Text("Same lots") })
                    FilterChip(selected = l.lotRule.rule == "scale", onClick = { update(rules.copy(layering = l.copy(lotRule = LotRule("scale", l.lotRule.factor ?: 1.5)))) }, label = { Text("Scale ×") })
                    if (l.lotRule.rule == "scale") NumberField("factor", l.lotRule.factor ?: 1.5, Modifier.weight(1f)) { update(rules.copy(layering = l.copy(lotRule = LotRule("scale", it)))) }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    FilterChip(selected = l.slMode.mode == "shared", onClick = { update(rules.copy(layering = l.copy(slMode = SlMode("shared")))) }, label = { Text("Shared stop") })
                    FilterChip(selected = l.slMode.mode == "per_layer", onClick = { update(rules.copy(layering = l.copy(slMode = SlMode("per_layer", l.slMode.pips ?: 15.0)))) }, label = { Text("Stop per layer") })
                    if (l.slMode.mode == "per_layer") NumberField("pips", l.slMode.pips ?: 15.0, Modifier.weight(1f)) { update(rules.copy(layering = l.copy(slMode = SlMode("per_layer", it)))) }
                }
                NumberField("Target per layer, pips (0 uses the trade's target)", l.tpPips ?: 0.0) { update(rules.copy(layering = l.copy(tpPips = it.takeIf { v -> v > 0 }))) }
            }
        }
        // Account-wide: every strategy's trades on these rules instead of its own exits.
        // Off again, each strategy goes back to its own choice, which stayed saved.
        SwitchLine(com.golddesk.mobile.data.StrategyPlan.USE_FOR_ALL, com.golddesk.mobile.data.StrategyPlan.USE_FOR_ALL_LINE, s.strategiesUseAccountManagement) {
            settings = s.copy(strategiesUseAccountManagement = it); dirty = true
        }
        // Account-wide, so it sits outside the per-symbol tabs above.
        val rg = s.reversalGuard
        Section("Smart reversal protection", rg.enabled, { settings = s.copy(reversalGuard = rg.copy(enabled = it)); dirty = true }) {
            Hint("Watches closed candles once a manual, signal, or strategy trade is in profit and alerts or protects on opposite reversal candles. Override any single open trade live from Trades.")
            ReversalGuardFields(rule = rg, enabled = true) { next ->
                settings = s.copy(reversalGuard = next); dirty = true
            }
        }
        val target = s.dailyTarget
        fun target(t: DailyTargetRule) { settings = s.copy(dailyTarget = t); dirty = true }
        Section("Daily target", target.enabled, { target(target.copy(enabled = it)) }) {
            val live = session.state?.dailyTarget
            if (live != null && live.startEquity > 0) {
                val progress = (live.gainPct / live.targetPct.coerceAtLeast(0.01)).toFloat().coerceIn(0f, 1f)
                Text(
                    if (live.hit) "Target reached — protecting open trades"
                    else String.format(Locale.UK, "%+.2f%% of %.2f%% today", live.gainPct, live.targetPct),
                    style = MaterialTheme.typography.bodyMedium,
                    color = if (live.hit) ProfitGreen else MaterialTheme.colorScheme.onSurface,
                )
                LinearProgressIndicator(
                    progress = { progress },
                    color = if (live.hit) ProfitGreen else MaterialTheme.colorScheme.primary,
                    modifier = Modifier.fillMaxWidth().padding(top = 4.dp, bottom = 2.dp),
                )
                KeyValue("Day started at", String.format(Locale.UK, "%.2f", live.startEquity))
            }
            NumberField("Target, % of the day's starting equity", target.targetPct) { target(target.copy(targetPct = it)) }
            Hint("Counts open profit, so it is what the day is worth if everything closed now.")
            Text("Once the target is reached", style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(top = 6.dp))
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((k, l) in listOf("stop" to "Stop for today", "reduce" to "Trade smaller", "continue" to "Carry on")) {
                    FilterChip(selected = target.mode == k, onClick = { target(target.copy(mode = k)) }, label = { Text(l, maxLines = 1, softWrap = false) })
                }
            }
            Hint("This gates automatic entries only. Your own orders always go through.")
            if (target.mode == "reduce") {
                NumberField("Risk per automatic trade after the target, % of equity", target.reducedRiskPct) { target(target.copy(reducedRiskPct = it)) }
            }
            Rule()
            Row(Modifier.fillMaxWidth().padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Lock in the target", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                Switch(checked = target.lockTarget, onCheckedChange = { target(target.copy(lockTarget = it)) })
            }
            Hint(
                if (target.lockTarget) "Each open trade's stop goes to whichever is tighter: the trail below, or the price that holds its share of the target."
                else "Open trades get the trail below and nothing more."
            )
            NumberField("Trail behind price (% of price)", target.trailPct) { target(target.copy(trailPct = it)) }
            NumberField("Step (% of price)", target.stepPct) { target(target.copy(stepPct = it)) }
            Hint("A percentage, not pips, because this applies to every symbol at once: a pip is $1 on BTC and 10c on gold, so one pip count would mean two very different stops.")
            Hint("Stops only tighten, never loosen. Gaps and the broker's minimum stop distance still apply, so this protects the day rather than guaranteeing it.")
        }

        // Chart markup tuning is rarely changed, so it sits under More options.
        MoreOptions(name = "Automatic markup") {
            SectionTitle("Automatic markup")
            Hint("How the app finds swings, levels and lines. Fewer, wider swings on a higher timeframe; more sensitive on a lower one.")
            NumberField("Swing needs N bars either side", s.markup.swingLeft.toDouble()) { v ->
                val n = v.toInt().coerceIn(1, 20); settings = s.copy(markup = s.markup.copy(swingLeft = n, swingRight = n)); dirty = true
            }
            NumberField("Most trend lines to keep", s.markup.maxTrendLines.toDouble()) { v ->
                settings = s.copy(markup = s.markup.copy(maxTrendLines = v.toInt().coerceIn(1, 30))); dirty = true
            }
            NumberField("Most support and resistance levels to keep", s.markup.maxLevels.toDouble()) { v ->
                settings = s.copy(markup = s.markup.copy(maxLevels = v.toInt().coerceIn(1, 40))); dirty = true
            }
            NumberField("Level zone width (× ATR)", s.markup.levelToleranceAtr) { v ->
                settings = s.copy(markup = s.markup.copy(levelToleranceAtr = v.coerceIn(0.05, 5.0))); dirty = true
            }
            NumberField("ATR period", s.markup.atrPeriod.toDouble()) { v ->
                settings = s.copy(markup = s.markup.copy(atrPeriod = v.toInt().coerceIn(2, 200))); dirty = true
            }
            // A level six ATR away is still a level when price returns to it. A
            // sloped line that far off is diving further away every bar, and
            // drawing it puts a long ray through prices that were never traded.
            NumberField("Drop trend lines beyond (× ATR)", s.markup.maxLineDistanceAtr) { v ->
                settings = s.copy(markup = s.markup.copy(maxLineDistanceAtr = v.coerceIn(0.0, 20.0))); dirty = true
            }
            // Many intraday traders treat an imbalance as dead if price has not
            // come back for it within five to seven candles. Zero keeps every gap
            // until it fills or the 200-bar expiry takes it.
            NumberField("Forget untouched fair value gaps after (bars)", s.markup.fvgStaleBars.toDouble()) { v ->
                settings = s.copy(markup = s.markup.copy(fvgStaleBars = v.toInt().coerceIn(0, 200))); dirty = true
            }
        }

        SectionTitle("Account limits")
        Hint("The risk cap, daily loss stop and every other account limit are in Settings, under Protections.")
        Gap(8)
        Button(onClick = {
            scope.launch {
                runCatching {
                    // Protections have one editor (Settings, Protections): take
                    // them from the engine now, never from this screen's copy,
                    // so a save here cannot undo a change made there meanwhile.
                    val live = session.client.settings()
                    session.client.putSettingsPreservingChannels(s.copy(
                        accountRiskCapPct = live.accountRiskCapPct,
                        signalDailyLossPct = live.signalDailyLossPct,
                        maxStaleMs = live.maxStaleMs,
                        maxQuoteAgeMs = live.maxQuoteAgeMs,
                        forbidHedging = live.forbidHedging,
                        signalsIgnoreRiskCap = live.signalsIgnoreRiskCap,
                    ))
                }.onSuccess { settings = it; dirty = false; onInfo("Rules saved") }.onFailure(onError)
            }
        }, enabled = dirty, modifier = Modifier.fillMaxWidth()) { Text(if (dirty) "Save rules" else "Saved") }
        }
    }
}

/** A rule group: title with its on/off switch, then the fields, dimmed while off. */
@Composable
private fun Section(title: String, enabled: Boolean, onEnabled: (Boolean) -> Unit, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth().settingSpot(title).padding(top = 14.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(title, style = MaterialTheme.typography.titleMedium, color = if (enabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
            Switch(checked = enabled, onCheckedChange = onEnabled)
        }
        if (enabled) content() else Hint("Off")
        Rule()
    }
}

@Composable
private fun TriggerRow(label: String, trigger: Trigger, onChange: (Trigger) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(label, style = MaterialTheme.typography.bodySmall)
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            FilterChip(selected = trigger.unit == "pips", onClick = { onChange(trigger.copy(unit = "pips")) }, label = { Text("pips") })
            FilterChip(selected = trigger.unit == "cash", onClick = { onChange(trigger.copy(unit = "cash")) }, label = { Text("$ profit") })
            NumberField(if (trigger.unit == "pips") "pips" else "amount", trigger.value, Modifier.weight(1f)) { onChange(trigger.copy(value = it)) }
        }
    }
}

@Composable
private fun NumberField(label: String, value: Double, modifier: Modifier = Modifier.fillMaxWidth(), onChange: (Double) -> Unit) {
    var text by remember(label) { mutableStateOf(trimNumber(value)) }
    // keep the field in sync when the value changes from elsewhere (tab switch)
    LaunchedEffect(value) { if (text.toDoubleOrNull() != value) text = trimNumber(value) }
    OutlinedTextField(
        value = text,
        onValueChange = { t -> text = t; t.toDoubleOrNull()?.let(onChange) },
        label = { Text(label) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
        modifier = modifier,
    )
}

private fun trimNumber(v: Double): String = if (v == Math.floor(v) && Math.abs(v) < 1e9) v.toLong().toString() else v.toString()
