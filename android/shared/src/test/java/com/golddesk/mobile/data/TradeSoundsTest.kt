package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** Which confirmed event sounds like what, and where its sound lives. */
class TradeSoundsTest {
    private fun json(s: String): JsonObject = Json.parseToJsonElement(s).jsonObject

    @Test fun aFillIsAnEntry() {
        assertEquals(TradeSoundEvent.ENTRY, TradeSounds.eventFor("position_opened", json("""{"symbol":"XAUUSD","side":"buy","volume":0.01}""")))
    }

    @Test fun aCloseSoundsByItsResult() {
        assertEquals(TradeSoundEvent.TAKE_PROFIT, TradeSounds.eventFor("position_closed", json("""{"profit":12.5}""")))
        assertEquals(TradeSoundEvent.STOP_LOSS, TradeSounds.eventFor("position_closed", json("""{"profit":-4.1}""")))
        assertEquals(TradeSoundEvent.UPDATE, TradeSounds.eventFor("position_closed", json("""{"profit":0}""")))
    }

    @Test fun onlyConfirmedChangesTick() {
        val partial = """{"auto":false,"command":{"type":"close_position","ticket":1,"volume":0.01},"result":{"ok":true}}"""
        assertEquals(TradeSoundEvent.UPDATE, TradeSounds.eventFor("mutation", json(partial)))
        val moved = """{"auto":false,"command":{"type":"modify_position","ticket":1,"sl":2350},"result":{"ok":true}}"""
        assertEquals(TradeSoundEvent.UPDATE, TradeSounds.eventFor("mutation", json(moved)))
        assertEquals(TradeSoundEvent.UPDATE, TradeSounds.eventFor("signal_managed", json("""{"what":"stop to breakeven"}""")))
        // Refused, the engine's own trailing, a full close (position_closed says it) and a send say nothing.
        assertNull(TradeSounds.eventFor("mutation", json(moved.replace("true}}", "false}}"))))
        assertNull(TradeSounds.eventFor("mutation", json(moved.replace("\"auto\":false", "\"auto\":true"))))
        assertNull(TradeSounds.eventFor("mutation", json("""{"auto":false,"command":{"type":"close_position","ticket":1},"result":{"ok":true}}""")))
        assertNull(TradeSounds.eventFor("signal_sent", json("""{"id":"1"}""")))
        assertNull(TradeSounds.eventFor("mutation", json("""{"auto":false,"command":{"type":"market","symbol":"XAUUSD"},"result":{"ok":true}}""")))
    }

    @Test fun choicesPickTheFileAndTheChannel() {
        assertEquals("trade_tp", TradeSounds.rawName(TradeSoundEvent.TAKE_PROFIT, SoundChoice.DEFAULT))
        assertEquals("trade_tp_alt", TradeSounds.rawName(TradeSoundEvent.TAKE_PROFIT, SoundChoice.ALTERNATIVE))
        assertNull(TradeSounds.rawName(TradeSoundEvent.TAKE_PROFIT, SoundChoice.NONE))
        assertEquals("trade-sound-sl-default", TradeSounds.channelId(TradeSoundEvent.STOP_LOSS, SoundChoice.DEFAULT, true))
        assertEquals("trade-sound-sl-none", TradeSounds.channelId(TradeSoundEvent.STOP_LOSS, SoundChoice.ALTERNATIVE, false))
        assertEquals("Stop loss hit", TradeSounds.channelName(TradeSoundEvent.STOP_LOSS, SoundChoice.DEFAULT, true))
        assertEquals(listOf("Trade entered", "Take profit hit", "Stop loss hit", "Trade updates"), TradeSoundEvent.entries.map { it.title })
        assertEquals(SoundChoice.DEFAULT, SoundChoice.of(null))
    }

    @Test fun everySoundIsShipped() {
        val raw = listOf(File("src/main/res/raw"), File("shared/src/main/res/raw")).first { it.isDirectory }
        for (e in TradeSoundEvent.entries) for (c in listOf(SoundChoice.DEFAULT, SoundChoice.ALTERNATIVE)) {
            val f = File(raw, TradeSounds.rawName(e, c) + ".ogg")
            assertTrue(f.path, f.isFile && f.length() in 1_000..60_000)
        }
    }

    @Test fun summary() {
        val all = TradeSoundEvent.entries.associateWith { SoundChoice.DEFAULT }
        assertEquals("On", TradeSounds.summary(true, all))
        assertEquals("Off", TradeSounds.summary(false, all))
        assertEquals("On · none for stop loss hit", TradeSounds.summary(true, all + (TradeSoundEvent.STOP_LOSS to SoundChoice.NONE)))
    }
}
