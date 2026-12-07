package com.golddesk.mobile.widget

import java.util.Calendar
import java.util.Locale
import java.util.TimeZone

/** Live UK (Europe/London) market session status & next transition countdown for widgets. */
data class TradingSessionInfo(
    val name: String,
    val shortBadge: String,
    val liquidityNote: String,
    val nextEvent: String,
    val ukClock: String,
    val isHighLiquidity: Boolean,
    val isRollover: Boolean,
    val isWeekend: Boolean,
)

/** Topic filter for the Sessions & Coach widget. */
enum class CoachingTopic(val key: String, val label: String) {
    ALL("all", "All topics"),
    RISK("risk", "Risk & sizing"),
    SESSIONS("sessions", "Sessions"),
    PRICE_ACTION("price_action", "Price action"),
    DISCIPLINE("discipline", "Discipline"),
    PLAYBOOKS("playbooks", "Trader playbooks");

    companion object {
        fun fromKey(key: String?): CoachingTopic =
            entries.firstOrNull { it.key.equals(key?.trim(), ignoreCase = true) } ?: ALL
    }
}

/** One concise, educational trading tip displayed on the home-screen coach widget. */
data class CoachingTip(
    val id: String,
    val topic: CoachingTopic,
    val title: String,
    val body: String,
    val actionLabel: String,
    val actionScreen: String,
)

/** Contextual discipline check computed from live snapshot + current session. */
data class CoachCheck(
    val headline: String,
    val detail: String,
    val tone: StatusTone,
)

/** Per-widget configuration for the Sessions & Coach widget. */
data class CoachWidgetConfig(
    val topic: CoachingTopic = CoachingTopic.ALL,
    val showSession: Boolean = true,
    val showChecklist: Boolean = true,
    val showTip: Boolean = true,
) {
    fun encode(): String = "${topic.key}|${if (showSession) 1 else 0}|${if (showChecklist) 1 else 0}|${if (showTip) 1 else 0}"

    companion object {
        fun parse(text: String?): CoachWidgetConfig {
            val parts = text.orEmpty().split('|')
            if (parts.isEmpty() || parts[0].isBlank()) return CoachWidgetConfig()
            return CoachWidgetConfig(
                topic = CoachingTopic.fromKey(parts.getOrNull(0)),
                showSession = parts.getOrNull(1) != "0",
                showChecklist = parts.getOrNull(2) != "0",
                showTip = parts.getOrNull(3) != "0",
            )
        }
    }
}

/**
 * Pure Kotlin session clock, contextual discipline helper, and curated educational knowledge bank
 * for home-screen widgets and Settings > Widgets. Free of Android types so every rule is unit-tested.
 *
 * Educational and testing content only — never advice, never places trades.
 */
object TradingCoachModel {
    const val DISCLAIMER = "Educational & testing only · not advice"

    /** Europe/London handles GMT/BST transitions automatically. */
    private val UK_ZONE: TimeZone = TimeZone.getTimeZone("Europe/London")

    fun sessionAt(nowMs: Long, zone: TimeZone = UK_ZONE): TradingSessionInfo {
        val cal = Calendar.getInstance(zone, Locale.UK).apply { timeInMillis = nowMs }
        val dow = cal.get(Calendar.DAY_OF_WEEK)
        val hour = cal.get(Calendar.HOUR_OF_DAY)
        val min = cal.get(Calendar.MINUTE)
        val totalMin = hour * 60 + min
        val clock = String.format(Locale.UK, "%02d:%02d UK", hour, min)

        val weekend = when (dow) {
            Calendar.SATURDAY -> true
            Calendar.FRIDAY -> hour >= 22
            Calendar.SUNDAY -> hour < 22
            else -> false
        }
        if (weekend) {
            val minsUntilOpen = when (dow) {
                Calendar.FRIDAY -> (24 - hour) * 60 - min + 24 * 60 + 22 * 60
                Calendar.SATURDAY -> (24 - hour) * 60 - min + 22 * 60
                else -> (22 - hour) * 60 - min
            }.coerceAtLeast(0)
            return TradingSessionInfo(
                name = "Weekend Closed",
                shortBadge = "Closed",
                liquidityNote = "FX & Gold closed · good time to review journal & replay",
                nextEvent = "Opens in ${formatDuration(minsUntilOpen)}",
                ukClock = clock,
                isHighLiquidity = false,
                isRollover = false,
                isWeekend = true,
            )
        }

        return when {
            hour < 8 -> TradingSessionInfo(
                name = "Asian Session",
                shortBadge = "Asia",
                liquidityNote = "Tighter Gold ranges · watch key H4 levels & patience",
                nextEvent = "London in ${formatDuration(8 * 60 - totalMin)}",
                ukClock = clock,
                isHighLiquidity = false,
                isRollover = false,
                isWeekend = false,
            )
            hour < 13 -> TradingSessionInfo(
                name = "London Session",
                shortBadge = "London",
                liquidityNote = "Strong European flow · let first 15m open noise settle",
                nextEvent = "NY overlap in ${formatDuration(13 * 60 - totalMin)}",
                ukClock = clock,
                isHighLiquidity = true,
                isRollover = false,
                isWeekend = false,
            )
            hour < 17 -> TradingSessionInfo(
                name = "London / NY Overlap",
                shortBadge = "LDN/NY",
                liquidityNote = "Peak Gold, FX & Indices liquidity · sharpest follow-through",
                nextEvent = "Overlap ends in ${formatDuration(17 * 60 - totalMin)}",
                ukClock = clock,
                isHighLiquidity = true,
                isRollover = false,
                isWeekend = false,
            )
            hour < 21 -> TradingSessionInfo(
                name = "New York Session",
                shortBadge = "New York",
                liquidityNote = "US indices & Gold momentum · protect open runners",
                nextEvent = "Rollover in ${formatDuration(21 * 60 - totalMin)}",
                ukClock = clock,
                isHighLiquidity = true,
                isRollover = false,
                isWeekend = false,
            )
            else -> TradingSessionInfo(
                name = "Rollover / Late NY",
                shortBadge = "Rollover",
                liquidityNote = "Spreads widen near daily close · avoid fresh scalps",
                nextEvent = "Asia in ${formatDuration(24 * 60 - totalMin)}",
                ukClock = clock,
                isHighLiquidity = false,
                isRollover = true,
                isWeekend = false,
            )
        }
    }

    fun formatDuration(totalMinutes: Int): String {
        val m = totalMinutes.coerceAtLeast(0)
        val h = m / 60
        val rem = m % 60
        return when {
            h >= 24 -> "${h / 24}d ${h % 24}h"
            h > 0 && rem > 0 -> "${h}h ${rem}m"
            h > 0 -> "${h}h"
            else -> "${rem}m"
        }
    }

    /** Short one-line session strip for Account / Guard / Chart widgets. */
    fun compactStrip(nowMs: Long, zone: TimeZone = UK_ZONE): String {
        val s = sessionAt(nowMs, zone)
        return "${s.shortBadge} · ${s.nextEvent} (${s.ukClock})"
    }

    /** Live discipline & risk-awareness prompt based on snapshot state and active session. */
    fun check(snapshot: WidgetSnapshot?, session: TradingSessionInfo): CoachCheck {
        if (snapshot == null) {
            return CoachCheck(
                headline = session.name,
                detail = session.liquidityNote,
                tone = if (session.isHighLiquidity) StatusTone.GOOD else StatusTone.MUTED,
            )
        }
        val limitPct = if (snapshot.lossLimit > 0) ((snapshot.lossUsed / snapshot.lossLimit) * 100.0).toInt().coerceIn(0, 100) else 0
        val unprotected = snapshot.rows.count { it.noStop }
        return when {
            snapshot.lossLimit > 0 && snapshot.lossUsed >= snapshot.lossLimit -> CoachCheck(
                headline = "Daily loss limit hit",
                detail = "Step away for the day — review trades in History instead of forcing recovery.",
                tone = StatusTone.ALARM,
            )
            unprotected > 0 -> CoachCheck(
                headline = "$unprotected open trade${if (unprotected > 1) "s" else ""} without a stop",
                detail = "Every position needs a hard protective stop before price moves against you.",
                tone = StatusTone.WARN,
            )
            snapshot.lossStreak >= 2 -> CoachCheck(
                headline = "${snapshot.lossStreak} losses in a row",
                detail = "A 2–3h cool-off breaks tilt and protects capital until fresh structure forms.",
                tone = StatusTone.WARN,
            )
            snapshot.lossLimit > 0 && limitPct >= 70 -> CoachCheck(
                headline = "$limitPct% of daily loss budget used",
                detail = "Consider cutting size in half or waiting only for A+ higher-timeframe zones.",
                tone = StatusTone.WARN,
            )
            session.isWeekend -> CoachCheck(
                headline = "Market closed — review mode",
                detail = "Use Trade Replay and Strategy Library to test setups calmly without live risk.",
                tone = StatusTone.MUTED,
            )
            session.isRollover -> CoachCheck(
                headline = "Rollover spread warning",
                detail = "Late-day spreads widen sharply. Wait for Asia or London liquidity before new entries.",
                tone = StatusTone.WARN,
            )
            snapshot.rows.isNotEmpty() -> CoachCheck(
                headline = "${snapshot.rows.size + snapshot.moreRows} open · manage the plan",
                detail = "Honour your original stop, scale partials at TP1, and never widen risk.",
                tone = StatusTone.GOOD,
            )
            else -> CoachCheck(
                headline = "${session.shortBadge} · ready for structure",
                detail = session.liquidityNote,
                tone = if (session.isHighLiquidity) StatusTone.GOOD else StatusTone.MUTED,
            )
        }
    }

    /** Curated educational knowledge cards (zero financial advice, zero forbidden words). */
    val TIPS: List<CoachingTip> = listOf(
        CoachingTip(
            id = "risk_1pct",
            topic = CoachingTopic.RISK,
            title = "Survive a cold streak first",
            body = "At 1% risk per trade, 5 losses in a row is a −5% drawdown. At 10% risk, the same streak cuts an account almost in half.",
            actionLabel = "Risk guard",
            actionScreen = "rules",
        ),
        CoachingTip(
            id = "risk_gold_math",
            topic = CoachingTopic.RISK,
            title = "Gold lot-size math (XAUUSD)",
            body = "0.01 lot on Gold moves roughly $0.10 per pip ($5 on a 50-pip stop, $10 on a 100-pip stop). Always size for the full stop plus all layers.",
            actionLabel = "Trading rules",
            actionScreen = "rules",
        ),
        CoachingTip(
            id = "risk_layered_sum",
            topic = CoachingTopic.RISK,
            title = "Count total layered exposure",
            body = "Five 0.01 entries across a 50-pip zone equal 0.05 total lots (~$25 risk at 50 pips). Plan your balance around full-zone exposure.",
            actionLabel = "Strategies",
            actionScreen = "strategies",
        ),
        CoachingTip(
            id = "risk_partial_math",
            topic = CoachingTopic.RISK,
            title = "Minimum size for 50% partials",
            body = "If a playbook closes 50% at TP1 and runs the rest, 0.02 lots is the smallest size that splits cleanly into 0.01 + 0.01.",
            actionLabel = "Open chart",
            actionScreen = "chart",
        ),
        CoachingTip(
            id = "session_overlap",
            topic = CoachingTopic.SESSIONS,
            title = "London / NY overlap (13:00–17:00 UK)",
            body = "Highest liquidity window for XAUUSD, EURUSD, GBPUSD, and US100. Breakouts follow through cleaner than during quiet rollover hours.",
            actionLabel = "Open chart",
            actionScreen = "chart",
        ),
        CoachingTip(
            id = "session_open_noise",
            topic = CoachingTopic.SESSIONS,
            title = "Wait past the session open spike",
            body = "The first 10–15 minutes of London (08:00 UK) and NY (13:30 UK) often sweep both sides before showing true direction.",
            actionLabel = "Strategies",
            actionScreen = "strategies",
        ),
        CoachingTip(
            id = "session_rollover",
            topic = CoachingTopic.SESSIONS,
            title = "Respect rollover (21:00–23:00 UK)",
            body = "Tight 10–20 pip stops easily get tagged by spread widening during daily rollover even when price barely moves.",
            actionLabel = "Risk guard",
            actionScreen = "rules",
        ),
        CoachingTip(
            id = "pa_htf_first",
            topic = CoachingTopic.PRICE_ACTION,
            title = "Top-down: H4 direction, LTF trigger",
            body = "Mark supply, demand, and key levels on H4/D1 first, then drop to M15/M5 and wait for a rejection or confirmation candle.",
            actionLabel = "Open chart",
            actionScreen = "chart",
        ),
        CoachingTip(
            id = "pa_sweep_close",
            topic = CoachingTopic.PRICE_ACTION,
            title = "Sweep + close beats blind limits",
            body = "Letting price wick beyond a prior high/low and close back inside confirms liquidity was taken before risking capital.",
            actionLabel = "Strategies",
            actionScreen = "strategies",
        ),
        CoachingTip(
            id = "pa_zone_to_zone",
            topic = CoachingTopic.PRICE_ACTION,
            title = "Trade zone to zone, not mid-range",
            body = "Entries in the middle of a range offer poor R:R. Patience at the edges cuts stop distance and expands target room.",
            actionLabel = "Open chart",
            actionScreen = "chart",
        ),
        CoachingTip(
            id = "disc_cool_off",
            topic = CoachingTopic.DISCIPLINE,
            title = "Cool-off after 2 consecutive losses",
            body = "Two quick losses usually mean either choppy conditions or emotional timing. Pausing 3 hours saves more capital than any indicator.",
            actionLabel = "Risk guard",
            actionScreen = "rules",
        ),
        CoachingTip(
            id = "disc_no_widen",
            topic = CoachingTopic.DISCIPLINE,
            title = "Never move a stop further away",
            body = "If price reaches your invalidation level, the idea was wrong. Take the planned 1R loss and stay clear-headed for the next setup.",
            actionLabel = "Open trades",
            actionScreen = "trades",
        ),
        CoachingTip(
            id = "disc_manual_edge",
            topic = CoachingTopic.DISCIPLINE,
            title = "Automation assists — judgment leads",
            body = "No strategy or bot sees breaking news or context like a focused trader. Treat backtests as educational stress tests, never guarantees.",
            actionLabel = "Strategies",
            actionScreen = "strategies",
        ),
        CoachingTip(
            id = "pb_layers_worst",
            topic = CoachingTopic.PLAYBOOKS,
            title = "Layering: know your average price",
            body = "Each added layer moves your average entry and your total risk. Decide the number of layers and the stop before the first one.",
            actionLabel = "Signals",
            actionScreen = "signals",
        ),
        CoachingTip(
            id = "pb_fib_zone",
            topic = CoachingTopic.PLAYBOOKS,
            title = "Tight stops need a plan",
            body = "A tight stop leaves little room for noise. Decide in advance where you will take part off or move to breakeven.",
            actionLabel = "Signals",
            actionScreen = "signals",
        ),
        CoachingTip(
            id = "pb_trend_add",
            topic = CoachingTopic.PLAYBOOKS,
            title = "Never average down blindly",
            body = "Adding to a losing trade grows the risk fastest. Add only when your plan says so and the total risk still fits.",
            actionLabel = "Strategies",
            actionScreen = "strategies",
        ),
        CoachingTip(
            id = "pb_h4_retest",
            topic = CoachingTopic.PLAYBOOKS,
            title = "Wait for confirmation",
            body = "Mark your levels on a higher timeframe first, then wait for price to react on a lower one before entering.",
            actionLabel = "Strategies",
            actionScreen = "strategies",
        ),
        CoachingTip(
            id = "pb_fixed_bracket",
            topic = CoachingTopic.PLAYBOOKS,
            title = "A fixed bracket is not an edge",
            body = "A stop and target of equal size are easy to follow, but costs mean you still need to win more than half the time.",
            actionLabel = "Signals",
            actionScreen = "signals",
        ),
    )

    fun tipsFor(topic: CoachingTopic): List<CoachingTip> =
        if (topic == CoachingTopic.ALL) TIPS else TIPS.filter { it.topic == topic }

    /** Deterministic tip selection by index (day-of-year offset + user taps on Next). */
    fun tipAt(topic: CoachingTopic, index: Int): CoachingTip {
        val list = tipsFor(topic).ifEmpty { TIPS }
        val safe = ((index % list.size) + list.size) % list.size
        return list[safe]
    }

    /** Educational illustrative Gold risk reference for Settings > Widgets (not advice). */
    fun goldLotRiskExample(lots: Double, stopPips: Int = 50): String {
        val riskUsd = lots * 10.0 * stopPips
        val perPip = lots * 10.0
        return String.format(Locale.UK, "%.2f lots ≈ $%.2f/pip · ~$%.0f on a %d-pip Gold stop", lots, perPip, riskUsd, stopPips)
    }
}
