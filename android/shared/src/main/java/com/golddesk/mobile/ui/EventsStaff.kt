@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package com.golddesk.mobile.ui

import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.foundation.text.KeyboardOptions
import com.golddesk.mobile.hub.Attendee
import com.golddesk.mobile.hub.Community
import com.golddesk.mobile.hub.EventCalendar
import com.golddesk.mobile.hub.EventFormInput
import com.golddesk.mobile.hub.Repeat
import com.golddesk.mobile.hub.StaffEvent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import java.time.ZoneId

// Staff (events.manage): the brand's events, a form to make and change one,
// and who is booked, waiting and here. The hub checks the capability again
// on every call; this tab only shows to those who hold it.

/** The staff event pages; [head] is the section's title and tabs. */
@Composable
internal fun StaffEvents(api: Community, padding: PaddingValues, onInfo: (String) -> Unit, head: @Composable () -> Unit) {
    var detail by rememberSaveable { mutableStateOf<Long?>(null) }
    var creating by rememberSaveable { mutableStateOf(false) }
    var editing by remember { mutableStateOf<StaffEvent?>(null) }
    var round by remember { mutableStateOf(0) }
    BackHandler(enabled = detail != null || creating || editing != null) {
        when {
            creating -> creating = false
            editing != null -> editing = null
            else -> detail = null
        }
    }
    val ed = editing
    val d = detail
    when {
        creating -> EventForm(api, null, padding, onInfo) { saved -> creating = false; round++; if (saved != null) detail = saved }
        ed != null -> EventForm(api, ed, padding, onInfo) { _ -> editing = null; round++ }
        d != null -> StaffEventPage(api, d, padding, onInfo, round, onEdit = { editing = it }, onGone = { detail = null; round++ })
        else -> StaffEventList(api, padding, round, head, onNew = { creating = true }, onOpen = { detail = it })
    }
}

@Composable
private fun StaffEventList(api: Community, padding: PaddingValues, round: Int, head: @Composable () -> Unit, onNew: () -> Unit, onOpen: (Long) -> Unit) {
    var past by rememberSaveable { mutableStateOf(false) }
    val (list, error, reload) = rememberLoad(Pair(past, round)) { api.staffEvents(past) }
    CommunityPage(padding) {
        item { head() }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                Button(onClick = onNew, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("New event") }
                Segmented(listOf(false to "Coming up", true to "Past"), past, { past = it })
                Loaded(list, error, "the brand's events", reload) { l ->
                    if (!l.enabled) Hint("Hubs & events is off for members, so only staff see these. The brand's owner turns it on in Brand admin.")
                    if (l.events.isEmpty()) Hint(if (past) "No past events yet." else "No events coming up. Make one with New event: members see it in their calendar straight away.")
                    for (e in l.events) {
                        LinkRow(
                            title = (if (e.status == "cancelled") "✕ " else "") + e.title,
                            detail = listOfNotNull(
                                dayTime(e.startsMs),
                                if (e.kind == "online") "◆ Online" else "▪ In person",
                                staffCounts(e),
                                e.repeatEvery?.let { if (it == "week") "weekly" else "monthly" },
                            ).joinToString(" · "),
                            onClick = { onOpen(e.id) },
                        )
                    }
                }
            }
        }
    }
}

/** "12 of 40 booked · 3 waiting", "12 coming". */
internal fun staffCounts(e: StaffEvent): String = buildList {
    add(if (e.capacity == null) "${e.going} coming" else "${e.going} of ${e.capacity} booked")
    if (e.waiting > 0) add("${e.waiting} waiting")
}.joinToString(" · ")

/** Words for one attendee: shape and word, never colour alone. */
internal fun attendeeLine(a: Attendee): String = when (a.state) {
    "waiting" -> "○ Waiting · number ${a.position ?: "?"}"
    else -> if (a.attended) "✓ Here" else "● Booked"
}

@Composable
private fun StaffEventPage(
    api: Community, id: Long, padding: PaddingValues, onInfo: (String) -> Unit, round: Int,
    onEdit: (StaffEvent) -> Unit, onGone: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var local by remember { mutableStateOf(0) }
    val (events, error, reload) = rememberLoad(Triple(id, round, local)) { api.staffEvents(false).events + api.staffEvents(true).events }
    val (people, peopleError, reloadPeople) = rememberLoad(Triple(id, round, local)) { api.attendees(id) }
    var messaging by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }

    fun act(done: String, block: suspend () -> Unit) {
        busy = true
        scope.launch {
            try { block(); onInfo(done); local++ } catch (e: CancellationException) { throw e } catch (e: Exception) { onInfo(hubError(e)) } finally { busy = false }
        }
    }

    val ev = events?.firstOrNull { it.id == id }
    if (messaging) MessageDialog(onDismiss = { messaging = false }) { text, to ->
        messaging = false
        busy = true
        scope.launch {
            try {
                val r = api.messageAttendees(id, text, to)
                onInfo(if (r.recipients == 1) "Sent to 1 person." else "Sent to ${r.recipients} people.")
            } catch (e: CancellationException) { throw e } catch (e: Exception) { onInfo(hubError(e)) } finally { busy = false }
        }
    }
    if (confirmDelete && ev != null) AlertDialog(
        onDismissRequest = { confirmDelete = false },
        title = { Text("Delete this event?") },
        text = { Text(if (ev.seriesId != null) "Delete only this date, or this and every later date in the series. Bookings go with it. To keep a record, cancel it instead." else "Its bookings go with it. To keep a record, cancel it instead.") },
        confirmButton = {
            Column {
                TextButton(onClick = { confirmDelete = false; scope.launch { runCatching { api.deleteEvent(id) }.onSuccess { onInfo("Event deleted."); onGone() }.onFailure { onInfo(hubError(it)) } } }) { Text("Delete this date") }
                if (ev.seriesId != null) TextButton(onClick = { confirmDelete = false; scope.launch { runCatching { api.deleteEvent(id, series = true) }.onSuccess { onInfo("This and later dates deleted."); onGone() }.onFailure { onInfo(hubError(it)) } } }) { Text("Delete this and later dates") }
            }
        },
        dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Keep it as it is") } },
    )

    CommunityPage(padding) {
        item {
            Loaded(events, error, "this event", reload) { _ ->
                if (ev == null) { Hint("This event is no longer there."); return@Loaded }
                Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                    PageHead(ev.title, dayTime(ev.startsMs))
                    if (ev.status == "cancelled") Text("✕ Cancelled", style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.error)
                    Hint(listOfNotNull(
                        if (ev.kind == "online") "◆ Online" else "▪ In person",
                        ev.hub?.name, ev.location.ifBlank { null }, staffCounts(ev),
                        if (ev.effectiveMembersOnly) "members only" else null,
                    ).joinToString(" · "))
                    EventCalendar.cutoffHours(ev.cutoffMin)?.let { Hint(it) }
                    OutlinedButton(onClick = { onEdit(ev) }, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Edit event") }
                    OutlinedButton(onClick = { messaging = true }, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Message attendees") }
                    OutlinedButton(onClick = {
                        scope.launch {
                            try {
                                val csv = api.attendeesCsv(id)
                                context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).apply {
                                    type = "text/csv"; putExtra(Intent.EXTRA_SUBJECT, "Attendees: ${ev.title}"); putExtra(Intent.EXTRA_TEXT, csv)
                                }, "Export attendees"))
                            } catch (e: CancellationException) { throw e } catch (e: Exception) { onInfo(hubError(e)) }
                        }
                    }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Export attendees (CSV)") }
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        if (ev.status == "cancelled") TextButton(onClick = { act("Event restored.") { api.setEventStatus(id, cancelled = false) } }, enabled = !busy) { Text("Restore event") }
                        else TextButton(onClick = { act("Event cancelled. Everyone booked or waiting is told.") { api.setEventStatus(id, cancelled = true) } }, enabled = !busy) { Text("Cancel event") }
                        TextButton(onClick = { confirmDelete = true }, enabled = !busy) { Text("Delete event…") }
                    }
                }
            }
        }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                Loaded(people, peopleError, "who is coming", reloadPeople) { p ->
                    SectionTitle("Attendees · ${p.booked} booked · ${p.waiting} waiting · ${p.attended} here")
                    if (p.attendees.isEmpty()) Hint("Nobody has booked yet. Bookings show here as members make them.")
                    for (a in p.attendees) {
                        Panel {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Column(Modifier.weight(1f)) {
                                    Text(a.name.ifBlank { "Member #${a.userId}" }, style = MaterialTheme.typography.titleSmall)
                                    Hint(attendeeLine(a))
                                }
                                if (a.state == "booked") Row(
                                    Modifier.heightIn(min = MinTap).toggleable(value = a.attended, enabled = !busy, role = Role.Checkbox) { on ->
                                        act(if (on) "${a.name.ifBlank { "Member" }} checked in." else "Check-in undone.") { api.checkIn(id, a.userId, on) }
                                    },
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Checkbox(checked = a.attended, onCheckedChange = null)
                                    Text("Here", style = MaterialTheme.typography.labelLarge)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun MessageDialog(onDismiss: () -> Unit, onSend: (String, String) -> Unit) {
    var text by remember { mutableStateOf("") }
    var to by remember { mutableStateOf("booked") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Message attendees") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                Segmented(listOf("booked" to "Booked", "waiting" to "Waiting", "everyone" to "Everyone"), to, { to = it })
                OutlinedTextField(text, { text = it.take(500) }, label = { Text("Message") }, minLines = 3, modifier = Modifier.fillMaxWidth(),
                    supportingText = { Text("Sent as a notification to their phones. ${500 - text.length} characters left.") })
            }
        },
        confirmButton = { TextButton(onClick = { onSend(text, to) }, enabled = text.isNotBlank()) { Text("Send message") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/** Make an event ([existing] null) or change one. [onDone] has the new event's id when one was made. */
@Composable
private fun EventForm(api: Community, existing: StaffEvent?, padding: PaddingValues, onInfo: (String) -> Unit, onDone: (Long?) -> Unit) {
    val zone = remember { ZoneId.systemDefault() }
    val scope = rememberCoroutineScope()
    var f by remember(existing?.id) { mutableStateOf(existing?.let { EventCalendar.formOf(it, zone) } ?: EventFormInput()) }
    var series by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val (hubs, _, _) = rememberLoad(Unit) { api.staffHubs().hubs }

    fun save() {
        val (draft, why) = EventCalendar.draft(f, zone)
        if (draft == null) { problem = why; return }
        problem = null; busy = true
        scope.launch {
            try {
                if (existing == null) {
                    val made = api.createEvent(draft)
                    onInfo(if (draft.repeatCount > 1) "${draft.repeatCount} dates made." else "Event made. Members see it now.")
                    onDone(made.id)
                } else {
                    api.updateEvent(existing.id, draft, series)
                    onInfo("Event saved.")
                    onDone(null)
                }
            } catch (e: CancellationException) { throw e } catch (e: Exception) { problem = hubError(e) } finally { busy = false }
        }
    }

    val number = KeyboardOptions(keyboardType = KeyboardType.Number)
    CommunityPage(padding) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                PageHead(if (existing == null) "New event" else "Edit event", "Members see it in their calendar and book from it.")
                OutlinedTextField(f.title, { f = f.copy(title = it.take(120)) }, label = { Text("Title") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Segmented(listOf(false to "In person", true to "Online"), f.online, { f = f.copy(online = it) })
                if (f.online) {
                    OutlinedTextField(f.joinUrl, { f = f.copy(joinUrl = it.trim()) }, label = { Text("Join link") }, singleLine = true, modifier = Modifier.fillMaxWidth(),
                        supportingText = { Text("Shown only to members with a booking.") }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri))
                } else {
                    Text("Hub", style = MaterialTheme.typography.labelLarge)
                    val list = hubs.orEmpty()
                    if (list.isEmpty()) Hint("No hubs yet; give the place below.")
                    for (h in listOf<Pair<Long?, String>>(null to "No hub") + list.map { it.id to listOf(it.name, it.city).filter { s -> s.isNotBlank() }.joinToString(", ") }) {
                        Row(
                            Modifier.fillMaxWidth().heightIn(min = MinTap).toggleable(value = f.hubId == h.first, role = Role.RadioButton) { f = f.copy(hubId = h.first) },
                            verticalAlignment = Alignment.CenterVertically,
                        ) { Text((if (f.hubId == h.first) "✓ " else "    ") + h.second, style = MaterialTheme.typography.bodyLarge) }
                    }
                    OutlinedTextField(f.location, { f = f.copy(location = it.take(300)) }, label = { Text("Room or place") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                }
                OutlinedTextField(f.date, { f = f.copy(date = it.take(10)) }, label = { Text("Date") }, singleLine = true, modifier = Modifier.fillMaxWidth(),
                    supportingText = { Text("Year-month-day, like 2026-10-18") })
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    OutlinedTextField(f.start, { f = f.copy(start = it.take(5)) }, label = { Text("Starts") }, singleLine = true, modifier = Modifier.weight(1f), supportingText = { Text("18:30") })
                    OutlinedTextField(f.end, { f = f.copy(end = it.take(5)) }, label = { Text("Ends") }, singleLine = true, modifier = Modifier.weight(1f), supportingText = { Text("21:00") })
                }
                OutlinedTextField(f.capacity, { f = f.copy(capacity = it.filter(Char::isDigit).take(6)) }, label = { Text("Places") }, singleLine = true, modifier = Modifier.fillMaxWidth(),
                    keyboardOptions = number, supportingText = { Text("Blank for no limit: members then say I'm coming. With a limit, a waiting list opens when it is full.") })
                OutlinedTextField(f.cutoffHours, { f = f.copy(cutoffHours = it.take(6)) }, label = { Text("Bookings close (hours before)") }, singleLine = true, modifier = Modifier.fillMaxWidth(),
                    keyboardOptions = number, supportingText = { Text("Blank to take bookings until it ends.") })
                if (existing == null) {
                    Text("Repeats", style = MaterialTheme.typography.labelLarge)
                    Segmented(Repeat.entries.map { it to it.label }, f.repeat, { f = f.copy(repeat = it) })
                    if (f.repeat != Repeat.None) {
                        OutlinedTextField(f.repeatCount, { f = f.copy(repeatCount = it.filter(Char::isDigit).take(2)) }, label = { Text("Dates in all") }, singleLine = true,
                            modifier = Modifier.fillMaxWidth(), keyboardOptions = number,
                            supportingText = { Text(if (f.repeat == Repeat.Monthly) "Same date each month; a month without that date is skipped. Each date is booked on its own." else "Each date is booked on its own.") })
                    }
                } else if (existing.seriesId != null) {
                    ToggleRow("Change later dates too", "The details, not the times, go to this and every later date in the series.", series) { series = it }
                }
                ToggleRow("Members only", "Only members can book and see the place or link; others see that it is on.", f.membersOnly) { f = f.copy(membersOnly = it) }
                OutlinedTextField(f.description, { f = f.copy(description = it.take(4000)) }, label = { Text("About this event") }, minLines = 3, modifier = Modifier.fillMaxWidth())
                problem?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
                Button(onClick = ::save, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(if (busy) "Saving…" else "Save event") }
                TextButton(onClick = { onDone(null) }, enabled = !busy) { Text("Cancel") }
            }
        }
    }
}
