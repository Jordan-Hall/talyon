package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChannelHoursTest {
    private val settings = Json.parseToJsonElement(
        """{"signal_channels":[{"id":7,"name":"Desk","mode":"notify","unmodeled":1},{"id":8,"name":"Other"}],"poll_ms":200}""",
    ).jsonObject

    @Test
    fun anUnpaintedChannelShowsEveryHourAndSavesNothing() {
        assertEquals(HoursGrid.EVERY_HOUR, HoursGrid.channelMask(null))
        assertEquals("Every hour", HoursGrid.channelLine(null))
        assertNull(HoursGrid.channelSaved(HoursGrid.EVERY_HOUR))
    }

    @Test
    fun paintingACellSavesTheGridAndTheLastCellStaysOn() {
        val off = HoursGrid.setMask(HoursGrid.EVERY_HOUR, day = 5, block = 0, on = false)!!
        assertEquals(0b1_1110, off[5])
        assertEquals(off, HoursGrid.channelSaved(off))
        val one = listOf(1, 0, 0, 0, 0, 0, 0)
        assertNull(HoursGrid.setMask(one, 0, 0, false))
        assertEquals("07:00–17:00 UK, Mon–Fri", HoursGrid.channelLine(listOf(6, 6, 6, 6, 6, 0, 0)))
    }

    @Test
    fun theRulesSaveWritesUkHoursAndKeepsEverythingElse() {
        val rules = ChannelRules.from(settings, 7)!!
        assertNull(rules.ukHours)
        val painted = ChannelRules.merge(settings, rules.copy(ukHours = listOf(6, 6, 6, 6, 6, 0, 0)))
        val ch = painted["signal_channels"]!!.jsonArray[0].jsonObject
        assertEquals("[6,6,6,6,6,0,0]", ch["uk_hours"].toString())
        assertEquals("1", ch["unmodeled"].toString())
        assertEquals(listOf(6, 6, 6, 6, 6, 0, 0), ChannelRules.from(painted, 7)!!.ukHours)
        assertFalse(painted["signal_channels"]!!.jsonArray[1].jsonObject.containsKey("uk_hours"))
        // Every hour again removes the key.
        val cleared = ChannelRules.merge(painted, ChannelRules.from(painted, 7)!!.copy(ukHours = null))
        assertFalse(cleared["signal_channels"]!!.jsonArray[0].jsonObject.containsKey("uk_hours"))
    }

    @Test
    fun aGridWithNothingOnIsRefused() {
        assertEquals("Switch on at least one block of hours", ChannelRules(ukHours = List(7) { 0 }).problem())
        assertNull(ChannelRules(ukHours = listOf(6, 6, 6, 6, 6, 0, 0)).problem())
    }

    @Test
    fun theBrandsSetupNeverOverwritesTheMembersHours() {
        val mine = SettingsJson.channelHours(settings, 7, listOf(6, 6, 6, 6, 6, 0, 0))
        assertEquals(listOf(6, 6, 6, 6, 6, 0, 0), SettingsJson.channelHoursOf(mine, 7))
        val brand = Json.parseToJsonElement("""{"uk_hours":[31,31,31,31,31,31,31],"risk_pct":1.0}""").jsonObject
        val after = SettingsJson.applySetup(mine, 7, brand)
        assertEquals(listOf(6, 6, 6, 6, 6, 0, 0), SettingsJson.channelHoursOf(after, 7))
        assertNull(SettingsJson.channelHoursOf(SettingsJson.channelHours(after, 7, null), 7))
        assertTrue(SettingsJson.channelHoursOf(after, 8) == null)
    }
}
