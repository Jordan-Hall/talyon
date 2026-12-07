package com.golddesk.mobile.ui

import com.golddesk.mobile.data.ConnectionMode
import com.golddesk.mobile.data.TradingAccount
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class AccountLoginTest {
    private fun status(
        connected: Boolean = false, brokerUp: Boolean = false, brokerMessage: String? = null,
        sessionError: String? = null, engineError: String? = null, engineRunning: Boolean = false,
    ) = accountStatus(connected, brokerUp, 10_240.5, "USD", brokerMessage, sessionError, engineError, engineRunning)

    @Test
    fun connectedShowsTheBalance() {
        val s = status(connected = true, brokerUp = true)
        assertEquals(Link.CONNECTED, s.link)
        assertEquals("Balance $10,240.50", s.detail)
    }

    @Test
    fun aRefusedLoginSaysWhyAndPointsAtLogInAgain() {
        val s = status(connected = true, brokerMessage = "Invalid account.")
        assertEquals(Link.DOWN, s.link)
        assertEquals("Broker login failed", s.title)
        assertTrue(s.detail, s.detail.startsWith("Invalid account. Log in again"))
    }

    @Test
    fun brokerNotUpYetIsConnecting() {
        assertEquals(Link.CONNECTING, status(connected = true).link)
        assertEquals(Link.CONNECTING, status(engineRunning = true).link)
    }

    @Test
    fun anEngineThatCouldNotStartIsDown() {
        val s = status(engineError = "No connection details saved for this account", engineRunning = false)
        assertEquals(Link.DOWN, s.link)
        assertTrue(s.detail, "No connection details saved" in s.detail)
        assertEquals(Link.DOWN, status().link)
    }

    /** 29 Nov: the card read "Connected" for the live account with the demo's balance under it. */
    @Test
    fun anEngineOnAnotherAccountIsNeverShownAsConnected() {
        val s = accountStatus(true, true, 290.87, "GBP", null, null, null, true, expectedLogin = 10_000_003, engineLogin = 10_000_001)
        assertEquals(Link.DOWN, s.link)
        assertEquals("Not on this account", s.title)
        assertTrue(s.detail, "10000001" in s.detail)
        assertTrue(s.detail, "Do not arm" in s.detail)
    }

    @Test
    fun theSameAccountOrOneNotKnownYetStaysConnected() {
        assertEquals(Link.CONNECTED, accountStatus(true, true, 1.0, "USD", null, null, null, true, expectedLogin = 5, engineLogin = 5).link)
        assertEquals(Link.CONNECTED, accountStatus(true, true, 1.0, "USD", null, null, null, true, expectedLogin = 5, engineLogin = 0).link)
        assertEquals(Link.CONNECTED, accountStatus(true, true, 1.0, "USD", null, null, null, true, expectedLogin = 0, engineLogin = 7).link)
    }

    @Test
    fun whatALoginReportsNeverCarriesThePassword() {
        val a = saved.copy(mtPassword = "hunter2-secret")
        val report = loginReport(a, typed = "typed-secret", stage = "start")
        assertTrue(report.toString(), report.values.none { "secret" in it })
        assertEquals("true", report["login.typed_new"])
        assertEquals("true", report["login.has_saved"])
        assertEquals("10000001", report["mt5.login"])
    }

    /** Owner, 29 Nov: a switch must say what it does, so an armed account is never left or swapped by accident. */
    @Test
    fun switchingAwayFromAnArmedAccountSaysSoOnTheWarningAndTheButton() {
        val armed = switchWords(inUse = false, leavingName = "Live USD", toName = "Demo", armed = true)!!
        assertTrue(armed.loud)
        assertTrue(armed.warning, "Live USD is armed" in armed.warning && "Demo starts disarmed" in armed.warning)
        assertEquals("Disarm Live USD and switch", armed.action)
        val quiet = switchWords(inUse = false, leavingName = "Live USD", toName = "Demo", armed = false)!!
        assertEquals(false, quiet.loud)
        assertEquals("Switch to Demo", quiet.action)
        assertEquals(null, switchWords(inUse = true, leavingName = "Live USD", toName = "Live USD", armed = true))
        assertTrue(switchWords(false, null, "Demo", true)!!.warning.startsWith("the account in use is armed"))
    }

    private val saved = TradingAccount("a1", "Main", connectionMode = ConnectionMode.NATIVE, mtLogin = 10_000_001, mtServer = "VantageInternational-Demo",
        mtPassword = "old", nativeProfile = "{\"old\":true}")

    @Test
    fun aNewPasswordReplacesTheSavedOneAndAnEmptyOneKeepsIt() {
        assertEquals("new", withNewLogin(saved, "new").mtPassword)
        assertEquals("old", withNewLogin(saved, "").mtPassword)
        assertThrows(IllegalArgumentException::class.java) { withNewLogin(saved.copy(mtPassword = ""), "") }
    }

    @Test
    fun freshEmulatorDetailsKeepTheSameRow() {
        val fresh = TradingAccount("other-id", "10000001 on VantageInternational-Demo", connectionMode = ConnectionMode.NATIVE,
            mtLogin = 10_000_001, mtServer = "VantageInternational-Demo", nativeProfile = "{\"new\":true}")
        val merged = withNewLogin(saved, "new", fresh)
        assertEquals("a1", merged.id)
        assertEquals("Main", merged.name)
        assertEquals("{\"new\":true}", merged.nativeProfile)
        assertEquals("new", merged.mtPassword)
    }
}
