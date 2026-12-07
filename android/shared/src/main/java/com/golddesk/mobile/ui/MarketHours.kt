package com.golddesk.mobile.ui

import java.time.DayOfWeek
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * The closes a market has every day and every week, so a price that is old
 * because the market is shut is not reported as a fault. Only the hours that
 * are the same at every broker: holidays and crypto are never called closed.
 */
object MarketHours {
    private val NEW_YORK = ZoneId.of("America/New_York")
    private val DAILY_BREAK = Regex("^(XAU|XAG|XPT|XPD|GOLD|SILVER|NAS|USTEC|US100|US30|US500|US2000|SPX|SP500|DJ|WTI|BRENT|XTI|XBR|USOIL|USOUSD|UKOIL|CL-OIL).*")
    private const val MONEY = "USD|EUR|GBP|JPY|CHF|AUD|NZD|CAD"
    private val FX = Regex("^($MONEY)($MONEY)([^A-Z].*)?")

    /** When [symbol] reopens, or null when it should be trading at [nowMs]. */
    fun reopensAt(symbol: String, nowMs: Long): Instant? {
        val s = symbol.uppercase(Locale.ROOT)
        val breaksDaily = DAILY_BREAK.matches(s)
        if (!breaksDaily && !FX.matches(s)) return null
        val openHour = if (breaksDaily) 18 else 17
        val ny = Instant.ofEpochMilli(nowMs).atZone(NEW_YORK)
        val days = when (ny.dayOfWeek) {
            DayOfWeek.SATURDAY -> 1L
            DayOfWeek.SUNDAY -> if (ny.hour < openHour) 0L else return null
            DayOfWeek.FRIDAY -> if (ny.hour >= 17) 2L else return null
            else -> if (breaksDaily && ny.hour == 17) 0L else return null
        }
        return ny.toLocalDate().plusDays(days).atTime(openHour, 0).atZone(NEW_YORK).toInstant()
    }

    /** "23:00", or "Sunday 23:00" on another day, on this phone's clock. */
    fun clock(at: Instant, nowMs: Long, zone: ZoneId = ZoneId.systemDefault()): String {
        val there = at.atZone(zone)
        val today = Instant.ofEpochMilli(nowMs).atZone(zone).toLocalDate()
        return there.format(DateTimeFormatter.ofPattern(if (there.toLocalDate() == today) "HH:mm" else "EEEE HH:mm", Locale.UK))
    }
}
