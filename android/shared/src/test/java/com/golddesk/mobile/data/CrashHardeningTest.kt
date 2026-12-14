package com.golddesk.mobile.data

import com.golddesk.mobile.hub.DeviceLogs
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.security.GeneralSecurityException

class CrashHardeningTest {

    @Test
    fun `secure prefs returns encrypted store on first open without clearing`() {
        var clears = 0
        var fallbacks = 0
        val result = SecurePrefsStore.openWithRecovery(
            name = "test-secure",
            openEncrypted = { "encrypted" },
            clearCorrupted = { clears++ },
            openFallback = { fallbacks++; "fallback" },
        )
        assertEquals("encrypted", result)
        assertEquals(0, clears)
        assertEquals(0, fallbacks)
    }

    @Test
    fun `secure prefs survives transient keystore error on retry without clearing data`() {
        var attempts = 0
        var clears = 0
        val result = SecurePrefsStore.openWithRecovery(
            name = "test-secure",
            openEncrypted = {
                attempts++
                if (attempts == 1) throw GeneralSecurityException("transient keystore IPC error")
                "encrypted-after-retry"
            },
            clearCorrupted = { clears++ },
            openFallback = { "fallback" },
        )
        assertEquals("encrypted-after-retry", result)
        assertEquals(2, attempts)
        assertEquals(0, clears)
    }

    @Test
    fun `secure prefs clears corrupted store and recreates encrypted store`() {
        var attempts = 0
        var clears = 0
        val result = SecurePrefsStore.openWithRecovery(
            name = "test-secure",
            openEncrypted = {
                attempts++
                if (attempts <= 2) throw GeneralSecurityException("AEADBadTagException")
                "encrypted-recreated"
            },
            clearCorrupted = { clears++ },
            openFallback = { "fallback" },
        )
        assertEquals("encrypted-recreated", result)
        assertEquals(3, attempts)
        assertEquals(1, clears)
    }

    @Test
    fun `secure prefs falls back cleanly when device keystore permanently fails`() {
        var clears = 0
        var fallbacks = 0
        val result = SecurePrefsStore.openWithRecovery(
            name = "test-secure",
            openEncrypted = { throw GeneralSecurityException("keystore broken") },
            clearCorrupted = { clears++ },
            openFallback = { fallbacks++; "private-fallback" },
        )
        assertEquals("private-fallback", result)
        assertEquals(1, clears)
        assertEquals(1, fallbacks)
    }

    @Test
    fun `reporter maps spooled crash to bounded hub device log`() {
        val giantStack = "java.lang.IllegalStateException: boom\n" + "\tat com.golddesk.mobile.Test.run(Test.kt:42)\n".repeat(400)
        val entry = buildJsonObject {
            put("level", "crash")
            put("kind", "app_crash")
            put("message", "IllegalStateException: boom")
            put("detail", giantStack)
            put("client", "android Google Pixel 7 (SDK 35)")
            put("app_version", "1.0.999")
            put("time_ms", 1_797_212_000_000L)
        }
        val row = Reporter.toHubCrashLog(entry, account = 10000001L, id = "crash-1")
        assertEquals("crash-1", row.id)
        assertEquals("error", row.level)
        assertEquals("app_crash", row.kind)
        assertEquals(10000001L, row.account)
        assertEquals(1_797_212_000_000L, row.atMs)
        assertEquals("IllegalStateException: boom", row.message)
        assertTrue(row.detail.toString().toByteArray().size <= DeviceLogs.MAX_DETAIL_BYTES)
        assertEquals("1.0.999", row.detail["app_version"]?.jsonPrimitive?.contentOrNull)
    }

    @Test
    fun `reporter defaults missing crash kind and preserves native crash kind`() {
        val nativeEntry = buildJsonObject {
            put("level", "crash")
            put("kind", "app_native_crash")
            put("message", "Native crash: SIGSEGV")
            put("time_ms", 1_797_212_111_000L)
        }
        val nativeRow = Reporter.toHubCrashLog(nativeEntry, id = "n1")
        assertEquals("app_native_crash", nativeRow.kind)

        val legacyEntry = buildJsonObject {
            put("level", "crash")
            put("message", "NullPointerException")
            put("time_ms", 1_797_212_222_000L)
        }
        val legacyRow = Reporter.toHubCrashLog(legacyEntry, id = "l1")
        assertEquals("app_crash", legacyRow.kind)
    }
}
