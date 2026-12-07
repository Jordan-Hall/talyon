package com.golddesk.mobile.engine

import android.content.SharedPreferences
import java.security.MessageDigest

internal fun newsReleaseDigest(key: String): String = MessageDigest.getInstance("SHA-256")
    .digest(key.toByteArray(Charsets.UTF_8)).joinToString("") { "%02x".format(it) }

/** Durable bounded receipts contain only hashes, never account names or release text. */
internal class NewsReleaseDedup(private val preferences: SharedPreferences) {
    @Synchronized fun claim(key: String): Boolean {
        val digest = newsReleaseDigest(key)
        val previous = preferences.getString("receipts", "").orEmpty().split(',')
            .filter { it.matches(Regex("[0-9a-f]{64}")) }.distinct()
        if (digest in previous) return false
        return preferences.edit().putString("receipts", (previous.takeLast(1023) + digest).joinToString(",")).commit()
    }
}

internal fun newsReleaseIdentity(releaseId: String?, scheduledTs: Long?, legacy: String, hasMetadata: Boolean = releaseId != null || scheduledTs != null): String? {
    if (!hasMetadata) return legacy
    if (releaseId == null || !releaseId.matches(Regex("news-[0-9a-f]{64}")) || scheduledTs == null || scheduledTs <= 0 || scheduledTs > 4102444800L) return null
    return releaseId
}
/** The notification body: "3.1 (expected 3.0, previous 3.2)"; parts the release lacks are left out. */
internal fun newsReleaseBody(actual: String, forecast: String?, previous: String?): String {
    val parts = listOfNotNull(
        forecast?.takeIf { it.isNotBlank() }?.let { "expected $it" },
        previous?.takeIf { it.isNotBlank() }?.let { "previous $it" },
    )
    return if (parts.isEmpty()) actual else "$actual (${parts.joinToString(", ")})"
}

internal fun newsImportanceAccepted(filter: String, importance: String): Boolean = when (filter) {
    "all" -> importance in setOf("low", "medium", "high")
    "medium_high" -> importance in setOf("medium", "high")
    "high" -> importance == "high"
    else -> false
}
