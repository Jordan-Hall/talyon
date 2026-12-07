package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SendStateTest {
    @Test fun onlyABrokerOkIsConfirmed() {
        val s = SendState.of(BrokerResult(ok = true, retcode = 10009, order = 7, position = 42))
        assertEquals(SendState.Confirmed(42, null), s)
        assertTrue(s.words().startsWith("Confirmed by the broker"))
        assertTrue(s.done)
    }

    @Test fun aBrokerNoIsRefusedWithItsReason() {
        val s = SendState.of(BrokerResult(ok = false, retcode = 10018, error = "Market closed"))
        assertTrue(s is SendState.Refused)
        assertEquals("Refused: the market is closed.", s.words())
        assertFalse(s.done)
    }

    @Test fun aRefusalNeverReadsAsNoReason() {
        val s = SendState.of(BrokerResult(ok = false, retcode = 10006))
        assertEquals("Refused: broker code 10006", s.words())
    }

    @Test fun aTimeoutOrUncertainIsUnknownNotPlaced() {
        assertTrue(SendState.of(java.io.IOException("timeout")) is SendState.Unknown)
        assertTrue(SendState.of(CoreError(502, "transport", "native trade outcome uncertain")) is SendState.Unknown)
        assertTrue(SendState.of(CoreError(409, "uncertain", "mutation x")) is SendState.Unknown)
        val unknown = SendState.of(java.io.IOException("timeout"))
        assertFalse(unknown.done)
        assertFalse(unknown.words().contains("Confirmed"))
    }

    @Test fun anEngineRefusalBeforeSendingIsRefused() {
        val s = SendState.of(CoreError(409, "not_armed", ""))
        assertTrue(s is SendState.Refused)
        assertTrue(s.words().contains("switched off"))
    }

    @Test fun checkingIsBusyButAPlainUnknownCanBeCheckedAgain() {
        assertTrue(SendState.Unknown("x", checking = true).busy)
        assertFalse(SendState.Unknown("x").busy)
    }

    @Test fun anEngineOnlyChangeSaysSavedNotConfirmed() {
        val s = SendState.Saved("breakeven scheduled for #1")
        assertTrue(s.done)
        assertFalse(s.words().contains("broker"))
    }

    /** 11 Nov: "Refused: supervision:unresolved_entry (code -1)" told the owner nothing. */
    @Test fun anEarlierOrderInDoubtIsSaidInPlainWords() {
        val s = SendState.of(BrokerResult(ok = false, retcode = -1, error = "supervision:unresolved_entry"))
        val words = s.words()
        assertTrue(words, words.contains("earlier order"))
        assertTrue(words, words.contains("paused"))
        assertTrue(words, words.contains("10 minutes"))
        assertFalse(words, words.contains("supervision"))
        assertFalse(words, words.contains("code -1"))
        // The same reason through the engine's refusal path.
        assertEquals(words, SendState.of(CoreError(409, "transport", "rejected: supervision:unresolved_entry")).words())
    }

    @Test fun anEntryThatNeverReachedTheBrokerSaysNothingWasPlaced() {
        val s = SendState.of(BrokerResult(ok = false, error = "not at the broker: no order, position or deal carried its tag 12 minutes after the send"))
        assertEquals("Refused: it never reached the broker, so nothing was placed.", s.words())
    }
}
