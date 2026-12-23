package com.golddesk.mobile.engine

import android.content.Context
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.TelegramStatus
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Keeps the owner's own Telegram connected once they have signed in.
 *
 * The engine never starts Telegram by itself, so every engine restart (28 in the
 * 14 days to 23 Dec 2026) left it off until the owner opened the screen and
 * tapped Connect again. This opens the session already saved on the phone; it
 * never asks Telegram for a code or signs in.
 */
object TelegramResume {
    private val HASH = Regex("[0-9a-fA-F]{32}")

    /** The start request, with the owner's own API keys or the app's. */
    fun request(customId: String, customHash: String, builtInId: Int, builtInHash: String): JsonObject = buildJsonObject {
        put("action", "start")
        val id = customId.toIntOrNull()?.takeIf { it > 0 } ?: builtInId.takeIf { it > 0 }
        val hash = customHash.takeIf { HASH.matches(it) } ?: builtInHash.takeIf { HASH.matches(it) }
        if (id != null && hash != null) { put("api_id", id); put("api_hash", hash) }
    }

    fun request(prefs: Prefs): JsonObject =
        request(prefs.telegramApiId, prefs.telegramApiHash, BuildConfig.TELEGRAM_API_ID, BuildConfig.TELEGRAM_API_HASH)

    /** What to do about a status: connect again, forget the link, or nothing. */
    enum class Step { Start, Forget, Nothing }

    fun step(linked: Boolean, s: TelegramStatus, now: Long): Step = when {
        !linked -> Step.Nothing
        // Signed out from another device: Telegram wants a phone number, which is the owner's to give.
        s.running && s.authorization == "authorizationStateWaitPhoneNumber" -> Step.Forget
        !s.running && s.retryAfterMs <= now -> Step.Start
        else -> Step.Nothing
    }

    /** Runs while [client]'s engine does; [account] is the storage key the link belongs to. */
    suspend fun keep(context: Context, client: CoreClient, account: String) {
        val prefs = Prefs(context)
        while (true) {
            try {
                when (step(prefs.telegramLinked(account), client.telegramStatus(), System.currentTimeMillis())) {
                    Step.Start -> client.telegramAction(request(prefs))
                    Step.Forget -> prefs.setTelegramLinked(account, false)
                    Step.Nothing -> Unit
                }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) { /* the engine is busy or stopping: next minute */ }
            delay(60_000)
        }
    }
}
