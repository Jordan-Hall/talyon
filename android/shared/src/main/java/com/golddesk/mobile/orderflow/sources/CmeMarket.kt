package com.golddesk.mobile.orderflow.sources

import java.time.DayOfWeek
import java.time.LocalDate
import java.time.YearMonth
import java.time.temporal.TemporalAdjusters
import java.util.Locale

/**
 * The markets a member's own CME data covers. The engine holds the same table
 * and roll rules (crates/talyon-orderflow/src/markets.rs); CmeMarketTest
 * checks this copy against the same hand-worked dates.
 */
enum class CmeMarket(
    val sym: String, val root: String,
    /** The smaller contract on the same price, or "". */
    val micro: String,
    /** The depth feed's exchange suffix. */
    val venue: String,
    /** What the exchange is called when it is billed. */
    val exchange: String,
    val label: String, val decimals: Int, private val months: String, private val rule: Rule, val aliases: List<String>,
) {
    GOLD("XAUUSD", "GC", "MGC", "XCEC", "COMEX", "gold", 1, "GJMQVZ", Rule.GOLD, listOf("XAUUSD", "GOLD")),
    SILVER("XAGUSD", "SI", "", "XCEC", "COMEX", "silver", 3, "HKNUZ", Rule.NOTICE, listOf("XAGUSD", "SILVER")),
    US500("US500", "ES", "MES", "XCME", "CME", "S&P 500", 2, "HMUZ", Rule.INDEX, listOf("US500", "SP500", "SPX500", "USA500")),
    NAS100("NAS100", "NQ", "MNQ", "XCME", "CME", "Nasdaq 100", 2, "HMUZ", Rule.INDEX, listOf("NAS100", "US100", "USTEC", "NDX100", "USTECH")),
    US30("US30", "YM", "MYM", "XCBT", "CBOT", "Dow Jones", 0, "HMUZ", Rule.INDEX, listOf("US30", "DJ30", "WS30", "USA30")),
    USOIL("USOIL", "CL", "MCL", "XNYM", "NYMEX", "US crude oil", 2, "FGHJKMNQUVXZ", Rule.CRUDE, listOf("USOIL", "XTIUSD", "WTI", "USOUSD", "CL-OIL", "WTICASH")),
    EURUSD("EURUSD", "6E", "", "XCME", "CME", "euro", 5, "HMUZ", Rule.CURRENCY, listOf("EURUSD")),
    GBPUSD("GBPUSD", "6B", "", "XCME", "CME", "pound", 4, "HMUZ", Rule.CURRENCY, listOf("GBPUSD")),
    AUDUSD("AUDUSD", "6A", "", "XCME", "CME", "Australian dollar", 5, "HMUZ", Rule.CURRENCY, listOf("AUDUSD"));

    enum class Rule { GOLD, NOTICE, INDEX, CURRENCY, CRUDE }

    val gold: Boolean get() = rule == Rule.GOLD
    /** At the start of one: "Gold", "S&P 500". */
    val title: String get() = label.replaceFirstChar { it.uppercase(Locale.UK) }
    val ownWords: String get() = "Your own data ($exchange futures)"
    /** Added to "your subscription may not include …" for exchanges sold on top of COMEX. */
    val billed: String get() = if (gold) "" else " (providers may bill each exchange separately)"

    fun price(v: Double): String = String.format(Locale.UK, "%,.${decimals}f", v)

    /** The contract to follow, for a member who prefers the standard or the micro one. */
    fun active(preferred: GoldRoot, today: LocalDate): GoldContract {
        if (gold) return GoldRoll.active(preferred, today)
        val code = if (preferred == GoldRoot.MGC && micro.isNotEmpty()) micro else root
        var ym = YearMonth.from(today)
        repeat(30) {
            if (listed(ym)) {
                val c = GoldContract(code, ym.year, ym.monthValue)
                if (today.isBefore(rollDate(c))) return c
            }
            ym = ym.plusMonths(1)
        }
        error("no active $label month found")
    }

    /** The first day [active] moves past [c]. */
    fun rollDate(c: GoldContract): LocalDate {
        val ym = YearMonth.of(c.year, c.month)
        return when (rule) {
            Rule.GOLD -> GoldRoll.rollDate(c)
            Rule.NOTICE -> before(ym.atDay(1), 6)
            Rule.INDEX -> nth(ym, DayOfWeek.FRIDAY, 3).minusDays(4).let { if (business(it)) it else before(it, 1) }
            Rule.CURRENCY -> before(nth(ym, DayOfWeek.WEDNESDAY, 3), 7)
            Rule.CRUDE -> ym.minusMonths(1).atDay(25).let { before(it, if (business(it)) 8 else 9) }
        }
    }

    fun next(c: GoldContract): GoldContract {
        if (gold) return GoldRoll.next(c)
        var ym = YearMonth.of(c.year, c.month).plusMonths(1)
        while (!listed(ym)) ym = ym.plusMonths(1)
        return GoldContract(c.code, ym.year, ym.monthValue)
    }

    private fun listed(ym: YearMonth) = GoldContract.MONTH_CODES[ym.monthValue - 1] in months

    companion object {
        val ALL: List<CmeMarket> = entries

        fun byRoot(code: String): CmeMarket? = entries.firstOrNull { it.root == code || (code.isNotEmpty() && it.micro == code) }

        /**
         * The market a broker's symbol is, whatever its suffix: "NAS100.r",
         * "XAUUSDm". A longer name is something else: "US300", "EURUSDT".
         * Any XAUUSD name is gold, as it always has been.
         */
        fun forChart(symbol: String): CmeMarket? {
            val raw = symbol.trim()
            val up = raw.uppercase(Locale.ROOT)
            return entries.firstOrNull { m ->
                m.aliases.any { a ->
                    if (!up.startsWith(a)) return@any false
                    val tail = raw.substring(a.length)
                    tail.isEmpty() || !(tail[0] in 'a'..'z' || tail[0] in 'A'..'Z' || tail[0] in '0'..'9') || (tail.length == 1 && tail[0] in 'a'..'z')
                }
            } ?: GOLD.takeIf { up.startsWith("XAUUSD") }
        }

        private fun nth(ym: YearMonth, day: DayOfWeek, n: Int): LocalDate = ym.atDay(1).with(TemporalAdjusters.dayOfWeekInMonth(n, day))

        private fun goodFriday(y: Int): LocalDate {
            val a = y % 19; val b = y / 100; val c = y % 100
            val h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30
            val l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7
            val k = (a + 11 * h + 22 * l) / 451
            val n = h + l - 7 * k + 114
            return LocalDate.of(y, n / 31, n % 31 + 1).minusDays(2)
        }

        /** A US exchange holiday, on the weekday it is kept. */
        private fun holiday(d: LocalDate): Boolean {
            val y = d.year
            fun kept(year: Int, m: Int, day: Int): LocalDate = LocalDate.of(year, m, day).let {
                when (it.dayOfWeek) { DayOfWeek.SATURDAY -> it.minusDays(1); DayOfWeek.SUNDAY -> it.plusDays(1); else -> it }
            }
            fun day(m: Int, w: DayOfWeek, n: Int) = nth(YearMonth.of(y, m), w, n)
            return d in listOf(
                kept(y, 1, 1), day(1, DayOfWeek.MONDAY, 3), day(2, DayOfWeek.MONDAY, 3), goodFriday(y),
                LocalDate.of(y, 5, 31).with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY)),
                kept(y, 6, 19), kept(y, 7, 4), day(9, DayOfWeek.MONDAY, 1), day(11, DayOfWeek.THURSDAY, 4), kept(y, 12, 25), kept(y + 1, 1, 1),
            )
        }

        private fun business(d: LocalDate) = GoldRoll.isBusinessDay(d) && !holiday(d)

        private fun before(d: LocalDate, n: Int): LocalDate {
            var x = d
            repeat(n) { do x = x.minusDays(1) while (!business(x)) }
            return x
        }
    }
}
