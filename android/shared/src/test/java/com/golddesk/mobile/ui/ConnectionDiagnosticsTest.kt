package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ConnectionDiagnosticsTest {
    @Test
    fun endpointsAreReadFromTheBrokerAddressList() {
        val list = ConnectionDiagnostics.endpoints("gw.example.com:700, gw.example.com:701 ,[2001:db8::1]:702,bad,host:0,:80")
        assertEquals(listOf("gw.example.com" to 700, "gw.example.com" to 701, "2001:db8::1" to 702), list)
    }

    @Test
    fun endpointsAreCappedAtEight() {
        val many = (1..12).joinToString(",") { "h$it.example.com:700" }
        assertEquals(8, ConnectionDiagnostics.endpoints(many).size)
    }

    @Test
    fun aBlockedBrokerWithWorkingInternetIsCalledANetworkBlock() {
        val closed = listOf(Probe("a:700 FAILED", false), Probe("a:701 FAILED", false))
        val words = ConnectionDiagnostics.verdict(true, true, true, closed, controlOk = true, brokerError = null)
        assertTrue(words.any { it.contains("blocking the broker") })
    }

    @Test
    fun anOpenBrokerPointsAtTheLoginAndNeverTheNetwork() {
        val open = listOf(Probe("a:700 open", true), Probe("a:701 open", true))
        val words = ConnectionDiagnostics.verdict(true, true, true, open, controlOk = true, brokerError = "login refused")
        assertTrue(words.any { it.contains("investor password") })
        assertTrue(words.any { it.contains("login refused") })
        assertTrue(words.none { it.contains("blocking") })
    }

    @Test
    fun beingSignedOutAndOfflineAreSaidFirst() {
        val words = ConnectionDiagnostics.verdict(false, false, false, emptyList(), controlOk = null, brokerError = null)
        assertTrue(words.first().contains("no working internet"))
        assertTrue(words.any { it.contains("not signed in") })
    }

    @Test
    fun noFindingStillAsksForTheReport() {
        val open = listOf(Probe("a:700 open", true))
        val words = ConnectionDiagnostics.verdict(true, true, true, open, controlOk = true, brokerError = null)
        assertTrue(words.isNotEmpty())
    }
}
