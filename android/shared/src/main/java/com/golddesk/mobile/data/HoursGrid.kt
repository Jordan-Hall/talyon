package com.golddesk.mobile.data

import java.util.Locale

/**
 * The trading-hours grid: Monday to Friday (and the weekend for markets that
 * trade it) by five blocks of the UK day. A painted grid saves into
 * [Session.ukHours], which the engine checks before every entry in UK time,
 * British Summer Time included. Kept free of Compose so it can be tested.
 */
object HoursGrid {
    /** [start, end) minutes of the UK day, with their labels. */
    data class Block(val start: Int, val end: Int, val label: String)

    val BLOCKS = listOf(
        Block(0, 7 * 60, "00–07"),
        Block(7 * 60, 12 * 60, "07–12"),
        Block(12 * 60, 17 * 60, "12–17"),
        Block(17 * 60, 20 * 60, "17–20"),
        Block(20 * 60, 24 * 60, "20–24"),
    )
    val DAYS = listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
    private const val ALL = 0b1_1111

    /** The market opens marked on the grid, in UK time. */
    data class Open(val name: String, val minute: Int) {
        val block: Int get() = blockOf(minute)
        val time: String get() = String.format(Locale.UK, "%02d:%02d", minute / 60, minute % 60)
    }
    val OPENS = listOf(Open("London", 8 * 60), Open("New York", 14 * 60 + 30))

    fun blockOf(minuteOfDay: Int): Int = BLOCKS.indexOfFirst { minuteOfDay >= it.start && minuteOfDay < it.end }.let { if (it < 0) BLOCKS.lastIndex else it }

    /** Weekday 07–17: the London and New York sessions. The grid's start for a strategy that had any hour off. */
    fun defaultMask(weekends: Boolean): List<Int> {
        val day = (1 shl 1) or (1 shl 2)
        return List(7) { if (it < 5 || weekends) day else 0 }
    }

    /** Show Saturday and Sunday rows: the market trades them, or the session already uses them. */
    fun showsWeekend(s: Session, marketTradesWeekends: Boolean): Boolean =
        marketTradesWeekends || s.ukHours?.drop(5)?.any { it and ALL != 0 } == true ||
            (s.ukHours == null && (s.days.getOrElse(5) { false } || s.days.getOrElse(6) { false }))

    /**
     * The grid as it should show for [s]. A painted session shows itself. An
     * older one-window session is shown in UK time: [serverOffsetMinutes] turns
     * its broker clock into UTC, and the UK is taken on winter time, so a
     * block is on when its middle falls in the window. Any hour shows every
     * block on its days.
     */
    fun mask(s: Session, serverOffsetMinutes: Int = 0): List<Int> {
        s.ukHours?.let { m -> return List(7) { (m.getOrElse(it) { 0 }) and ALL } }
        val days = (0 until 7).map { s.days.getOrElse(it) { true } }.let { d -> if (d.none { it }) List(7) { true } else d }
        if (s.startMinute == s.endMinute) return days.map { if (it) ALL else 0 }
        return days.map { on ->
            if (!on) 0 else BLOCKS.foldIndexed(0) { i, acc, b ->
                val brokerMinute = ((b.start + b.end) / 2 + serverOffsetMinutes).mod(1440)
                if (inWindow(s, brokerMinute)) acc or (1 shl i) else acc
            }
        }
    }

    private fun inWindow(s: Session, minute: Int): Boolean =
        if (s.startMinute < s.endMinute) minute >= s.startMinute && minute < s.endMinute
        else minute >= s.startMinute || minute < s.endMinute

    fun isOn(mask: List<Int>, day: Int, block: Int): Boolean = (mask.getOrElse(day) { 0 } shr block) and 1 == 1

    /**
     * [s] with one cell set. The last cell on cannot be switched off: a grid
     * with nothing on would never trade, so it returns null instead.
     */
    fun set(s: Session, mask: List<Int>, day: Int, block: Int, on: Boolean): Session? =
        setMask(mask, day, block, on)?.let { painted(s, it) }

    /** [mask] with one cell set, or null when that would leave nothing on. */
    fun setMask(mask: List<Int>, day: Int, block: Int, on: Boolean): List<Int>? {
        val next = List(7) { i -> val m = mask.getOrElse(i) { 0 } and ALL; if (i != day) m else if (on) m or (1 shl block) else m and (1 shl block).inv() }
        return if (next.all { it == 0 }) null else next
    }

    /** Every block on, every day: how a channel with no painted hours shows. */
    val EVERY_HOUR: List<Int> = List(7) { ALL }

    /** A channel's grid as shown: its painted hours, or every block when it has none. */
    fun channelMask(ukHours: List<Int>?): List<Int> =
        ukHours?.takeIf { it.size == 7 }?.map { it and ALL } ?: EVERY_HOUR

    /** What a channel saves: null (every hour) when every block is on, so an untouched grid writes nothing. */
    fun channelSaved(mask: List<Int>): List<Int>? = mask.map { it and ALL }.takeUnless { m -> m.all { it == ALL } }

    /** "Every hour" for a channel with no painted hours, else [line]. */
    fun channelLine(ukHours: List<Int>?): String = ukHours?.let { line(it) } ?: "Every hour"

    /** [s] saved as a painted grid. The broker window is cleared and the days follow the rows, so nothing else reads stale hours. */
    fun painted(s: Session, mask: List<Int>): Session =
        s.copy(startMinute = 0, endMinute = 0, days = mask.map { it and ALL != 0 }, ukHours = mask.map { it and ALL })

    /** Every block on the shown days. */
    fun everyHour(s: Session, weekends: Boolean): Session = painted(s, List(7) { if (it < 5 || weekends) ALL else 0 })

    fun problem(s: Session): String? {
        val m = s.ukHours ?: return null
        if (m.size != 7) return "Paint the hours for each day"
        if (m.all { it and ALL == 0 }) return "Switch on at least one block of hours"
        return null
    }

    /** "07:00–17:00 UK, Mon–Fri" / "Every hour, Mon–Fri" / "Painted hours, UK time". */
    fun line(m: List<Int>): String {
        val active = (0 until 7).filter { m.getOrElse(it) { 0 } and ALL != 0 }
        if (active.isEmpty()) return "No hours on"
        val masks = active.map { m[it] and ALL }.distinct()
        val dayWords = when (active) {
            (0 until 7).toList() -> "every day"
            (0 until 5).toList() -> "Mon–Fri"
            else -> active.joinToString(", ") { DAYS[it] }
        }
        if (masks.size != 1) return "Painted hours, UK time, $dayWords"
        val mask = masks.single()
        if (mask == ALL) return "Every hour, $dayWords"
        val runs = mutableListOf<Pair<Int, Int>>()
        for (i in BLOCKS.indices) if ((mask shr i) and 1 == 1) {
            if (runs.isNotEmpty() && runs.last().second == BLOCKS[i].start) runs[runs.lastIndex] = runs.last().first to BLOCKS[i].end
            else runs += BLOCKS[i].start to BLOCKS[i].end
        }
        fun hm(x: Int) = String.format(Locale.UK, "%02d:%02d", x / 60, x % 60)
        return runs.joinToString(" and ") { "${hm(it.first)}–${hm(it.second)}" } + " UK, $dayWords"
    }
}
