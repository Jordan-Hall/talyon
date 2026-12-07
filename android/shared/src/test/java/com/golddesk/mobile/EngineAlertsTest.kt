package com.golddesk.mobile

import com.golddesk.mobile.data.CoreEvent
import com.golddesk.mobile.engine.EngineAlerts
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EngineAlertsTest {
    private fun ev(type: String, json: String) = CoreEvent(type, Json.parseToJsonElement(json).jsonObject)

    @Test
    fun standaloneAlertsReachTheNotificationFormatter() {
        assertEquals("XAUUSD price alert" to "Price crossed above 2000.0. Now 2001.0.",
            EngineAlerts.alertFor(ev("alert", """{"symbol":"XAUUSD","kind":"price_cross_up","level":2000.0,"price":2001.0,"upward":true}"""), true))
        assertEquals("BTCUSD price alert" to "Price is at or below 60000.0. Now 59999.0.",
            EngineAlerts.alertFor(ev("alert", """{"symbol":"BTCUSD","kind":"price_below","level":60000.0,"price":59999.0,"upward":false}"""), true))
    }

    @Test
    fun chartCrossingsKeepTheirOwnNotificationWording() {
        assertEquals("XAUUSD chart alert" to "Price crossed below 2000.0. Now 1999.0.",
            EngineAlerts.alertFor(ev("alert", """{"symbol":"XAUUSD","kind":"hline","level":2000.0,"price":1999.0,"upward":false}"""), true))
    }

    @Test
    fun incompleteAlertEventsCannotProduceMisleadingNotifications() {
        assertNull(EngineAlerts.alertFor(ev("alert", """{"symbol":"XAUUSD","kind":"price_above"}"""), true))
        assertNull(EngineAlerts.alertFor(ev("alert", """{"symbol":"XAUUSD","kind":"price_above","level":{},"price":2001.0,"upward":true}"""), true))
    }

    @Test
    fun aLiveCallReminderNeverSharesAnIdWithASignal() {
        for (id in listOf(0L, 1L, 3L, 0xffffL, 0x10003L, Long.MAX_VALUE)) {
            val n = EngineAlerts.liveCallId(id)
            org.junit.Assert.assertTrue(EngineAlerts.isLiveCallId(n))
            org.junit.Assert.assertFalse(EngineAlerts.isHubSignalId(n))
            // Desk signals use 20000 + 16 bits, hub signals the next 16-bit block.
            org.junit.Assert.assertFalse(n in 20_000 until 20_000 + 2 * 0x10000)
        }
    }

    @Test
    fun aLiveCallOrEventHasOneNotificationIdWhicheverPathBringsIt() {
        for (id in listOf(0L, 9L, 0xffffL, 0x10009L, Long.MAX_VALUE)) {
            // Stream and push both post with this id, so the second replaces the first.
            org.junit.Assert.assertEquals(EngineAlerts.liveCallId(id), EngineAlerts.liveCallId(id))
            org.junit.Assert.assertEquals(EngineAlerts.eventNoticeId(id), EngineAlerts.eventNoticeId(id))
            val ev = EngineAlerts.eventNoticeId(id)
            org.junit.Assert.assertFalse(EngineAlerts.isLiveCallId(ev))
            org.junit.Assert.assertFalse(EngineAlerts.isPriceAlertId(ev))
        }
        org.junit.Assert.assertNotEquals(EngineAlerts.liveCallId(5), EngineAlerts.eventNoticeId(5))
    }

    @Test
    fun leaseLossAlertsButUserDisarmDoesNot() {
        assertEquals("Account disarmed", EngineAlerts.alertFor(ev("lease", """{"armed":false,"lease":null,"reason":"lease_lost"}"""), true)?.first)
        assertNull(EngineAlerts.alertFor(ev("lease", """{"armed":false,"lease":null,"reason":"user"}"""), true))
        assertNull(EngineAlerts.alertFor(ev("lease", """{"armed":false,"lease":null,"reason":"shutdown"}"""), true))
        assertNull(EngineAlerts.alertFor(ev("lease", """{"armed":true,"lease":{"engine_id":"phone"},"reason":"armed"}"""), true))
    }

    @Test
    fun transportDownAlertsButRecoveryIsQuiet() {
        val down = EngineAlerts.alertFor(ev("transport", """{"name":"mt5-native","up":false,"message":"transport error: timeout"}"""), true)!!
        assertEquals("Broker connection", down.first)
        assertEquals(false, "timeout" in down.second || "Native" in down.second)
        // The engine's own minute-long warning says the same thing in the same words: one notification, not two.
        assertEquals(down, com.golddesk.mobile.engine.plainWarning("Could not reach your broker account for a minute. It keeps trying in the background; check this device's internet connection and the account's server name."))
        assertNull(EngineAlerts.alertFor(ev("warning", """{"message":"Your broker account is connected again."}"""), false))
        assertNull(EngineAlerts.alertFor(ev("transport", """{"name":"bridge","up":true,"message":"connected"}"""), false))
        assertNull(EngineAlerts.alertFor(ev("transport", """{"name":"bridge","up":true,"message":"connected"}"""), null))
    }

    @Test
    fun onlyAnAutoRefusalIsToldAndManualOnesAreNot() {
        val failed = """{"id":"x","command":{"type":"modify_sltp","symbol":"XAUUSD"},"result":{"ok":false,"error":"stops_level"},"auto":true}"""
        assertEquals("Auto modify sltp · Gold not placed", EngineAlerts.alertFor(ev("mutation", failed), true)?.first)
        val okAuto = """{"id":"x","command":{"type":"market","symbol":"XAUUSD","side":"buy"},"result":{"ok":true,"position":5},"auto":true}"""
        // A confirmed trade is told by position_opened, without a ticket number.
        assertNull(EngineAlerts.alertFor(ev("mutation", okAuto), true))
        val doubt = """{"id":"x","command":{"type":"market","symbol":"XAUUSD","side":"buy"},"result":{"ok":false,"error":"transport:native trade outcome uncertain"},"auto":true}"""
        assertNull(EngineAlerts.alertFor(ev("mutation", doubt), true))
        val manualFail = """{"id":"x","command":{"type":"market"},"result":{"ok":false,"error":"rejected"},"auto":false}"""
        assertNull(EngineAlerts.alertFor(ev("mutation", manualFail), true))
        assertNull(EngineAlerts.alertFor(ev("tick", """{"symbol":"XAUUSD","bid":1,"ask":2,"time_ms":1}"""), true))
    }

    @Test
    fun tickStreamWarningsAreQuiet() {
        assertNull(
            EngineAlerts.alertFor(
                ev("warning", """{"message":"tick stream unavailable: transport unavailable: unknown symbol USOIL"}"""),
                true,
            ),
        )
        assertNull(
            EngineAlerts.alertFor(
                ev("warning", """{"message":"tick stream ended; reconnecting"}"""),
                true,
            ),
        )
        assertNull(
            EngineAlerts.alertFor(
                ev("warning", """{"message":"tick stream is back"}"""),
                true,
            ),
        )
        // Live prices come back on their own and the app's status shows it: no push.
        assertNull(EngineAlerts.alertFor(ev("warning", """{"message":"tick stream unavailable: transport unavailable: socket closed"}"""), true))
    }
}
