package com.golddesk.mobile.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

class EngineLinkReportTest {
    private val timedOut = "transport unavailable: web-terminal connection: IO error: Connection timed out (os error 110); waiting 1s before dialling again after 1 failed connection attempts"

    @Test
    fun aRetryCountdownIsTheSameReason() {
        val later = timedOut.replace("waiting 1s", "waiting 15s").replace("after 1 failed", "after 4 failed")
        assertEquals(EngineLinkReport.key(false, timedOut, 0, false), EngineLinkReport.key(false, later, 0, false))
    }

    @Test
    fun aNewReasonAnotherAccountOrALinkComingUpIsReported() {
        val down = EngineLinkReport.key(false, timedOut, 0, false)
        assertNotEquals(down, EngineLinkReport.key(false, "login refused; check the account number, password and server (challenge rejected with status 11)", 0, false))
        assertNotEquals(down, EngineLinkReport.key(true, null, 10_000_003, false))
        assertNotEquals(EngineLinkReport.key(true, null, 10_000_003, false), EngineLinkReport.key(true, null, 10_000_001, true))
    }

    @Test
    fun anOldReasonIsForgottenOnceTheLinkIsUp() {
        assertEquals(EngineLinkReport.key(true, null, 5, false), EngineLinkReport.key(true, timedOut, 5, false))
    }

    @Test
    fun theWrongAccountIsNamedAheadOfTheLinkState() {
        assertEquals("mt5.account.mismatch", EngineLinkReport.name(transportUp = true, wrongAccount = true))
        assertEquals("mt5.engine.link_up", EngineLinkReport.name(transportUp = true, wrongAccount = false))
        assertEquals("mt5.engine.link_down", EngineLinkReport.name(transportUp = false, wrongAccount = false))
    }
}
