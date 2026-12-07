package com.golddesk.mobile.hub

import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

// The member sections of the brand's hub: journal, live calls, hubs and
// events, traders (docs/HUB.md, "Journal, live calls, hubs and events,
// traders"). Each is behind its own brand switch; while it is off every
// route answers 404, which the screens read as "not on at this brand".

// ---- journal --------------------------------------------------------------------

@Serializable
data class JournalImage(
    val id: Long,
    @SerialName("content_type") val contentType: String = "",
    val size: Long = 0,
    val url: String = "",
    @SerialName("created_ms") val createdMs: Long = 0,
)

@Serializable
data class JournalEntry(
    val id: Long,
    /** `trade` (synced from an account) or `manual`. */
    val source: String = "manual",
    val account: Long? = null,
    val ticket: Long? = null,
    val symbol: String = "",
    val side: String = "buy",
    val lots: Double = 0.0,
    @SerialName("open_price") val openPrice: Double? = null,
    @SerialName("close_price") val closePrice: Double? = null,
    @SerialName("stop_loss") val stopLoss: Double? = null,
    @SerialName("take_profit") val takeProfit: Double? = null,
    @SerialName("opened_ms") val openedMs: Long = 0,
    @SerialName("closed_ms") val closedMs: Long? = null,
    val profit: Double? = null,
    val comment: String = "",
    val origin: String = "",
    val setup: String = "",
    /** win, loss, breakeven, open, or blank. */
    val result: String = "",
    @SerialName("result_set") val resultSet: Boolean = false,
    val r: Double? = null,
    @SerialName("mindset_before") val mindsetBefore: Int? = null,
    @SerialName("mindset_after") val mindsetAfter: Int? = null,
    val emotions: List<String> = emptyList(),
    val notes: String = "",
    val tags: List<String> = emptyList(),
    val images: List<JournalImage> = emptyList(),
    /** The opening order's comment, when the phone sent it. */
    @SerialName("open_comment") val openComment: String = "",
    /** The trade's deals, oldest first: only on one entry read by id, and empty from a hub or app from before. */
    val deals: List<JournalDeal> = emptyList(),
    @SerialName("created_ms") val createdMs: Long = 0,
    @SerialName("updated_ms") val updatedMs: Long = 0,
) {
    val manual: Boolean get() = source == "manual"
}

@Serializable
data class JournalCursor(@SerialName("before_ms") val beforeMs: Long, @SerialName("before_id") val beforeId: Long)

@Serializable
data class JournalPage(val entries: List<JournalEntry> = emptyList(), val next: JournalCursor? = null)

@Serializable
data class JournalGroup(
    val setup: String? = null,
    val tag: String? = null,
    val day: String? = null,
    val trades: Int = 0,
    val wins: Int = 0,
    val losses: Int = 0,
    val net: Double = 0.0,
    @SerialName("win_rate") val winRate: Double? = null,
) {
    val label: String get() = setup ?: tag ?: day ?: ""
}

@Serializable
data class EquityPoint(val t: Long, val balance: Double, @SerialName("entry_id") val entryId: Long = 0)

@Serializable
data class Mindset(val before: Double? = null, val after: Double? = null)

@Serializable
data class JournalSummary(
    val account: Long? = null,
    val currencies: List<String> = emptyList(),
    @SerialName("starting_balance") val startingBalance: Double? = null,
    val balance: Double? = null,
    val trades: Int = 0,
    val open: Int = 0,
    val wins: Int = 0,
    val losses: Int = 0,
    val breakeven: Int = 0,
    @SerialName("win_rate") val winRate: Double? = null,
    val net: Double = 0.0,
    @SerialName("gross_win") val grossWin: Double = 0.0,
    @SerialName("gross_loss") val grossLoss: Double = 0.0,
    @SerialName("profit_factor") val profitFactor: Double? = null,
    @SerialName("average_win") val averageWin: Double? = null,
    @SerialName("average_loss") val averageLoss: Double? = null,
    val best: Double? = null,
    val worst: Double? = null,
    @SerialName("average_r") val averageR: Double? = null,
    @SerialName("r_trades") val rTrades: Int = 0,
    val mindset: Mindset = Mindset(),
    @SerialName("by_setup") val bySetup: List<JournalGroup> = emptyList(),
    @SerialName("by_tag") val byTag: List<JournalGroup> = emptyList(),
    @SerialName("by_day") val byDay: List<JournalGroup> = emptyList(),
    val equity: List<EquityPoint> = emptyList(),
)

@Serializable
data class JournalAccount(
    val account: Long,
    @SerialName("starting_balance") val startingBalance: Double = 0.0,
    val currency: String = "",
    @SerialName("updated_ms") val updatedMs: Long = 0,
)

@Serializable
data class Person(val id: Long, val name: String = "")

@Serializable
data class JournalShares(
    @SerialName("shared_with") val sharedWith: List<Person> = emptyList(),
    @SerialName("shared_to_me") val sharedToMe: List<Person> = emptyList(),
)

@Serializable
data class SharedJournal(
    val owner: Person,
    val accounts: List<JournalAccount> = emptyList(),
    val entries: List<JournalEntry> = emptyList(),
    val summary: JournalSummary = JournalSummary(),
)

/** One closed trade from the phone's ledger, as `POST /v1/me/journal/sync` takes it. */
@Serializable
data class SyncTrade(
    val ticket: Long,
    val symbol: String,
    val side: String,
    val lots: Double,
    @SerialName("open_price") val openPrice: Double? = null,
    @SerialName("close_price") val closePrice: Double? = null,
    @SerialName("opened_ms") val openedMs: Long,
    @SerialName("closed_ms") val closedMs: Long? = null,
    val profit: Double? = null,
    val comment: String = "",
    val origin: String = "",
    /** The position's deals, for trade replay. Null is left out, and the hub keeps what it has. */
    val deals: List<SyncDeal>? = null,
    /** The opening order's comment (a channel's name and message id, say). */
    @SerialName("open_comment") val openComment: String? = null,
    /** The last stop and target the phone saw on the position; null leaves what the hub has. */
    @SerialName("stop_loss") val stopLoss: Double? = null,
    @SerialName("take_profit") val takeProfit: Double? = null,
)

/** One deal of a synced trade: `in`, `partial` (a part closed) or `out` (the rest closed). */
@Serializable
data class SyncDeal(
    @SerialName("time_ms") val timeMs: Long,
    val volume: Double,
    val price: Double,
    val type: String,
    val comment: String = "",
)

/** A deal of a journal entry, as the hub returns it on the entry itself. */
@Serializable
data class JournalDeal(
    @SerialName("time_ms") val timeMs: Long = 0,
    val volume: Double = 0.0,
    val price: Double = 0.0,
    /** in, partial or out. */
    val type: String = "",
    val comment: String = "",
)

@Serializable
data class SyncResult(val created: Int = 0, val updated: Int = 0, val unchanged: Int = 0)

/**
 * What a member writes about a trade. On a synced trade only these go up:
 * its numbers change only by sync, and the hub refuses a PATCH of them.
 */
data class JournalNotes(
    val setup: String,
    val result: String,
    val mindsetBefore: Int?,
    val mindsetAfter: Int?,
    val emotions: List<String>,
    val notes: String,
    val tags: List<String>,
)

/** A trade logged by hand, or a manual entry's numbers. */
data class ManualTrade(
    val symbol: String,
    val side: String,
    val openedMs: Long,
    val account: Long? = null,
    val lots: Double? = null,
    val openPrice: Double? = null,
    val closePrice: Double? = null,
    val stopLoss: Double? = null,
    val takeProfit: Double? = null,
    val closedMs: Long? = null,
    val profit: Double? = null,
)

// ---- live calls ------------------------------------------------------------------

@Serializable
data class LiveCall(
    val id: Long,
    val title: String = "",
    val description: String = "",
    val educator: Person? = null,
    @SerialName("starts_ms") val startsMs: Long = 0,
    @SerialName("duration_min") val durationMin: Int = 60,
    @SerialName("ends_ms") val endsMs: Long = 0,
    @SerialName("members_only") val membersOnly: Boolean = false,
    /** scheduled, live, ended, cancelled. */
    val status: String = "scheduled",
    val entitled: Boolean = false,
    @SerialName("join_url") val joinUrl: String? = null,
    @SerialName("recording_url") val recordingUrl: String? = null,
    @SerialName("updated_ms") val updatedMs: Long = 0,
)

@Serializable
data class LiveNext(
    val session: LiveCall? = null,
    val alerts: Boolean = false,
    @SerialName("now_ms") val nowMs: Long = 0,
)

@Serializable
data class LiveAlerts(val on: Boolean = false, @SerialName("leads_min") val leadsMin: List<Int> = emptyList())

// ---- hubs and events -----------------------------------------------------------

@Serializable
data class HubPlace(
    val id: Long,
    val name: String = "",
    val city: String = "",
    val address: String = "",
    val description: String = "",
    @SerialName("members_only") val membersOnly: Boolean = false,
    val locked: Boolean = false,
    val upcoming: Int = 0,
)

@Serializable
data class PlaceRef(
    val id: Long,
    val name: String = "",
    val city: String = "",
    /** The hub's street address; blank when held back from non-members. */
    val address: String = "",
)

@Serializable
data class BrandMeetup(
    val id: Long,
    val title: String = "",
    val description: String = "",
    val location: String = "",
    val hub: PlaceRef? = null,
    @SerialName("starts_ms") val startsMs: Long = 0,
    @SerialName("ends_ms") val endsMs: Long = 0,
    val capacity: Int? = null,
    val going: Int = 0,
    @SerialName("spots_left") val spotsLeft: Int? = null,
    @SerialName("members_only") val membersOnly: Boolean = false,
    val locked: Boolean = false,
    val status: String = "scheduled",
    /** I am booked (kept for older hubs; [myBooking] says booked or waiting). */
    val rsvp: Boolean = false,
    /** in_person or online. */
    val kind: String = "in_person",
    /** People on the waiting list. */
    val waiting: Int = 0,
    /** booked, waiting, or null when I have no booking. */
    @SerialName("my_booking") val myBooking: String? = null,
    /** 1-based, while [myBooking] is waiting. */
    @SerialName("waiting_position") val waitingPosition: Int? = null,
    val attended: Boolean = false,
    /** The online link: only once I am booked. */
    @SerialName("join_url") val joinUrl: String? = null,
    @SerialName("cutoff_min") val cutoffMin: Int? = null,
    @SerialName("booking_closes_ms") val bookingClosesMs: Long? = null,
    /** Open for bookings now; an older hub leaves it out, and then it is taken as open. */
    @SerialName("booking_open") val bookingOpen: Boolean = true,
    @SerialName("series_id") val seriesId: Long? = null,
    /** week, month, or null. */
    @SerialName("repeat_every") val repeatEvery: String? = null,
    @SerialName("updated_ms") val updatedMs: Long = 0,
)

/** `GET /v1/me/calendar-feed`; [path] only on the answer that made the link. */
@Serializable
data class CalendarFeed(
    val active: Boolean = false,
    @SerialName("created_ms") val createdMs: Long? = null,
    val path: String? = null,
)

/** One person on a staff attendee list. */
@Serializable
data class Attendee(
    @SerialName("user_id") val userId: Long,
    val name: String = "",
    /** booked or waiting. */
    val state: String = "booked",
    val position: Int? = null,
    @SerialName("joined_ms") val joinedMs: Long = 0,
    val attended: Boolean = false,
)

@Serializable
data class AttendeeList(
    val attendees: List<Attendee> = emptyList(),
    val booked: Int = 0,
    val waiting: Int = 0,
    val attended: Int = 0,
)

/** What a staff message reached. */
@Serializable
data class MessageResult(val recipients: Int = 0, val streamed: Int = 0, val pushed: Int = 0)

/** An event as staff see it (`/v1/admin/events`): the join link and its own flags included. */
@Serializable
data class StaffEvent(
    val id: Long,
    val title: String = "",
    val description: String = "",
    val location: String = "",
    val hub: PlaceRef? = null,
    @SerialName("starts_ms") val startsMs: Long = 0,
    @SerialName("ends_ms") val endsMs: Long = 0,
    val capacity: Int? = null,
    val going: Int = 0,
    val waiting: Int = 0,
    @SerialName("members_only") val membersOnly: Boolean = false,
    @SerialName("effective_members_only") val effectiveMembersOnly: Boolean = false,
    val status: String = "scheduled",
    val kind: String = "in_person",
    @SerialName("join_url") val joinUrl: String = "",
    @SerialName("cutoff_min") val cutoffMin: Int? = null,
    @SerialName("series_id") val seriesId: Long? = null,
    @SerialName("repeat_every") val repeatEvery: String? = null,
)

@Serializable
data class StaffEventList(val events: List<StaffEvent> = emptyList(), val enabled: Boolean = false)

@Serializable
data class StaffHubList(val hubs: List<HubPlace> = emptyList(), val enabled: Boolean = false)

/**
 * The staff event form. [repeatStarts] are the later occurrences' starts,
 * worked out on the phone in its own time zone (EventCalendar.repeatStarts).
 */
data class EventDraft(
    val title: String,
    val description: String,
    val online: Boolean,
    val location: String,
    val hubId: Long?,
    val joinUrl: String,
    val startsMs: Long,
    val endsMs: Long,
    val capacity: Int?,
    val cutoffMin: Int?,
    val membersOnly: Boolean,
    val repeat: Repeat = Repeat.None,
    val repeatCount: Int = 1,
    val repeatStarts: List<Long> = emptyList(),
)

@Serializable
data class HubList(val hubs: List<HubPlace> = emptyList(), val member: Boolean = false)

@Serializable
data class MeetupList(val events: List<BrandMeetup> = emptyList(), val member: Boolean = false)

@Serializable
data class HubWithEvents(val hub: HubPlace, val events: List<BrandMeetup> = emptyList())

@Serializable
data class NextMeetup(val event: BrandMeetup? = null, @SerialName("now_ms") val nowMs: Long = 0)

// ---- traders ---------------------------------------------------------------------

@Serializable
data class LearningItem(
    /** course, lesson, link or note. */
    val kind: String = "note",
    val title: String = "",
    val url: String = "",
    @SerialName("course_id") val courseId: String = "",
    val note: String = "",
)

@Serializable
data class Trader(
    val id: Long,
    val name: String = "",
    val headline: String = "",
    val specialities: List<String> = emptyList(),
    @SerialName("avatar_url") val avatarUrl: String? = null,
    val followers: Int = 0,
    val following: Boolean = false,
    val bio: String = "",
    @SerialName("learning_notes") val learningNotes: String = "",
    val path: List<LearningItem> = emptyList(),
    @SerialName("updated_ms") val updatedMs: Long = 0,
    /** On my own profile: whether members see it yet. */
    val listed: Boolean = true,
)

/** A provider's own profile edit; every field is sent (the path is replaced whole). */
data class TraderEdit(
    val headline: String,
    val bio: String,
    val specialities: List<String>,
    val learningNotes: String,
    val path: List<LearningItem>,
)

// ---- the calls -----------------------------------------------------------------

/**
 * The member routes of the four sections, over [client]'s signed-in session.
 * Bodies are built field by field: the hub refuses a field it does not know,
 * and a `null` must reach it to clear a mindset.
 */
class Community(private val client: HubClient) {
    private fun <T> field(s: KSerializer<T>, text: String, key: String): T =
        HubJson.decodeFromJsonElement(s, HubJson.parseToJsonElement(text).jsonObject[key] ?: throw HubError(0, "the server's answer had no $key"))

    private fun <T> whole(s: KSerializer<T>, text: String): T = HubJson.decodeFromString(s, text)

    private fun seg(v: String) = java.net.URLEncoder.encode(v, "UTF-8")

    private fun query(vararg pairs: Pair<String, Any?>): String =
        pairs.filter { it.second != null && it.second.toString().isNotEmpty() }
            .joinToString("&") { "${it.first}=${seg(it.second.toString())}" }
            .let { if (it.isEmpty()) "" else "?$it" }

    // journal

    suspend fun journal(
        account: Long? = null, tag: String? = null, setup: String? = null, source: String? = null,
        before: JournalCursor? = null, limit: Int = 50, by: String? = null,
    ): JournalPage = whole(JournalPage.serializer(), client.send("/v1/me/journal" + query(
        "account" to account, "tag" to tag, "setup" to setup, "source" to source, "by" to by,
        "before_ms" to before?.beforeMs, "before_id" to before?.beforeId, "limit" to limit,
    )))

    suspend fun summary(account: Long? = null, tzMinutes: Int = 0): JournalSummary =
        field(JournalSummary.serializer(), client.send("/v1/me/journal/summary" + query("account" to account, "tz" to tzMinutes)), "summary")

    suspend fun entry(id: Long): JournalEntry = field(JournalEntry.serializer(), client.send("/v1/me/journal/$id"), "entry")

    suspend fun logTrade(t: ManualTrade, notes: JournalNotes): JournalEntry =
        field(JournalEntry.serializer(), client.send("/v1/me/journal", "POST", JournalBodies.logTrade(t, notes),refreshOn401=false), "entry")

    suspend fun saveNotes(entry: JournalEntry, notes: JournalNotes, numbers: ManualTrade? = null): JournalEntry =
        field(JournalEntry.serializer(), client.send("/v1/me/journal/${entry.id}", "PATCH", JournalBodies.patch(entry, notes, numbers),refreshOn401=false), "entry")

    suspend fun deleteEntry(id: Long) { client.send("/v1/me/journal/$id", "DELETE",refreshOn401=false) }

    suspend fun addImage(entryId: Long, bytes: ByteArray, contentType: String): JournalImage =
        field(JournalImage.serializer(), client.sendBytes("/v1/me/journal/$entryId/images", "POST", bytes, contentType,refreshOn401=false), "image")

    suspend fun removeImage(imageId: Long) { client.send("/v1/me/journal/images/$imageId", "DELETE",refreshOn401=false) }

    suspend fun image(url: String): ByteArray = client.image(url)

    suspend fun accounts(): List<JournalAccount> =
        field(ListSerializer(JournalAccount.serializer()), client.send("/v1/me/journal/accounts"), "accounts")

    suspend fun setBalance(account: Long, startingBalance: Double, currency: String) {
        client.send("/v1/me/journal/accounts/$account", "PUT", buildJsonObject {
            put("starting_balance", startingBalance)
            if (currency.isNotBlank()) put("currency", currency.trim().uppercase())
        },refreshOn401=false)
    }

    suspend fun removeBalance(account: Long) { client.send("/v1/me/journal/accounts/$account", "DELETE",refreshOn401=false) }

    suspend fun shares(): JournalShares = whole(JournalShares.serializer(), client.send("/v1/me/journal/shares"))
    suspend fun share(userId: Long) { client.send("/v1/me/journal/shares/$userId", "PUT",refreshOn401=false) }
    suspend fun unshare(userId: Long) { client.send("/v1/me/journal/shares/$userId", "DELETE",refreshOn401=false) }

    suspend fun sharedJournal(owner: Long, tzMinutes: Int = 0): SharedJournal =
        whole(SharedJournal.serializer(), client.send("/v1/journals/$owner" + query("tz" to tzMinutes, "limit" to 100)))

    /** One batch from the phone's ledger; the hub keys it by account and ticket, so a repeat changes nothing. */
    /** The newest signals I received (`GET /v1/signals?before=0`), newest first: to find the one behind a trade. */
    suspend fun recentSignals(limit: Int = 500): List<HubSignal> =
        whole(HubSignalPage.serializer(), client.send("/v1/signals?before=0&limit=${limit.coerceIn(1, 500)}")).events

    suspend fun sync(account: Long, trades: List<SyncTrade>, currency: String = ""): SyncResult =
        whole(SyncResult.serializer(), client.send("/v1/me/journal/sync", "POST", buildJsonObject {
            put("account", account)
            // The account's currency (e.g. USD), for the journal's starting balance.
            if (currency.isNotBlank()) put("currency", currency)
            put("trades", HubJson.encodeToJsonElement(ListSerializer(SyncTrade.serializer()), trades))
        }))

    // live calls

    suspend fun nextCall(): LiveNext = whole(LiveNext.serializer(), client.send("/v1/live-calls/next"))
    suspend fun calls(past: Boolean = false): List<LiveCall> =
        field(ListSerializer(LiveCall.serializer()), client.send("/v1/live-calls" + query("past" to if (past) "true" else null, "limit" to 50)), "sessions")
    suspend fun call(id: Long): LiveCall = field(LiveCall.serializer(), client.send("/v1/live-calls/$id"), "session")
    suspend fun alerts(): LiveAlerts = whole(LiveAlerts.serializer(), client.send("/v1/me/live-alerts"))
    suspend fun setAlerts(on: Boolean): LiveAlerts =
        whole(LiveAlerts.serializer(), client.send("/v1/me/live-alerts", "PUT", buildJsonObject { put("on", on) }))

    // hubs and events

    suspend fun hubs(): HubList = whole(HubList.serializer(), client.send("/v1/hubs"))
    suspend fun hub(id: Long): HubWithEvents = whole(HubWithEvents.serializer(), client.send("/v1/hubs/$id"))
    suspend fun events(past: Boolean = false): MeetupList =
        whole(MeetupList.serializer(), client.send("/v1/events" + query("past" to if (past) "true" else null)))
    suspend fun nextEvent(): NextMeetup = whole(NextMeetup.serializer(), client.send("/v1/events/next"))
    suspend fun event(id: Long): BrandMeetup = field(BrandMeetup.serializer(), client.send("/v1/events/$id"), "event")
    suspend fun myRsvps(): List<BrandMeetup> = field(ListSerializer(BrandMeetup.serializer()), client.send("/v1/me/rsvps"), "events")
    /** The events overlapping `[fromMs, toMs)`, soonest first; [mine] only those I booked or wait for. */
    suspend fun eventsBetween(fromMs: Long, toMs: Long, mine: Boolean = false): List<BrandMeetup> =
        field(ListSerializer(BrandMeetup.serializer()), client.send("/v1/events" + query(
            "from_ms" to fromMs, "to_ms" to toMs, "mine" to if (mine) "true" else null, "limit" to 200,
        )), "events")
    /** Book a place, or say I'm coming; with [waitlist], join the waiting list when it is full. */
    suspend fun rsvp(id: Long, waitlist: Boolean = false): BrandMeetup =
        field(BrandMeetup.serializer(), client.send("/v1/events/$id/rsvp" + query("waitlist" to if (waitlist) "true" else null), "PUT"), "event")
    /** Cancel my booking or leave the waiting list. A hub from before answers only `{rsvp: false}`; then the event is read again. */
    suspend fun cancelRsvp(id: Long): BrandMeetup {
        val text = client.send("/v1/events/$id/rsvp", "DELETE")
        val ev = runCatching { HubJson.parseToJsonElement(text).jsonObject["event"] }.getOrNull()
        return if (ev != null && ev !is JsonNull) HubJson.decodeFromJsonElement(BrandMeetup.serializer(), ev) else event(id)
    }
    /** The event as an .ics file's text. */
    suspend fun eventIcs(id: Long): String = client.send("/v1/events/$id/ics")
    suspend fun calendarFeed(): CalendarFeed = whole(CalendarFeed.serializer(), client.send("/v1/me/calendar-feed"))
    /** A new feed link; the old one stops working. */
    suspend fun newCalendarFeed(): CalendarFeed = whole(CalendarFeed.serializer(), client.send("/v1/me/calendar-feed", "POST"))
    suspend fun revokeCalendarFeed(): CalendarFeed = whole(CalendarFeed.serializer(), client.send("/v1/me/calendar-feed", "DELETE"))

    /** The hub's address, for the feed's full link. */
    val hubBase: String get() = client.base

    // hubs and events: staff (events.manage)

    /** Whether I may run the brand's events (the staff tab shows only then; the hub checks again on every call). */
    suspend fun canManageEvents(): Boolean = "events.manage" in client.capabilities().capabilities

    suspend fun staffEvents(past: Boolean = false): StaffEventList =
        whole(StaffEventList.serializer(), client.send("/v1/admin/events" + query("past" to if (past) "true" else null, "limit" to 200)))
    suspend fun staffHubs(): StaffHubList = whole(StaffHubList.serializer(), client.send("/v1/admin/hubs"))
    suspend fun createEvent(d: EventDraft): StaffEvent =
        field(StaffEvent.serializer(), client.send("/v1/admin/events", "POST", EventBodies.create(d), refreshOn401 = false), "event")
    /** [series]: the details (not the times) go to this and every later occurrence. */
    suspend fun updateEvent(id: Long, d: EventDraft, series: Boolean = false): StaffEvent =
        field(StaffEvent.serializer(), client.send("/v1/admin/events/$id", "PATCH", EventBodies.patch(d, series), refreshOn401 = false), "event")
    suspend fun setEventStatus(id: Long, cancelled: Boolean): StaffEvent =
        field(StaffEvent.serializer(), client.send("/v1/admin/events/$id", "PATCH", buildJsonObject { put("status", if (cancelled) "cancelled" else "scheduled") }, refreshOn401 = false), "event")
    suspend fun deleteEvent(id: Long, series: Boolean = false) {
        client.send("/v1/admin/events/$id" + query("series" to if (series) "true" else null), "DELETE", refreshOn401 = false)
    }
    suspend fun attendees(id: Long): AttendeeList = whole(AttendeeList.serializer(), client.send("/v1/admin/events/$id/rsvps"))
    suspend fun attendeesCsv(id: Long): String = client.send("/v1/admin/events/$id/attendees.csv")
    suspend fun checkIn(id: Long, userId: Long, attended: Boolean) {
        client.send("/v1/admin/events/$id/check-in", "POST", buildJsonObject { put("user_id", userId); put("attended", attended) }, refreshOn401 = false)
    }
    /** [to]: booked, waiting or everyone. */
    suspend fun messageAttendees(id: Long, text: String, to: String): MessageResult =
        whole(MessageResult.serializer(), client.send("/v1/admin/events/$id/message", "POST", buildJsonObject { put("text", text.trim()); put("to", to) }, refreshOn401 = false))

    // traders

    suspend fun traders(): List<Trader> = field(ListSerializer(Trader.serializer()), client.send("/v1/traders"), "traders")
    suspend fun trader(id: Long): Trader = field(Trader.serializer(), client.send("/v1/traders/$id"), "trader")
    suspend fun follow(id: Long) { client.follow(id) }
    suspend fun unfollow(id: Long) { client.unfollow(id) }
    suspend fun myProfile(): Trader = field(Trader.serializer(), client.send("/v1/me/trader-profile"), "profile")
    suspend fun saveProfile(edit: TraderEdit): Trader =
        field(Trader.serializer(), client.send("/v1/me/trader-profile", "PATCH", JournalBodies.profile(edit)), "profile")
    suspend fun setAvatar(bytes: ByteArray, contentType: String) { client.sendBytes("/v1/me/trader-profile/avatar", "PUT", bytes, contentType) }
    suspend fun removeAvatar() { client.send("/v1/me/trader-profile/avatar", "DELETE") }
}

/** The staff event form as the hub takes it; pure so it is tested. */
object EventBodies {
    private fun common(d: EventDraft): Map<String, JsonElement> = linkedMapOf<String, JsonElement>(
        "title" to JsonPrimitive(d.title.trim()),
        "description" to JsonPrimitive(d.description.trim()),
        "kind" to JsonPrimitive(if (d.online) "online" else "in_person"),
        "location" to JsonPrimitive(if (d.online) "" else d.location.trim()),
        "hub_id" to (if (d.online) null else d.hubId)?.let { JsonPrimitive(it) }.orNull(),
        "join_url" to JsonPrimitive(if (d.online) d.joinUrl.trim() else ""),
        "capacity" to d.capacity?.let { JsonPrimitive(it) }.orNull(),
        "cutoff_min" to d.cutoffMin?.let { JsonPrimitive(it) }.orNull(),
        "members_only" to JsonPrimitive(d.membersOnly),
    )

    private fun JsonPrimitive?.orNull(): JsonElement = this ?: JsonNull

    private fun times(d: EventDraft): Map<String, JsonElement> =
        linkedMapOf<String, JsonElement>("starts_ms" to JsonPrimitive(d.startsMs), "ends_ms" to JsonPrimitive(d.endsMs))

    /** `POST /v1/admin/events`, with `repeat` only when it repeats. */
    fun create(d: EventDraft): JsonObject {
        val all = LinkedHashMap<String, JsonElement>(common(d) + times(d))
        val every = d.repeat.wire
        if (every != null && d.repeatCount >= 2) {
            all["repeat"] = buildJsonObject {
                put("every", every)
                put("count", d.repeatCount.coerceAtMost(EventCalendar.MAX_REPEATS))
                if (d.repeatStarts.isNotEmpty()) put("starts_ms", JsonArray(d.repeatStarts.map { JsonPrimitive(it) }))
            }
        }
        return JsonObject(all)
    }

    /** `PATCH /v1/admin/events/{id}`; with [series] the times stay out, as each occurrence keeps its own. */
    fun patch(d: EventDraft, series: Boolean): JsonObject =
        if (series) JsonObject(common(d) + ("series" to JsonPrimitive(true))) else JsonObject(common(d) + times(d))
}

/** The request bodies, pure so they are tested: closed shapes, and a null reaches the hub when it clears. */
object JournalBodies {
    private fun strings(v: List<String>) = JsonArray(v.map { JsonPrimitive(it) })
    private fun num(v: Double?): JsonElement = v?.let { JsonPrimitive(it) } ?: JsonNull
    private fun num(v: Long?): JsonElement = v?.let { JsonPrimitive(it) } ?: JsonNull
    private fun int(v: Int?): JsonElement = v?.let { JsonPrimitive(it) } ?: JsonNull

    fun notes(n: JournalNotes): Map<String, JsonElement> = linkedMapOf(
        "setup" to JsonPrimitive(n.setup.trim()),
        "result" to JsonPrimitive(n.result),
        "mindset_before" to int(n.mindsetBefore),
        "mindset_after" to int(n.mindsetAfter),
        "emotions" to strings(n.emotions),
        "notes" to JsonPrimitive(n.notes),
        "tags" to strings(n.tags),
    )

    private fun numberFields(t: ManualTrade): Map<String, JsonElement> = linkedMapOf(
        "symbol" to JsonPrimitive(t.symbol.trim().uppercase()),
        "side" to JsonPrimitive(t.side),
        "opened_ms" to JsonPrimitive(t.openedMs),
        "account" to num(t.account),
        "lots" to num(t.lots),
        "open_price" to num(t.openPrice),
        "close_price" to num(t.closePrice),
        "stop_loss" to num(t.stopLoss),
        "take_profit" to num(t.takeProfit),
        "closed_ms" to num(t.closedMs),
        "profit" to num(t.profit),
    )

    /** `POST /v1/me/journal`: nothing blank or null is sent, so the hub's own defaults stand. */
    fun logTrade(t: ManualTrade, n: JournalNotes): JsonObject {
        val all = numberFields(t) + notes(n)
        return JsonObject(all.filterValues { v ->
            v !is JsonNull && !(v is JsonPrimitive && v.isString && v.content.isEmpty()) && !(v is JsonArray && v.isEmpty())
        } + ("origin" to JsonPrimitive("manual")))
    }

    /**
     * `PATCH /v1/me/journal/{id}`. A synced trade's numbers change only by
     * sync (a PATCH of them is a 400), so they go up only for a manual entry.
     */
    fun patch(entry: JournalEntry, n: JournalNotes, numbers: ManualTrade?): JsonObject =
        JsonObject(notes(n) + if (entry.manual && numbers != null) numberFields(numbers) else emptyMap())

    fun profile(e: TraderEdit): JsonObject = buildJsonObject {
        put("headline", e.headline.trim())
        put("bio", e.bio.trim())
        put("specialities", strings(e.specialities))
        put("learning_notes", e.learningNotes.trim())
        put("path", JsonArray(e.path.map { p ->
            buildJsonObject {
                put("kind", p.kind); put("title", p.title.trim())
                if (p.url.isNotBlank()) put("url", p.url.trim())
                if (p.courseId.isNotBlank()) put("course_id", p.courseId.trim())
                if (p.note.isNotBlank()) put("note", p.note.trim())
            }
        }))
    }
}
