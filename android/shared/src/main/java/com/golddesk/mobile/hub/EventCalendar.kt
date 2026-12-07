package com.golddesk.mobile.hub

import java.net.URLEncoder
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.temporal.TemporalAdjusters

// The calendar of a brand's events, kept free of Android so it is tested on
// the JVM: the month grid, the week, the agenda, the filters, what the one
// booking button says, repeats and the calendar-feed links. The screens in
// ui/EventsScreen.kt only draw what these return.

/** One square of the month grid, or one day of the week view. */
data class CalendarDay(
    val date: LocalDate,
    /** False for the days of the months either side that fill the first and last weeks. */
    val inMonth: Boolean,
    val today: Boolean,
    val events: List<BrandMeetup>,
)

/** A mark under a day: a shape and the words a screen reader says for it. Never colour alone. */
enum class DayMark(val glyph: String, val words: String) {
    /** I have a place: filled. */
    Booked("●", "booked"),
    /** I am on the waiting list: a ring. */
    Waiting("○", "on the waiting list"),
    /** Online, and not mine: a diamond. */
    Online("◆", "online"),
    /** In person, and not mine: a small square. */
    InPerson("▪", "in person"),
}

enum class EventFilter(val label: String) {
    All("All"),
    InPerson("In person"),
    Online("Online"),
    Mine("My bookings"),
}

enum class Repeat(val wire: String?, val label: String) {
    None(null, "Does not repeat"),
    Weekly("week", "Every week"),
    Monthly("month", "Every month"),
}

/** What the one button on an event does. */
enum class BookingKind { Book, JoinWaitlist, Coming, Cancel, LeaveWaitlist }

/**
 * The event page's single right action, and the line under it. [kind] null
 * means there is nothing to press, and [note] says why.
 */
data class BookingAction(
    val kind: BookingKind?,
    val label: String?,
    val note: String,
    /** The online join link, only once I am booked. */
    val joinUrl: String? = null,
)

/** The staff event form as typed. */
data class EventFormInput(
    val title: String = "",
    val description: String = "",
    val online: Boolean = false,
    val location: String = "",
    val hubId: Long? = null,
    val joinUrl: String = "",
    /** 2026-10-18 */
    val date: String = "",
    /** 18:30 */
    val start: String = "",
    val end: String = "",
    /** Blank: no limit. */
    val capacity: String = "",
    /** Hours before the start; blank: none. */
    val cutoffHours: String = "",
    val membersOnly: Boolean = false,
    val repeat: Repeat = Repeat.None,
    /** Dates in all, the first included. */
    val repeatCount: String = "4",
)

object EventCalendar {
    const val DAY_MS = 86_400_000L
    const val MAX_REPEATS = 52

    /** The local days an event is on: its start day to the day of its last minute. */
    fun daysOf(e: BrandMeetup, zone: ZoneId): List<LocalDate> {
        val first = Instant.ofEpochMilli(e.startsMs).atZone(zone).toLocalDate()
        val lastMs = if (e.endsMs > e.startsMs) e.endsMs - 1 else e.startsMs
        val last = Instant.ofEpochMilli(lastMs).atZone(zone).toLocalDate()
        val out = ArrayList<LocalDate>()
        var d = first
        // A guard against a bad end: never more than 62 days for one event.
        while (!d.isAfter(last) && out.size < 62) { out += d; d = d.plusDays(1) }
        return out
    }

    /** Events by local day, each day's soonest first. */
    fun byDay(events: List<BrandMeetup>, zone: ZoneId): Map<LocalDate, List<BrandMeetup>> {
        val out = HashMap<LocalDate, MutableList<BrandMeetup>>()
        for (e in events) for (d in daysOf(e, zone)) out.getOrPut(d) { ArrayList() } += e
        return out.mapValues { (_, v) -> v.sortedWith(compareBy({ it.startsMs }, { it.id })) }
    }

    /** The first day the month grid shows: the Monday on or before the 1st. */
    fun gridStart(month: YearMonth): LocalDate = month.atDay(1).with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY))

    /** The day after the last the month grid shows: the Monday after the week holding the last day. */
    fun gridEnd(month: YearMonth): LocalDate = month.atEndOfMonth().with(TemporalAdjusters.nextOrSame(DayOfWeek.SUNDAY)).plusDays(1)

    /** The month as weeks of seven days, Monday first; days of other months fill the first and last weeks. */
    fun monthGrid(month: YearMonth, events: List<BrandMeetup>, zone: ZoneId, today: LocalDate): List<List<CalendarDay>> {
        val days = byDay(events, zone)
        val weeks = ArrayList<List<CalendarDay>>()
        var d = gridStart(month)
        val end = gridEnd(month)
        while (d.isBefore(end)) {
            weeks += (0 until 7).map { i ->
                val day = d.plusDays(i.toLong())
                CalendarDay(day, YearMonth.from(day) == month, day == today, days[day].orEmpty())
            }
            d = d.plusDays(7)
        }
        return weeks
    }

    /** The Monday-to-Sunday week holding [day]. */
    fun week(day: LocalDate, events: List<BrandMeetup>, zone: ZoneId, today: LocalDate): List<CalendarDay> {
        val monday = day.with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY))
        val days = byDay(events, zone)
        return (0 until 7).map { i -> monday.plusDays(i.toLong()).let { CalendarDay(it, true, it == today, days[it].orEmpty()) } }
    }

    /** The agenda: each day that has events, in order, with that day's events; an event on several days is listed under its first. */
    fun agenda(events: List<BrandMeetup>, zone: ZoneId): List<Pair<LocalDate, List<BrandMeetup>>> =
        events.sortedWith(compareBy({ it.startsMs }, { it.id }))
            .groupBy { Instant.ofEpochMilli(it.startsMs).atZone(zone).toLocalDate() }
            .toList()
            .sortedBy { it.first }

    /** The hub's range for a grid: `[from, to)` in ms, the whole of the first and last weeks. */
    fun range(from: LocalDate, toExclusive: LocalDate, zone: ZoneId): Pair<Long, Long> =
        from.atStartOfDay(zone).toInstant().toEpochMilli() to toExclusive.atStartOfDay(zone).toInstant().toEpochMilli()

    fun monthRange(month: YearMonth, zone: ZoneId): Pair<Long, Long> = range(gridStart(month), gridEnd(month), zone)

    fun weekRange(day: LocalDate, zone: ZoneId): Pair<Long, Long> {
        val monday = day.with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY))
        return range(monday, monday.plusDays(7), zone)
    }

    fun isOnline(e: BrandMeetup): Boolean = e.kind == "online"

    fun filter(events: List<BrandMeetup>, f: EventFilter): List<BrandMeetup> = when (f) {
        EventFilter.All -> events
        EventFilter.InPerson -> events.filter { !isOnline(it) }
        EventFilter.Online -> events.filter { isOnline(it) }
        EventFilter.Mine -> events.filter { it.myBooking != null }
    }

    fun mark(e: BrandMeetup): DayMark = when {
        e.myBooking == "booked" -> DayMark.Booked
        e.myBooking == "waiting" -> DayMark.Waiting
        isOnline(e) -> DayMark.Online
        else -> DayMark.InPerson
    }

    /** At most [max] marks for a day, mine first; the rest are counted by [moreThan]. */
    fun marks(events: List<BrandMeetup>, max: Int = 3): List<DayMark> =
        events.map(::mark).sortedBy { it.ordinal }.take(max)

    fun moreThan(events: List<BrandMeetup>, max: Int = 3): Int = (events.size - max).coerceAtLeast(0)

    /** What a screen reader says for a day: "Saturday 18 October: 2 events, 1 booked". */
    fun dayWords(day: CalendarDay): String {
        val date = "${day.date.dayOfWeek.name.lowercase().replaceFirstChar { it.uppercase() }} ${day.date.dayOfMonth} " +
            day.date.month.name.lowercase().replaceFirstChar { it.uppercase() }
        val n = day.events.size
        if (n == 0) return "$date: no events" + if (day.today) ", today" else ""
        val counts = day.events.groupingBy(::mark).eachCount()
        val detail = DayMark.entries.mapNotNull { m -> counts[m]?.let { "$it ${m.words}" } }
        return "$date: $n ${if (n == 1) "event" else "events"}, " + detail.joinToString(", ") + if (day.today) ", today" else ""
    }

    /** The one action on an event now (the contract's table, in order). */
    fun action(e: BrandMeetup, nowMs: Long): BookingAction = when {
        e.status == "cancelled" -> BookingAction(null, null, "This event was cancelled.")
        e.endsMs in 1..nowMs -> BookingAction(null, null, "This event has ended.")
        e.myBooking == "booked" || (e.myBooking == null && e.rsvp) -> BookingAction(
            BookingKind.Cancel, "Cancel my booking",
            if (e.capacity == null) "✓ You're coming." else "✓ You have a place.",
            e.joinUrl?.takeIf { it.isNotBlank() },
        )
        e.myBooking == "waiting" -> BookingAction(
            BookingKind.LeaveWaitlist, "Leave the waiting list",
            "You are number ${e.waitingPosition ?: "?"} on the waiting list. If a place opens up it is yours, and we tell you.",
        )
        e.locked -> BookingAction(null, null, "Members only. Members are clients with a verified MT5 account at this brand.")
        !e.bookingOpen -> BookingAction(null, null, "Bookings have closed.")
        e.capacity == null -> BookingAction(BookingKind.Coming, "I'm coming", "No limit on places. Say you're coming so we know to expect you.")
        (e.spotsLeft ?: 0) > 0 -> BookingAction(BookingKind.Book, "Book a place · ${e.spotsLeft} left", "Your place is kept for you.")
        else -> BookingAction(
            BookingKind.JoinWaitlist, "Join the waiting list · position ${e.waiting + 1}",
            "Every place is taken. If one opens up, the first on the waiting list gets it.",
        )
    }

    /** Where to look the place up on a map; null when online, held back, or not given. */
    fun mapLink(e: BrandMeetup): String? {
        if (isOnline(e) || e.locked) return null
        val h = e.hub
        // The hub's street address when there is one; otherwise the room or place, the hub's name and its city.
        val parts = if (!h?.address.isNullOrBlank()) listOf(h?.address.orEmpty(), h?.city.orEmpty())
        else listOf(e.location, h?.name.orEmpty(), h?.city.orEmpty())
        val query = parts.map { it.trim().replace('\n', ' ') }.filter { it.isNotEmpty() }.distinct().joinToString(", ")
        if (query.isBlank()) return null
        return "https://www.google.com/maps/search/?api=1&query=" + URLEncoder.encode(query, "UTF-8")
    }

    /**
     * The starts of a series' later occurrences, at the same local time in
     * [zone] (so a weekly 18:30 stays 18:30 when the clocks change). Monthly is
     * the same date each month; a month without that date (the 31st) is skipped.
     * [count] includes the first, so `count - 1` starts come back.
     */
    fun repeatStarts(firstStartMs: Long, repeat: Repeat, count: Int, zone: ZoneId): List<Long> {
        if (repeat == Repeat.None || count < 2) return emptyList()
        val n = count.coerceAtMost(MAX_REPEATS) - 1
        val first: ZonedDateTime = Instant.ofEpochMilli(firstStartMs).atZone(zone)
        val out = ArrayList<Long>(n)
        when (repeat) {
            Repeat.Weekly -> for (i in 1..n) out += first.plusWeeks(i.toLong()).toInstant().toEpochMilli()
            Repeat.Monthly -> {
                val day = first.dayOfMonth
                var ym = YearMonth.from(first)
                var guard = 0
                while (out.size < n && guard < n * 2 + 12) {
                    ym = ym.plusMonths(1); guard++
                    if (!ym.isValidDay(day)) continue
                    out += ZonedDateTime.of(ym.atDay(day), first.toLocalTime(), zone).toInstant().toEpochMilli()
                }
            }
            Repeat.None -> {}
        }
        return out
    }

    /** The feed's https link, for Google or Outlook ("From URL"). */
    fun feedHttps(hubBase: String, path: String): String = hubBase.trim().trimEnd('/') + "/" + path.trimStart('/')

    /** The same feed as `webcal://`, which a phone's calendar subscribes to when opened. */
    fun feedWebcal(hubBase: String, path: String): String = feedHttps(hubBase, path).replaceFirst(Regex("^https?://", RegexOption.IGNORE_CASE), "webcal://")

    /**
     * The staff form as typed, read into what the hub takes, or the one
     * sentence that says what to fix. Times are local to [zone]; an end at or
     * before the start is taken as the next day (an evening that runs past midnight).
     */
    fun draft(f: EventFormInput, zone: ZoneId): Pair<EventDraft?, String?> {
        val title = f.title.trim()
        if (title.isEmpty()) return null to "Give the event a title."
        if (title.length > 120) return null to "The title is at most 120 characters."
        if (f.online && !f.joinUrl.trim().startsWith("https://")) return null to "An online event needs its join link, starting https://."
        val date = runCatching { LocalDate.parse(f.date.trim()) }.getOrNull() ?: return null to "Write the date as year-month-day, like 2026-10-18."
        val start = parseTime(f.start) ?: return null to "Write the start time as hours:minutes, like 18:30."
        val end = parseTime(f.end) ?: return null to "Write the end time as hours:minutes, like 21:00."
        val startsAt = ZonedDateTime.of(date, start, zone)
        var endsAt = ZonedDateTime.of(date, end, zone)
        if (!endsAt.isAfter(startsAt)) endsAt = endsAt.plusDays(1)
        val capacity = f.capacity.trim().takeIf { it.isNotEmpty() }?.let { c ->
            c.toIntOrNull()?.takeIf { it in 1..100_000 } ?: return null to "Places is a whole number from 1, or blank for no limit."
        }
        val cutoff = f.cutoffHours.trim().takeIf { it.isNotEmpty() }?.let { h ->
            h.replace(',', '.').toDoubleOrNull()?.takeIf { it >= 0 && it <= 24 * 365 }?.let { (it * 60).toInt() }
                ?: return null to "Bookings close is a number of hours before the start, or blank to take bookings until it ends."
        }
        val count = if (f.repeat == Repeat.None) 1 else f.repeatCount.trim().toIntOrNull()?.takeIf { it in 2..MAX_REPEATS }
            ?: return null to "Say how many dates in all, from 2 to $MAX_REPEATS."
        val startMs = startsAt.toInstant().toEpochMilli()
        return EventDraft(
            title = title,
            description = f.description.trim(),
            online = f.online,
            location = if (f.online) "" else f.location.trim(),
            hubId = if (f.online) null else f.hubId,
            joinUrl = if (f.online) f.joinUrl.trim() else "",
            startsMs = startMs,
            endsMs = endsAt.toInstant().toEpochMilli(),
            capacity = capacity,
            cutoffMin = cutoff,
            membersOnly = f.membersOnly,
            repeat = f.repeat,
            repeatCount = count,
            repeatStarts = repeatStarts(startMs, f.repeat, count, zone),
        ) to null
    }

    private fun parseTime(t: String): java.time.LocalTime? {
        val m = Regex("^(\\d{1,2})[:.](\\d{2})$").matchEntire(t.trim()) ?: return null
        val h = m.groupValues[1].toInt()
        val min = m.groupValues[2].toInt()
        return if (h in 0..23 && min in 0..59) java.time.LocalTime.of(h, min) else null
    }

    /** The form filled from an event, for editing. */
    fun formOf(e: StaffEvent, zone: ZoneId): EventFormInput {
        val s = Instant.ofEpochMilli(e.startsMs).atZone(zone)
        val en = Instant.ofEpochMilli(e.endsMs).atZone(zone)
        fun hm(z: ZonedDateTime) = "%02d:%02d".format(z.hour, z.minute)
        return EventFormInput(
            title = e.title, description = e.description, online = e.kind == "online", location = e.location,
            hubId = e.hub?.id, joinUrl = e.joinUrl, date = s.toLocalDate().toString(), start = hm(s), end = hm(en),
            capacity = e.capacity?.toString().orEmpty(),
            cutoffHours = e.cutoffMin?.let { if (it % 60 == 0) (it / 60).toString() else "%.2f".format(java.util.Locale.UK, it / 60.0) }.orEmpty(),
            membersOnly = e.membersOnly,
        )
    }

    /** "Bookings close Sat 18 Oct, 12:00", or null with no cut-off. */
    fun cutoffHours(minutes: Int?): String? = minutes?.let { m ->
        when {
            m <= 0 -> "Bookings close when it starts."
            m % 1440 == 0 -> (m / 1440).let { "Bookings close $it ${if (it == 1) "day" else "days"} before it starts." }
            m % 60 == 0 -> (m / 60).let { "Bookings close $it ${if (it == 1) "hour" else "hours"} before it starts." }
            else -> "Bookings close $m minutes before it starts."
        }
    }
}
