package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class AuthChecksTest {
    @Test fun emailNeedsANameASiteAndADot() {
        for (bad in listOf("", "ann", "ann@", "ann@example", "a b@example.com")) assertNotNull(bad, AuthChecks.email(bad))
        assertNull(AuthChecks.email(" ann@example.com "))
    }

    @Test fun passwordSaysHowManyMore() {
        assertEquals("5 more characters needed.", AuthChecks.newPassword("short"))
        assertEquals("1 more character needed.", AuthChecks.newPassword("ninechars"))
        assertNull(AuthChecks.newPassword("ten chars!"))
        assertEquals("Long enough.", AuthChecks.newPasswordHelp("ten chars!"))
    }
}
