@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package com.golddesk.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import com.golddesk.mobile.hub.Community
import com.golddesk.mobile.hub.LiveCall
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The brand's live calls: Alerts on or off, what is coming up and what has
 * been, and each call's page with its join link for those it is open to.
 * [open] is a call to show first (a tapped reminder).
 */
@Composable
fun LiveCallsScreen(api: Community, padding: androidx.compose.foundation.layout.PaddingValues, open: Long?, onInfo: (String) -> Unit) {
    var showing by rememberSaveable(open) { mutableStateOf(open) }
    BackHandler(enabled = showing != null) { showing = null }
    // The hub's clock, for every countdown on these pages.
    var skew by remember { mutableStateOf(ClockSkew.NONE) }
    LaunchedEffect(api) { runCatching { api.nextCall() }.onSuccess { skew = ClockSkew.of(it.nowMs, System.currentTimeMillis()) } }
    val id = showing
    if (id != null) LiveCallDetail(api, id, skew, padding) else LiveCallList(api, skew, padding, onInfo) { showing = it }
}

@Composable
private fun LiveCallList(api: Community, skew: ClockSkew, padding: androidx.compose.foundation.layout.PaddingValues, onInfo: (String) -> Unit, onOpen: (Long) -> Unit) {
    val scope = rememberCoroutineScope()
    var past by rememberSaveable { mutableStateOf(false) }
    val (calls, error, reload) = rememberLoad(past) { api.calls(past) }
    val (alerts, alertsError, reloadAlerts) = rememberLoad(Unit) { api.alerts() }
    var alertsOn by remember(alerts) { mutableStateOf(alerts?.on) }
    var changeError by remember { mutableStateOf<String?>(null) }
    CommunityPage(padding) {
        item { PageHead("Live calls", "Weekly live sessions with the traders. Join from here while a call is on.") }
        item {
            Panel {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                    androidx.compose.foundation.layout.Column(Modifier.weight(1f)) {
                        Text(if (alertsOn == true) "Alerts on" else "Alerts off", style = MaterialTheme.typography.titleMedium)
                        Hint("A reminder a day before and 15 minutes before each call you can join.")
                    }
                    Switch(
                        checked = alertsOn == true,
                        enabled = alertsOn != null,
                        onCheckedChange = { on ->
                            alertsOn = on
                            scope.launch {
                                val ok = attempt({ changeError = it }) { alertsOn = api.setAlerts(on).on }
                                if (ok) { changeError = null; onInfo(if (on) "Alerts on: you'll be reminded before each call" else "Alerts off") } else alertsOn = !on
                            }
                        },
                    )
                }
                (changeError ?: alertsError)?.let { FailedLine(it, if (alertsError != null) reloadAlerts else null) }
            }
        }
        item { Segmented(listOf(false to "Coming up", true to "Past calls"), past, { past = it }) }
        item { error?.let { FailedLine(it, reload) } }
        val list = calls
        when {
            list == null && error == null -> item { LoadingLine("the schedule") }
            list != null && list.isEmpty() -> item {
                Hint(if (past) "No past calls yet. Each call is listed here once it ends, with its recording when there is one." else "No live call on the schedule yet. The next one shows here as soon as it is booked.")
            }
            list != null -> items(list, key = { it.id }) { c -> CallRow(c, skew) { onOpen(c.id) } }
        }
    }
}

@Composable
private fun CallRow(c: LiveCall, skew: ClockSkew, onClick: () -> Unit) {
    Panel(onClick = onClick, label = "Open ${c.title}") {
        Text(c.title, style = MaterialTheme.typography.titleMedium)
        Hint(listOfNotNull(c.educator?.name?.let { "With $it" }, dayTime(c.startsMs), "${c.durationMin} min").joinToString(" · "))
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
            Text(
                CommunityWords.callState(c.status, skew.msLeft(c.startsMs, System.currentTimeMillis()), c.durationMin * 60_000L),
                style = MaterialTheme.typography.labelLarge, modifier = Modifier.weight(1f),
            )
            if (c.membersOnly) MembersOnly()
        }
    }
}

@Composable
private fun LiveCallDetail(api: Community, id: Long, skew: ClockSkew, padding: androidx.compose.foundation.layout.PaddingValues) {
    val context = LocalContext.current
    val (call, error, reload) = rememberLoad(id) { api.call(id) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(id) { while (true) { now = System.currentTimeMillis(); com.golddesk.mobile.engine.visibleDelay(1_000) } }
    CommunityPage(padding) {
        item {
            Loaded(call, error, "this call", reload) { c ->
                androidx.compose.foundation.layout.Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                    PageHead(c.title, listOfNotNull(c.educator?.name?.let { "With $it" }, "${c.durationMin} min").joinToString(" · "))
                    Text(dayTime(c.startsMs), style = MaterialTheme.typography.titleMedium)
                    // Ticks in place, never animated.
                    Text(CommunityWords.callState(c.status, skew.msLeft(c.startsMs, now), c.durationMin * 60_000L), style = MaterialTheme.typography.headlineSmall)
                    if (c.membersOnly) MembersOnly()
                    if (c.description.isNotBlank()) Text(c.description, style = MaterialTheme.typography.bodyLarge)
                    val join = c.joinUrl
                    val recording = c.recordingUrl
                    when {
                        c.status == "cancelled" -> Hint("This call was cancelled.")
                        !c.entitled -> Hint("This call is for members. Members are clients with a verified MT5 account at this brand; the join link shows here for them.")
                        join != null && c.status != "ended" -> Button(onClick = { if (!openLink(context, join)) reload() }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Join the call") }
                        c.status != "ended" -> Hint("The join link shows here once the host adds it.")
                    }
                    if (recording != null && c.entitled) {
                        OutlinedButton(onClick = { openLink(context, recording) }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Watch the recording") }
                    } else if (c.status == "ended" && c.entitled) {
                        Hint("No recording has been added for this call.")
                    }
                }
            }
        }
    }
}
