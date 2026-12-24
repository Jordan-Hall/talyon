package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TelegramPhoneTest {
    private val uk = { digits: String -> digits.takeIf { it.length == 11 && it.startsWith("0") }?.let { "+44" + it.drop(1) } }

    @Test fun aNumberIsTakenHoweverItIsTyped() {
        for (typed in listOf("+44 7700 900123", "0044 7700 900123", "07700 900123", "+44 (7700) 900-123"))
            assertEquals(typed, "+447700900123", telegramPhone(typed, uk))
    }

    @Test fun anUnfinishedOrUnknownNumberIsNot() {
        for (typed in listOf("", "+", "+44", "07700", "7700900123", "hello")) assertNull(typed, telegramPhone(typed, uk))
    }
}
