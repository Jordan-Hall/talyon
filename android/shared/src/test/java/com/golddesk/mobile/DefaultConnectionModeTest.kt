package com.golddesk.mobile

import com.golddesk.mobile.data.ConnectionMode
import com.golddesk.mobile.ui.defaultConnectionMode
import com.golddesk.mobile.ui.emulatorNeedsSignIn
import com.golddesk.mobile.ui.emulatorUnavailable
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DefaultConnectionModeTest {
    @Test
    fun aNewAccountConnectsByTheMt5EmulatorWhichPlacesTrades() {
        assertEquals(ConnectionMode.NATIVE, defaultConnectionMode())
    }

    @Test
    fun withoutASignInTheFormSaysSoInsteadOfFallingBackToTheWebTerminal() {
        val words = emulatorNeedsSignIn("Talyon")
        assertTrue(words, words.startsWith("Sign in to Talyon first"))
        assertTrue(words, words.contains("cannot place trades yet"))
    }

    @Test
    fun anUnavailableEmulatorNeverTellsTheUserToChooseTheWebTerminal() {
        val words = emulatorUnavailable("Broker-Live", "Talyon", "Not allowed: no profile.")
        assertTrue(words, words.startsWith("The MT5 emulator is not ready for Broker-Live yet"))
        assertTrue(words, words.contains("Not allowed: no profile."))
        assertFalse(words, words.contains("web terminal", ignoreCase = true))
        assertFalse(emulatorUnavailable("S", "B", null as String?).contains("null"))
        val missing = emulatorUnavailable("Broker-Live", "Talyon", com.golddesk.mobile.hub.HubError(404, "not found"))
        assertTrue(missing, missing.contains("Talyon has no MT5 emulator connection for Broker-Live yet."))
    }
}
