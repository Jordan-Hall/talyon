package com.golddesk.mobile.ui

import com.golddesk.mobile.hub.HubPinned
import com.golddesk.mobile.hub.HubPinnedPost
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class PinnedRulesTest {
    private val rules = HubPinned(summary = "100-pip stop · 2-3 entries", lines = listOf("Stop 100 pips", "2-3 entries"))
    private val groupRules = HubPinned(lines = listOf("Gold only"))

    // A forum topic key and the group it belongs to (gd-core signals::topics).
    private val group = -1_002_345_678_901L
    private val topic = -(1_000_000_000_000_000L + 5L * 10_000_000_000L + 2_345_678_901L)

    @Test fun theTopicKeyBelongsToTheGroup() {
        assertEquals(group, com.golddesk.mobile.data.TraderFollow.groupOf(topic))
    }

    @Test fun hiddenWithoutLinesOrPosts() {
        assertFalse(PinnedRules.visible(null))
        assertFalse(PinnedRules.visible(HubPinned()))
        assertFalse(PinnedRules.visible(HubPinned(summary = "x", lines = listOf(" "), unread = listOf("Not read"))))
        assertTrue(PinnedRules.visible(rules))
        assertTrue(PinnedRules.visible(HubPinned(posts = listOf(HubPinnedPost("Be patient")))))
    }

    @Test fun aChannelUsesItsOwnEntry() {
        assertSame(rules, PinnedRules.forChannel(topic, mapOf(topic to rules, group to groupRules)))
    }

    @Test fun aChannelNotListedFallsBackToItsGroup() {
        assertSame(groupRules, PinnedRules.forChannel(topic, mapOf(group to groupRules)))
        assertNull(PinnedRules.forChannel(-42L, mapOf(group to groupRules)))
    }

    @Test fun aChannelListedWithNothingPinnedDoesNotBorrowTheGroups() {
        assertNull(PinnedRules.forChannel(topic, mapOf(topic to null, group to groupRules)))
        assertNull(PinnedRules.forChannel(topic, mapOf(topic to HubPinned(), group to groupRules)))
    }

    @Test fun theSummaryIsNeverBlank() {
        assertEquals("100-pip stop · 2-3 entries", PinnedRules.summary(rules))
        assertEquals("Gold only", PinnedRules.summary(groupRules))
        assertEquals("Pinned post: no rules read from it yet", PinnedRules.summary(HubPinned(posts = listOf(HubPinnedPost("Hi")))))
    }

    @Test fun theSheetShowsWhatWasNotUnderstoodThenTopicPostsThenGroupPosts() {
        val p = HubPinned(
            lines = listOf("Stop 100 pips"),
            unread = listOf("Calls can arrive at any hour"),
            posts = listOf(HubPinnedPost("Group welcome", fromGroup = true), HubPinnedPost("Stop 100 pips"), HubPinnedPost("  ")),
        )
        assertEquals(
            listOf(
                RuleSection("Not understood yet", listOf("Calls can arrive at any hour")),
                RuleSection("The pinned post", listOf("Stop 100 pips"), bulleted = false),
                RuleSection("Pinned for the whole group", listOf("Group welcome"), bulleted = false),
            ),
            PinnedRules.sections(p),
        )
        assertTrue(PinnedRules.sections(rules).isEmpty())
    }
}
