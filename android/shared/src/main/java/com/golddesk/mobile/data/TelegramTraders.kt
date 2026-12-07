package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import java.time.Instant
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * One replay setting of a Telegram trader's backtest (config/telegram_traders.json,
 * docs/research/2026-11-11-deskalpha-backtest.md). The baseline carries only the
 * first three fields; the best setting carries its results too.
 */
@Serializable
data class TraderSetting(
    /** "edge", "middle" or "far": where a zone is entered. */
    val entry: String = "middle",
    /** "be_tp1_tp2", "tp1", "half_tp1_be_tp3" or "be_tp1_last". */
    val exit: String = "be_tp1_tp2",
    @SerialName("follow_management") val followManagement: Boolean = false,
    @SerialName("chosen_on") val chosenOn: String? = null,
    val trades: Int? = null,
    @SerialName("sum_r") val sumR: Double? = null,
    @SerialName("profit_factor") val profitFactor: Double? = null,
    @SerialName("first_half_r") val firstHalfR: Double? = null,
    @SerialName("second_half_r") val secondHalfR: Double? = null,
    @SerialName("second_half_trades") val secondHalfTrades: Int? = null,
)

/** Backtest summary of the trader's live profile (what actually runs on its topic). */
@Serializable
data class TraderProfileStats(
    val filled: Int = 0,
    @SerialName("win_pct") val winPct: Double = 0.0,
    @SerialName("sum_r") val sumR: Double = 0.0,
    @SerialName("avg_r") val avgR: Double = 0.0,
    @SerialName("profit_factor") val profitFactor: Double? = null,
    @SerialName("max_drawdown_r") val maxDrawdownR: Double = 0.0,
    @SerialName("first_half_r") val firstHalfR: Double = 0.0,
    @SerialName("second_half_r") val secondHalfR: Double = 0.0,
)

/** One backtested Telegram trader, as `GET /v1/telegram-traders` serves it. */
@Serializable
data class TelegramTrader(
    @SerialName("channel_id") val channelId: Long,
    val channel: String = "",
    /** The trader's tag in a channel where several post; null for a single-trader channel. */
    val source: String? = null,
    val name: String = "",
    val archived: Boolean = false,
    /** Unix seconds: the first and last message replayed. */
    val from: Long = 0,
    val to: Long = 0,
    val signals: Int = 0,
    val filled: Int = 0,
    @SerialName("win_pct") val winPct: Double = 0.0,
    @SerialName("sum_r") val sumR: Double = 0.0,
    @SerialName("avg_r") val avgR: Double = 0.0,
    /** Null when nothing lost. */
    @SerialName("profit_factor") val profitFactor: Double? = null,
    @SerialName("max_drawdown_r") val maxDrawdownR: Double = 0.0,
    @SerialName("first_half_r") val firstHalfR: Double = 0.0,
    @SerialName("second_half_r") val secondHalfR: Double = 0.0,
    val baseline: TraderSetting = TraderSetting(),
    /** Missing when there were too few trades to choose one. */
    val best: TraderSetting? = null,
    /** Backtest numbers of the trader's live profile, when the topic has one. */
    val profile: TraderProfileStats? = null,
    /** "follow", "watch" or "skip", from the live profile when present else the best setting. */
    val verdict: String = "skip",
    /** Tag kept for reading/saving `source_rules` after [TraderFollow.onTopic] maps a trader onto its own topic row. */
    @kotlinx.serialization.Transient val rulesSource: String? = null,
) {
    /** The same row whatever case the tag came in. */
    val key: String get() = "$channelId/${(source ?: rulesSource)?.lowercase(Locale.ROOT).orEmpty()}"

    /** Tag used to read/edit this trader's `source_rules` on [channelId]. */
    val effectiveSource: String? get() = source ?: rulesSource

    /** Headline stats: the live profile's backtest when present, else the baseline. */
    val displayFilled: Int get() = profile?.filled ?: filled
    val displayWinPct: Double get() = profile?.winPct ?: winPct
    val displaySumR: Double get() = profile?.sumR ?: sumR
    val displayAvgR: Double get() = profile?.avgR ?: avgR
    val displayProfitFactor: Double? get() = if (profile != null) profile.profitFactor else profitFactor
    val displayMaxDrawdownR: Double get() = profile?.maxDrawdownR ?: maxDrawdownR
    val displayFirstHalfR: Double get() = profile?.firstHalfR ?: firstHalfR
    val displaySecondHalfR: Double get() = profile?.secondHalfR ?: secondHalfR
}

@Serializable
data class TelegramTraderList(
    @SerialName("generated_by") val generatedBy: String? = null,
    val traders: List<TelegramTrader> = emptyList(),
    val note: String? = null,
) {
    companion object {
        private val json = Json { ignoreUnknownKeys = true; isLenient = true; coerceInputValues = true }
        fun parse(text: String): TelegramTraderList = json.decodeFromString(serializer(), text)
    }
}

/** The traders in the order the screen shows them: current before archived, Follow, Watch, Skip, then most R first. */
fun List<TelegramTrader>.forScreen(showArchived: Boolean): List<TelegramTrader> =
    filter { showArchived || !it.archived }
        .sortedWith(compareBy<TelegramTrader>({ it.archived }, { TraderWords.verdictRank(it.verdict) }, { -it.displaySumR }))

/**
 * Who a channel follows on this engine: its mode, and for a channel where
 * several traders post, the tags of the ones it follows. An empty [sources]
 * follows every trader there, as the engine reads it (gd-core
 * `ChannelConfig::follows`); this app never writes an empty list, so "every
 * trader" only ever means a channel nobody has narrowed. [rules] is the
 * channel's `source_rules` as it came: each trader's own rules, by tag.
 */
data class ChannelFollow(
    val present: Boolean,
    val mode: String = "off",
    val sources: List<String> = emptyList(),
    val rules: JsonObject = JsonObject(emptyMap()),
) {
    val on: Boolean get() = present && mode != "off"
    val everyone: Boolean get() = sources.isEmpty()

    /** The trader [source]'s own rules, or null when it uses the channel's. */
    fun rulesFor(source: String?): SourceRules? = source?.let { SourceRules.read(SourceRules.find(rules, it)) }

    /** Whether a call by [source] (null: the channel's only trader) is followed now. */
    fun follows(source: String?): Boolean =
        on && (source == null || everyone || sources.any { it.equals(source, ignoreCase = true) })

    companion object {
        val ABSENT = ChannelFollow(present = false)
    }
}

/** What turning one trader's switch on or off does to its channel. */
sealed interface FollowPlan {
    /** Already as asked. */
    object Unchanged : FollowPlan

    /** The channel is not on this engine: nothing to switch. */
    object NotOnEngine : FollowPlan

    /** The channel stays on its mode; it follows exactly [sources] from now. */
    data class Sources(val sources: List<String>) : FollowPlan

    /**
     * The channel is Off: write [sources] first (null for a single-trader
     * channel), then the owner chooses Ask me or Auto.
     */
    data class ChooseMode(val sources: List<String>?) : FollowPlan

    /** Nobody is left to follow: the channel goes Off, its list kept as it is. */
    object TurnOff : FollowPlan
}

/**
 * Following and unfollowing traders, as pure functions over the engine's
 * settings document, so every case is tested off the phone.
 */
object TraderFollow {
    /** The forum group a channel key belongs to (gd-core `signals::topics::split`): the group for a topic key, else itself. */
    fun groupOf(id: Long): Long {
        val m = if (id == Long.MIN_VALUE) 0 else -id
        if (m < TOPIC_BASE + 2 * TOPIC_PLACE || m >= TOPIC_BASE + 800_000L * TOPIC_PLACE) return id
        return -(SUPERGROUP + (m - TOPIC_BASE) % TOPIC_PLACE)
    }

    /**
     * A trader listed on a forum group (SIGNAL FORUM, by tag) whose topic is a
     * channel of its own on this engine: the trader as that topic's only
     * trader, so Follow switches the row that actually reads them. Unchanged
     * when no topic row on the engine reads only this tag.
     */
    fun onTopic(t: TelegramTrader, follows: Map<Long, ChannelFollow>): TelegramTrader {
        val tag = t.source ?: return t
        val key = follows.entries.firstOrNull { (id, f) ->
            id != t.channelId && f.present && groupOf(id) == t.channelId && f.sources.size == 1 && f.sources[0].equals(tag, ignoreCase = true)
        }?.key ?: return t
        return t.copy(channelId = key, source = null, rulesSource = tag)
    }

    private const val TOPIC_BASE = 1_000_000_000_000_000L
    private const val TOPIC_PLACE = 10_000_000_000L
    private const val SUPERGROUP = 1_000_000_000_000L

    /** The channel's follow state, read from its own object in the settings. */
    fun state(settings: JsonObject, channelId: Long): ChannelFollow {
        val c = SettingsJson.channels(settings).firstOrNull { SettingsJson.idOf(it) == channelId } ?: return ChannelFollow.ABSENT
        val mode = (c["mode"] as? JsonPrimitive)?.contentOrNull ?: "off"
        val sources = (c["sources"] as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull?.takeIf(String::isNotBlank) }.orEmpty()
        return ChannelFollow(true, mode, sources, (c["source_rules"] as? JsonObject) ?: JsonObject(emptyMap()))
    }

    /**
     * What to do for the switch of the trader tagged [source] (null for a
     * single-trader channel). [known] are the tags of every trader known on
     * that channel, used when narrowing a channel that follows everyone.
     */
    fun plan(state: ChannelFollow, source: String?, follow: Boolean, known: List<String>): FollowPlan {
        if (!state.present) return FollowPlan.NotOnEngine
        if (follow == state.follows(source)) return FollowPlan.Unchanged
        if (source == null) return if (follow) FollowPlan.ChooseMode(null) else FollowPlan.TurnOff
        if (follow) {
            // Off follows nobody, whatever list it keeps: this trader alone.
            if (!state.on) return FollowPlan.ChooseMode(listOf(source))
            return FollowPlan.Sources(state.sources + source)
        }
        val from = if (state.everyone) distinct(known) else state.sources
        val rest = from.filterNot { it.equals(source, ignoreCase = true) }
        // Never an empty list: to the engine that is every trader.
        return if (rest.isEmpty()) FollowPlan.TurnOff else FollowPlan.Sources(rest)
    }

    private fun distinct(tags: List<String>): List<String> {
        val seen = mutableSetOf<String>()
        return tags.filter { it.isNotBlank() && seen.add(it.lowercase(Locale.ROOT)) }
    }

    /** Whether the engine kept [wanted] as the channel's list (it drops keys it does not know). */
    fun kept(state: ChannelFollow, wanted: List<String>): Boolean =
        state.sources.map { it.lowercase(Locale.ROOT) }.toSet() == wanted.map { it.lowercase(Locale.ROOT) }.toSet()
}

/** The screen's words for a trader's numbers and settings. */
object TraderWords {
    private const val MINUS = "−"

    /**
     * A channel the hub has not put on this phone: the hub puts every channel it
     * has switched on there by itself (on Ask me), so the reason is the hub's switch
     * (23 Nov: Forum's channels were off on the hub and the switch here said only "not on this phone").
     */
    fun notOnPhone(channel: String): String =
        "Not added to this phone yet. Turn on to add $channel and choose Ask me or Auto. Its calls only arrive while $channel is switched on under Channels in the CRM."

    fun verdictRank(v: String): Int = when (v) { "follow" -> 0; "watch" -> 1; else -> 2 }

    /** "Follow", "Watch" or "Skip". */
    fun verdict(v: String): String = when (v) { "follow" -> "Follow"; "watch" -> "Watch"; else -> "Skip" }

    fun verdictMeaning(v: String): String = when (v) {
        "follow" -> "Its best setting made money in both halves of the test, with a profit factor of 1.2 or more over 30 trades or more."
        "watch" -> "It made money overall, but one half of the test lost or there were fewer than 30 trades. Watch it on Ask me before money follows it."
        else -> "It lost money in the test, or made too few trades to tell."
    }

    /** "+13.2R", "−1.7R", "0.0R": a real minus, and no sign on zero. */
    fun r(v: Double): String {
        val body = String.format(Locale.UK, "%.1f", kotlin.math.abs(v))
        return when { body == "0.0" -> "0.0R"; v > 0 -> "+${body}R"; else -> "$MINUS${body}R" }
    }

    fun profitFactor(pf: Double?): String = when {
        pf == null -> "no losing trades"
        else -> String.format(Locale.UK, "%.2f", kotlin.math.abs(pf))
    }

    fun winPct(v: Double): String = String.format(Locale.UK, "%.0f%% won", v)

    /** "+3.1R · +10.1R": the first half, then the second. */
    fun halves(first: Double, second: Double): String = "${r(first)} · ${r(second)}"

    fun trades(n: Int): String = if (n == 1) "1 trade" else "$n trades"

    /** "9 Oct – 10 Nov", with the years when they are not this one's. */
    fun period(from: Long, to: Long, thisYear: Int = java.time.Year.now(ZoneOffset.UTC).value): String {
        if (from <= 0 || to <= 0) return "period unknown"
        val a = Instant.ofEpochSecond(from).atZone(ZoneOffset.UTC)
        val b = Instant.ofEpochSecond(to).atZone(ZoneOffset.UTC)
        val short = DateTimeFormatter.ofPattern("d MMM", Locale.UK)
        val long = DateTimeFormatter.ofPattern("d MMM yyyy", Locale.UK)
        val f = if (a.year == thisYear && b.year == thisYear) short else long
        return "${f.format(a)} – ${f.format(b)}"
    }

    fun entry(e: String): String = when (e) {
        "edge", "near_edge" -> "Limit at the near edge of the zone"
        "far", "far_edge" -> "Limit at the far edge of the zone"
        else -> "Limit at the middle of the zone"
    }

    fun exit(x: String): String = when (x) {
        "tp1" -> "out at TP1"
        "half_tp1_be_tp3" -> "half off at TP1 with the stop to breakeven, the rest out at TP3"
        "be_tp1_last" -> "stop to breakeven at TP1, out at the last target"
        else -> "stop to breakeven at TP1, out at TP2"
    }

    /** "Limit at the middle of the zone, stop to breakeven at TP1, out at TP2; the trader's replies ignored". */
    fun setting(s: TraderSetting): String =
        "${entry(s.entry)}, ${exit(s.exit)}; " + if (s.followManagement) "the trader's replies followed" else "the trader's replies ignored"

    /** The best setting's test, its honest half named as such. */
    fun bestResult(b: TraderSetting): String {
        val first = b.firstHalfR?.let { "first half ${r(it)} (it chose this setting)" }
        val second = b.secondHalfR?.let { s -> "second half ${r(s)}" + (b.secondHalfTrades?.let { " over ${trades(it)}" } ?: "") + " (the honest test)" }
        return listOfNotNull(first, second).joinToString("; ").ifEmpty { "no results" }
    }

    /** What the backtest is, for the detail sheet. */
    fun note(t: TelegramTrader): String =
        "A backtest on the broker's ticks over ${period(t.from, t.to)}, each call read the way the desk reads it. " +
            "R is measured against the call's own stop. It is not a forecast."

    /** Why turning on a trader the backtest says to skip needs a second look. */
    fun skipWarning(t: TelegramTrader): String {
        val head = "${t.name}: ${r(t.displaySumR)} over ${trades(t.displayFilled)}, profit factor ${profitFactor(t.displayProfitFactor)}, halves ${halves(t.displayFirstHalfR, t.displaySecondHalfR)}."
        val best = t.best?.secondHalfR?.let { " Its best setting made ${r(it)} in the second half." } ?: ""
        return head + best
    }
}

