package com.golddesk.mobile.hub

import com.golddesk.mobile.data.CorePending
import com.golddesk.mobile.data.SettingsJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class HubChannelsTest {
    // -1 and -2 came from the hub; -9 is the user's own Telegram channel, never recorded.
    private val added = setOf(-1L, -2L)
    private val onEngine = mapOf(-1L to "notify", -2L to "auto", -9L to "off")

    @Test
    fun signedOutTakesOffEveryChannelTheHubAddedAndNothingElse() {
        val plan = HubChannels.plan(added, entitled = null, onEngine = onEngine, openTrades = emptySet())
        assertEquals(setOf(-1L, -2L), plan.remove)
        assertEquals(setOf(-1L, -2L), plan.forget)
        assertTrue(plan.switchOff.isEmpty())
        assertTrue(-9L !in plan.remove && -9L !in plan.dropPendingOf)
    }

    @Test
    fun signedInTakesOffOnlyWhatTheUserLost() {
        val plan = HubChannels.plan(added, entitled = setOf(-1L, -9L), onEngine = onEngine, openTrades = emptySet())
        assertEquals(setOf(-2L), plan.remove)
        assertEquals(setOf(-2L), plan.dropPendingOf)
        assertTrue(HubChannels.plan(added, setOf(-1L, -2L), onEngine, emptySet()).empty)
    }

    @Test
    fun aChannelWithAnOpenTradeIsSwitchedOffAndKeptUntilItCloses() {
        val plan = HubChannels.plan(added, entitled = null, onEngine = onEngine, openTrades = setOf(-2L))
        assertEquals(setOf(-1L), plan.remove)
        assertEquals(setOf(-2L), plan.switchOff)
        assertEquals("still tracked, to go once the trade has closed", setOf(-1L), plan.forget)
        assertEquals(setOf(-1L, -2L), plan.dropPendingOf)
        // Once off it is not switched off again.
        val later = HubChannels.plan(setOf(-2L), null, mapOf(-2L to "off"), setOf(-2L))
        assertTrue(later.empty)
    }

    @Test
    fun aChannelTheUserAlreadyTookOffIsForgottenAndItsWaitingSignalsDropped() {
        val plan = HubChannels.plan(setOf(-3L), entitled = null, onEngine = onEngine, openTrades = emptySet())
        assertTrue(plan.remove.isEmpty())
        assertEquals(setOf(-3L), plan.forget)
        assertEquals(setOf(-3L), plan.dropPendingOf)
    }

    @Test
    fun anOlderInstallRecordsTheHubsChannelsButNotOnesItsOwnTelegramCanSee() {
        val seeded = HubChannels.seed(offered = setOf(-1L, -2L, -3L), onEngine = setOf(-1L, -2L, -9L), ownTelegram = setOf(-2L, -9L))
        assertEquals("-3 is not on the engine; -2 may be the user's own", setOf(-1L), seeded)
    }

    @Test
    fun onlyTheLostChannelsWaitingSignalsAreDeclined() {
        val pending = listOf(
            CorePending(id = "p1", channelId = -1),
            CorePending(id = "p2", channelId = -9),
            CorePending(id = "p3", channelId = -2),
            CorePending(id = "", channelId = -1),
        )
        assertEquals(listOf("p1", "p3"), HubChannels.pendingToDrop(pending, setOf(-1L, -2L)))
    }

    @Test
    fun removingChannelsKeepsTheOthersAndEveryOtherKey() {
        val live = Json.parseToJsonElement("""{
            "poll_ms": 200,
            "signal_channels": [
                {"id": -1, "name": "Hub A", "mode": "notify", "max_layers": 3},
                {"id": -9, "name": "Mine", "mode": "off", "accept_relayers": false}
            ]
        }""").jsonObject
        val after = SettingsJson.removeChannels(live, setOf(-1L))
        val channels = after["signal_channels"]!!.jsonArray
        assertEquals(1, channels.size)
        assertEquals(-9L, channels[0].jsonObject["id"]!!.jsonPrimitive.long)
        assertEquals(live["signal_channels"]!!.jsonArray[1], channels[0])
        assertEquals(live["poll_ms"], after["poll_ms"])
        assertSame("nothing to remove: unchanged", live, SettingsJson.removeChannels(live, setOf(-5L)))
    }
}
