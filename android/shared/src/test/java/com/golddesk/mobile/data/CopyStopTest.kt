package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.ZoneId

class CopyStopTest {
    private val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true; explicitNulls = false }
    private val utc = ZoneId.of("UTC")
    private val nov14 = 1_794_614_400_000L // 14 Nov 2026 00:00 UTC

    @Test
    fun reads_the_engines_answer() {
        val raw = """{"channels":[
            {"channel_id":-1,"name":"Delts","copy_stop":{"enabled":true,"amount":120.0,"unit":"money","close_trades":true},
             "currency":"GBP","since_ms":$nov14,"limit":120.0,"total":-123.4,"paused_at_ms":${nov14 + 3_600_000},
             "paused_loss":-123.4,"reason":"Copying stopped: this channel lost 123.40 GBP since 14 Nov","extra":1},
            {"channel_id":-2,"name":"Other","copy_stop":{"enabled":false,"amount":0.0,"unit":"money","close_trades":false},
             "currency":"GBP","since_ms":null,"limit":0.0,"total":0.0,"paused_at_ms":null,"paused_loss":null,"reason":null}]}"""
        val list = json.decodeFromString(CopyStopList.serializer(), raw).channels
        assertEquals(2, list.size)
        assertTrue(list[0].paused && list[0].copyStop.closeTrades)
        assertFalse(list[1].paused || list[1].copyStop.enabled)
    }

    @Test
    fun sends_the_setting_in_the_engines_words() {
        val out = json.encodeToString(CopyStopSetting.serializer(), CopyStopSetting(true, 2.0, CopyStopSetting.PCT, false))
        val o = json.parseToJsonElement(out).jsonObject
        assertEquals("\"pct_balance\"", o["unit"].toString())
        assertEquals("false", o["close_trades"].toString())
    }

    @Test
    fun says_what_was_lost_and_since_when() {
        val s = CopyStopStatus(channelId = -1, copyStop = CopyStopSetting(true, 120.0), currency = "GBP",
            sinceMs = nov14, limit = 120.0, total = -150.0, pausedAtMs = nov14 + 86_400_000, pausedLoss = -120.5)
        assertEquals("Copying stopped: this channel lost £120.50 since 14 Nov", CopyStopWords.pausedLine(s, utc))
        assertNull(CopyStopWords.pausedLine(s.copy(pausedAtMs = null), utc))
        assertNull("no count line while stopped", CopyStopWords.progress(s, utc))
    }

    @Test
    fun the_count_is_money_signed_with_the_currency_after() {
        val s = CopyStopStatus(copyStop = CopyStopSetting(true, 120.0), currency = "GBP", sinceMs = nov14, limit = 120.0, total = -20.0)
        assertEquals("Since 14 Nov: −£20.00 of a £120.00 limit", CopyStopWords.progress(s, utc))
        assertEquals("+$5.00", CopyStopWords.signed(5.0, "USD"))
        assertEquals("$0.00", CopyStopWords.signed(-0.001, "USD"))
    }

    @Test
    fun the_summary_says_what_happens_to_open_trades() {
        assertEquals("Off: this channel is copied whatever it loses", CopyStopWords.summary(CopyStopSetting(), "GBP"))
        assertEquals("Stops copying after a loss of £120.00; its open trades keep their stops",
            CopyStopWords.summary(CopyStopSetting(true, 120.0), "GBP"))
        assertEquals("Stops copying after a loss of 2.5% of the balance; its open trades are closed",
            CopyStopWords.summary(CopyStopSetting(true, 2.5, CopyStopSetting.PCT, true), "GBP"))
    }

    @Test
    fun refuses_what_the_engine_would_refuse() {
        assertNull(CopyStopSetting().problem())
        assertNotNull(CopyStopSetting(true, 0.0).problem())
        assertNotNull(CopyStopSetting(true, 150.0, CopyStopSetting.PCT).problem())
        assertNull(CopyStopSetting(true, 150.0).problem())
    }

    @Test
    fun a_brand_setup_never_changes_the_members_copy_stop() {
        val live = json.parseToJsonElement("""{"signal_channels":[{"id":-1,"name":"A","mode":"auto",
            "copy_stop":{"enabled":true,"amount":50.0,"unit":"money","close_trades":false}}]}""").jsonObject
        val setup = json.parseToJsonElement("""{"range_layers":2,"copy_stop":{"enabled":false}}""").jsonObject
        val c = SettingsJson.applySetup(live, -1, setup)["signal_channels"]!!.jsonArray[0] as JsonObject
        assertEquals(live["signal_channels"]!!.jsonArray[0].jsonObject["copy_stop"], c["copy_stop"])
        assertEquals("2", c["range_layers"].toString())
    }

    @Test
    fun saving_the_rules_leaves_the_copy_stop_alone() {
        val live = json.parseToJsonElement("""{"signal_channels":[{"id":-1,"name":"A","mode":"auto",
            "copy_stop":{"enabled":true,"amount":50.0,"unit":"money","close_trades":true}}]}""").jsonObject
        val rules = ChannelRules.from(live, -1)!!.copy(rangeLayers = 4)
        val c = ChannelRules.merge(live, rules)["signal_channels"]!!.jsonArray[0].jsonObject
        assertEquals(live["signal_channels"]!!.jsonArray[0].jsonObject["copy_stop"], c["copy_stop"])
    }
}
