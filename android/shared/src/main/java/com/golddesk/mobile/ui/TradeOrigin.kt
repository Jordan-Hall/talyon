package com.golddesk.mobile.ui

import java.util.Locale

/** A signal channel as the history needs it: its id and the name it trades under. */
data class ChannelRef(val id: Long, val name: String)

/**
 * Where a closed trade came from, read from the comment its opening deal was
 * placed with. The four answers are the History filter's keys, and are stored
 * in the preferences, so they must not be renamed.
 */
object TradeOrigin {
    const val SIGNALS = "Signals"
    const val AUTO = "Auto"
    const val MANUAL = "Manual"
    const val OTHER = "Other"

    /**
     * The name shown for a signal trade whose channel the desk no longer
     * knows. A display name, not a filter key.
     */
    const val TELEGRAM = "Telegram"

    /**
     * The short name a channel's orders are tagged with. A port of gd-core's
     * `channel_tag`: drop the "2:0" / "signals" / "&" decoration, keep
     * letters, digits, spaces and hyphens, and fall back to the whole cleaned
     * name when fewer than four letters or digits are left.
     */
    fun channelTag(channel: String): String {
        val name = channel.trim()
        fun clean(text: String): String =
            text.filter { it.isAsciiAlnum() || it == ' ' || it == '-' }.split(' ').filter { it.isNotEmpty() }.joinToString(" ")
        fun alnum(text: String) = text.count { it.isAsciiAlnum() }
        val words = name.split(Regex("\\s+")).filter { w ->
            w.isNotEmpty() && w.lowercase(Locale.ROOT).trimEnd(':') !in setOf("2:0", "signals", "signal", "&")
        }
        val stripped = clean(words.joinToString(" "))
        return if (alnum(stripped) >= 4) stripped else clean(name)
    }

    private fun Char.isAsciiAlnum() = this in 'a'..'z' || this in 'A'..'Z' || this in '0'..'9'

    /**
     * The channel a comment belongs to, the way the engine attributes a deal
     * whose basket it no longer holds: "bkt-<channel id>", or a comment that
     * starts with the channel's tag (the longest tag wins). MT5 cuts a comment
     * to fit and appends "#…", which can leave only the front of the tag, so a
     * comment that is itself the start of a tag also counts when it is long
     * enough not to match by accident. A comment in the engine's own signal
     * shape that names no known channel (one that has since gone) comes back
     * as [TELEGRAM], so past trades still show where they came from.
     */
    fun channelOf(comment: String, channels: List<ChannelRef>): ChannelRef? {
        val core = comment.substringBefore('#').trim().lowercase(Locale.ROOT)
        if (core.isEmpty()) return null
        val basket = if (core.startsWith("bkt-")) core.removePrefix("bkt-").takeWhile { it.isDigit() }.toLongOrNull() else null
        if (basket != null) channels.firstOrNull { kotlin.math.abs(it.id) == basket }?.let { return it }
        return knownChannel(core, channels) ?: if (signalShaped(comment)) ChannelRef(basket ?: 0L, TELEGRAM) else null
    }

    /** The channel whose tag the lowercased comment starts with, or the start of whose tag it is. */
    private fun knownChannel(core: String, channels: List<ChannelRef>): ChannelRef? {
        val tagged = channels.map { it to channelTag(it.name).lowercase(Locale.ROOT) }.filter { (_, tag) -> tag.length >= 4 }
        tagged.filter { (_, tag) -> core.startsWith(tag) }.maxByOrNull { (_, tag) -> tag.length }?.let { return it.first }
        // Cut short by the broker: "gold scalps zon" for "gold scalps zones".
        if (core.length >= MIN_CUT) {
            val head = core.substringBeforeLast(' ').takeIf { core.substringAfterLast(' ').all(Char::isDigit) && it.length >= MIN_CUT } ?: core
            tagged.filter { (_, tag) -> tag.startsWith(head) }.maxByOrNull { (_, tag) -> tag.length }?.let { return it.first }
        }
        return null
    }

    /**
     * Signals when the comment names one of the channels the desk knows, or
     * is in the engine's own signal shape (see [signalShaped]); the
     * strategy's "AUTO …" / "st:…" is Auto; by hand ("mobile", "manual",
     * one-click, an adopted "re-…" order or no comment) is Manual. Anything
     * else -- another EA, a broker tag -- is Other, so it can no longer
     * inflate the Signals count.
     */
    fun sourceOf(comment: String, channels: List<ChannelRef>): String {
        val c = comment.trim()
        val lower = c.lowercase(Locale.ROOT)
        return when {
            isStrategy(lower) -> AUTO
            isManual(c, lower) -> MANUAL
            channelOf(c, channels) != null -> SIGNALS
            else -> OTHER
        }
    }

    /**
     * A comment the engine puts on a signal's orders, whether or not its
     * channel is still known: "bkt-<digits>…" (a basket id), or gd-core's
     * order_comment "<tag> <message id>", a tag of letters, digits, spaces
     * and hyphens with at least four letters or digits, one space, then only
     * digits. The "#…" MT5 appends is dropped first. Strategy and by-hand
     * comments never count.
     */
    fun signalShaped(comment: String): Boolean {
        val c = comment.trim()
        val lower = c.lowercase(Locale.ROOT)
        if (isStrategy(lower) || isManual(c, lower)) return false
        val core = c.substringBefore('#').trim()
        if (core.lowercase(Locale.ROOT).startsWith("bkt-")) return core.drop(4).firstOrNull()?.let { it in '0'..'9' } == true
        val tag = core.substringBeforeLast(' ', "")
        val id = core.substringAfterLast(' ')
        return tag.isNotEmpty() && tag == tag.trim() && id.isNotEmpty() && id.all { it in '0'..'9' } &&
            tag.all { it.isAsciiAlnum() || it == ' ' || it == '-' } && tag.count { it.isAsciiAlnum() } >= 4
    }

    private fun isStrategy(lower: String) = STRATEGY_PREFIXES.any { lower.startsWith(it) }

    private fun isManual(c: String, lower: String) = c.isEmpty() || lower.startsWith("mobile") || lower.startsWith("manual") ||
        lower.startsWith("oneclick") || lower.startsWith("re-")

    /**
     * How strategies tag what they open: the engine's "st:<id>" and its own
     * extra layers "layer:<root>:<n>", and the desk strategies' "AUTO <id>",
     * "Quality B: …", "Template B: …" and "HTF trend pullback". Anything a
     * strategy opened is Auto, never Other.
     */
    private val STRATEGY_PREFIXES = listOf("auto", "st:", "layer:", "quality ", "template ", "htf ")

    /** Shortest comment accepted as a broker-shortened channel tag. */
    private const val MIN_CUT = 8
}
