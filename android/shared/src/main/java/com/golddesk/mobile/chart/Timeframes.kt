package com.golddesk.mobile.chart

/**
 * The chart's timeframes: MT5's full list (M1 M2 M3 M4 M5 M6 M10 M12 M15 M20
 * M30, H1 H2 H3 H4 H6 H8 H12, D1 W1 MN1) and any N minutes, hours, days,
 * weeks or months the member adds ("90m", "2D", "3M", TradingView-style).
 * gd-core stores seven of them ([CORE]) and builds every other from the
 * largest stored one that divides it (gd-core `chart_frame`), on the broker's
 * server clock; [frameStart] is the same rule, for live bars here.
 *
 * Favourites are kept in the member's own order (they can be moved); anything
 * that is not a timeframe is dropped on read, so an old or hand-edited value
 * never offers one that cannot load.
 */
object Timeframes {
    /** What the engine stores and a strategy can run on. */
    val CORE = listOf("M1", "M5", "M15", "M30", "H1", "H4", "D1")

    /** Sub-minute tick-aggregated scalp frames (`gd-studies::bars::aggregate_seconds`). */
    val SUB_MINUTE = listOf("S5", "S15", "S30")

    /** MT5's 21 standard timeframes, in its order. */
    val ALL = listOf(
        "M1", "M2", "M3", "M4", "M5", "M6", "M10", "M12", "M15", "M20", "M30",
        "H1", "H2", "H3", "H4", "H6", "H8", "H12", "D1", "W1", "MN1",
    )

    /** Seconds of each of [ALL]; a month is taken as 30 days (for spacing and counts only). */
    val SECONDS: Map<String, Long> = ALL.associateWith { nominalSeconds(it) ?: 0L }

    /** What a new install starts with: the three the owner switches between. */
    val DEFAULT_FAVOURITES = listOf("M15", "H1", "H4")

    /** (group title, timeframes in it), in the picker's order. */
    val GROUPS: List<Pair<String, List<String>>> = listOf(
        "Minutes" to ALL.filter { it.startsWith("M") && !it.startsWith("MN") },
        "Hours" to ALL.filter { it.startsWith("H") },
        "Days" to ALL.filter { it.startsWith("D") || it.startsWith("W") || it.startsWith("MN") },
    )

    private const val MAX_MINUTES = 1439
    private const val MAX_HOURS = 23
    private const val MAX_DAYS = 365
    private const val MAX_WEEKS = 52
    private const val MAX_MONTHS = 12

    /**
     * The canonical name for what was typed or stored: "M15", "h4", "MN", "W1"
     * and the short forms "90m", "2h", "2D", "1W", "3M" (a capital M after the
     * number is months, a small m minutes). 120 minutes is "H2", 24 hours "D1".
     * Null when it is not a timeframe or is out of range.
     */
    fun canonical(raw: String): String? {
        val t = raw.trim()
        if (t.isEmpty() || t.length > 8) return null
        val unit: Char
        val n: Int
        if (t.startsWith("MN", ignoreCase = true)) {
            unit = 'N'; n = if (t.length == 2) 1 else t.substring(2).toIntOrNull() ?: return null
        } else if (t[0].isLetter()) {
            n = t.substring(1).toIntOrNull() ?: return null
            unit = when (t[0]) { 'S', 's' -> 'S'; 'M', 'm' -> 'M'; 'H', 'h' -> 'H'; 'D', 'd' -> 'D'; 'W', 'w' -> 'W'; else -> return null }
        } else {
            val split = t.indexOfFirst { !it.isDigit() }.takeIf { it > 0 } ?: return null
            n = t.substring(0, split).toIntOrNull() ?: return null
            unit = when (t.substring(split)) { "s", "sec" -> 'S'; "m", "min" -> 'M'; "h", "H" -> 'H'; "d", "D" -> 'D'; "w", "W" -> 'W'; "M", "mo", "MN" -> 'N'; else -> return null }
        }
        if (n <= 0) return null
        if (unit == 'S') {
            return if (n in setOf(5, 15, 30)) "S$n" else null
        }
        val (u, v) = when {
            unit == 'M' && n % 1440 == 0 -> 'D' to n / 1440
            unit == 'M' && n % 60 == 0 && n / 60 <= MAX_HOURS -> 'H' to n / 60
            unit == 'H' && n % 24 == 0 -> 'D' to n / 24
            else -> unit to n
        }
        val max = when (u) { 'M' -> MAX_MINUTES; 'H' -> MAX_HOURS; 'D' -> MAX_DAYS; 'W' -> MAX_WEEKS; else -> MAX_MONTHS }
        if (v > max) return null
        return when (u) { 'N' -> "MN$v"; else -> "$u$v" }
    }

    fun isValid(tf: String): Boolean = canonical(tf) == tf

    /** The bar length in seconds (a month as 30 days), or null when it is not a timeframe. */
    fun nominalSeconds(tf: String): Long? {
        val c = canonical(tf) ?: return null
        if (c.startsWith("MN")) return c.substring(2).toLong() * 30 * 86_400
        val n = c.substring(1).toLong()
        return when (c[0]) { 'S' -> n; 'M' -> n * 60; 'H' -> n * 3600; 'D' -> n * 86_400; else -> n * 7 * 86_400 }
    }

    /** Seconds per bar for spacing and countdowns; 15 minutes for anything unreadable. */
    fun seconds(tf: String): Long = nominalSeconds(tf) ?: 900L

    /** The stored timeframe the engine builds [tf] from (itself when stored), as gd-core's ChartFrame::base. */
    fun base(tf: String): String {
        val c = canonical(tf) ?: return "M15"
        if (c in CORE) return c
        if (c.startsWith("D") || c.startsWith("W") || c.startsWith("MN")) return "D1"
        val secs = nominalSeconds(c) ?: return "M1"
        return CORE.filter { it != "D1" }.reversed().firstOrNull {
            val s = SECONDS[it] ?: 0L
            s in 1L..secs && secs % s == 0L
        } ?: "M1"
    }

    /**
     * When the bar holding [time] opens, in unix seconds UTC, on the broker's
     * server clock ([offsetNow] its offset now): gd-core's `frame_start`.
     */
    fun frameStart(time: Long, tf: String, offsetNow: Long): Long {
        val c = canonical(tf) ?: return time
        val offset = serverOffsetAt(time, offsetNow)
        val local = time + offset
        val day = Math.floorDiv(local, 86_400L)
        val midnight = day * 86_400
        val startLocal = when {
            c.startsWith("MN") -> {
                val n = c.substring(2).toLong()
                val (y, m, _) = civilFromDays(day)
                val index = y * 12 + (m - 1)
                val first = Math.floorDiv(index, n) * n
                daysFromCivil(Math.floorDiv(first, 12L), Math.floorMod(first, 12L) + 1, 1) * 86_400
            }
            c.startsWith("W") -> {
                val n = c.substring(1).toLong()
                val sunday = day - weekday(day)
                val week = Math.floorDiv(sunday - 3, 7L)
                (Math.floorDiv(week, n) * n * 7 + 3) * 86_400
            }
            c.startsWith("D") -> { val n = c.substring(1).toLong(); Math.floorDiv(day, n) * n * 86_400 }
            else -> { val p = nominalSeconds(c) ?: 60L; midnight + Math.floorDiv(local - midnight, p) * p }
        }
        return startLocal - offset
    }

    /** A GMT+2/+3 broker keeps New York close: +3 while the US is on summer time. Any other offset is fixed. */
    fun serverOffsetAt(time: Long, offsetNow: Long): Long =
        if (offsetNow == 7200L || offsetNow == 10_800L) (if (usSummerTime(time)) 10_800L else 7200L) else offsetNow

    fun usSummerTime(t: Long): Boolean {
        val (year, _, _) = civilFromDays(Math.floorDiv(t, 86_400L))
        val march = daysFromCivil(year, 3, 1)
        val secondSunday = march + Math.floorMod(7 - weekday(march), 7L) + 7
        val nov = daysFromCivil(year, 11, 1)
        val firstSunday = nov + Math.floorMod(7 - weekday(nov), 7L)
        return t >= secondSunday * 86_400 + 7 * 3600 && t < firstSunday * 86_400 + 6 * 3600
    }

    private fun weekday(days: Long): Long = Math.floorMod(days + 4, 7L)

    private fun daysFromCivil(y0: Long, m: Long, d: Long): Long {
        val y = if (m <= 2) y0 - 1 else y0
        val era = Math.floorDiv(y, 400L)
        val yoe = y - era * 400
        val mp = (m + 9) % 12
        val doy = (153 * mp + 2) / 5 + d - 1
        val doe = yoe * 365 + yoe / 4 - yoe / 100 + doy
        return era * 146_097 + doe - 719_468
    }

    private fun civilFromDays(z0: Long): Triple<Long, Long, Long> {
        val z = z0 + 719_468
        val era = Math.floorDiv(z, 146_097L)
        val doe = z - era * 146_097
        val yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365
        val y = yoe + era * 400
        val doy = doe - (365 * yoe + yoe / 4 - yoe / 100)
        val mp = (5 * doy + 2) / 153
        val d = doy - (153 * mp + 2) / 5 + 1
        val m = if (mp < 10) mp + 3 else mp - 9
        return Triple(if (m <= 2) y + 1 else y, m, d)
    }

    /** Stored favourites in the member's order; null (never set) is the defaults, empty stays empty. */
    fun parseFavourites(stored: String?): List<String> {
        if (stored == null) return DEFAULT_FAVOURITES
        return stored.split(',').mapNotNull { canonical(it) }.distinct()
    }

    fun encodeFavourites(list: List<String>): String = list.mapNotNull { canonical(it) }.distinct().joinToString(",")

    /** The star: add [tf] at the end, or take it off. The order is the member's own. */
    fun toggle(favourites: List<String>, tf: String): List<String> {
        val c = canonical(tf) ?: return favourites
        return if (c in favourites) favourites - c else favourites + c
    }

    /** Move a favourite one place earlier ([by] = -1) or later (+1). */
    fun move(favourites: List<String>, tf: String, by: Int): List<String> {
        val i = favourites.indexOf(tf)
        val j = i + by
        if (i < 0 || j !in favourites.indices) return favourites
        return favourites.toMutableList().apply { removeAt(i); add(j, tf) }
    }

    /** "Add your own": the canonical frame for what was typed, joined to [custom] unless it is already offered. */
    fun addCustom(custom: List<String>, typed: String): List<String>? {
        val c = canonical(typed) ?: return null
        return if (c in ALL || c in custom) custom else custom + c
    }

    /** "15 minutes", "4 hours", "1 day", "2 weeks", "3 months": what the button says to a screen reader. */
    fun words(tf: String): String {
        val c = canonical(tf) ?: return tf
        val (n, unit) = if (c.startsWith("MN")) c.substring(2).toInt() to "month" else c.substring(1).toInt() to when (c[0]) { 'S' -> "second"; 'M' -> "minute"; 'H' -> "hour"; 'D' -> "day"; else -> "week" }
        return if (n == 1) "1 $unit" else "$n ${unit}s"
    }

    /** MT5's candle countdown: "12:04", or "1:02:03" once it is over an hour, "2d 3h" over a day. */
    fun countdown(seconds: Long): String {
        val s = seconds.coerceAtLeast(0)
        return when {
            s >= 86_400 -> "${s / 86_400}d ${(s % 86_400) / 3600}h"
            s >= 3600 -> String.format(java.util.Locale.UK, "%d:%02d:%02d", s / 3600, (s % 3600) / 60, s % 60)
            else -> String.format(java.util.Locale.UK, "%d:%02d", s / 60, s % 60)
        }
    }
}
