@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package com.golddesk.mobile.ui

import android.content.Context
import android.content.Intent
import android.provider.CalendarContract
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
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
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.hub.BookingKind
import com.golddesk.mobile.hub.BrandMeetup
import com.golddesk.mobile.hub.CalendarDay
import com.golddesk.mobile.hub.CalendarFeed
import com.golddesk.mobile.hub.Community
import com.golddesk.mobile.hub.EventCalendar
import com.golddesk.mobile.hub.EventFilter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import java.text.SimpleDateFormat
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Date
import java.util.Locale

/** The Home card's shape for one of the hub's events. */
internal fun BrandMeetup.asCard(): BrandEvent =
    BrandEvent(id = id.toString(), title = title, place = CommunityWords.place(this), startsAtMs = startsMs, membersOnly = membersOnly)

private enum class EventsTab(val label: String) { Calendar("Calendar"), Hubs("Hubs"), Manage("Manage") }

private enum class CalendarMode(val label: String) { Month("Month"), Week("Week"), Agenda("List") }

/**
 * Hubs and events: a calendar of what is coming up (month, week or list),
 * the brand's hubs, and for staff the events they run. An event's page has
 * the one right action: book a place, join the waiting list, say I'm coming,
 * or cancel. [open] is an event to show first (tapped on Home or in a notice).
 */
@Composable
fun EventsScreen(api: Community, padding: PaddingValues, open: Long?, onInfo: (String) -> Unit) {
    var event by rememberSaveable(open) { mutableStateOf(open) }
    var hub by rememberSaveable { mutableStateOf<Long?>(null) }
    var tab by rememberSaveable { mutableStateOf(EventsTab.Calendar) }
    val (canManage, _, _) = rememberLoad(Unit) { runCatching { api.canManageEvents() }.getOrDefault(false) }
    BackHandler(enabled = event != null || hub != null) { if (event != null) event = null else hub = null }
    val e = event
    val h = hub
    val tabs = if (canManage == true) EventsTab.entries else listOf(EventsTab.Calendar, EventsTab.Hubs)
    val head: @Composable () -> Unit = {
        Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
            PageHead("Hubs & events", "Meet-ups at the brand's hubs, online sessions and tour dates. Book a place, or say you're coming.")
            Segmented(tabs.map { it to it.label }, tab, { tab = it })
        }
    }
    when {
        e != null -> EventDetail(api, e, padding, onInfo)
        h != null -> HubDetail(api, h, padding) { event = it }
        tab == EventsTab.Manage && canManage == true -> StaffEvents(api, padding, onInfo, head)
        else -> CommunityPage(padding) {
            item { head() }
            when (tab) {
                EventsTab.Hubs -> item { HubList(api) { hub = it } }
                else -> {
                    item { EventCalendarView(api) { event = it } }
                    item { CalendarFeedPanel(api, onInfo) }
                }
            }
        }
    }
}

// ---- the calendar -----------------------------------------------------------------

private val MONTH_TITLE = DateTimeFormatter.ofPattern("MMMM yyyy", Locale.UK)
private val DAY_TITLE = DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.UK)
private val SHORT_DAY = DateTimeFormatter.ofPattern("EEE d MMM", Locale.UK)

internal fun hoursOf(e: BrandMeetup): String {
    val f = SimpleDateFormat("HH:mm", Locale.UK)
    return f.format(Date(e.startsMs)) + if (e.endsMs > e.startsMs) "–" + f.format(Date(e.endsMs)) else ""
}

/** The line under an event's title in a list: my booking first, then the places. */
internal fun bookingLine(e: BrandMeetup): String = when {
    e.status == "cancelled" -> "✕ Cancelled"
    e.myBooking == "booked" || (e.myBooking == null && e.rsvp) -> "● You're booked"
    e.myBooking == "waiting" -> "○ On the waiting list · number ${e.waitingPosition ?: "?"}"
    else -> CommunityWords.spaces(e)
}

@Composable
private fun EventCalendarView(api: Community, onOpen: (Long) -> Unit) {
    val zone = remember { ZoneId.systemDefault() }
    val today = LocalDate.now(zone)
    var mode by rememberSaveable { mutableStateOf(CalendarMode.Month) }
    var filter by rememberSaveable { mutableStateOf(EventFilter.All) }
    // Days as epoch days: they save across a rotation.
    var anchor by rememberSaveable { mutableStateOf(today.toEpochDay()) }
    var selected by rememberSaveable { mutableStateOf<Long?>(today.toEpochDay()) }
    val anchorDay = LocalDate.ofEpochDay(anchor)
    val month = YearMonth.from(anchorDay)
    val range = when (mode) {
        CalendarMode.Month -> EventCalendar.monthRange(month, zone)
        CalendarMode.Week -> EventCalendar.weekRange(anchorDay, zone)
        CalendarMode.Agenda -> EventCalendar.range(today, today.plusDays(120), zone)
    }
    val mine = filter == EventFilter.Mine
    val (events, error, reload) = rememberLoad(Triple(range, mine, mode)) { api.eventsBetween(range.first, range.second, mine) }

    Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
        Segmented(CalendarMode.entries.map { it to it.label }, mode, { mode = it })
        Segmented(EventFilter.entries.map { it to it.label }, filter, { filter = it })
        if (mode != CalendarMode.Agenda) {
            val title = if (mode == CalendarMode.Month) MONTH_TITLE.format(month) else {
                val days = EventCalendar.week(anchorDay, emptyList(), zone, today)
                SHORT_DAY.format(days.first().date) + " to " + SHORT_DAY.format(days.last().date)
            }
            val unit = if (mode == CalendarMode.Month) "month" else "week"
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { anchor = (if (mode == CalendarMode.Month) anchorDay.minusMonths(1) else anchorDay.minusWeeks(1)).toEpochDay() },
                    modifier = Modifier.heightIn(min = MinTap).semantics { contentDescription = "Previous $unit" }) { Text("‹") }
                Text(title, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center, modifier = Modifier.weight(1f).semantics { heading() })
                TextButton(onClick = { anchor = (if (mode == CalendarMode.Month) anchorDay.plusMonths(1) else anchorDay.plusWeeks(1)).toEpochDay() },
                    modifier = Modifier.heightIn(min = MinTap).semantics { contentDescription = "Next $unit" }) { Text("›") }
            }
            if (anchorDay != today) TextButton(onClick = { anchor = today.toEpochDay(); selected = today.toEpochDay() }) { Text("Back to today") }
        }
        Loaded(events, error, "the calendar", reload) { all ->
            val shown = EventCalendar.filter(all, filter)
            when (mode) {
                CalendarMode.Month -> {
                    MonthGrid(EventCalendar.monthGrid(month, shown, zone, today), selected) { selected = it.toEpochDay() }
                    MarkKey()
                    val day = selected?.let(LocalDate::ofEpochDay)?.takeIf { YearMonth.from(it) == month }
                    if (day != null) {
                        SectionTitle(DAY_TITLE.format(day))
                        val onDay = EventCalendar.byDay(shown, zone)[day].orEmpty()
                        if (onDay.isEmpty()) Hint("Nothing on this day.")
                        for (ev in onDay) EventRow(ev) { onOpen(ev.id) }
                    }
                    if (shown.isEmpty()) Hint(emptyWords(filter, "this month"))
                }
                CalendarMode.Week -> {
                    val week = EventCalendar.week(anchorDay, shown, zone, today)
                    for (d in week) {
                        SectionTitle(DAY_TITLE.format(d.date) + if (d.today) " · today" else "")
                        if (d.events.isEmpty()) Hint("Nothing on.")
                        for (ev in d.events) EventRow(ev) { onOpen(ev.id) }
                    }
                    if (shown.isEmpty()) Hint(emptyWords(filter, "this week"))
                }
                CalendarMode.Agenda -> {
                    val groups = EventCalendar.agenda(shown, zone)
                    if (groups.isEmpty()) Hint(emptyWords(filter, "in the next four months"))
                    for ((day, list) in groups) {
                        SectionTitle(DAY_TITLE.format(day) + if (day == today) " · today" else "")
                        for (ev in list) EventRow(ev) { onOpen(ev.id) }
                    }
                }
            }
        }
    }
}

private fun emptyWords(filter: EventFilter, span: String): String = when (filter) {
    EventFilter.Mine -> "You have no bookings $span. Open an event and book a place, or say you're coming."
    EventFilter.Online -> "No online events $span."
    EventFilter.InPerson -> "No in-person events $span."
    EventFilter.All -> "No events $span. New meet-ups, online sessions and tour dates show here as soon as they are announced."
}

@Composable
private fun MonthGrid(weeks: List<List<CalendarDay>>, selected: Long?, onPick: (LocalDate) -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        Row(Modifier.fillMaxWidth().clearAndSetSemantics { }) {
            for (d in listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")) {
                Text(d, style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant, textAlign = TextAlign.Center, modifier = Modifier.weight(1f))
            }
        }
        for (week in weeks) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                for (day in week) {
                    val isSelected = selected == day.date.toEpochDay()
                    val marks = EventCalendar.marks(day.events)
                    val more = EventCalendar.moreThan(day.events)
                    Surface(
                        Modifier.weight(1f).aspectRatio(0.8f)
                            .clickable(role = Role.Button, onClickLabel = "Show this day") { onPick(day.date) }
                            .clearAndSetSemantics { contentDescription = EventCalendar.dayWords(day) + if (isSelected) ", selected" else "" },
                        shape = RoundedCornerShape(Radius.control),
                        color = if (isSelected) scheme.surfaceVariant else scheme.surface,
                        // The chosen day has a thick ring and today a thin one: never colour alone.
                        border = when {
                            isSelected -> BorderStroke(2.dp, scheme.primary)
                            day.today -> BorderStroke(1.dp, scheme.primary)
                            else -> BorderStroke(1.dp, scheme.outline.copy(alpha = 0.4f))
                        },
                    ) {
                        Column(Modifier.padding(2.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                            Text(
                                day.date.dayOfMonth.toString(),
                                style = MaterialTheme.typography.labelLarge,
                                fontWeight = if (day.today) FontWeight.Bold else FontWeight.Normal,
                                color = if (day.inMonth) scheme.onSurface else scheme.onSurfaceVariant.copy(alpha = 0.6f),
                            )
                            if (marks.isNotEmpty()) Text(
                                marks.joinToString("") { it.glyph } + if (more > 0) "+" else "",
                                style = MaterialTheme.typography.labelSmall,
                                color = scheme.primary,
                                maxLines = 1,
                                overflow = TextOverflow.Clip,
                            )
                        }
                    }
                }
            }
        }
    }
}

/** What the marks under a day mean. */
@Composable
private fun MarkKey() {
    Hint(com.golddesk.mobile.hub.DayMark.entries.joinToString("   ") { "${it.glyph} ${it.words.replaceFirstChar { c -> c.uppercase() }}" })
}

@Composable
private fun EventRow(ev: BrandMeetup, onOpen: () -> Unit) {
    Panel(onClick = onOpen, label = "Open ${ev.title}") {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(ev.title, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    textDecoration = if (ev.status == "cancelled") androidx.compose.ui.text.style.TextDecoration.LineThrough else null)
                Hint("${hoursOf(ev)} · ${CommunityWords.kind(ev)} · ${CommunityWords.place(ev)}")
                Text(bookingLine(ev), style = MaterialTheme.typography.labelLarge)
                if (ev.membersOnly) MembersOnly()
            }
            Text("›", style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.primary)
        }
    }
}

// ---- the calendar feed -------------------------------------------------------------

/** Subscribe: the member's bookings in the phone's own calendar, kept up to date. */
@Composable
private fun CalendarFeedPanel(api: Community, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    val (loaded, error, reload) = rememberLoad(Unit) { api.calendarFeed() }
    var feed by remember(loaded) { mutableStateOf<CalendarFeed?>(loaded) }
    var busy by remember { mutableStateOf(false) }
    var confirmStop by remember { mutableStateOf(false) }

    fun run(block: suspend () -> CalendarFeed, done: String) {
        busy = true
        scope.launch {
            try { feed = block(); onInfo(done) } catch (e: CancellationException) { throw e } catch (e: Exception) { onInfo(hubError(e)) } finally { busy = false }
        }
    }

    if (confirmStop) AlertDialog(
        onDismissRequest = { confirmStop = false },
        title = { Text("Stop your calendar link?") },
        text = { Text("Calendars subscribed to it stop updating. You can make a new link at any time.") },
        confirmButton = { TextButton(onClick = { confirmStop = false; run({ api.revokeCalendarFeed() }, "Your calendar link is stopped.") }) { Text("Stop the link") } },
        dismissButton = { TextButton(onClick = { confirmStop = false }) { Text("Keep it") } },
    )

    Column {
    SectionTitle("In your own calendar")
    Panel {
        Loaded(feed, error, "your calendar link", reload) { f ->
            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                val path = f.path
                when {
                    f.active && path != null -> {
                        val https = EventCalendar.feedHttps(api.hubBase, path)
                        Text("Your link is ready. Your phone's calendar, Google Calendar or Outlook shows your bookings and keeps them up to date.", style = MaterialTheme.typography.bodyMedium)
                        OutlinedButton(onClick = {
                            if (!openLink(context, EventCalendar.feedWebcal(api.hubBase, path))) onInfo("No calendar app here took the link. Copy it and add it in your calendar as a subscription.")
                        }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Open in my calendar app") }
                        OutlinedButton(onClick = { clipboard.setText(AnnotatedString(https)); onInfo("Link copied. In Google Calendar choose Other calendars, then From URL.") },
                            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Copy the link") }
                        Hint("Keep the link to yourself: anyone with it sees your bookings.")
                        TextButton(onClick = { confirmStop = true }, enabled = !busy) { Text("Stop this link…") }
                    }
                    f.active -> {
                        Text("Your calendar link is on. For safety it is shown only once; make a new one to see it again (the old one stops working).", style = MaterialTheme.typography.bodyMedium)
                        OutlinedButton(onClick = { run({ api.newCalendarFeed() }, "New calendar link made.") }, enabled = !busy,
                            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(if (busy) "Making…" else "Make a new link") }
                        TextButton(onClick = { confirmStop = true }, enabled = !busy) { Text("Stop this link…") }
                    }
                    else -> {
                        Text("See your bookings in your phone's calendar, Google Calendar or Outlook, kept up to date as you book and cancel.", style = MaterialTheme.typography.bodyMedium)
                        OutlinedButton(onClick = { run({ api.newCalendarFeed() }, "Calendar link made.") }, enabled = !busy,
                            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(if (busy) "Making…" else "Make my calendar link") }
                    }
                }
            }
        }
    }
    }
}

// ---- hubs ----------------------------------------------------------------------------

@Composable
private fun HubList(api: Community, onOpen: (Long) -> Unit) {
    val (hubs, error, reload) = rememberLoad(Unit) { api.hubs() }
    Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Loaded(hubs, error, "the hubs", reload) { list ->
            if (list.hubs.isEmpty()) Hint("${BuildConfig.BRAND_NAME} has no hubs listed yet.")
            for (h in list.hubs) {
                Panel(onClick = { onOpen(h.id) }, label = "Open ${h.name}") {
                    Text(h.name, style = MaterialTheme.typography.titleMedium)
                    Hint(listOfNotNull(h.city.ifBlank { null }, if (h.upcoming == 1) "1 event coming up" else "${h.upcoming} events coming up").joinToString(" · "))
                    if (h.membersOnly) MembersOnly()
                }
            }
        }
    }
}

@Composable
private fun HubDetail(api: Community, id: Long, padding: PaddingValues, onOpenEvent: (Long) -> Unit) {
    val context = LocalContext.current
    val (data, error, reload) = rememberLoad(id) { api.hub(id) }
    CommunityPage(padding) {
        item {
            Loaded(data, error, "this hub", reload) { d ->
                Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                    PageHead(d.hub.name, d.hub.city.ifBlank { null })
                    if (d.hub.membersOnly) MembersOnly()
                    when {
                        d.hub.address.isNotBlank() -> {
                            Text(d.hub.address, style = MaterialTheme.typography.bodyLarge)
                            TextButton(onClick = {
                                openLink(context, "https://www.google.com/maps/search/?api=1&query=" +
                                    java.net.URLEncoder.encode(listOf(d.hub.address, d.hub.city).filter { it.isNotBlank() }.joinToString(", "), "UTF-8"))
                            }) { Text("Open in maps") }
                        }
                        d.hub.locked -> Hint("The address is shown to members: clients with a verified MT5 account at this brand.")
                    }
                    if (d.hub.description.isNotBlank()) Text(d.hub.description, style = MaterialTheme.typography.bodyMedium)
                    SectionTitle("Coming up here")
                    if (d.events.isEmpty()) Hint("Nothing booked at this hub yet.")
                    for (ev in d.events) Panel { EventCard(ev.asCard(), Modifier.fillMaxWidth(), onOpen = { onOpenEvent(ev.id) }) }
                }
            }
        }
    }
}

// ---- one event -------------------------------------------------------------------------

/** "Add to my calendar": the phone's calendar app, filled in. */
private fun addToCalendar(context: Context, ev: BrandMeetup): Boolean = runCatching {
    val notes = listOfNotNull(ev.description.ifBlank { null }, ev.joinUrl?.takeIf { it.isNotBlank() }?.let { "Join online: $it" }).joinToString("\n\n")
    val where = if (ev.kind == "online") (ev.joinUrl ?: "Online") else
        listOf(ev.location, ev.hub?.address.orEmpty(), ev.hub?.name.orEmpty(), ev.hub?.city.orEmpty()).filter { it.isNotBlank() }.distinct().joinToString(", ")
    context.startActivity(
        Intent(Intent.ACTION_INSERT)
            .setData(CalendarContract.Events.CONTENT_URI)
            .putExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME, ev.startsMs)
            .putExtra(CalendarContract.EXTRA_EVENT_END_TIME, if (ev.endsMs > ev.startsMs) ev.endsMs else ev.startsMs + 3_600_000)
            .putExtra(CalendarContract.Events.TITLE, ev.title)
            .putExtra(CalendarContract.Events.EVENT_LOCATION, where)
            .putExtra(CalendarContract.Events.DESCRIPTION, notes)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )
}.isSuccess

@Composable
private fun EventDetail(api: Community, id: Long, padding: PaddingValues, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val (loaded, error, reload) = rememberLoad(id) { api.event(id) }
    // The event as the last answer had it: a booking answers with the new counts.
    var event by remember(loaded) { mutableStateOf(loaded) }
    var busy by remember { mutableStateOf(false) }
    var refusal by remember { mutableStateOf<String?>(null) }
    var confirmLeave by remember { mutableStateOf<BookingKind?>(null) }

    fun change(kind: BookingKind) {
        busy = true; refusal = null
        scope.launch {
            try {
                val after = when (kind) {
                    BookingKind.Book, BookingKind.Coming -> api.rsvp(id)
                    BookingKind.JoinWaitlist -> api.rsvp(id, waitlist = true)
                    BookingKind.Cancel, BookingKind.LeaveWaitlist -> api.cancelRsvp(id)
                }
                event = after
                onInfo(when {
                    after.myBooking == "waiting" -> "You're on the waiting list, number ${after.waitingPosition ?: "?"}."
                    kind == BookingKind.Coming -> "Thanks. We've noted you're coming."
                    kind == BookingKind.Book -> "Booked. Your place is kept for you."
                    kind == BookingKind.LeaveWaitlist -> "You've left the waiting list."
                    else -> "Your booking is cancelled."
                })
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                refusal = CommunityWords.rsvpError(e, BuildConfig.BRAND_NAME)
                // Full or closed since it was loaded: show it as it is now.
                runCatching { api.event(id) }.onSuccess { event = it }
            } finally {
                busy = false
            }
        }
    }

    confirmLeave?.let { kind ->
        val waiting = kind == BookingKind.LeaveWaitlist
        AlertDialog(
            onDismissRequest = { confirmLeave = null },
            title = { Text(if (waiting) "Leave the waiting list?" else "Cancel your booking?") },
            text = { Text(if (waiting) "If you join again later, you go to the back of the list." else "Your place goes to the next person waiting. If the event fills up, you may not get it back.") },
            confirmButton = { TextButton(onClick = { confirmLeave = null; change(kind) }) { Text(if (waiting) "Leave the waiting list" else "Cancel my booking") } },
            dismissButton = { TextButton(onClick = { confirmLeave = null }) { Text("Keep it as it is") } },
        )
    }

    CommunityPage(padding) {
        item {
            Loaded(event, error, "this event", reload) { ev ->
                val action = EventCalendar.action(ev, System.currentTimeMillis())
                Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                    PageHead(ev.title, ev.hub?.name)
                    if (ev.status == "cancelled") Text("✕ This event was cancelled", style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.error)
                    Text(dayTime(ev.startsMs) + if (ev.endsMs > ev.startsMs) " to " + dayTime(ev.endsMs).substringAfter(", ") else "", style = MaterialTheme.typography.titleMedium)
                    Text("${CommunityWords.kind(ev)} · ${CommunityWords.place(ev)}", style = MaterialTheme.typography.bodyLarge)
                    ev.hub?.address?.takeIf { it.isNotBlank() && ev.kind != "online" }?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                    if (ev.membersOnly) MembersOnly()
                    Text(bookingLine(ev).takeIf { ev.myBooking != null || ev.rsvp } ?: CommunityWords.spaces(ev), style = MaterialTheme.typography.labelLarge)
                    EventCalendar.cutoffHours(ev.cutoffMin)?.let { Hint(it) }
                    when (ev.repeatEvery) {
                        "week" -> Hint("Repeats every week. Each date is booked on its own.")
                        "month" -> Hint("Repeats every month. Each date is booked on its own.")
                    }
                    if (ev.description.isNotBlank()) Text(ev.description, style = MaterialTheme.typography.bodyMedium)
                    refusal?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }

                    // One filled button: Join online once booked for an online event, otherwise the booking action.
                    val join = action.joinUrl
                    if (join != null) {
                        Button(onClick = { if (!openLink(context, join)) onInfo("No app on this phone opens the link.") },
                            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Join online") }
                    }
                    val kind = action.kind
                    val label = action.label
                    if (kind != null && label != null) {
                        val leaving = kind == BookingKind.Cancel || kind == BookingKind.LeaveWaitlist
                        val text = if (busy) "Saving…" else label
                        if (leaving) OutlinedButton(onClick = { confirmLeave = kind }, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(text) }
                        else Button(onClick = { change(kind) }, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(text) }
                    }
                    Hint(action.note)

                    if (ev.status != "cancelled") Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        TextButton(onClick = { if (!addToCalendar(context, ev)) onInfo("No calendar app on this phone took the event.") }, modifier = Modifier.heightIn(min = MinTap)) { Text("Add to my calendar") }
                        EventCalendar.mapLink(ev)?.let { url ->
                            TextButton(onClick = { if (!openLink(context, url)) onInfo("No maps app on this phone opened the place.") }, modifier = Modifier.heightIn(min = MinTap)) { Text("Open in maps") }
                        }
                    }
                }
            }
        }
    }
}
