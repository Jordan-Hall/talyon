package com.golddesk.mobile.hub

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull

/** One post pinned in the channel, or for the whole forum group when [fromGroup]. */
data class HubPinnedPost(
    val text: String,
    val atMs: Long = 0,
    val fromGroup: Boolean = false,
)

/**
 * A channel's pinned rules as the hub read them (`pinned` on `GET /v1/channels`,
 * pinned-rules plan). Stage 2 lays [rules] under the member's own `source_rules`
 * and over channel defaults; mode and risk/lot sizing are never overridden.
 */
data class HubPinned(
    /** The one-line pill text. */
    val summary: String = "",
    /** Plain sentences for the sheet. */
    val lines: List<String> = emptyList(),
    /** Sentences that looked like rules but were not understood. */
    val unread: List<String> = emptyList(),
    val posts: List<HubPinnedPost> = emptyList(),
    val symbols: List<String> = emptyList(),
    /** Parsed gd-core SourceRules JSON (only fields stated in the pin; never mode/lot/risk). */
    val rules: JsonObject? = null,
) {
    companion object {
        /**
         * Read leniently: an older hub sends nothing, and a field of the wrong
         * type is skipped rather than failing the whole channel list.
         */
        fun from(e: JsonElement?): HubPinned? {
            val o = e as? JsonObject ?: return null
            val parsedRules = (o["rules"] as? JsonObject)?.takeIf { it.isNotEmpty() }
            return HubPinned(
                summary = o.text("summary").orEmpty().trim(),
                lines = o.strings("lines"),
                unread = o.strings("unread"),
                posts = (o["posts"] as? JsonArray).orEmpty().mapNotNull { p ->
                    val post = p as? JsonObject ?: return@mapNotNull null
                    val text = post.text("text")?.trim().orEmpty()
                    if (text.isEmpty()) null else HubPinnedPost(
                        text = text,
                        atMs = (post["at_ms"] as? JsonPrimitive)?.let { it.longOrNull ?: it.doubleOrNull?.toLong() } ?: 0L,
                        fromGroup = (post["from_group"] as? JsonPrimitive)?.booleanOrNull ?: false,
                    )
                },
                symbols = o.strings("symbols"),
                rules = parsedRules,
            )
        }

        private fun JsonObject.text(key: String): String? =
            (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull

        private fun JsonObject.strings(key: String): List<String> =
            (this[key] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.contentOrNull?.trim()?.takeIf(String::isNotEmpty) }
    }
}
