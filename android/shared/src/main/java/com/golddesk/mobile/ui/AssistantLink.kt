package com.golddesk.mobile.ui

/**
 * What the phone's own assistant (Google Assistant App Actions, see docs/research/2026-11-15-phone-assistant.md) hands
 * the app: the feature it named, or the words it heard. Pure Kotlin so it can be tested on the JVM.
 *
 * It never decides anything. Words go to the app's own reader (`POST /assistant/read`, the sheet's [AssistantSheet]),
 * so an order is only ever prepared and then confirmed by a tap in the app; nothing is sent on the assistant's word.
 */
object AssistantLink {
    /** Intent extra keys, as the capabilities in shortcuts.xml name them. */
    const val EXTRA_FEATURE = "feature"
    const val EXTRA_NAME = "name"
    const val EXTRA_TEXT = "q"

    const val MAX_WORDS = 300

    sealed interface Result {
        /** Run these words through the assistant sheet, exactly as if they had been typed there. */
        data class Ask(val words: String) : Result
        /** Open a screen the app already knows by name ([AppLinks.screen]). */
        data class Screen(val name: String) : Result
        data object Nothing : Result
    }

    /** Fixed read-only features, by the names the assistant may say. Each becomes words the reader already knows. */
    private val featureWords = mapOf(
        "positions" to "show my positions", "open positions" to "show my positions", "open trades" to "show my positions",
        "trades" to "show my positions", "my positions" to "show my positions",
        "history" to "show my trade history", "trade history" to "show my trade history", "todays result" to "show my trade history",
        "today result" to "show my trade history", "results" to "show my trade history", "closed trades" to "show my trade history",
        "market notes" to "read the market", "market reader" to "read the market", "market read" to "read the market",
        "notes" to "read the market", "market" to "read the market",
    )

    private val featureScreens = mapOf(
        "armed" to "today", "status" to "today", "today" to "today", "account" to "today", "desk" to "today", "engine" to "today",
        "chart" to "chart",
    )

    /** Words as the assistant gave them: one line, no control characters, no longer than the sheet accepts. */
    fun clean(raw: String?): String? {
        val s = raw.orEmpty().map { if (it.isISOControl()) ' ' else it }.joinToString("").trim().replace(Regex("\\s+"), " ").take(MAX_WORDS).trim()
        return s.ifEmpty { null }
    }

    private fun featureKey(raw: String?): String? =
        clean(raw)?.lowercase()?.replace("'", "")?.replace("’", "")?.replace(Regex("[^a-z ]"), " ")?.replace(Regex("\\s+"), " ")?.trim()?.ifEmpty { null }

    /** Free words win over a feature name; a feature the app does not list opens nothing. */
    fun from(text: String?, name: String?, feature: String?): Result {
        (clean(text) ?: clean(name))?.let { return Result.Ask(it) }
        val key = featureKey(feature) ?: return Result.Nothing
        featureWords[key]?.let { return Result.Ask(it) }
        featureScreens[key]?.let { return Result.Screen(it) }
        return Result.Nothing
    }
}
