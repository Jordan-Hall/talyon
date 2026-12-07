package com.golddesk.mobile

import com.golddesk.mobile.data.Accounts
import com.golddesk.mobile.data.ConnectionMode
import com.golddesk.mobile.data.TradingAccount
import com.golddesk.mobile.data.SessionEndpoint
import com.golddesk.mobile.data.defaultEngineMode
import com.golddesk.mobile.data.sessionEndpoint
import org.junit.Assert.assertNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * REQUIREMENTS 2.12: a fresh install takes prices and bars from the engine on
 * the phone, straight from the broker. A build made without -PownerDeskPreset
 * carries no desk address at all, so nothing can try the owner's old PC.
 */
class NoBakedDeskTest {
    @Test
    fun aDefaultBuildCarriesNoDeskAddress() {
        assertEquals("", BuildConfig.DESK_CORE_URL)
        assertEquals("", BuildConfig.DESK_BRIDGE_URL)
        assertEquals("", Accounts.deskPreset())
    }

    @Test
    fun aFreshInstallGetsItsQuotesAndBarsFromThePhoneEngine() {
        assertEquals("phone", defaultEngineMode(stored = null, storedCoreUrl = "", accounts = emptyList()))
        assertEquals("phone", defaultEngineMode(stored = "", storedCoreUrl = "", accounts = listOf(
            TradingAccount("a1", "Demo", mtLogin = 5, mtServer = "Broker-Demo", connectionMode = ConnectionMode.NATIVE))))
    }

    @Test
    fun aDeskTheUserSavedThemselvesIsKept() {
        assertEquals("remote", defaultEngineMode(null, "http://desk.example:8791", emptyList()))
        assertEquals("remote", defaultEngineMode(null, "", listOf(TradingAccount("d", "Desk", engineUrl = "http://desk.example:8791"))))
        assertEquals("phone", defaultEngineMode("phone", "http://desk.example:8791", emptyList()))
        assertTrue(defaultEngineMode("remote", "", emptyList()) == "remote")
    }

    @Test
    fun aFreshInstallReadsQuotesAndBarsFromThePhoneEngineAndNoRemoteUrl() {
        val mode = defaultEngineMode(null, "", emptyList())
        // Before an MT5 account is connected there is no source at all: the chart asks for one.
        assertNull(sessionEndpoint(mode, coreUrl = "", coreToken = "", phoneEngineRunning = false, phoneUrl = "", phoneToken = ""))
        // Once the phone engine runs, it is the source, on loopback.
        assertEquals(SessionEndpoint("http://127.0.0.1:41000", "t", onPhone = true),
            sessionEndpoint(mode, "", "", phoneEngineRunning = true, phoneUrl = "http://127.0.0.1:41000", phoneToken = "t"))
        // A desk the build was made with never becomes the source.
        assertNull(sessionEndpoint(mode, coreUrl = BuildConfig.DESK_CORE_URL, coreToken = "", phoneEngineRunning = false, phoneUrl = "", phoneToken = ""))
    }
}
