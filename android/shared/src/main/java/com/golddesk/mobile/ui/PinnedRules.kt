package com.golddesk.mobile.ui

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.golddesk.mobile.data.TraderFollow
import com.golddesk.mobile.hub.HubPinned

/** Pure helpers for showing a channel's pinned rules on a card (display only; nothing trades on them). */
object PinnedRules {
    const val SOURCE_NOTE = "From the channel's pinned post"

    /** Shown only with at least one rule line or one pinned post; unread sentences alone are not enough. */
    fun visible(p: HubPinned?): Boolean =
        p != null && (p.lines.any { it.isNotBlank() } || p.posts.any { it.text.isNotBlank() })

    /**
     * The channel's pinned rules: its own entry first. Only a channel the list
     * does not have at all falls back to its forum group, whose pins apply to
     * every topic; a channel listed with nothing pinned stays empty.
     */
    fun forChannel(channelId: Long, byId: Map<Long, HubPinned?>): HubPinned? {
        val p = if (channelId in byId) byId[channelId] else byId[TraderFollow.groupOf(channelId)]
        return p?.takeIf(::visible)
    }

    /** The pill's one line, never blank: the hub's summary, else the lines, else what the post is. */
    fun summary(p: HubPinned): String =
        p.summary.trim().ifEmpty { RuleLineFormatter.compactSummary(p.lines, fallback = "") }
            .ifEmpty { "Pinned post: no rules read from it yet" }

    /** The sheet's groups after the rule lines: what was not understood, then the topic's posts, then the group's. */
    fun sections(p: HubPinned): List<RuleSection> {
        val own = p.posts.filter { !it.fromGroup }.map { it.text.trim() }.filter { it.isNotEmpty() }
        val group = p.posts.filter { it.fromGroup }.map { it.text.trim() }.filter { it.isNotEmpty() }
        return listOfNotNull(
            p.unread.filter { it.isNotBlank() }.takeIf { it.isNotEmpty() }?.let { RuleSection("Not understood yet", it) },
            own.takeIf { it.isNotEmpty() }?.let { RuleSection(if (it.size == 1) "The pinned post" else "The pinned posts", it, bulleted = false) },
            group.takeIf { it.isNotEmpty() }?.let { RuleSection("Pinned for the whole group", it, bulleted = false) },
        )
    }
}

/** A channel's pinned rules as one line that opens the full list; nothing when there are none. */
@Composable
internal fun PinnedRuleLine(pinned: HubPinned?, modifier: Modifier = Modifier) {
    val p = pinned?.takeIf(PinnedRules::visible) ?: return
    RuleLine(
        summary = PinnedRules.summary(p),
        modifier = modifier,
        label = "Pinned",
        detailTitle = "The channel's rules",
        detailLines = p.lines,
        sourceNote = PinnedRules.SOURCE_NOTE,
        sections = PinnedRules.sections(p),
    )
}
