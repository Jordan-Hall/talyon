package com.golddesk.mobile.data

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * How fast things are on this phone, for Diagnostics: each order's round trip
 * to the broker's answer, and each signal's time from the channel's post to
 * the hub and from the hub to here. Kept in memory, the last 20 of each.
 */
object Timing {
    data class Order(val atMs: Long, val ms: Long, val ok: Boolean)
    data class Signal(val atMs: Long, val toHubMs: Long?, val toPhoneMs: Long?)

    private const val KEEP = 20
    private val _orders = MutableStateFlow<List<Order>>(emptyList())
    val orders: StateFlow<List<Order>> = _orders
    private val _signals = MutableStateFlow<List<Signal>>(emptyList())
    val signals: StateFlow<List<Signal>> = _signals

    fun order(ms: Long, ok: Boolean, now: Long = System.currentTimeMillis()) {
        _orders.value = (_orders.value + Order(now, ms, ok)).takeLast(KEEP)
    }

    /** [postedMs] the channel's post, [hubMs] when the hub had it, [now] when this phone did. */
    fun signal(postedMs: Long, hubMs: Long, now: Long = System.currentTimeMillis()) {
        val toHub = if (postedMs > 0 && hubMs > 0) (hubMs - postedMs).coerceAtLeast(0) else null
        val toPhone = if (hubMs > 0) (now - hubMs).coerceAtLeast(0) else null
        _signals.value = (_signals.value + Signal(now, toHub, toPhone)).takeLast(KEEP)
    }

    /** "median 120 ms, slowest 340 ms" for a list of durations, or null when empty. */
    fun describe(ms: List<Long>): String? {
        if (ms.isEmpty()) return null
        val sorted = ms.sorted()
        return "median ${words(sorted[sorted.size / 2])}, slowest ${words(sorted.last())}"
    }

    fun words(ms: Long): String = if (ms < 1000) "$ms ms" else "%.1f s".format(ms / 1000.0)
}
