package com.golddesk.mobile.orderflow

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** A fixed-size ring: adding past [capacity] drops the oldest. Not thread-safe; the store locks around it. */
class Ring<T : Any>(val capacity: Int) {
    init { require(capacity > 0) }
    private val items = arrayOfNulls<Any>(capacity)
    private var start = 0
    var size = 0; private set

    fun add(x: T) {
        if (size < capacity) {
            items[(start + size) % capacity] = x
            size++
        } else {
            items[start] = x
            start = (start + 1) % capacity
        }
    }

    /** Oldest first. */
    @Suppress("UNCHECKED_CAST")
    operator fun get(i: Int): T {
        if (i < 0 || i >= size) throw IndexOutOfBoundsException("$i of $size")
        return items[(start + i) % capacity] as T
    }

    fun last(): T? = if (size == 0) null else get(size - 1)

    fun replaceLast(x: T) {
        check(size > 0)
        items[(start + size - 1) % capacity] = x
    }

    fun clear() {
        java.util.Arrays.fill(items, null)
        start = 0; size = 0
    }
}

/** What the chart's labels show; changes a few times a second at most. */
data class OfInfo(
    val meta: OfMeta? = null,
    val status: OfStatus? = null,
    /** The backlog has been received and frames are live. */
    val live: Boolean = false,
    /** Frames were dropped (a `gap`): the history held is incomplete until the next subscribe. */
    val historyStale: Boolean = false,
    val dropped: Long = 0,
    /** Why the hub refused, or null. */
    val refused: String? = null,
    /** Socket lost: what is held is the past, not now. */
    val disconnected: Boolean = false,
)

/**
 * Order flow held on the phone for one subscription, in bounded rings with
 * hard caps, so a long session never grows without limit. Frames arrive on
 * the stream's thread; the chart reads under the same lock while it draws.
 *
 * Caps (at one column a second): 30 minutes of heat (about 2 MB of cells),
 * 30 minutes of trade columns, 24 hours of one-minute bars, 500 marks and
 * 400 tape prints.
 */
class OrderFlowStore(
    heatCap: Int = HEAT_CAP,
    tradeCap: Int = TRADE_CAP,
    private val barCap: Int = BAR_CAP,
    markCap: Int = MARK_CAP,
    tapeCap: Int = TAPE_CAP,
) {
    private val lock = Any()
    val heat = Ring<OfHeat>(heatCap)
    val trades = Ring<OfTrades>(tradeCap)
    /** Bars ascending by start time; one per start, the newest version of it. */
    private val barList = ArrayList<OfBar>()
    val marks = Ring<OfMark>(markCap)
    val tape = Ring<OfPrint>(tapeCap)

    /**
     * The colour scale this phone works out for itself, for frames that come
     * with `lo = hi = 0` (the hub's scale not warmed up yet): the 20th and
     * 98.5th percentiles of the column's non-zero cells, smoothed over columns.
     */
    var autoLo: Long = 0; private set
    var autoHi: Long = 0; private set
    private var sortBuf = LongArray(0)

    @Volatile var changes: Long = 0; private set

    private val _dom = MutableStateFlow<OfDom?>(null)
    val dom: StateFlow<OfDom?> = _dom

    private val _info = MutableStateFlow(OfInfo())
    val info: StateFlow<OfInfo> = _info

    /** Read the rings consistently; keep the block short, frames wait behind it. */
    fun <R> read(block: OrderFlowStore.() -> R): R = synchronized(lock) { block() }

    val barCount: Int get() = barList.size
    fun bar(i: Int): OfBar = barList[i]

    fun latestMeta(): OfMeta? = _info.value.meta

    /** Middle of the best bid and ask now, in plain price, from the ladder or else the last heat column. */
    fun mid(): Double? {
        val pd = _info.value.meta?.pd ?: return null
        _dom.value?.let { d -> OrderFlowAlign.mid(d.bb, d.ba, pd)?.let { return it } }
        val h = synchronized(lock) { heat.last() } ?: return null
        return OrderFlowAlign.mid(h.bb, h.ba, pd)
    }

    fun accept(f: OfFrame) {
        synchronized(lock) {
            when (f) {
                is OfMeta -> {
                    // A new subscription's history follows; start clean so the
                    // backlog is never laid over what was held.
                    clearLocked()
                    _info.value = OfInfo(meta = f)
                }
                is OfHeat -> {
                    addTimed(heat, f, f.t) { it.t }
                    if (f.lo <= 0 || f.hi <= f.lo) learnScale(f.q)
                }
                is OfTrades -> addTimed(trades, f, f.t) { it.t }
                is OfBar -> upsertBar(f)
                is OfDom -> _dom.value = f
                is OfTape -> for (p in f.prints) tape.add(p)
                is OfMark -> marks.add(f)
                is OfStatus -> _info.value = _info.value.copy(status = f)
                is OfBacklogEnd -> _info.value = _info.value.copy(live = true, disconnected = false)
                is OfGap -> _info.value = _info.value.copy(historyStale = true, dropped = _info.value.dropped + f.dropped)
                is OfRefused -> _info.value = _info.value.copy(refused = f.reason, live = false)
            }
            changes++
        }
    }

    /** The socket closed: keep what is held but say it is not live. */
    fun disconnected() {
        synchronized(lock) {
            _info.value = _info.value.copy(live = false, disconnected = true)
            changes++
        }
    }

    fun clear() {
        synchronized(lock) {
            clearLocked()
            _info.value = OfInfo()
            changes++
        }
    }

    private fun clearLocked() {
        heat.clear(); trades.clear(); barList.clear(); marks.clear(); tape.clear()
        autoLo = 0; autoHi = 0
        _dom.value = null
    }

    private fun learnScale(q: IntArray) {
        if (sortBuf.size < q.size) sortBuf = LongArray(q.size)
        var n = 0
        for (v in q) if (v > 0) sortBuf[n++] = v.toLong()
        if (n == 0) return
        java.util.Arrays.sort(sortBuf, 0, n)
        val lo = sortBuf[((n - 1) * 0.20).toInt()]
        val hi = sortBuf[((n - 1) * 0.985).toInt()]
        // The first column sets it; later ones move it a tenth of the way.
        autoLo = if (autoLo == 0L) lo else autoLo + (lo - autoLo) / 10
        autoHi = if (autoHi == 0L) hi else autoHi + (hi - autoHi) / 10
    }

    /** Columns come in time order: the same start again replaces it, an older one is dropped. */
    private inline fun <T : Any> addTimed(ring: Ring<T>, x: T, t: Long, time: (T) -> Long) {
        val last = ring.last()
        when {
            last == null -> ring.add(x)
            time(last) == t -> ring.replaceLast(x)
            time(last) < t -> ring.add(x)
            else -> {}
        }
    }

    /**
     * A bar replaces the one with the same start: the bar in progress is sent
     * again and again until it is final. A closed bar is never replaced by a
     * late copy of itself still in progress.
     */
    private fun upsertBar(b: OfBar) {
        var lo = 0
        var hi = barList.size - 1
        while (lo <= hi) {
            val mid = (lo + hi) ushr 1
            val t = barList[mid].t
            when {
                t < b.t -> lo = mid + 1
                t > b.t -> hi = mid - 1
                else -> {
                    if (!(barList[mid].final && !b.final)) barList[mid] = b
                    return
                }
            }
        }
        barList.add(lo, b)
        while (barList.size > barCap) barList.removeAt(0)
    }

    companion object {
        const val HEAT_CAP = 1800
        const val TRADE_CAP = 1800
        // 48 hours of one-minute bars, so yesterday's full session is still there for the session-level lines.
        const val BAR_CAP = 2880
        const val MARK_CAP = 500
        const val TAPE_CAP = 400
    }
}
