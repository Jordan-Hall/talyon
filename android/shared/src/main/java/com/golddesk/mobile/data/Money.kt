package com.golddesk.mobile.data

import java.util.Locale
import kotlin.math.abs

/**
 * Every money figure the app shows, in the account's own currency: "£4.10"
 * for the currencies with a sign (GBP, USD, EUR), "4.10 CHF" for the rest and
 * a bare "4.10" when the currency is not known. Never assumes dollars.
 */
object Money {
    private const val MINUS = "\u2212"

    /** "£" for GBP, "$" USD, "€" EUR; null for the rest. */
    fun sign(currency: String): String? = when (currency.trim().uppercase(Locale.ROOT)) {
        "GBP" -> "£"
        "USD" -> "$"
        "EUR" -> "€"
        else -> null
    }

    /** "£1,234.50", "−£2.13", with [signed] "+£5.00"; "4.10 CHF"; "4.10". */
    fun format(value: Double, currency: String, signed: Boolean = false, decimals: Int = 2): String {
        if (!value.isFinite()) return "—"
        val digits = decimals.coerceIn(0, 8)
        val body = String.format(Locale.UK, "%,.${digits}f", abs(value))
        val zero = body.all { it == '0' || it == '.' || it == ',' }
        val lead = when { zero -> ""; value < 0 -> MINUS; signed -> "+"; else -> "" }
        val ccy = currency.trim().uppercase(Locale.ROOT)
        val sign = sign(ccy)
        return when {
            sign != null -> lead + sign + body
            ccy.isEmpty() -> lead + body
            else -> "$lead$body $ccy"
        }
    }

    /** "▲ +£24.57" / "▼ −£2.13" / "£0.00": money with its arrow and sign, for gains and losses. */
    fun words(value: Double, currency: String, decimals: Int = 2): String {
        val text = format(value, currency, signed = true, decimals = decimals)
        return when { text.startsWith("+") -> "▲ $text"; text.startsWith(MINUS) -> "▼ $text"; else -> text }
    }
}
