package com.golddesk.mobile.orderflow.sources

import java.time.DayOfWeek
import java.time.LocalDate
import java.time.YearMonth
import java.time.format.TextStyle
import java.util.Locale

/** COMEX gold futures: GC (100 oz) or MGC (10 oz). */
enum class GoldRoot(val code: String, val words: String) {
    GC("GC", "Gold (GC, 100 oz)"),
    MGC("MGC", "Micro gold (MGC, 10 oz)"),
}

/** One futures contract month: gold, or any other [CmeMarket]. */
data class GoldContract(val code: String, val year: Int, val month: Int) {
    constructor(root: GoldRoot, year: Int, month: Int) : this(root.code, year, month)

    val market: CmeMarket = requireNotNull(CmeMarket.byRoot(code)) { "not a market: $code" }

    init { require(month in 1..12) }

    val letter: Char get() = MONTH_CODES[month - 1]

    /** The engine's and Databento's symbol: `GCZ6` (one year digit, as CME's Globex symbols). */
    val engineSymbol: String get() = "$code$letter${year % 10}"

    /** dxFeed's symbol: `/GCZ26:XCEC` (two year digits, the exchange's namespace). */
    val dxFeedSymbol: String get() = "/$code$letter${String.format(Locale.ROOT, "%02d", year % 100)}:${market.venue}"

    /** First notice day: the last business day of the month before the contract month. */
    val firstNoticeDay: LocalDate get() = GoldRoll.lastBusinessDay(YearMonth.of(year, month).minusMonths(1))

    /** Last trading day: the third last business day of the contract month. */
    val lastTradingDay: LocalDate get() = GoldRoll.businessDaysBefore(GoldRoll.lastBusinessDay(YearMonth.of(year, month)), 2)

    /** "December 2026 (GCZ6)". */
    val words: String get() = YearMonth.of(year, month).month.getDisplayName(TextStyle.FULL, Locale.UK) + " $year ($engineSymbol)"

    companion object {
        /** CME month codes, January to December. */
        const val MONTH_CODES = "FGHJKMNQUVXZ"
    }
}

/**
 * Which gold contract to show. COMEX gold trades most in the even months
 * (February, April, June, August, October, December). Traders leave the
 * front month before first notice day so they are not handed metal, so the
 * busiest contract moves to the next even month a few days before it.
 *
 * Rule: use the nearest active month whose first notice day is more than
 * [ROLL_BUSINESS_DAYS] business days away; on that day and after, use the
 * next one. Business days here are Monday to Friday: exchange holidays are
 * not counted, so a roll can come a day early around one.
 */
object GoldRoll {
    val ACTIVE_MONTHS = listOf(2, 4, 6, 8, 10, 12)
    const val ROLL_BUSINESS_DAYS = 5

    fun active(root: GoldRoot, today: LocalDate, rollBusinessDays: Int = ROLL_BUSINESS_DAYS): GoldContract {
        var ym = YearMonth.from(today)
        repeat(30) {
            if (ym.monthValue in ACTIVE_MONTHS) {
                val c = GoldContract(root, ym.year, ym.monthValue)
                if (today.isBefore(rollDate(c, rollBusinessDays))) return c
            }
            ym = ym.plusMonths(1)
        }
        error("no active gold month found")
    }

    /** The first day [active] moves past [c]. */
    fun rollDate(c: GoldContract, rollBusinessDays: Int = ROLL_BUSINESS_DAYS): LocalDate =
        businessDaysBefore(c.firstNoticeDay, rollBusinessDays)

    /** The contract after [c] in the active cycle. */
    fun next(c: GoldContract): GoldContract {
        var ym = YearMonth.of(c.year, c.month).plusMonths(1)
        while (ym.monthValue !in ACTIVE_MONTHS) ym = ym.plusMonths(1)
        return GoldContract(c.code, ym.year, ym.monthValue)
    }

    fun isBusinessDay(d: LocalDate): Boolean = d.dayOfWeek != DayOfWeek.SATURDAY && d.dayOfWeek != DayOfWeek.SUNDAY

    fun lastBusinessDay(ym: YearMonth): LocalDate {
        var d = ym.atEndOfMonth()
        while (!isBusinessDay(d)) d = d.minusDays(1)
        return d
    }

    /** [n] business days before [d] (n = 0 is [d]). */
    fun businessDaysBefore(d: LocalDate, n: Int): LocalDate {
        var x = d
        var left = n
        while (left > 0) {
            x = x.minusDays(1)
            if (isBusinessDay(x)) left--
        }
        return x
    }
}
