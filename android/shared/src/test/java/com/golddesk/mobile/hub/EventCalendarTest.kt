package com.golddesk.mobile.hub

import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.YearMonth
import java.time.ZoneId
import java.time.ZoneOffset

class EventCalendarTest {
    private val utc: ZoneId = ZoneOffset.UTC
    private val london: ZoneId = ZoneId.of("Europe/London")
    private val hour = 3_600_000L

    private fun at(y: Int, m: Int, d: Int, h: Int = 18, min: Int = 30, zone: ZoneId = utc): Long =
        LocalDateTime.of(y, m, d, h, min).atZone(zone).toInstant().toEpochMilli()

    private fun ev(id: Long, starts: Long, ends: Long = starts + 2 * hour, kind: String = "in_person", mine: String? = null) =
        BrandMeetup(id = id, title = "Event $id", startsMs = starts, endsMs = ends, kind = kind, myBooking = mine, capacity = 10, spotsLeft = 5, going = 5)

    // ---- layout --------------------------------------------------------------------------

    @Test
    fun theMonthGridStartsOnMondayAndFillsWholeWeeks() {
        val today = LocalDate.of(2026, 10, 3)
        val weeks = EventCalendar.monthGrid(YearMonth.of(2026, 10), emptyList(), utc, today)
        assertEquals(5, weeks.size)
        assertTrue(weeks.all { it.size == 7 })
        assertEquals(LocalDate.of(2026, 9, 28), weeks.first().first().date)
        assertEquals(LocalDate.of(2026, 11, 1), weeks.last().last().date)
        assertFalse("September's days fill the first week", weeks[0][0].inMonth)
        assertTrue(weeks[0][3].inMonth)
        assertEquals(listOf(LocalDate.of(2026, 10, 3)), weeks.flatten().filter { it.today }.map { it.date })
        // A month that starts on a Monday has no days of the month before.
        assertEquals(LocalDate.of(2027, 2, 1), EventCalendar.gridStart(YearMonth.of(2027, 2)))
        assertEquals(4, EventCalendar.monthGrid(YearMonth.of(2027, 2), emptyList(), utc, today).size)
    }

    @Test
    fun eventsLandOnTheirLocalDaysAndMultiDayEventsOnEach() {
        val one = ev(1, at(2026, 10, 10))
        val weekend = ev(2, at(2026, 10, 17, 10, 0), at(2026, 10, 19, 16, 0))
        // 23:30 UTC on the 24th is 00:30 on the 25th in a zone an hour ahead.
        val late = ev(3, at(2026, 10, 24, 23, 30), at(2026, 10, 25, 0, 30))
        val days = EventCalendar.byDay(listOf(one, weekend, late), utc)
        assertEquals(listOf(1L), days[LocalDate.of(2026, 10, 10)]!!.map { it.id })
        assertEquals(listOf(2L), days[LocalDate.of(2026, 10, 18)]!!.map { it.id })
        assertEquals(3, EventCalendar.daysOf(weekend, utc).size)
        assertEquals(listOf(LocalDate.of(2026, 10, 25)), EventCalendar.daysOf(late, ZoneOffset.ofHours(1)))
        // An event that ends exactly at midnight is not on the next day.
        assertEquals(1, EventCalendar.daysOf(ev(4, at(2026, 10, 9, 22, 0), at(2026, 10, 10, 0, 0)), utc).size)
        val grid = EventCalendar.monthGrid(YearMonth.of(2026, 10), listOf(one, weekend), utc, LocalDate.of(2026, 10, 3)).flatten()
        assertEquals(listOf(1L), grid.first { it.date == LocalDate.of(2026, 10, 10) }.events.map { it.id })
    }

    @Test
    fun theWeekRunsMondayToSundayAndTheAgendaGroupsByStartDay() {
        val week = EventCalendar.week(LocalDate.of(2026, 10, 15), listOf(ev(1, at(2026, 10, 18))), utc, LocalDate.of(2026, 10, 3))
        assertEquals(LocalDate.of(2026, 10, 12), week.first().date)
        assertEquals(LocalDate.of(2026, 10, 18), week.last().date)
        assertEquals(1, week.last().events.size)
        val agenda = EventCalendar.agenda(listOf(ev(3, at(2026, 10, 20)), ev(1, at(2026, 10, 18, 9, 0)), ev(2, at(2026, 10, 18, 19, 0))), utc)
        assertEquals(listOf(LocalDate.of(2026, 10, 18), LocalDate.of(2026, 10, 20)), agenda.map { it.first })
        assertEquals(listOf(1L, 2L), agenda[0].second.map { it.id })
        val (from, to) = EventCalendar.weekRange(LocalDate.of(2026, 10, 15), utc)
        assertEquals(at(2026, 10, 12, 0, 0), from)
        assertEquals(7 * 24 * hour, to - from)
    }

    @Test
    fun marksAreShapesWithWordsAndMineComeFirst() {
        val day = listOf(ev(1, 0, kind = "online"), ev(2, 0, mine = "waiting"), ev(3, 0), ev(4, 0, mine = "booked"))
        assertEquals(listOf(DayMark.Booked, DayMark.Waiting, DayMark.Online), EventCalendar.marks(day))
        assertEquals(1, EventCalendar.moreThan(day))
        assertEquals(setOf("●", "○", "◆", "▪"), DayMark.entries.map { it.glyph }.toSet())
        val words = EventCalendar.dayWords(CalendarDay(LocalDate.of(2026, 10, 18), true, false, day))
        assertEquals("Sunday 18 October: 4 events, 1 booked, 1 on the waiting list, 1 online, 1 in person", words)
        assertEquals("Saturday 3 October: no events, today", EventCalendar.dayWords(CalendarDay(LocalDate.of(2026, 10, 3), true, true, emptyList())))
    }

    @Test
    fun filtersKeepInPersonOnlineOrMine() {
        val all = listOf(ev(1, 0), ev(2, 0, kind = "online"), ev(3, 0, mine = "waiting"), ev(4, 0, kind = "online", mine = "booked"))
        assertEquals(listOf(1L, 2L, 3L, 4L), EventCalendar.filter(all, EventFilter.All).map { it.id })
        assertEquals(listOf(1L, 3L), EventCalendar.filter(all, EventFilter.InPerson).map { it.id })
        assertEquals(listOf(2L, 4L), EventCalendar.filter(all, EventFilter.Online).map { it.id })
        assertEquals(listOf(3L, 4L), EventCalendar.filter(all, EventFilter.Mine).map { it.id })
    }

    // ---- the one action (every row of the contract's table, in order) ---------------------

    private val now = 1_790_000_000_000L
    private val open = BrandMeetup(id = 9, title = "Tour", startsMs = now + 86_400_000, endsMs = now + 90_000_000, capacity = 40, going = 12, spotsLeft = 28)

    @Test
    fun theSingleRightActionFollowsTheTable() {
        fun a(e: BrandMeetup) = EventCalendar.action(e, now)
        // cancelled: nothing to press, even when booked.
        a(open.copy(status = "cancelled", myBooking = "booked")).let { assertNull(it.kind); assertEquals("This event was cancelled.", it.note) }
        // ended
        a(open.copy(endsMs = now - 1, myBooking = "booked")).let { assertNull(it.kind); assertEquals("This event has ended.", it.note) }
        // booked: cancel, with the join link when there is one.
        a(open.copy(myBooking = "booked", spotsLeft = 0, joinUrl = "https://zoom.us/j/1")).let {
            assertEquals(BookingKind.Cancel, it.kind); assertEquals("Cancel my booking", it.label); assertEquals("https://zoom.us/j/1", it.joinUrl)
        }
        // an older hub says only rsvp: true.
        assertEquals(BookingKind.Cancel, a(open.copy(rsvp = true)).kind)
        // waiting: leave, and the place in the queue.
        a(open.copy(myBooking = "waiting", waitingPosition = 2, spotsLeft = 0)).let {
            assertEquals(BookingKind.LeaveWaitlist, it.kind); assertEquals("Leave the waiting list", it.label); assertTrue(it.note.startsWith("You are number 2 on the waiting list"))
        }
        // locked
        a(open.copy(locked = true, membersOnly = true)).let { assertNull(it.kind); assertTrue(it.note.startsWith("Members only")) }
        // closed by the cut-off
        a(open.copy(bookingOpen = false)).let { assertNull(it.kind); assertEquals("Bookings have closed.", it.note) }
        // no limit
        a(open.copy(capacity = null, spotsLeft = null)).let { assertEquals(BookingKind.Coming, it.kind); assertEquals("I'm coming", it.label) }
        // places left
        a(open).let { assertEquals(BookingKind.Book, it.kind); assertEquals("Book a place · 28 left", it.label); assertNull(it.joinUrl) }
        // full: the waiting list, at the next position.
        a(open.copy(spotsLeft = 0, going = 40, waiting = 3)).let {
            assertEquals(BookingKind.JoinWaitlist, it.kind); assertEquals("Join the waiting list · position 4", it.label)
        }
    }

    // ---- links ---------------------------------------------------------------------------------

    @Test
    fun theMapLinkUsesTheAddressAndNeverForOnlineOrLocked() {
        val e = open.copy(location = "Room 4", hub = PlaceRef(3, "Manchester hub", "Manchester", "2 Mill Rd"))
        assertEquals("https://www.google.com/maps/search/?api=1&query=2+Mill+Rd%2C+Manchester", EventCalendar.mapLink(e))
        assertEquals("https://www.google.com/maps/search/?api=1&query=Room+4%2C+Manchester+hub%2C+Manchester", EventCalendar.mapLink(e.copy(hub = e.hub!!.copy(address = ""))))
        assertNull(EventCalendar.mapLink(e.copy(kind = "online")))
        assertNull(EventCalendar.mapLink(e.copy(locked = true)))
        assertNull(EventCalendar.mapLink(open))
    }

    @Test
    fun theFeedLinksAreHttpsAndWebcal() {
        val path = "/v1/calendar/abc_DEF-1.ics"
        assertEquals("https://hub.example.com/v1/calendar/abc_DEF-1.ics", EventCalendar.feedHttps("https://hub.example.com/", path))
        assertEquals("webcal://hub.example.com/v1/calendar/abc_DEF-1.ics", EventCalendar.feedWebcal("https://hub.example.com", path))
        assertEquals("webcal://10.0.0.2:8780/v1/calendar/abc_DEF-1.ics", EventCalendar.feedWebcal("http://10.0.0.2:8780", path))
    }

    // ---- repeats ---------------------------------------------------------------------------

    @Test
    fun weeklyRepeatsKeepTheLocalTimeAcrossTheClockChange() {
        // 18:30 in London on Sunday 18 October 2026 (summer time); the clocks go back on the 25th.
        val first = at(2026, 10, 18, zone = london)
        val starts = EventCalendar.repeatStarts(first, Repeat.Weekly, 3, london)
        assertEquals(2, starts.size)
        for (s in starts) assertEquals(LocalTime.of(18, 30), java.time.Instant.ofEpochMilli(s).atZone(london).toLocalTime())
        assertEquals(7 * 24 * hour + hour, starts[0] - first)
        assertEquals(emptyList<Long>(), EventCalendar.repeatStarts(first, Repeat.None, 5, london))
        assertEquals(51, EventCalendar.repeatStarts(first, Repeat.Weekly, 99, london).size)
    }

    @Test
    fun monthlyRepeatsSkipMonthsWithoutThatDate() {
        val first = at(2027, 1, 31, zone = london)
        val days = EventCalendar.repeatStarts(first, Repeat.Monthly, 4, london).map { java.time.Instant.ofEpochMilli(it).atZone(london).toLocalDate() }
        assertEquals(listOf(LocalDate.of(2027, 3, 31), LocalDate.of(2027, 5, 31), LocalDate.of(2027, 7, 31)), days)
    }

    // ---- the staff form -----------------------------------------------------------------------

    @Test
    fun theFormReadsWhatStaffTypedOrSaysWhatToFix() {
        val base = EventFormInput(title = "Gold evening", date = "2026-10-18", start = "18:30", end = "21:00", capacity = "40", cutoffHours = "24")
        val (d, why) = EventCalendar.draft(base, london)
        assertNull(why)
        d!!
        assertEquals(at(2026, 10, 18, zone = london), d.startsMs)
        assertEquals(d.startsMs + 150 * 60_000L, d.endsMs)
        assertEquals(40, d.capacity)
        assertEquals(1440, d.cutoffMin)
        assertEquals(Repeat.None, d.repeat)
        // Past midnight: the next day.
        assertEquals(d.startsMs + 6 * hour, EventCalendar.draft(base.copy(end = "00:30"), london).first!!.endsMs)
        assertNull(EventCalendar.draft(base.copy(capacity = ""), london).first!!.capacity)
        assertEquals("Give the event a title.", EventCalendar.draft(base.copy(title = " "), london).second)
        assertTrue(EventCalendar.draft(base.copy(date = "18/10/2026"), london).second!!.startsWith("Write the date"))
        assertTrue(EventCalendar.draft(base.copy(start = "25:00"), london).second!!.startsWith("Write the start"))
        assertTrue(EventCalendar.draft(base.copy(capacity = "0"), london).second!!.startsWith("Places"))
        assertTrue(EventCalendar.draft(base.copy(online = true, joinUrl = "http://x"), london).second!!.contains("join link"))
        val online = EventCalendar.draft(base.copy(online = true, joinUrl = "https://zoom.us/j/1", location = "Room", hubId = 3), london).first!!
        assertEquals("" to null, online.location to online.hubId)
        val series = EventCalendar.draft(base.copy(repeat = Repeat.Weekly, repeatCount = "4"), london).first!!
        assertEquals(3, series.repeatStarts.size)
        assertTrue(EventCalendar.draft(base.copy(repeat = Repeat.Weekly, repeatCount = "1"), london).second!!.startsWith("Say how many"))
    }

    @Test
    fun theBodiesAreWhatTheHubTakes() {
        val d = EventDraft(title = " Gold ", description = "", online = false, location = "Room 4", hubId = 3, joinUrl = "https://ignored",
            startsMs = 1_000, endsMs = 2_000, capacity = null, cutoffMin = 60, membersOnly = true,
            repeat = Repeat.Weekly, repeatCount = 3, repeatStarts = listOf(5_000, 9_000))
        val made = EventBodies.create(d)
        assertEquals("Gold", made["title"]!!.jsonPrimitive.content)
        assertEquals("in_person", made["kind"]!!.jsonPrimitive.content)
        assertEquals("", made["join_url"]!!.jsonPrimitive.content)
        assertEquals("null", made["capacity"].toString())
        assertEquals(3L, made["hub_id"]!!.jsonPrimitive.long)
        val repeat = made["repeat"]!!.jsonObject
        assertEquals("week", repeat["every"]!!.jsonPrimitive.content)
        assertEquals(listOf(5_000L, 9_000L), repeat["starts_ms"]!!.jsonArray.map { it.jsonPrimitive.long })
        assertFalse("no repeat when it does not repeat", EventBodies.create(d.copy(repeat = Repeat.None)).containsKey("repeat"))
        val online = EventBodies.create(d.copy(online = true))
        assertEquals("null", online["hub_id"].toString())
        assertEquals("https://ignored", online["join_url"]!!.jsonPrimitive.content)
        val series = EventBodies.patch(d, series = true)
        assertFalse(series.containsKey("starts_ms"))
        assertEquals("true", series["series"].toString())
        assertTrue(EventBodies.patch(d, series = false).containsKey("starts_ms"))
        assertFalse(EventBodies.patch(d, series = false).containsKey("repeat"))
    }

    // ---- what the hub sends ------------------------------------------------------------------

    @Test
    fun theNewFieldsAreReadAndAnOlderHubStillWorks() {
        val e = HubJson.decodeFromString(BrandMeetup.serializer(), """
            {"id":9,"title":"Tour","kind":"online","location":"","hub":{"id":3,"name":"M","city":"Manchester","address":"2 Mill Rd"},
             "starts_ms":1,"ends_ms":2,"capacity":40,"going":40,"spots_left":0,"waiting":3,"members_only":false,"locked":false,
             "status":"scheduled","rsvp":false,"my_booking":"waiting","waiting_position":2,"attended":false,"join_url":null,
             "cutoff_min":60,"booking_closes_ms":0,"booking_open":true,"series_id":7,"repeat_every":"week","updated_ms":5}
        """.trimIndent())
        assertEquals("online", e.kind)
        assertEquals(3, e.waiting)
        assertEquals("waiting", e.myBooking)
        assertEquals(2, e.waitingPosition)
        assertEquals(60, e.cutoffMin)
        assertEquals(7L, e.seriesId)
        assertEquals("week", e.repeatEvery)
        assertEquals("2 Mill Rd", e.hub!!.address)
        val old = HubJson.decodeFromString(BrandMeetup.serializer(), """{"id":1,"capacity":null,"going":2,"rsvp":true}""")
        assertEquals("in_person", old.kind)
        assertTrue(old.bookingOpen)
        assertNull(old.myBooking)
        val list = HubJson.decodeFromString(AttendeeList.serializer(),
            """{"going":[{"id":4,"name":"A"}],"attendees":[{"user_id":4,"name":"A","state":"booked","position":null,"joined_ms":1,"attended":true},
                {"user_id":5,"name":"B","state":"waiting","position":1,"joined_ms":2,"attended":false}],"booked":1,"waiting":1,"attended":1}""")
        assertEquals(listOf("booked", "waiting"), list.attendees.map { it.state })
        assertEquals(1, list.attendees[1].position)
        assertEquals(CalendarFeed(true, 9, "/v1/calendar/t.ics"), HubJson.decodeFromString(CalendarFeed.serializer(), """{"active":true,"created_ms":9,"path":"/v1/calendar/t.ics"}"""))
    }

    @Test
    fun eventFramesAreReadFromTheStream() {
        val f = HubFrame.parse("""{"type":"event_reminder","event_id":9,"title":"Tour","starts_ms":100,"lead_min":60}""")
        assertEquals(HubFrame.EventNotice("event_reminder", 9, "Tour", "", 100, 60), f)
        val m = HubFrame.parse("""{"type":"event_message","event_id":9,"title":"Tour","text":"Bring ID"}""") as HubFrame.EventNotice
        assertEquals("Bring ID", m.text)
        assertNull(m.leadMin)
        assertTrue(HubFrame.parse("""{"type":"event_booking"}""") is HubFrame.Other)
    }
}
