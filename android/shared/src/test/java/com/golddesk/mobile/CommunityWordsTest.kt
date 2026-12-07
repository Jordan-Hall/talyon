package com.golddesk.mobile

import com.golddesk.mobile.hub.BrandMeetup
import com.golddesk.mobile.hub.HubError
import com.golddesk.mobile.hub.HubMe
import com.golddesk.mobile.hub.HubSwitches
import com.golddesk.mobile.hub.HubTenant
import com.golddesk.mobile.hub.HubUser
import com.golddesk.mobile.hub.JournalSummary
import com.golddesk.mobile.hub.PlaceRef
import com.golddesk.mobile.ui.ClockSkew
import com.golddesk.mobile.ui.CommunityWords
import com.golddesk.mobile.ui.HomeWords
import com.golddesk.mobile.ui.Sections
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CommunityWordsTest {
    private fun me(s: HubSwitches) = HubMe(HubUser(id = 1), HubTenant(id = "b", name = "B", switches = s))

    // ---- switch gating ----------------------------------------------------------------

    @Test
    fun eachSectionShowsOnlyWhenItsOwnSwitchIsOn() {
        assertEquals(Sections.OFF, Sections.of(null))
        assertEquals(Sections.OFF, Sections.of(HubMe(HubUser(id = 1), tenant = null)))
        assertFalse(Sections.of(me(HubSwitches(providersCanShare = true, copyMarkup = true))).any)
        val some = Sections.of(me(HubSwitches(journal = true, hubsAndEvents = true)))
        assertTrue(some.journal); assertTrue(some.events)
        assertFalse(some.liveCalls); assertFalse(some.traders)
        val all = Sections.of(me(HubSwitches(journal = true, liveCalls = true, hubsAndEvents = true, traderProfiles = true)))
        assertEquals(Sections(true, true, true, true), all)
    }

    @Test
    fun switchesTheHubAddsLaterStillDecode() {
        val text = """{"user":{"id":3,"provider":true},"tenant":{"id":"b","name":"B","switches":{"journal":true,"live_calls":false,"hubs_and_events":true,"trader_profiles":true,"something_new":true}}}"""
        val parsed = com.golddesk.mobile.hub.HubJson.decodeFromString(HubMe.serializer(), text)
        assertEquals(Sections(journal = true, liveCalls = false, events = true, traders = true), Sections.of(parsed))
        assertTrue(parsed.user.provider)
    }

    // ---- summary formatting -------------------------------------------------------------

    private val summary = JournalSummary(
        currencies = listOf("GBP"), trades = 3, wins = 2, losses = 1, breakeven = 0, winRate = 2.0 / 3, net = 30.0, profitFactor = 2.5,
    )

    @Test
    fun theJournalNetCarriesSignArrowAndCurrencyAndTheWinRateIsAPercentage() {
        assertEquals("▲ +£30.00", CommunityWords.net(summary))
        assertEquals("▼ −20.00", CommunityWords.net(summary.copy(net = -20.0, currencies = listOf("GBP", "USD"))))
        assertEquals("£0.00", CommunityWords.net(summary.copy(net = 0.0)))
        assertEquals("67%", CommunityWords.winRate(summary.winRate))
        assertEquals("—", CommunityWords.winRate(null))
        assertEquals("2 wins · 1 loss", CommunityWords.record(summary))
        assertEquals("1 win · 0 losses · 2 breakeven", CommunityWords.record(summary.copy(wins = 1, losses = 0, breakeven = 2)))
        assertEquals("3 closed trades · 2 wins · 1 loss", CommunityWords.homeLine(summary))
        assertTrue(CommunityWords.homeLine(JournalSummary()).startsWith("No closed trades yet"))
        assertEquals("2.50", CommunityWords.profitFactor(2.5))
        assertEquals("—", CommunityWords.profitFactor(null))
        assertEquals("−0.20 R", CommunityWords.rMultiple(-0.2))
    }

    @Test
    fun resultsAndMindsetAreWordsNotColours() {
        assertEquals("✓ Win", CommunityWords.result("win"))
        assertEquals("✕ Loss", CommunityWords.result("loss"))
        assertEquals("– Breakeven", CommunityWords.result("breakeven"))
        assertEquals("No result", CommunityWords.result(""))
        assertEquals("4 of 5", CommunityWords.mindset(4))
        assertEquals("—", CommunityWords.mindset(null as Int?))
        assertEquals("3.5 of 5", CommunityWords.mindset(3.5))
    }

    @Test
    fun typedTagsAreTrimmedDeduplicatedAndCapped() {
        assertEquals(listOf("London", "a+"), CommunityWords.words(" London, a+ ,, london, A+ ", 20))
        assertEquals(2, CommunityWords.words("a,b,c", 2).size)
        assertEquals(1.5, CommunityWords.number(" 1,5 ")!!, 0.0)
        assertNull(CommunityWords.number("abc"))
        assertNull(CommunityWords.number(""))
        assertEquals(60, CommunityWords.tzMinutes(3_600_000))
        assertEquals(-840, CommunityWords.tzMinutes(-20 * 3_600_000))
    }

    // ---- countdown with skew ------------------------------------------------------------

    @Test
    fun theCountdownRunsOnTheHubsClockNotThePhones() {
        // The phone is two minutes slow: the hub says 12:00:00 when the phone says 11:58:00.
        val hubNow = 1_790_000_000_000L
        val skew = ClockSkew.of(serverNowMs = hubNow, localAtReceiptMs = hubNow - 120_000)
        val starts = hubNow + 60_000
        // One second later on the phone, the call is 59 s away, not 2 min 59 s.
        val phoneLater = hubNow - 120_000 + 1_000
        assertEquals(59_000, skew.msLeft(starts, phoneLater))
        assertEquals("Starts in 00:00:59", HomeWords.countdown(skew.msLeft(starts, phoneLater), 3_600_000))
        // Without the skew the phone would still be counting.
        assertEquals("Starts in 00:02:59", HomeWords.countdown(ClockSkew.NONE.msLeft(starts, phoneLater), 3_600_000))
        // At the start by the hub's clock it is live, though the phone reads two minutes before.
        assertEquals("Live now", HomeWords.countdown(skew.msLeft(starts, starts - 120_000), 3_600_000))
        assertEquals(ClockSkew.NONE, ClockSkew.of(0, 123))
    }

    @Test
    fun aCallsStateSaysCancelledOrEndedBeforeAnyCountdown() {
        assertEquals("Cancelled", CommunityWords.callState("cancelled", 60_000, 3_600_000))
        assertEquals("Ended", CommunityWords.callState("ended", 60_000, 3_600_000))
        assertEquals("Starts in 2 d 0 h", CommunityWords.callState("scheduled", 48 * 3_600_000L, 3_600_000))
    }

    @Test
    fun remindersSayWhatStartsAndWhen() {
        assertEquals("Gold weekly starts in 15 minutes", CommunityWords.reminder("Gold weekly", 15))
        assertEquals("Gold weekly starts in 24 hours", CommunityWords.reminder("Gold weekly", 1440))
        assertEquals("The live call starts in 1 hour", CommunityWords.reminder("", 60))
        assertEquals(15, CommunityWords.minutesUntil(1_000_000 + 15 * 60_000 - 10_000, 1_000_000))
    }

    @Test
    fun aLiveCallPushIsReadAndASignalPushIsLeftForTheCatchUp() {
        val live = CommunityWords.livePush("""{"event_id":3,"channel_id":0,"kind":"live_call","title":"Live call in 15 min","body":"Gold weekly"}""".toByteArray())
        assertEquals(3L, live!!.id)
        assertEquals("Gold weekly", live.body)
        assertNull(CommunityWords.livePush("""{"event_id":3,"channel_id":-5,"kind":"call","title":"VIP","body":"BUY"}""".toByteArray()))
        assertNull(CommunityWords.livePush("not json".toByteArray()))
    }

    // ---- RSVP -----------------------------------------------------------------------------

    private val now = 1_790_000_000_000L
    private val event = BrandMeetup(
        id = 9, title = "UK tour: Manchester", location = "Room 4", hub = PlaceRef(3, "Manchester", "Manchester"),
        startsMs = now + 86_400_000, endsMs = now + 90_000_000, capacity = 40, going = 12, spotsLeft = 28,
    )

    @Test
    fun theHubsRefusalsAreSaidPlainly() {
        assertTrue(CommunityWords.rsvpError(HubError(403, "this event is full"), "B").contains("waiting list"))
        assertEquals("This event is for members only.", CommunityWords.rsvpError(HubError(403, "this event is for members only"), "B"))
        assertTrue(CommunityWords.rsvpError(HubError(400, "bookings for this event have closed"), "B").contains("closed"))
        assertEquals("Cannot reach B. Check your connection and try again.", CommunityWords.rsvpError(HubError(0, "x"), "B"))
    }

    @Test
    fun eventPushesAreReadAndOtherKindsAreNot() {
        val p = CommunityWords.eventPush("""{"kind":"event_booking","event_id":9,"title":"You have a place","body":"UK tour"}""".toByteArray())
        assertEquals(com.golddesk.mobile.ui.EventPush("event_booking", 9, "You have a place", "UK tour"), p)
        assertNull(CommunityWords.eventPush("""{"kind":"live_call","event_id":9}""".toByteArray()))
        assertNull(CommunityWords.eventPush("""{"kind":"event_message"}""".toByteArray()))
        assertEquals("A place opened up: you're booked for UK tour.", CommunityWords.eventLine("event_booking", "UK tour", "", null))
        assertEquals("UK tour starts in 1 hour.", CommunityWords.eventLine("event_reminder", "UK tour", "", 60))
        assertEquals("UK tour starts in 15 minutes.", CommunityWords.eventLine("event_reminder", "UK tour", "", 15))
        assertEquals("UK tour starts in 15 minutes.", CommunityWords.eventLine("event_reminder", "UK tour", "", null))
        assertEquals("UK tour: Bring ID", CommunityWords.eventLine("event_message", "UK tour", "Bring ID", null))
        assertEquals("UK tour has been cancelled.", CommunityWords.eventLine("event_cancelled", "UK tour", "", null))
    }

    @Test
    fun anEventSaysWhereAndHowFull() {
        assertEquals("Online", CommunityWords.place(event.copy(kind = "online")))
        assertEquals("40 going · full · 3 waiting", CommunityWords.spaces(event.copy(going = 40, spotsLeft = 0, waiting = 3)))
        assertEquals("Room 4 · Manchester", CommunityWords.place(event))
        assertEquals("Place shown to members", CommunityWords.place(event.copy(location = "", hub = null, locked = true)))
        assertEquals("12 going · 28 places left", CommunityWords.spaces(event))
        assertEquals("40 going · full", CommunityWords.spaces(event.copy(going = 40, spotsLeft = 0)))
        assertEquals("3 going", CommunityWords.spaces(event.copy(going = 3, capacity = null, spotsLeft = null)))
    }
}
