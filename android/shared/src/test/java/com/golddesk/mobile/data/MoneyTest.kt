package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Test

class MoneyTest {
    @Test fun moneyIsShownInTheAccountCurrencyNeverAssumedDollars() {
        assertEquals("£1,234.50", Money.format(1234.5, "GBP"))
        assertEquals("€4.10", Money.format(4.1, "eur"))
        assertEquals("\$4.10", Money.format(4.1, "USD"))
        assertEquals("4.10 CHF", Money.format(4.1, "CHF"))
        assertEquals("4.10", Money.format(4.1, ""))
    }

    @Test fun theSignGoesBeforeTheCurrencySign() {
        assertEquals("−£2.13", Money.format(-2.13, "GBP"))
        assertEquals("+£5.00", Money.format(5.0, "GBP", signed = true))
        assertEquals("£0.00", Money.format(0.001, "GBP", signed = true))
        assertEquals("−2.13 CHF", Money.format(-2.13, "CHF"))
        assertEquals("+£420", Money.format(420.0, "GBP", signed = true, decimals = 0))
        assertEquals("—", Money.format(Double.NaN, "GBP"))
    }

    @Test fun signedWordsCarryAnArrowAsWellAsTheSign() {
        assertEquals("▲ +£24.57", Money.words(24.57, "GBP"))
        assertEquals("▼ −2.13 CHF", Money.words(-2.13, "CHF"))
        assertEquals("£0.00", Money.words(0.0, "GBP"))
    }
}
