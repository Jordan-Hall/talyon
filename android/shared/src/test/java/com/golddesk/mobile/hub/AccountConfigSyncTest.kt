package com.golddesk.mobile.hub

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AccountConfigSyncTest {
    @Test
    fun sanitizeStripsTransportPasswordsAndApiKeys() {
        val raw = buildJsonObject {
            put("transport", buildJsonObject { put("kind", "mt5_native"); put("password", "pw123") })
            put("ai", buildJsonObject { put("api_key", "sk-secret"); put("model", "gpt-5") })
            put("armed", true)
            put("signal_daily_loss_pct", 6.0)
            put("nested", buildJsonObject {
                put("keep", "yes")
                put("refresh_token", "nope")
                put("broker_password", "nope")
            })
        }
        val clean = AccountConfigSync.sanitizeForCloud(raw)
        assertFalse("transport" in clean)
        assertFalse("ai" in clean)
        assertFalse("armed" in clean)
        assertEquals(JsonPrimitive(6.0), clean["signal_daily_loss_pct"])
        val nested = clean["nested"] as JsonObject
        assertEquals(JsonPrimitive("yes"), nested["keep"])
        assertFalse("refresh_token" in nested)
        assertFalse("broker_password" in nested)
    }

    @Test
    fun mergeRemoteIntoLocalPreservesLocalTransportAndKeys() {
        val local = buildJsonObject {
            put("transport", buildJsonObject { put("kind", "mt5_native"); put("password", "keep-me") })
            put("ai", buildJsonObject { put("api_key", "sk-keep") })
            put("signal_daily_loss_pct", 0.0)
            put("max_stale_ms", 5000)
        }
        val remote = buildJsonObject {
            put("transport", buildJsonObject { put("kind", "sim") })
            put("armed", true)
            put("signal_daily_loss_pct", 6.0)
        }
        val merged = AccountConfigSync.mergeRemoteIntoLocal(local, remote)
        assertEquals(local["transport"], merged["transport"])
        assertEquals(local["ai"], merged["ai"])
        assertFalse("armed" in merged)
        assertEquals(JsonPrimitive(6.0), merged["signal_daily_loss_pct"])
        assertEquals(JsonPrimitive(5000), merged["max_stale_ms"])
    }

    @Test
    fun fingerprintIsKeyOrderIndependentAndIgnoresSecrets() {
        val a = buildJsonObject {
            put("b", 2)
            put("a", 1)
            put("transport", buildJsonObject { put("password", "one") })
        }
        val b = buildJsonObject {
            put("a", 1)
            put("b", 2)
            put("transport", buildJsonObject { put("password", "two") })
        }
        val rb = JsonArray(emptyList())
        assertEquals(AccountConfigSync.fingerprint(a, rb), AccountConfigSync.fingerprint(b, rb))
        val c = buildJsonObject { put("a", 1); put("b", 3) }
        assertNotEquals(AccountConfigSync.fingerprint(a, rb), AccountConfigSync.fingerprint(c, rb))
    }

    @Test
    fun decideHandlesPullPushUpToDateAndForcePull() {
        // Remote bumped -> Pull
        assertEquals(
            SyncAction.Pull,
            AccountConfigSync.decide("h1", "h1", lastSyncedVersion = 1, remoteVersion = 2, remoteHasSettings = true),
        )
        // Local changed on same version -> Push
        assertEquals(
            SyncAction.Push,
            AccountConfigSync.decide("h2", "h1", lastSyncedVersion = 2, remoteVersion = 2, remoteHasSettings = true),
        )
        // First bootstrap when remote empty -> Push
        assertEquals(
            SyncAction.Push,
            AccountConfigSync.decide("h1", null, lastSyncedVersion = 0, remoteVersion = 0, remoteHasSettings = false),
        )
        // Nothing changed -> UpToDate
        assertEquals(
            SyncAction.UpToDate,
            AccountConfigSync.decide("h1", "h1", lastSyncedVersion = 2, remoteVersion = 2, remoteHasSettings = true),
        )
        // Force pull on notice
        assertEquals(
            SyncAction.Pull,
            AccountConfigSync.decide("h1", "h1", lastSyncedVersion = 2, remoteVersion = 2, remoteHasSettings = true, forcePull = true),
        )
    }

    @Test
    fun matchAccountRequiresExactLoginAndCaseInsensitiveServer() {
        val accounts = listOf(
            HubAccount(id = 1, login = 10000001, server = "VantageMarkets-Demo", broker = "Vantage", mode = "demo"),
            HubAccount(id = 2, login = 10000003, server = "VantageMarkets-Live 6", broker = "Vantage", mode = "real"),
        )
        assertEquals(2L, AccountConfigSync.matchAccount(accounts, 10000003, "vantagemarkets-live 6")?.id)
        assertNull(AccountConfigSync.matchAccount(accounts, 10000003, "VantageMarkets-Demo"))
        assertNull(AccountConfigSync.matchAccount(accounts, 99999999, "VantageMarkets-Live 6"))
    }

    @Test
    fun everyRunningAccountSyncsInItsOwnTime() {
        val pace = SyncPace(55_000)
        assertTrue(pace.due(1, background = false, nowMs = 100_000))
        // The one on screen does not use up the background account's turn.
        assertTrue(pace.due(2, background = true, nowMs = 100_001))
        assertFalse(pace.due(1, background = false, nowMs = 110_000))
        assertFalse(pace.due(2, background = true, nowMs = 110_000))
        // Put on screen: synced at once, so the card shows this account.
        assertTrue(pace.due(2, background = false, nowMs = 111_000))
        assertTrue(pace.due(1, background = true, nowMs = 111_000))
        // And back again.
        assertTrue(pace.due(1, background = false, nowMs = 112_000))
        assertTrue(pace.due(1, background = false, nowMs = 167_000))
    }
}
