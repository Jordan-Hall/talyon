package com.golddesk.mobile.data

import android.content.SharedPreferences
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppHandoffTest {

    /** An editor that records what it was given. */
    private class Recording : SharedPreferences.Editor {
        val values = HashMap<String, Any?>()
        override fun putString(k: String, v: String?) = apply { values[k] = v }
        override fun putStringSet(k: String, v: MutableSet<String>?) = apply { values[k] = v }
        override fun putInt(k: String, v: Int) = apply { values[k] = v }
        override fun putLong(k: String, v: Long) = apply { values[k] = v }
        override fun putFloat(k: String, v: Float) = apply { values[k] = v }
        override fun putBoolean(k: String, v: Boolean) = apply { values[k] = v }
        override fun remove(k: String) = apply { values.remove(k) }
        override fun clear() = apply { values.clear() }
        override fun commit() = true
        override fun apply() = Unit
    }

    @Test
    fun every_kind_of_setting_comes_back_as_it_was() {
        val before = mapOf(
            "name" to "JTrades", "armed" to true, "count" to 7, "since" to 1_797_520_000_000L,
            "risk" to 0.75f, "markets" to setOf("XAUUSD", "EURUSD"), "quote" to "say \"hi\"\n",
        )
        val wire = HandoffRules.encodePrefs(before).toString()
        val after = Recording()
        HandoffRules.applyPrefs(Json.parseToJsonElement(wire).jsonObject, after)
        assertEquals(before, after.values)
    }

    @Test
    fun a_bad_entry_is_skipped_and_the_rest_kept() {
        val wire = """{"ok":{"t":"i","v":3},"bad":{"t":"i","v":"x"},"odd":{"t":"zz","v":1},"none":{"t":"s"}}"""
        val after = Recording()
        HandoffRules.applyPrefs(Json.parseToJsonElement(wire).jsonObject, after)
        assertEquals(mapOf<String, Any?>("ok" to 3), after.values)
    }

    @Test
    fun per_install_state_and_keys_never_travel() {
        for (name in listOf("gold-desk-update", "gd-device-logs", "gd-handoff", "gold-data-vault", "gold-desk-secure", "gd-hub-secure",
            "__androidx_security_crypto_encrypted_prefs__", "androidx.work.util.preferences", "WebViewChromiumPrefs")) {
            assertTrue(name, HandoffRules.skipPrefs(name))
        }
        for (name in listOf("gd-setups", "gd-hub", "orderflow_gold", "gold-desk-secure-fallback")) assertFalse(name, HandoffRules.skipPrefs(name))
    }

    @Test
    fun files_stay_inside_and_models_are_fetched_again() {
        for (rel in listOf("models/swing.json", "crash-hub/1.txt", "device-logs.json", "../shared_prefs/x.xml", "a/../../b", "", "a//b")) {
            assertTrue(rel, HandoffRules.skipFile(rel))
        }
        for (rel in listOf("gd-core/accounts.db", "reports/2026-12.json", "journal.json")) assertFalse(rel, HandoffRules.skipFile(rel))
    }

    private val bridge = AppRelease(available = true, versionCode = 200, appId = "com.golddesk.mobile", url = "/v1/app/jtradesbridge/app.apk")
    private val next = AppRelease(versionCode = 300, appId = "com.talyon.mobile.jtrades", url = "/v1/app/jtrades/app.apk")
    private val feed = bridge.copy(releases = listOf(next))

    @Test
    fun the_old_app_reads_the_top_of_the_feed() {
        assertEquals(bridge, Updater.pick(feed, "com.golddesk.mobile"))
    }

    @Test
    fun the_new_app_finds_its_own_release_below() {
        val mine = Updater.pick(feed, "com.talyon.mobile.jtrades")
        assertEquals(300, mine.versionCode)
        assertTrue("inherits the feed's availability", mine.available)
        assertTrue(Updater.offered(mine, "com.talyon.mobile.jtrades", 250))
    }

    @Test
    fun the_bridge_offers_its_successor_until_it_is_installed() {
        val pick = Updater.pick(feed, "com.golddesk.mobile", "com.talyon.mobile.jtrades", successorInstalled = false)
        assertEquals("com.talyon.mobile.jtrades", pick.appId)
        assertTrue(Updater.offered(pick, "com.talyon.mobile.jtrades", 200))
        val after = Updater.pick(feed, "com.golddesk.mobile", "com.talyon.mobile.jtrades", successorInstalled = true)
        assertFalse("the bridge itself is not newer than itself", Updater.offered(after, "com.golddesk.mobile", 200))
    }

    @Test
    fun the_successor_is_offered_even_when_built_before_the_bridge() {
        // Built apart, so its stamp may be the lower one: the bridge checks it against 0, not its own stamp.
        val early = bridge.copy(versionCode = 400, releases = listOf(next.copy(versionCode = 350)))
        val pick = Updater.pick(early, "com.golddesk.mobile", "com.talyon.mobile.jtrades")
        assertEquals(350, pick.versionCode)
        assertTrue(Updater.offered(pick, "com.talyon.mobile.jtrades", 0))
    }

    @Test
    fun another_brands_app_is_offered_nothing() {
        val pick = Updater.pick(feed, "com.talyon.mobile.tfg")
        assertFalse(Updater.offered(pick, "com.talyon.mobile.tfg", 0))
    }

    @Test
    fun a_feed_with_nested_releases_parses_and_old_feeds_still_do() {
        val json = Json { ignoreUnknownKeys = true }
        val parsed = json.decodeFromString(AppRelease.serializer(),
            """{"version_code":200,"app_id":"com.golddesk.mobile","url":"u","releases":[{"version_code":300,"app_id":"com.talyon.mobile.jtrades","url":"v"}]}""")
        assertEquals(300, parsed.releases.single().versionCode)
        val old = json.decodeFromString(AppRelease.serializer(), """{"version_code":5,"app_id":"x"}""")
        assertTrue(old.releases.isEmpty())
        assertNull(old.releases.firstOrNull())
    }
}
