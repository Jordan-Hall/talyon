package com.golddesk.mobile.data

import java.util.concurrent.atomic.AtomicInteger

/**
 * Requests that change something on an engine (orders, closes, settings),
 * counted while they are on the wire: CoreClient's writes begin and end here.
 * An install replaces the process, so it never starts while one is open.
 */
object WritesInFlight {
    private val open = AtomicInteger(0)
    val count: Int get() = open.get()
    fun begin() { open.incrementAndGet() }
    fun end() { open.updateAndGet { if (it > 0) it - 1 else 0 } }
}
