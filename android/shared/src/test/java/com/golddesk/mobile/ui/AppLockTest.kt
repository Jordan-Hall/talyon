package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AppLockTest {
    @Test
    fun pinValidationRequiresExactlyFourDigits() {
        assertTrue(AppLockCrypto.isValidPin("1234"))
        assertTrue(AppLockCrypto.isValidPin("0000"))
        assertFalse(AppLockCrypto.isValidPin("123"))
        assertFalse(AppLockCrypto.isValidPin("12345"))
        assertFalse(AppLockCrypto.isValidPin("12a4"))
        assertFalse(AppLockCrypto.isValidPin(""))
    }

    @Test
    fun saltedPinHashVerifiesExactPinOnly() {
        val saltA = AppLockCrypto.generateSalt()
        val saltB = AppLockCrypto.generateSalt()
        assertNotEquals(saltA, saltB)

        val hashA = AppLockCrypto.hashPin("4829", saltA)
        val hashB = AppLockCrypto.hashPin("4829", saltB)
        assertNotEquals(hashA, hashB)
        assertNotEquals("4829", hashA)

        assertTrue(AppLockCrypto.verifyPin("4829", saltA, hashA))
        assertFalse(AppLockCrypto.verifyPin("4828", saltA, hashA))
        assertFalse(AppLockCrypto.verifyPin("4829", saltB, hashA))
        assertFalse(AppLockCrypto.verifyPin("", saltA, hashA))
    }

    @Test
    fun relockRespectsEnabledFlagAndGracePeriod() {
        assertFalse(AppLockCrypto.shouldRelock(enabled = false, backgroundedAtMs = 1000L, nowMs = 50000L, graceSeconds = 0))
        assertFalse(AppLockCrypto.shouldRelock(enabled = true, backgroundedAtMs = 0L, nowMs = 50000L, graceSeconds = 0))
        assertTrue(AppLockCrypto.shouldRelock(enabled = true, backgroundedAtMs = 1000L, nowMs = 1001L, graceSeconds = 0))
        assertFalse(AppLockCrypto.shouldRelock(enabled = true, backgroundedAtMs = 10_000L, nowMs = 25_000L, graceSeconds = 30))
        assertTrue(AppLockCrypto.shouldRelock(enabled = true, backgroundedAtMs = 10_000L, nowMs = 40_000L, graceSeconds = 30))
    }

    @Test
    fun summaryReflectsStateAndMode() {
        assertEquals("Off", AppLockCrypto.summary(false, AppLockCrypto.MODE_EITHER, true))
        assertEquals("On · Biometric + PIN", AppLockCrypto.summary(true, AppLockCrypto.MODE_EITHER, true))
        assertEquals("On · PIN only", AppLockCrypto.summary(true, AppLockCrypto.MODE_PIN, true))
        assertEquals("On · Biometric only", AppLockCrypto.summary(true, AppLockCrypto.MODE_BIOMETRIC, false))
    }
}
