package com.golddesk.mobile.hub

import android.content.Context
import com.golddesk.mobile.data.CorePending

/**
 * The channels on this phone's own engine that the hub put there, by id.
 * Only these are ever taken off again: a channel the user added from their
 * own Telegram, or one the engine had before the hub offered it, is never
 * recorded, so it is never touched.
 */
interface HubChannelLedger {
    fun added(): Set<Long>
    fun add(id: Long)
    fun forget(ids: Set<Long>)
    /** Whether the one-time record of channels added before this ledger existed is done. */
    fun seeded(): Boolean
    fun seed(ids: Set<Long>)
}

/** The ledger in the phone's prefs (the engine drops settings keys it does not know). */
class HubChannelRecords(context: Context) : HubChannelLedger {
    private val prefs = context.applicationContext.getSharedPreferences("gd-hub-channels", Context.MODE_PRIVATE)

    override fun added(): Set<Long> = prefs.getStringSet(KEY, emptySet()).orEmpty().mapNotNull { it.toLongOrNull() }.toSet()

    @Synchronized
    override fun add(id: Long) {
        prefs.edit().putStringSet(KEY, (added() + id).map { it.toString() }.toSet()).commit()
    }

    @Synchronized
    override fun forget(ids: Set<Long>) {
        if (ids.isEmpty()) return
        prefs.edit().putStringSet(KEY, (added() - ids).map { it.toString() }.toSet()).commit()
    }

    override fun seeded(): Boolean = prefs.getBoolean(SEEDED, false)

    @Synchronized
    override fun seed(ids: Set<Long>) {
        prefs.edit().putStringSet(KEY, (added() + ids).map { it.toString() }.toSet()).putBoolean(SEEDED, true).commit()
    }

    private companion object {
        const val KEY = "added"
        const val SEEDED = "seeded"
    }
}

/**
 * What to take off the phone's engine when the hub no longer gives a user a
 * channel: signed out (no channels at all), or signed in and no longer
 * entitled to it. Pure, so it is unit-tested.
 */
object HubChannels {
    /**
     * [remove]: off the engine now. [switchOff]: still has an open trade, so
     * it stays on the engine, switched off, until the trade closes: taking it
     * off would leave the trade without its breakeven and trailing. [forget]:
     * no longer to be tracked (removed now, or already gone from the engine).
     * [dropPendingOf]: every channel the user lost, whose waiting signals
     * are declined.
     */
    data class Plan(val remove: Set<Long>, val switchOff: Set<Long>, val forget: Set<Long>) {
        val dropPendingOf: Set<Long> get() = forget + switchOff
        val empty: Boolean get() = remove.isEmpty() && switchOff.isEmpty() && forget.isEmpty()
    }

    /**
     * @param added the channels the hub put on this engine
     * @param entitled the channels the hub gives the user now; null when signed out
     * @param onEngine the engine's channels now, id to mode
     * @param openTrades channels with an open basket on the engine
     */
    fun plan(added: Set<Long>, entitled: Set<Long>?, onEngine: Map<Long, String>, openTrades: Set<Long>): Plan {
        val gone = if (entitled == null) added else added - entitled
        val present = gone.filter { it in onEngine }.toSet()
        val held = present.filter { it in openTrades }.toSet()
        val remove = present - held
        return Plan(
            remove = remove,
            switchOff = held.filter { onEngine[it] != "off" }.toSet(),
            forget = remove + (gone - present),
        )
    }

    /**
     * Once, on an install from before channels were recorded: the channels
     * the hub offers now that are already on the engine came from the hub,
     * unless the phone's own Telegram can see that chat (the user may have
     * added it themselves), which is left alone.
     */
    fun seed(offered: Set<Long>, onEngine: Set<Long>, ownTelegram: Set<Long>): Set<Long> =
        offered.intersect(onEngine) - ownTelegram

    /** The ids of waiting signals from these channels, to decline. */
    fun pendingToDrop(pending: List<CorePending>, channels: Set<Long>): List<String> =
        pending.filter { it.channelId in channels && it.id.isNotBlank() }.map { it.id }
}
