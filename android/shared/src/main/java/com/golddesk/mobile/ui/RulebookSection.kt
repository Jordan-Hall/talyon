package com.golddesk.mobile.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import kotlinx.coroutines.launch

/**
 * The owner's own rules for [session]'s account, at the top of Trade management.
 * On a paper account, the ones kept with that account:
 * the rulebook, read every 15 s, shown, and changed from here.
 */
@Composable
internal fun RulebookSection(session: com.golddesk.mobile.data.CoreSession, onError: (Throwable) -> Unit, onInfo: (String) -> Unit) {
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    val appContext = androidx.compose.ui.platform.LocalContext.current
    val state = session.state
    var nowMs by remember { mutableStateOf(System.currentTimeMillis()) }
    var busy by remember { mutableStateOf(false) }
    var book by remember(session) { mutableStateOf<com.golddesk.mobile.data.RulebookView?>(null) }
    var unread by remember(session) { mutableStateOf<String?>(null) }
    val paper = session.paper != null
    androidx.compose.runtime.LaunchedEffect(session) {
        while (true) {
            // An engine without the rulebook (older than 13 Nov, the desk until it is redeployed)
            // answers 404: the card stays away rather than showing an error every 15 s.
            // A paper account that can't say what its rules are says so: orders are refused meanwhile.
            try { book = if (paper) session.client.ownRulebook() else session.client.rulebook(); unread = null }
            catch (e: kotlinx.coroutines.CancellationException) { throw e }
            catch (e: Exception) { if (paper) unread = (e as? com.golddesk.mobile.data.CoreError)?.detail?.ifBlank { null } ?: "This paper account's own rules could not be read right now." }
            nowMs = System.currentTimeMillis()
            com.golddesk.mobile.engine.visibleDelay(15_000)
        }
    }
    unread?.let { androidx.compose.material3.Text(it, color = WarnAmber, style = androidx.compose.material3.MaterialTheme.typography.bodyMedium) }
    val view = book ?: run { if (paper && unread == null) Hint("Reading this account's rules…"); return }
    val lossPct = state?.today?.lossLimitPct ?: 0.0
    RulebookCard(view, LossGuard.guard(state?.let { HomeWords.limitChange(it) }, state?.equity ?: 0.0, lossPct), lossPct > 0, nowMs, busy,
        onRemove = { id -> busy = true; scope.launch {
            // The wait is worded from now, not from the last refresh: "24 h 1 min" otherwise.
            try { book = session.client.removeRule(id); nowMs = System.currentTimeMillis(); onInfo("Done") }
            catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (e: Exception) { onError(e) } finally { busy = false } } },
        onKeep = { id -> busy = true; scope.launch {
            try { book = session.client.cancelRuleChange(id); onInfo("Your rule stays as it is") }
            catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (e: Exception) { onError(e) } finally { busy = false } } },
        onRead = { text -> session.client.readRulebook(text) },
        assistant = remember(session) { if (com.golddesk.mobile.engine.ModelConfig.OFFERED) assistantHook(appContext) { text -> session.client.readRulebook(text) } else null },
        onClarify = { sentence, answers -> session.client.clarifyRule(sentence, answers) },
        onSaveRule = { id, rule ->
            // Always show news on the chart automatically when a news rule is added/saved.
            com.golddesk.mobile.data.RulePresets.newsImportanceForRule(rule)?.let { imp ->
                val p = com.golddesk.mobile.data.Prefs(appContext)
                p.newsOnChart = true
                if (imp == "low") p.newsMinImportance = "low"
            }
            if (id == null) {
                book = session.client.addRule(rule)
                onInfo("Rule added. It is in force now.")
            } else {
                val next = session.client.changeRule(id, rule)
                book = next
                nowMs = System.currentTimeMillis()
                onInfo(if (next.pending.any { it.id == id }) "Change saved. It takes effect in 24 hours; until then the rule stays as it is."
                    else "Rule changed. It is in force now.")
            }
        },
        onAdd = { rules, done -> busy = true; scope.launch {
            var added = 0
            try {
                val p = com.golddesk.mobile.data.Prefs(appContext)
                for (r in rules) {
                    com.golddesk.mobile.data.RulePresets.newsImportanceForRule(r)?.let { imp ->
                        p.newsOnChart = true
                        if (imp == "low") p.newsMinImportance = "low"
                    }
                    book = session.client.addRule(r); added++
                }
                done()
                onInfo(if (added == 1) "1 rule added. It is in force now." else "$added rules added. They are in force now.")
            } catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (e: Exception) {
                onError(e)
                if (added > 0) done()
            } finally { busy = false }
        } })
}
