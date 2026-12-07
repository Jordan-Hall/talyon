package com.golddesk.mobile.ui

import com.golddesk.mobile.hub.BrandMeetup
import com.golddesk.mobile.hub.HubError
import com.golddesk.mobile.hub.HubJson
import com.golddesk.mobile.hub.HubMe
import com.golddesk.mobile.hub.JournalEntry
import com.golddesk.mobile.hub.JournalSummary
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import java.util.Locale

/**
 * Which member sections the brand has on (`tenant.switches` from `GET /v1/me`).
 * Each is off until the brand's owner turns it on; Home states when a section
 * is disabled and offers its member screens only while enabled.
 */
data class Sections(
    val journal: Boolean = false,
    val liveCalls: Boolean = false,
    val events: Boolean = false,
    val traders: Boolean = false,
) {
    val any: Boolean get() = journal || liveCalls || events || traders

    companion object {
        val OFF = Sections()

        /** From `/v1/me`; no answer (signed out, no hub, a failed read) is all off. */
        fun of(me: HubMe?): Sections {
            val s = me?.tenant?.switches ?: return OFF
            return Sections(journal = s.journal, liveCalls = s.liveCalls, events = s.hubsAndEvents, traders = s.traderProfiles)
        }
    }
}

/**
 * The hub's clock against this phone's. A countdown reads the phone's clock
 * every second; a phone a minute off would say "Live now" a minute early, so
 * the hub's `now_ms` sets the offset once, when it arrives.
 */
data class ClockSkew(val offsetMs: Long) {
    fun serverNow(localNowMs: Long): Long = localNowMs + offsetMs
    fun msLeft(startsMs: Long, localNowMs: Long): Long = startsMs - serverNow(localNowMs)

    companion object {
        val NONE = ClockSkew(0)

        /** [serverNowMs] from the answer, [localAtReceiptMs] the phone's clock when it came. */
        fun of(serverNowMs: Long, localAtReceiptMs: Long): ClockSkew =
            if (serverNowMs <= 0) NONE else ClockSkew(serverNowMs - localAtReceiptMs)
    }
}

/** The words of the four member sections, kept free of Compose so they are tested. */
object CommunityWords {
    // ---- journal ----------------------------------------------------------------

    /** "62%", or "—" with no wins or losses yet (breakevens are left out). */
    fun winRate(rate: Double?): String = rate?.let { String.format(Locale.UK, "%.0f%%", it * 100) } ?: "—"

    /** "3 wins · 2 losses · 1 breakeven". */
    fun record(s: JournalSummary): String = buildList {
        add("${s.wins} ${if (s.wins == 1) "win" else "wins"}")
        add("${s.losses} ${if (s.losses == 1) "loss" else "losses"}")
        if (s.breakeven > 0) add("${s.breakeven} breakeven")
    }.joinToString(" · ")

    /** The currency to show money in: the only one, or none when the accounts differ. */
    fun currency(s: JournalSummary): String = s.currencies.singleOrNull().orEmpty()

    /** The journal's net, with sign and arrow: "▲ +30.00 GBP". */
    fun net(s: JournalSummary): String = moneyWords(s.net, currency(s))

    /** Home's journal line: what the numbers are over. */
    fun homeLine(s: JournalSummary): String = when {
        s.trades == 0 && s.open == 0 -> "No closed trades yet. Trades from your account arrive here as they close, or log one by hand."
        s.trades == 0 -> "${s.open} open. The result shows once it closes."
        else -> "${s.trades} closed ${if (s.trades == 1) "trade" else "trades"} · ${record(s)}"
    }

    fun profitFactor(v: Double?): String = v?.let { String.format(Locale.UK, "%.2f", it) } ?: "—"

    fun rMultiple(v: Double?): String = v?.let { signed(it, 2) + " R" } ?: "—"

    /** A result as a mark and a word, never colour alone. */
    fun result(r: String): String = when (r) {
        "win" -> "✓ Win"
        "loss" -> "✕ Loss"
        "breakeven" -> "– Breakeven"
        "open" -> "○ Open"
        else -> "No result"
    }

    /** "4 of 5", or "—". */
    fun mindset(v: Int?): String = v?.let { "$it of 5" } ?: "—"
    fun mindset(v: Double?): String = v?.let { String.format(Locale.UK, "%.1f of 5", it) } ?: "—"

    /** "Gold · ▲ Buy · 0.10 lots" style identity line for an entry. */
    fun entryLine(e: JournalEntry): String {
        val dir = if (e.side == "sell") "${Glyph.DOWN} Sell" else "${Glyph.UP} Buy"
        val lots = if (e.lots > 0) String.format(Locale.UK, "%.2f lots", e.lots) else null
        return listOfNotNull(dir, lots, e.symbol.ifBlank { null }).joinToString(" · ")
    }

    /** Where an entry came from, in words. */
    fun source(e: JournalEntry): String = when {
        e.manual -> "Logged by hand"
        e.origin == "auto" -> "Auto strategy" + (e.account?.let { " · #$it" } ?: "")
        e.origin == "manual" || e.origin.isBlank() -> "From your account" + (e.account?.let { " · #$it" } ?: "")
        else -> "From ${e.origin}" + (e.account?.let { " · #$it" } ?: "")
    }

    /** Tags and emotions as typed: split on commas, trimmed, de-duplicated ignoring case, at most [max]. */
    fun words(text: String, max: Int): List<String> =
        text.split(',').map { it.trim() }.filter { it.isNotEmpty() }.distinctBy { it.lowercase(Locale.ROOT) }.take(max).map { it.take(30) }

    /** A typed number, or null when blank; "abc" is also null. */
    fun number(text: String): Double? = text.trim().replace(',', '.').takeIf { it.isNotEmpty() }?.toDoubleOrNull()?.takeIf { it.isFinite() }

    /** Minutes east of UTC, as the summary's `tz` takes it. */
    fun tzMinutes(offsetMs: Int): Int = (offsetMs / 60_000).coerceIn(-840, 840)

    // ---- live calls ----------------------------------------------------------------

    /** "in 15 minutes", "in 1 hour", "in 24 hours". */
    fun lead(minutes: Int): String = when {
        minutes < 60 -> "in $minutes ${if (minutes == 1) "minute" else "minutes"}"
        minutes % 60 == 0 -> (minutes / 60).let { "in $it ${if (it == 1) "hour" else "hours"}" }
        else -> "in ${minutes / 60} h ${minutes % 60} min"
    }

    /** The reminder's line: "Gold weekly starts in 15 minutes". */
    fun reminder(title: String, leadMinutes: Int): String = "${title.ifBlank { "The live call" }} starts ${lead(leadMinutes)}"

    /** Minutes to a start, rounded to the nearest, for a reminder read from a push. */
    fun minutesUntil(startsMs: Long, nowMs: Long): Int = (((startsMs - nowMs) + 30_000) / 60_000).toInt().coerceAtLeast(0)

    /**
     * A push of kind `live_call`: the call's id and the push's own words. Null
     * for any other kind (a signal: the app catches up with signals instead).
     */
    fun livePush(content: ByteArray): LivePush? = runCatching {
        val o = HubJson.parseToJsonElement(content.decodeToString()).jsonObject
        if (o["kind"]?.jsonPrimitive?.content != "live_call") return null
        val id = o["event_id"]?.jsonPrimitive?.longOrNull ?: return null
        LivePush(id, o["title"]?.jsonPrimitive?.content.orEmpty(), o["body"]?.jsonPrimitive?.content.orEmpty())
    }.getOrNull()

    /** A call's state in words, with the countdown for one still to come. */
    fun callState(status: String, msLeft: Long, durationMs: Long): String = when (status) {
        "cancelled" -> "Cancelled"
        "ended" -> "Ended"
        else -> HomeWords.countdown(msLeft, durationMs)
    }

    // ---- events -------------------------------------------------------------------

    /** Where an event is: its room and hub, or "Members only" when the place is held back. */
    fun place(e: BrandMeetup): String {
        if (e.kind == "online") return "Online"
        val parts = listOfNotNull(e.location.ifBlank { null }, e.hub?.let { h -> h.city.ifBlank { h.name }.ifBlank { null } })
        return when {
            parts.isNotEmpty() -> parts.joinToString(" · ")
            e.locked -> "Place shown to members"
            else -> "Place to be announced"
        }
    }

    /** "12 going · 28 places left", "12 going · full · 3 waiting", "12 going". */
    fun spaces(e: BrandMeetup): String = buildList {
        add("${e.going} going")
        when {
            e.capacity == null -> {}
            (e.spotsLeft ?: 0) <= 0 -> add("full")
            else -> add("${e.spotsLeft} ${if (e.spotsLeft == 1) "place" else "places"} left")
        }
        if (e.waiting > 0) add("${e.waiting} waiting")
    }.joinToString(" · ")

    /** "In person" or "Online", with its mark. */
    fun kind(e: BrandMeetup): String = if (e.kind == "online") "◆ Online" else "▪ In person"

    /** The hub's refusal of a booking, in the app's words. */
    fun rsvpError(e: Throwable, brand: String): String = when {
        e is HubError && e.code == 403 && e.error.contains("full", ignoreCase = true) -> "The last place has just been taken. You can join the waiting list instead."
        e is HubError && e.code == 403 && e.error.contains("members", ignoreCase = true) -> "This event is for members only."
        e is HubError && e.code == 400 -> "Bookings for this event have closed, or it was cancelled."
        e is HubError && e.code == 429 -> "Too many changes in a minute. Wait a moment and try again."
        else -> com.golddesk.mobile.hub.HubWords.error(e, brand)
    }

    /**
     * A push about an event: a waiting-list place became a booking, a
     * reminder, a message from staff, or a cancellation. Null for any other kind.
     */
    fun eventPush(content: ByteArray): EventPush? = runCatching {
        val o = HubJson.parseToJsonElement(content.decodeToString()).jsonObject
        val kind = o["kind"]?.jsonPrimitive?.content ?: return null
        if (kind !in EventPush.KINDS) return null
        val id = o["event_id"]?.jsonPrimitive?.longOrNull ?: return null
        EventPush(kind, id, o["title"]?.jsonPrimitive?.content.orEmpty(), o["body"]?.jsonPrimitive?.content.orEmpty())
    }.getOrNull()

    /** The notification's line for an event push or stream frame. */
    fun eventLine(kind: String, title: String, text: String, leadMin: Int?): String {
        val t = title.ifBlank { "Your event" }
        return when (kind) {
            "event_booking" -> "A place opened up: you're booked for $t."
            "event_reminder" -> "$t starts ${lead(leadMin ?: 15)}."
            "event_cancelled" -> "$t has been cancelled."
            "event_message" -> if (text.isBlank()) "A message about $t." else "$t: $text"
            else -> text.ifBlank { t }
        }
    }
}

/** An event notification that came by push. */
data class EventPush(val kind: String, val id: Long, val title: String, val body: String) {
    companion object {
        val KINDS = setOf("event_booking", "event_reminder", "event_message", "event_cancelled")
    }
}

/** A live-call reminder that came by push. */
data class LivePush(val id: Long, val title: String, val body: String)
