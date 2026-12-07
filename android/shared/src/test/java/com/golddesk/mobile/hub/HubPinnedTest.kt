package com.golddesk.mobile.hub

import kotlinx.serialization.builtins.ListSerializer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** `pinned` on the hub's channel list (pinned-rules plan, now in git history, Hub -> phone). */
class HubPinnedTest {
    private fun channels(body: String): List<HubChannel> = HubJson.decodeFromString(ListSerializer(HubChannel.serializer()), body)

    private val full = """
        [{"id": -1001, "name": "Gold room", "pinned":
          {"posts": [{"message_id": 7402, "at_ms": 1795400000000, "text": "Stop 100 pips, target 100. 2-3 entries.", "from_group": false},
                     {"message_id": 12, "at_ms": 1795300000000, "text": "Welcome to the group", "from_group": true}],
           "summary": "100-pip stop, 100-pip target · 2-3 entries",
           "lines": ["Stop 100 pips (${'$'}10.00 on gold)", "Target 100 pips", "2-3 entries"],
           "unread": ["Calls can arrive at any hour of the day."],
           "symbols": ["XAUUSD", "NAS100"],
           "default_symbol": null,
           "rules": {"stop_pips": 100.0},
           "stop_pips": 100.0, "target_pips": [100.0],
           "lot_size": null, "risk_pct": null}}]
    """.trimIndent()

    @Test fun theContractExampleReadsInFull() {
        val p = channels(full).single().pinned!!
        assertEquals("100-pip stop, 100-pip target · 2-3 entries", p.summary)
        assertEquals(listOf("Stop 100 pips (\$10.00 on gold)", "Target 100 pips", "2-3 entries"), p.lines)
        assertEquals(listOf("Calls can arrive at any hour of the day."), p.unread)
        assertEquals(listOf("XAUUSD", "NAS100"), p.symbols)
        assertEquals(2, p.posts.size)
        assertEquals(HubPinnedPost("Stop 100 pips, target 100. 2-3 entries.", 1795400000000, fromGroup = false), p.posts[0])
        assertTrue(p.posts[1].fromGroup)
    }

    @Test fun anOlderHubWithoutTheFieldHasNothingPinned() {
        val c = channels("""[{"id": -1, "name": "A", "trailing_allowed": false}]""").single()
        assertNull(c.pinned)
        assertFalse(c.trailingAllowed)
    }

    @Test fun nullMeansNothingPinned() {
        assertNull(channels("""[{"id": -1, "pinned": null}]""").single().pinned)
    }

    @Test fun missingAndNullFieldsInsideReadAsEmpty() {
        val p = channels("""[{"id": -1, "pinned": {"summary": null, "lines": null, "posts": [{"text": "Hi"}, {"at_ms": 5}, null]}}]""").single().pinned!!
        assertEquals("", p.summary)
        assertTrue(p.lines.isEmpty() && p.unread.isEmpty() && p.symbols.isEmpty())
        // A post without text is dropped; one without time or group reads as 0 and the topic's own.
        assertEquals(listOf(HubPinnedPost("Hi", 0, false)), p.posts)
        assertEquals(HubPinned(), channels("""[{"id": -1, "pinned": {}}]""").single().pinned)
    }

    @Test fun aValueOfTheWrongTypeNeverFailsTheList() {
        val list = channels("""[{"id": -1, "pinned": "x"}, {"id": -2, "pinned": {"lines": 5, "summary": 3, "posts": {"text": "a"}, "unread": ["ok", 7, null]}}]""")
        assertEquals(2, list.size)
        assertNull(list[0].pinned)
        val p = list[1].pinned!!
        assertTrue(p.lines.isEmpty() && p.posts.isEmpty())
        assertEquals("", p.summary)
        assertEquals(listOf("ok"), p.unread)
    }

    @Test fun aWholeNumberTimeSentAsADecimalStillReads() {
        val p = HubPinned.from(HubJson.parseToJsonElement("""{"posts": [{"text": "a", "at_ms": 1.7954E12, "from_group": true}]}"""))!!
        assertEquals(1795400000000L, p.posts.single().atMs)
        assertTrue(p.posts.single().fromGroup)
    }
}
