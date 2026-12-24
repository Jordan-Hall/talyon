package com.golddesk.mobile.data

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

/**
 * Edits to the engine's settings made on the settings document itself.
 *
 * [CoreSettings] and [SignalChannel] model what the app shows, not everything
 * the engine keeps: a channel's take-profit plan, exit policy and layering,
 * the auto-cull and more are not in them. Decoding the settings into them and
 * sending that back puts every one of those to its default, so a mode change
 * on one channel wiped the trading rules of all of them. Each write here
 * changes the keys it means to and passes the rest through as it came.
 */
object SettingsJson {
    /** One channel set to off, notify or auto. */
    fun channelMode(settings: JsonObject, id: Long, mode: String): JsonObject =
        withChannels(settings, channels(settings).map { c ->
            if (idOf(c) == id) JsonObject(c + ("mode" to JsonPrimitive(mode))) else c
        })

    /**
     * Whether the engine may trail stops on one channel's trades, as its brand
     * set it on the hub. A missing key is allowed. The same document comes back
     * when nothing changes, so a caller can skip the write.
     */
    fun channelTrailing(settings: JsonObject, id: Long, allowed: Boolean): JsonObject {
        val list = channels(settings)
        val channel = list.firstOrNull { idOf(it) == id } ?: return settings
        val now = (channel["trailing_allowed"] as? JsonPrimitive)?.booleanOrNull ?: true
        if (now == allowed) return settings
        return withChannels(settings, list.map { c ->
            if (idOf(c) == id) JsonObject(c + ("trailing_allowed" to JsonPrimitive(allowed))) else c
        })
    }

    /**
     * The brand's setup for one channel over its current rules: take-profit,
     * stops, layers, exits from [setup]; its id, name, mode, the traders it
     * follows (`sources`), each trader's own rules (`source_rules`) and the
     * member's "Stop copying at a loss" (`copy_stop`) stay this phone's.
     */
    fun applySetup(settings: JsonObject, id: Long, setup: JsonObject): JsonObject =
        withChannels(settings, channels(settings).map { c ->
            if (idOf(c) == id) JsonObject(c + setup.filterKeys { it !in setOf("id", "name", "mode", "sources", "source_rules", "copy_stop", "uk_hours") }) else c
        })

    /** One channel's painted hours (see [HoursGrid]); null clears them, so it trades every hour. Every other key stays as it came. */
    fun channelHours(settings: JsonObject, id: Long, mask: List<Int>?): JsonObject =
        withChannels(settings, channels(settings).map { c ->
            if (idOf(c) != id) c
            else if (mask == null) JsonObject(c - "uk_hours")
            else JsonObject(c + ("uk_hours" to JsonArray(mask.map { JsonPrimitive(it and 0b1_1111) })))
        })

    /** One channel's painted hours, or null when it trades every hour. */
    fun channelHoursOf(settings: JsonObject, id: Long): List<Int>? =
        (channels(settings).firstOrNull { idOf(it) == id }?.get("uk_hours") as? JsonArray)
            ?.mapNotNull { it.jsonPrimitive.intOrNull }?.takeIf { it.size == 7 }

    /**
     * Who one channel follows: its [mode] and, for a channel where several
     * traders post, the tags of the ones it follows ([sources]). Null leaves
     * that key as it is. Every other key on the channel and everywhere else
     * stays exactly as it came. An empty list is refused: the engine reads it
     * as every trader, so narrowing to nobody is the mode Off instead.
     */
    fun channelFollow(settings: JsonObject, id: Long, mode: String? = null, sources: List<String>? = null): JsonObject {
        require(sources == null || sources.isNotEmpty()) { "An empty trader list follows everyone; turn the channel Off instead" }
        return withChannels(settings, channels(settings).map { c ->
            if (idOf(c) != id) return@map c
            var out: Map<String, JsonElement> = c
            if (mode != null) out = out + ("mode" to JsonPrimitive(mode))
            if (sources != null) out = out + ("sources" to JsonArray(sources.map { JsonPrimitive(it) }))
            JsonObject(out)
        })
    }

    /**
     * One trader's own rules on a channel where several post: [rules] as
     * `source_rules.<source>`, or null to take that trader's rules off. The
     * tag is matched whatever case it is in and kept in the spelling already
     * there. Every other trader's rules, every other key on the channel and
     * everything else stay exactly as they came. Taking off the last trader's
     * rules takes off `source_rules` too, as the engine leaves an empty one
     * out of its JSON.
     */
    fun channelSourceRules(settings: JsonObject, id: Long, source: String, rules: JsonObject?): JsonObject {
        require(source.isNotBlank()) { "A trader's rules need the trader's tag" }
        return withChannels(settings, channels(settings).map { c ->
            if (idOf(c) != id) return@map c
            val all = (c["source_rules"] as? JsonObject).orEmpty()
            val key = all.keys.firstOrNull { it.equals(source, ignoreCase = true) } ?: source
            val next = LinkedHashMap<String, JsonElement>(all)
            if (rules == null) next.remove(key) else next[key] = rules
            if (next.isEmpty()) JsonObject(c - "source_rules") else JsonObject(c + ("source_rules" to JsonObject(next)))
        })
    }

    /**
     * Stage 2 pinned rules: writes each known channel's `pinned_rules` onto its
     * existing config without ever touching `mode`, `risk_pct`, `lots_per_100`,
     * `sources` or `source_rules`. A null or empty rules object removes `pinned_rules`.
     */
    fun channelPinnedRules(settings: JsonObject, byId: Map<Long, JsonObject?>): JsonObject {
        if (byId.isEmpty()) return settings
        var changed = false
        val updated = channels(settings).map { c ->
            val id = idOf(c) ?: return@map c
            if (id !in byId) return@map c
            val rules = byId[id]?.takeIf { it.isNotEmpty() }
            val current = c["pinned_rules"] as? JsonObject
            if (rules == current) return@map c
            changed = true
            if (rules == null) JsonObject(c - "pinned_rules") else JsonObject(c + ("pinned_rules" to rules))
        }
        return if (changed) withChannels(settings, updated) else settings
    }

    /** A channel added, unless it is already there. */
    fun addChannel(settings: JsonObject, channel: JsonObject): JsonObject {
        val list = channels(settings)
        if (list.any { idOf(it) == idOf(channel) }) return settings
        return withChannels(settings, list + channel)
    }

    /** These channels taken off; every other channel and key as it came. */
    fun removeChannels(settings: JsonObject, ids: Set<Long>): JsonObject {
        val list = channels(settings)
        val kept = list.filter { idOf(it) !in ids }
        return if (kept.size == list.size) settings else withChannels(settings, kept)
    }

    /**
     * A screen's edited settings over the engine's live ones: what the screen
     * models is taken from it, everything else from the live document, and
     * the channels always from the live document, since they are edited only
     * one at a time.
     */
    fun overlay(live: JsonObject, edited: JsonObject): JsonObject {
        val out = live + edited.filterKeys { it != "signal_channels" && it !in PROTECTION_KEYS }
        val strategies = edited["strategies"] as? JsonArray ?: return JsonObject(out)
        return JsonObject(out + ("strategies" to keepUnmodeled(live["strategies"] as? JsonArray, strategies)))
    }

    private val STRATEGY_KEYS = Strategy.serializer().descriptor.let { d -> (0 until d.elementsCount).map(d::getElementName).toSet() }
    private val EXIT_KEYS = StrategyExits.serializer().descriptor.let { d -> (0 until d.elementsCount).map(d::getElementName).toSet() }

    /**
     * Each edited strategy over the live one with the same id: keys the app
     * does not model (newer engine fields) are kept from the live copy, one
     * level down for the exits too. A modelled key left out because it is at
     * its default stays out, so turning a field off still works.
     */
    internal fun keepUnmodeled(live: JsonArray?, edited: JsonArray): JsonArray {
        val byId = live.orEmpty().mapNotNull { it as? JsonObject }.associateBy { (it["id"] as? JsonPrimitive)?.content }
        return JsonArray(edited.map { e ->
            val obj = e as? JsonObject ?: return@map e
            val old = byId[(obj["id"] as? JsonPrimitive)?.content] ?: return@map obj
            val merged = old.filterKeys { it !in STRATEGY_KEYS } + obj
            val oldExits = old["exits"] as? JsonObject
            val newExits = obj["exits"] as? JsonObject
            if (oldExits != null && newExits != null) {
                JsonObject(merged + ("exits" to JsonObject(oldExits.filterKeys { it !in EXIT_KEYS } + newExits)))
            } else JsonObject(merged)
        })
    }

    /**
     * Account protections have one editor, Settings → Protections
     * ([ProtectionsJson]). A screen saving its whole copy of the settings
     * never writes them, so it cannot undo a protection changed meanwhile.
     */
    val PROTECTION_KEYS = setOf(
        "account_risk_cap_pct", "signal_daily_loss_pct", "max_stale_ms", "max_quote_age_ms",
        "forbid_hedging", "allow_hedging", "signals_ignore_risk_cap", "signals_keep_all_layers",
        "currency_exposure_cap_pct", "account_max_leverage", "max_trade_risk_cash", "max_trade_risk_pct",
    )

    internal fun channels(settings: JsonObject): List<JsonObject> =
        (settings["signal_channels"] as? JsonArray)?.map { it.jsonObject } ?: emptyList()

    internal fun idOf(channel: JsonElement): Long? = channel.jsonObject["id"]?.jsonPrimitive?.longOrNull

    private fun withChannels(settings: JsonObject, channels: List<JsonObject>): JsonObject =
        JsonObject(settings + ("signal_channels" to JsonArray(channels)))
}
