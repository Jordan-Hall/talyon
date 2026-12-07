package com.golddesk.mobile.engine

import org.junit.Assert.*
import org.junit.Test

class NewsReleaseIdentityTest {
    @Test fun stableIdentitySurvivesActualRevisionsAndRejectsPartialMetadata() {
        val id = "news-" + "a".repeat(64)
        assertEquals(id, newsReleaseIdentity(id, 1760000000L, "old actual"))
        assertEquals(id, newsReleaseIdentity(id, 1760000000L, "revised actual"))
        assertNull(newsReleaseIdentity(id, null, "legacy"))
        assertNull(newsReleaseIdentity(null, 1760000000L, "legacy"))
        assertNull(newsReleaseIdentity("news-bad", 1760000000L, "legacy"))
        assertEquals("legacy", newsReleaseIdentity(null, null, "legacy"))
        assertNull(newsReleaseIdentity(null, null, "legacy", hasMetadata = true))
    }
    @Test fun receiptsBindAccountBrandAndModeWithoutStoringIdentity() {
        val event = "news-" + "a".repeat(64)
        val first = newsReleaseDigest("gold|1|server|NATIVE|$event")
        assertEquals(64, first.length)
        assertNotEquals(first, newsReleaseDigest("gold|2|server|NATIVE|$event"))
        assertNotEquals(first, newsReleaseDigest("tmt|1|server|NATIVE|$event"))
        assertNotEquals(first, newsReleaseDigest("gold|1|server|WEBTERM|$event"))
    }
    @Test fun receiptStoreSurvivesRecreationAndKeepsABoundedHistory() {
        var stored = ""
        var staged = ""
        val editor = java.lang.reflect.Proxy.newProxyInstance(javaClass.classLoader, arrayOf(android.content.SharedPreferences.Editor::class.java)) { proxy, method, args ->
            when (method.name) {
                "putString" -> { staged = args!![1] as String; proxy }
                "commit" -> { stored = staged; true }
                else -> throw UnsupportedOperationException(method.name)
            }
        } as android.content.SharedPreferences.Editor
        val preferences = java.lang.reflect.Proxy.newProxyInstance(javaClass.classLoader, arrayOf(android.content.SharedPreferences::class.java)) { _, method, _ ->
            when (method.name) { "getString" -> stored; "edit" -> editor; else -> throw UnsupportedOperationException(method.name) }
        } as android.content.SharedPreferences
        assertTrue(NewsReleaseDedup(preferences).claim("original"))
        assertFalse(NewsReleaseDedup(preferences).claim("original"))
        repeat(1100) { assertTrue(NewsReleaseDedup(preferences).claim("event-$it")) }
        assertEquals(1024, stored.split(',').size)
        assertFalse(NewsReleaseDedup(preferences).claim("event-1099"))
        assertTrue(NewsReleaseDedup(preferences).claim("original"))
    }
    @Test fun bodyStatesActualAgainstForecastAndPrevious() {
        assertEquals("3.1 (expected 3.0, previous 3.2)", newsReleaseBody("3.1", "3.0", "3.2"))
        assertEquals("3.1 (expected 3.0)", newsReleaseBody("3.1", "3.0", null))
        assertEquals("3.1 (previous 3.2)", newsReleaseBody("3.1", " ", "3.2"))
        assertEquals("3.1", newsReleaseBody("3.1", null, null))
    }
    @Test fun importanceFiltersDoNotAcceptUnknownEvents() {
        assertTrue(newsImportanceAccepted("all", "low"))
        assertFalse(newsImportanceAccepted("medium_high", "low"))
        assertTrue(newsImportanceAccepted("medium_high", "medium"))
        assertFalse(newsImportanceAccepted("high", "medium"))
        assertTrue(newsImportanceAccepted("high", "high"))
        assertFalse(newsImportanceAccepted("all", "unknown"))
    }
}
