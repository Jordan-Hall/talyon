package com.golddesk.mobile.data

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File

class UpdateChannelsTest {
    private val hub = "https://hub.example.com"
    private val brandFeed = "https://hub.example.com/v1/app/talyon/latest.json"

    @Test
    fun testBuildsNeedTheSwitchTheCapabilityAndASignIn() {
        assertEquals(ReleaseChannel.Test, UpdateFeeds.channel(switchedOn = true, allowed = true, signedIn = true))
        for ((on, allowed, signedIn) in listOf(Triple(false, true, true), Triple(true, false, true), Triple(true, true, false), Triple(false, false, false))) {
            assertEquals("$on $allowed $signedIn", ReleaseChannel.Stable, UpdateFeeds.channel(on, allowed, signedIn))
        }
    }

    @Test
    fun theStableNativeFeedIsTheOnePhonesAlreadyRead() {
        assertEquals(brandFeed, UpdateFeeds.feedUrl(hub, "talyon", AppKind.Native, ReleaseChannel.Stable, brandFeed))
        val github = "https://github.com/tmt/releases/latest.json"
        assertEquals(github, UpdateFeeds.feedUrl(hub, "tmt", AppKind.Native, ReleaseChannel.Stable, github))
        assertNull(UpdateFeeds.feedUrl(hub, "talyon", AppKind.Native, ReleaseChannel.Stable, ""))
    }

    @Test
    fun eachAppAndChannelReadsItsOwnFeedOnTheHub() {
        assertEquals("$hub/v1/app/talyon/test/latest.json", UpdateFeeds.feedUrl("$hub/", "talyon", AppKind.Native, ReleaseChannel.Test, brandFeed))
        assertEquals("$hub/v1/app/talyon/rn/stable/latest.json", UpdateFeeds.feedUrl(hub, "talyon", AppKind.Rn, ReleaseChannel.Stable, brandFeed))
        assertEquals("$hub/v1/app/talyon/rn/test/latest.json", UpdateFeeds.feedUrl(hub, "talyon", AppKind.Rn, ReleaseChannel.Test, brandFeed))
        assertEquals("$hub/v1/app/talyon/rn/test/bundle.json", UpdateFeeds.bundleManifestUrl(hub, "talyon", ReleaseChannel.Test))
        assertNull("no hub, no test feed", UpdateFeeds.feedUrl("", "talyon", AppKind.Native, ReleaseChannel.Test, brandFeed))
        assertNull(UpdateFeeds.feedUrl("", "talyon", AppKind.Rn, ReleaseChannel.Stable, brandFeed))
    }

    @Test
    fun theReactNativeAppNeverResolvesToTheNativeFeed() {
        for (channel in ReleaseChannel.values()) for (h in listOf(hub, "")) {
            val url = UpdateFeeds.feedUrl(h, "talyon", AppKind.Rn, channel, brandFeed)
            assertTrue("$channel $h: $url", url == null || "/rn/" in url)
            assertFalse(url == brandFeed)
        }
        assertEquals(AppKind.Rn, AppKind.of("rn"))
        assertEquals(AppKind.Native, AppKind.of(null))
        assertEquals(AppKind.Native, AppKind.of("native"))
    }

    @Test
    fun theSignInGoesOnlyToTheHub() {
        assertTrue(UpdateFeeds.onHub("$hub/v1/app/talyon/test/app.apk", "$hub/"))
        assertFalse(UpdateFeeds.onHub("https://github.com/x/app.apk", hub))
        assertFalse("another scheme", UpdateFeeds.onHub("http://hub.example.com/v1/app/x", hub))
        assertFalse("another port", UpdateFeeds.onHub("https://hub.example.com:8443/v1/app/x", hub))
        assertFalse(UpdateFeeds.onHub("https://hub.example.com.evil.test/v1", hub))
        assertFalse(UpdateFeeds.onHub("not a url", hub))
    }

    @Test
    fun onlyANewerBuildForThisAppIsOffered() {
        val release = AppRelease(available = true, versionCode = 200, appId = "com.golddesk.mobile.rn")
        assertTrue(Updater.offered(release, "com.golddesk.mobile.rn", 100))
        assertFalse("the React Native APK is never offered to the native app", Updater.offered(release, "com.golddesk.mobile", 100))
        assertFalse("not newer", Updater.offered(release, "com.golddesk.mobile.rn", 200))
        assertFalse(Updater.offered(release.copy(available = false), "com.golddesk.mobile.rn", 100))
        assertTrue("a feed from before app_id", Updater.offered(release.copy(appId = ""), "com.golddesk.mobile", 100))
    }

    private class Tokens(var current: String) : FeedAuth {
        val refreshedFrom = mutableListOf<String>()
        override suspend fun token(): String = current
        override suspend fun refreshed(stale: String): String { refreshedFrom += stale; current = "fresh"; return current }
    }

    private fun json(body: String) = MockResponse().setHeader("Content-Type", "application/json").setBody(body)

    @Test
    fun aTestFeedIsSignedAndAnExpiredTokenIsRefreshedOnce() = runBlocking {
        val server = MockWebServer(); server.start()
        try {
            val base = server.url("/").toString().trimEnd('/')
            val tokens = Tokens("stale")
            val feed = FeedUpdates("$base/v1/app/talyon/test/latest.json", tokens, base)
            server.enqueue(MockResponse().setResponseCode(401))
            server.enqueue(json("""{"version_code": 7, "version_name": "1.0.7", "size": 3, "url": "$base/v1/app/talyon/test/app.apk", "app_id": "com.golddesk.mobile"}"""))
            val release = feed.latest()
            assertEquals(7L, release.versionCode); assertEquals("com.golddesk.mobile", release.appId); assertTrue(release.available)
            assertEquals("Bearer stale", server.takeRequest().getHeader("Authorization"))
            assertEquals("Bearer fresh", server.takeRequest().getHeader("Authorization"))
            assertEquals(listOf("stale"), tokens.refreshedFrom)
        } finally { server.shutdown() }
    }

    @Test
    fun everyDownloadTryCarriesTheSignIn() = runBlocking {
        val server = MockWebServer(); server.start()
        try {
            val base = server.url("/").toString().trimEnd('/')
            val tokens = Tokens("t1")
            val feed = FeedUpdates("$base/feed", tokens, base)
            val into = File.createTempFile("update", ".part").apply { deleteOnExit() }
            server.enqueue(MockResponse().setResponseCode(503))
            server.enqueue(MockResponse().setBody("apk"))
            tokens.current = "t1"
            feed.download("$base/app.apk", into)
            assertArrayEquals("apk".toByteArray(), into.readBytes())
            assertEquals("Bearer t1", server.takeRequest().getHeader("Authorization"))
            assertEquals("Bearer t1", server.takeRequest().getHeader("Authorization"))
        } finally { server.shutdown() }
    }

    @Test
    fun aStableFeedElsewhereNeverReceivesTheToken() = runBlocking {
        val server = MockWebServer(); server.start()
        try {
            val base = server.url("/").toString().trimEnd('/')
            val feed = FeedUpdates("$base/latest.json", Tokens("secret"), "https://hub.example.com")
            server.enqueue(json("""{"version_code": 1}"""))
            feed.latest()
            assertNull(server.takeRequest().getHeader("Authorization"))
        } finally { server.shutdown() }
    }

    @Test
    fun aRefusedTestFeedFallsBackToStableAndHidesTheSwitch() = runBlocking {
        val server = MockWebServer(); server.start()
        try {
            val base = server.url("/").toString().trimEnd('/')
            var refused = 0
            val updates = ChannelUpdates(FeedUpdates("$base/test/latest.json", Tokens("t"), base), FeedUpdates("$base/latest.json")) { refused++ }
            server.enqueue(MockResponse().setResponseCode(403))
            server.enqueue(json("""{"version_code": 5, "url": "$base/app.apk"}"""))
            server.enqueue(MockResponse().setBody("apk"))
            val release = updates.latest()
            assertEquals(5L, release.versionCode); assertEquals(1, refused)
            assertEquals("/test/latest.json", server.takeRequest().path)
            assertEquals("/latest.json", server.takeRequest().path)
            val into = File.createTempFile("update", ".apk").apply { deleteOnExit() }
            updates.download(release.url, into)
            assertArrayEquals("apk".toByteArray(), into.readBytes())
            assertNull("the stable download is not signed", server.takeRequest().getHeader("Authorization"))
        } finally { server.shutdown() }
    }

    @Test
    fun aRefusedTestDownloadIsNotRetried() = runBlocking {
        val server = MockWebServer(); server.start()
        try {
            val base = server.url("/").toString().trimEnd('/')
            server.enqueue(MockResponse().setResponseCode(403))
            try {
                FeedUpdates("$base/feed", Tokens("t"), base).download("$base/app.apk", File.createTempFile("update", ".part").apply { deleteOnExit() })
                fail("refused")
            } catch (e: FeedRefused) {
                assertEquals(403, e.code)
            }
            assertEquals(1, server.requestCount)
        } finally { server.shutdown() }
    }

    @Test
    fun newerStableReleaseWinsOverStaleTestFeed() = runBlocking {
        val server = MockWebServer(); server.start()
        try {
            val base = server.url("/").toString().trimEnd('/')
            var refused = 0
            val updates = ChannelUpdates(FeedUpdates("$base/test/latest.json", Tokens("t"), base), FeedUpdates("$base/latest.json")) { refused++ }
            server.enqueue(json("""{"version_code": 100, "url": "$base/test/app.apk"}"""))
            server.enqueue(json("""{"version_code": 200, "url": "$base/app.apk"}"""))
            server.enqueue(MockResponse().setBody("stable-apk"))
            val release = updates.latest()
            assertEquals(200L, release.versionCode)
            assertEquals(0, refused)
            val into = File.createTempFile("update", ".apk").apply { deleteOnExit() }
            updates.download(release.url, into)
            assertArrayEquals("stable-apk".toByteArray(), into.readBytes())
        } finally { server.shutdown() }
    }
}
