package com.golddesk.mobile.data

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** A moment the broker has confirmed that gets its own sound. */
enum class TradeSoundEvent(val key: String, val title: String, val defaultName: String) {
    ENTRY("entry", "Trade entered", "Swish"),
    TAKE_PROFIT("tp", "Take profit hit", "Cha-ching"),
    STOP_LOSS("sl", "Stop loss hit", "Soft thud"),
    UPDATE("update", "Trade updates", "Tick");

    companion object { fun of(key: String): TradeSoundEvent? = entries.firstOrNull { it.key == key } }
}

/** Which sound an event plays: the default one, the alternative, or none. */
enum class SoundChoice(val key: String, val label: String) {
    DEFAULT("default", "Default"), ALTERNATIVE("alternative", "Other"), NONE("none", "None");

    companion object { fun of(key: String?): SoundChoice = entries.firstOrNull { it.key == key } ?: DEFAULT }
}

/**
 * The pure rules behind trade sounds, unit-tested: which engine event sounds
 * like what, which raw file plays, and which notification channel carries it.
 * Every event here is one the broker has confirmed: a fill, a close, an
 * accepted change. Nothing sounds when an order is only sent.
 */
object TradeSounds {
    /**
     * The sound for an engine event, or null for none.
     * - position_opened: the broker filled a trade.
     * - position_closed: closed in profit is a take profit, at a loss a stop
     *   loss, flat (breakeven) a light update.
     * - signal_managed: a channel's follow-up went through (breakeven, a partial).
     * - mutation: an accepted change you made: a partial close, or moving the
     *   stop or target. A full close is left to position_closed, and the
     *   engine's own trailing, which moves the stop often, stays quiet.
     */
    fun eventFor(type: String, data: JsonObject): TradeSoundEvent? = when (type) {
        "position_opened" -> TradeSoundEvent.ENTRY
        "position_closed" -> {
            val profit = data["profit"]?.jsonPrimitive?.doubleOrNull ?: 0.0
            when {
                profit > 0.0 -> TradeSoundEvent.TAKE_PROFIT
                profit < 0.0 -> TradeSoundEvent.STOP_LOSS
                else -> TradeSoundEvent.UPDATE
            }
        }
        "signal_managed" -> TradeSoundEvent.UPDATE
        "mutation" -> {
            val ok = runCatching { data["result"]?.jsonObject?.get("ok")?.jsonPrimitive?.booleanOrNull }.getOrNull() ?: false
            val auto = data["auto"]?.jsonPrimitive?.booleanOrNull ?: false
            val command = runCatching { data["command"]?.jsonObject }.getOrNull()
            val kind = command?.get("type")?.jsonPrimitive?.content
            val partial = command?.get("volume")?.jsonPrimitive?.doubleOrNull != null
            when {
                !ok -> null
                kind == "close_position" && partial -> TradeSoundEvent.UPDATE
                kind == "modify_position" && !auto -> TradeSoundEvent.UPDATE
                else -> null
            }
        }
        else -> null
    }

    /** The raw resource name for [event] with [choice], or null for none. */
    fun rawName(event: TradeSoundEvent, choice: SoundChoice): String? = when (choice) {
        SoundChoice.DEFAULT -> "trade_${event.key}"
        SoundChoice.ALTERNATIVE -> "trade_${event.key}_alt"
        SoundChoice.NONE -> null
    }

    /**
     * The notification channel for [event] as set now. A channel's sound
     * cannot change once made, so each choice is its own channel; switched
     * off (or None) it is a silent one.
     */
    fun channelId(event: TradeSoundEvent, choice: SoundChoice, enabled: Boolean): String =
        "trade-sound-${event.key}-" + if (enabled) choice.key else SoundChoice.NONE.key

    fun channelName(event: TradeSoundEvent, choice: SoundChoice, enabled: Boolean): String = event.title + when {
        !enabled || choice == SoundChoice.NONE -> " (silent)"
        choice == SoundChoice.ALTERNATIVE -> " (other sound)"
        else -> ""
    }

    /** Settings' one line: "On" with what is changed, or "Off". */
    fun summary(enabled: Boolean, choices: Map<TradeSoundEvent, SoundChoice>): String {
        if (!enabled) return "Off"
        val silent = TradeSoundEvent.entries.filter { choices[it] == SoundChoice.NONE }
        return when {
            silent.isEmpty() -> "On"
            silent.size == TradeSoundEvent.entries.size -> "On, every sound set to none"
            else -> "On · none for " + silent.joinToString(", ") { it.title.lowercase() }
        }
    }
}
