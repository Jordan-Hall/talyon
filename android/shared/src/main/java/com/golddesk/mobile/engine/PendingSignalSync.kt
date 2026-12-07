package com.golddesk.mobile.engine

import android.content.Context
import com.golddesk.mobile.data.CorePending
import com.golddesk.mobile.ui.marketName
import java.util.Locale

/**
 * Keeps Android OS notifications in sync with the engine's waiting (`pending`)
 * signals across every path: live SSE `signal_queued`, hub delivery, service
 * restarts, SSE reconnects, and foreground/background transitions.
 *
 * Pure state machine ([PendingSignalTracker]) plus an in-process + persisted
 * [PendingSignalRegistry] so `EngineService`, `DeskApp`, and `HubRuntime` share
 * one atomic deduplication ledger:
 *  - Every pending signal ID gets an actual OS notification at most once.
 *  - Signals queued during a startup race, SSE reconnect, or while the app was
 *    open are never silently dropped.
 *  - Signals that are approved, declined, placed, or withdrawn are cancelled
 *    automatically so stale action buttons never linger in the shade.
 */
data class PendingReconcilePlan(
    val toNotify: List<CorePending>,
    val toCancel: List<String>,
)

class PendingSignalTracker(
    initialNotified: Collection<String> = emptyList(),
    private val maxStored: Int = 200,
) {
    private val notified = LinkedHashSet<String>().apply { addAll(initialNotified.filter { it.isNotBlank() }) }
    private val active = LinkedHashSet<String>()
    /** When each active id was claimed, on [seq]'s clock. */
    private val claimedAt = HashMap<String, Long>()
    private var seq = 0L

    /** The clock now: take it before fetching the pending list and pass it to
     *  [reconcile], so a signal claimed while the fetch was in flight is not
     *  cancelled for missing from a list read before it arrived. */
    @Synchronized
    fun mark(): Long = seq

    /** Claim [id] for OS notification. Returns true only the first time [id] is seen. */
    @Synchronized
    fun claim(id: String): Boolean {
        if (id.isBlank()) return false
        if (!notified.add(id)) return false
        active.add(id)
        claimedAt[id] = ++seq
        trimLocked(keep = active)
        return true
    }

    /**
     * Reconcile the engine's current [pending] list against what we have
     * already notified and what is currently active.
     */
    @Synchronized
    fun reconcile(pending: List<CorePending>, fetchedSince: Long = Long.MAX_VALUE): PendingReconcilePlan {
        val currentIds = LinkedHashSet<String>(pending.size)
        val toNotify = ArrayList<CorePending>()
        for (p in pending) {
            if (p.id.isBlank()) continue
            currentIds.add(p.id)
            if (notified.add(p.id)) {
                toNotify.add(p)
            }
        }
        val newer = active.filter { it !in currentIds && (claimedAt[it] ?: 0L) > fetchedSince }
        val toCancel = active.filter { it !in currentIds && it !in newer }
        active.clear()
        active.addAll(currentIds)
        active.addAll(newer)
        claimedAt.keys.retainAll(active)
        trimLocked(keep = currentIds)
        return PendingReconcilePlan(toNotify = toNotify, toCancel = toCancel)
    }

    /** Mark [id] as resolved (approved, declined, placed, withdrawn) so it is no longer active. */
    @Synchronized
    fun markResolved(id: String) {
        if (id.isBlank()) return
        active.remove(id)
        claimedAt.remove(id)
        notified.add(id)
        trimLocked(keep = active)
    }

    /** Snapshot of persisted notified IDs (oldest first, bounded to [maxStored]). */
    @Synchronized
    fun snapshotNotified(): List<String> = notified.toList()

    private fun trimLocked(keep: Set<String>) {
        if (notified.size <= maxStored) return
        val iter = notified.iterator()
        while (notified.size > maxStored && iter.hasNext()) {
            val next = iter.next()
            if (next !in keep) iter.remove()
        }
    }

    companion object {
        /** Plain-English headline matching `gd-core` `words::queued_title` ("Gold buy", "Bitcoin sell"). */
        fun headlineFor(p: CorePending): String {
            val sym = p.plan.symbol.trim()
            val side = p.plan.side.trim().lowercase(Locale.ROOT)
            if (sym.isBlank()) return "New signal"
            val name = marketName(sym)
            return if (side.isBlank()) name else "$name $side"
        }

        /** Concise summary line for a reconciled pending signal notification. */
        fun summaryFor(p: CorePending): String {
            val base = p.summary()
            val extras = buildList {
                if (p.plan.stop > 0.0) add("Stop ${TradeWords.price(p.plan.stop)}")
                p.plan.targets.firstOrNull()?.takeIf { it > 0.0 }?.let { add("Target ${TradeWords.price(it)}") }
                if (p.opposite.isNotEmpty()) {
                    val n = p.opposite.size
                    add("closes $n opposite open trade${if (n == 1) "" else "s"} first")
                }
            }
            return if (extras.isEmpty()) base else "$base · ${extras.joinToString(" · ")}"
        }
    }
}

/**
 * Process-wide persisted ledger shared by [EngineAlerts] instances across
 * [EngineService], [DeskApp], and [HubRuntime].
 */
internal object PendingSignalRegistry {
    private const val PREFS = "pending-signal-notified"
    private const val KEY_IDS = "ids"
    private val lock = Any()
    @Volatile private var tracker: PendingSignalTracker? = null

    private fun prefs(context: Context) =
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    private fun instance(context: Context): PendingSignalTracker {
        tracker?.let { return it }
        return synchronized(lock) {
            tracker ?: run {
                val saved = prefs(context).getString(KEY_IDS, "").orEmpty()
                    .split('\n')
                    .filter { it.isNotBlank() }
                PendingSignalTracker(saved).also { tracker = it }
            }
        }
    }

    private fun persist(context: Context, t: PendingSignalTracker) {
        val raw = t.snapshotNotified().joinToString("\n")
        prefs(context).edit().putString(KEY_IDS, raw).apply()
    }

    fun claim(context: Context, id: String): Boolean {
        val t = instance(context)
        val fresh = t.claim(id)
        if (fresh) persist(context, t)
        return fresh
    }

    fun mark(context: Context): Long = instance(context).mark()

    fun reconcile(context: Context, pending: List<CorePending>, fetchedSince: Long = Long.MAX_VALUE): PendingReconcilePlan {
        val t = instance(context)
        val plan = t.reconcile(pending, fetchedSince)
        if (plan.toNotify.isNotEmpty() || plan.toCancel.isNotEmpty()) persist(context, t)
        return plan
    }

    fun markResolved(context: Context, id: String) {
        val t = instance(context)
        t.markResolved(id)
        persist(context, t)
    }
}
