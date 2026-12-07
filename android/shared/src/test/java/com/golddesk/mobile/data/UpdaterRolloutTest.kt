package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UpdaterRolloutTest {
    private val pkg = "com.golddesk.mobile"
    private val release = AppRelease(available = true, versionCode = 1_800_000_000, versionName = "1.0.50", appId = pkg)
    private val ids = (1..1000).map { "install-$it" }

    @Test
    fun feedWithoutTheNewKeysHasNoMinimumAndEveryPhone() {
        val json = Json { ignoreUnknownKeys = true }
        val old = json.decodeFromString(AppRelease.serializer(), """{"version_code": 7, "version_name": "1.0.7", "size": 10, "url": "u"}""")
        assertEquals(0L, old.minVersionCode)
        assertEquals(100, old.rolloutPercent)
        val new = json.decodeFromString(AppRelease.serializer(), """{"version_code": 7, "min_version_code": 42, "rollout_percent": 20}""")
        assertEquals(42L, new.minVersionCode)
        assertEquals(20, new.rolloutPercent)
    }

    @Test
    fun belowTheMinimumIsRequired() {
        val r = release.copy(minVersionCode = 45)
        assertTrue(Updater.required(r, 44))
        assertFalse("at the minimum", Updater.required(r, 45))
        assertFalse("above it", Updater.required(r, 46))
        assertFalse("0 is no minimum", Updater.required(release.copy(minVersionCode = 0), 1))
    }

    @Test
    fun theSamePhoneAndReleaseAlwaysGetTheSamePlace() {
        for (id in ids.take(50)) {
            val b = Updater.rolloutBucket(id, release.versionCode)
            assertTrue(b in 0..99)
            assertEquals(b, Updater.rolloutBucket(id, release.versionCode))
            assertEquals(Updater.inRollout(30, id, release.versionCode), Updater.inRollout(30, id, release.versionCode))
        }
    }

    @Test
    fun raisingThePercentOnlyAddsPhones() {
        var last = emptySet<String>()
        for (pct in listOf(1, 10, 30, 60, 99, 100)) {
            val inNow = ids.filter { Updater.inRollout(pct, it, release.versionCode) }.toSet()
            assertTrue("$pct% keeps everyone already in", inNow.containsAll(last))
            last = inNow
        }
        assertEquals("100% is every phone", ids.toSet(), last)
    }

    @Test
    fun aRolloutTakesAboutItsShare() {
        val n = ids.count { Updater.inRollout(30, it, release.versionCode) }
        assertTrue("30% of 1000 took $n", n in 230..370)
    }

    @Test
    fun anotherReleaseDrawsAgain() {
        val a = ids.filter { Updater.inRollout(30, it, 1) }.toSet()
        val b = ids.filter { Updater.inRollout(30, it, 2) }.toSet()
        assertTrue(a != b)
    }

    @Test
    fun aPhoneOutOfTheRolloutIsNotOffered() {
        val r = release.copy(rolloutPercent = 1)
        val out = ids.first { !Updater.inRollout(1, it, r.versionCode) }
        assertFalse(Updater.offered(r, pkg, 100, 40, out))
        val inside = ids.first { Updater.inRollout(1, it, r.versionCode) }
        assertTrue(Updater.offered(r, pkg, 100, 40, inside))
        assertTrue("no rollout key: every phone", Updater.offered(release, pkg, 100, 40, out))
    }

    @Test
    fun belowTheMinimumIsOfferedWhateverTheRollout() {
        val r = release.copy(rolloutPercent = 1, minVersionCode = 45)
        val out = ids.first { !Updater.inRollout(1, it, r.versionCode) }
        assertTrue(Updater.offered(r, pkg, 100, 44, out))
        assertFalse("at the minimum the rollout decides", Updater.offered(r, pkg, 100, 45, out))
    }

    @Test
    fun theMinimumNeverOffersAnOlderBuildOrAnotherApp() {
        val r = release.copy(minVersionCode = 45)
        assertFalse("not newer than the build running", Updater.offered(r, pkg, release.versionCode, 44, "x"))
        assertFalse("another app's APK", Updater.offered(r, "com.other", 100, 44, "x"))
    }

    @Test
    fun abortedInstallEventIncrementsCounter() {
        val before = UpdateInstallEvents.aborted.value
        UpdateInstallEvents.noteAborted()
        assertEquals(before + 1L, UpdateInstallEvents.aborted.value)
    }

    @Test
    fun pinnedRulesSyncPreservesModeRiskAndMemberOverrides() {
        val json = Json { ignoreUnknownKeys = true }
        val base = json.parseToJsonElement(
            """{"signal_channels":[{"id":10,"name":"Ch","mode":"notify","risk_pct":0.5,"source_rules":{"vip":{"max_stop_pips":80}}}]}""",
        ) as kotlinx.serialization.json.JsonObject
        val pin = json.parseToJsonElement("""{"max_stop_pips":120,"layers":{"count":3,"spacing_pips":15}}""") as kotlinx.serialization.json.JsonObject
        val updated = SettingsJson.channelPinnedRules(base, mapOf(10L to pin))
        val ch = (updated["signal_channels"] as kotlinx.serialization.json.JsonArray)[0] as kotlinx.serialization.json.JsonObject
        assertEquals("notify", (ch["mode"] as kotlinx.serialization.json.JsonPrimitive).content)
        assertEquals("0.5", (ch["risk_pct"] as kotlinx.serialization.json.JsonPrimitive).content)
        assertEquals(pin, ch["pinned_rules"])
        assertTrue(ch.containsKey("source_rules"))
        val cleared = SettingsJson.channelPinnedRules(updated, mapOf(10L to null))
        val ch2 = (cleared["signal_channels"] as kotlinx.serialization.json.JsonArray)[0] as kotlinx.serialization.json.JsonObject
        assertFalse(ch2.containsKey("pinned_rules"))
    }
}
