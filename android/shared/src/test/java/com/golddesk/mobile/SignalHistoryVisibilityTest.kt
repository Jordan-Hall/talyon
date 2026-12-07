package com.golddesk.mobile

import com.golddesk.mobile.data.SignalSource
import com.golddesk.mobile.data.SourceMessage
import com.golddesk.mobile.data.signalHistoryVisible
import kotlinx.serialization.json.Json
import org.junit.Assert.*
import org.junit.Test

class SignalHistoryVisibilityTest {
    private val owner = SignalSource("hub", "https://trusted", "brand", 42)
    private val hub = SourceMessage(source = owner, channelId = -1)

    @Test fun entitlementAndIdentityAreRequiredForHubHistory() {
        assertTrue(signalHistoryVisible(hub, true, owner, setOf(-1)))
        assertFalse(signalHistoryVisible(hub, true, null, setOf(-1)))
        assertFalse(signalHistoryVisible(hub, true, owner.copy(tenantId = "other"), setOf(-1)))
        assertFalse(signalHistoryVisible(hub, true, owner.copy(memberId = 99), setOf(-1)))
        assertFalse(signalHistoryVisible(hub, true, owner.copy(hubId = "https://other"), setOf(-1)))
        assertFalse(signalHistoryVisible(hub, true, owner, emptySet()))
        assertFalse(signalHistoryVisible(hub, true, owner, null))
    }

    @Test fun privateAndLegacyRowsRemainStoredWithReversibleVisibility() {
        val private = hub.copy(source = SignalSource("private_telegram"))
        assertTrue(signalHistoryVisible(private, true, null, null))
        val legacy = hub.copy(source = null)
        assertFalse(signalHistoryVisible(legacy, true, null, null))
        assertTrue(signalHistoryVisible(legacy, true, owner, null))
        assertTrue(signalHistoryVisible(legacy, false, null, null))
        assertFalse(signalHistoryVisible(hub.copy(source = SignalSource("unknown")), true, owner, setOf(-1)))
        assertEquals(owner, Json.decodeFromString<SourceMessage>("""{"channel_id":-1,"source":{"kind":"hub","hub_id":"https://trusted","tenant_id":"brand","member_id":42}}""").source)
    }
}
