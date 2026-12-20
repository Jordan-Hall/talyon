package com.golddesk.mobile.engine

import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first

/** Whether the app is on screen, for alerts raised outside the UI. */
object AppVisibility {
    private val visible = MutableStateFlow(false)

    var foreground: Boolean
        get() = visible.value
        set(value) { visible.value = value }

    /** Returns at once while the app is on screen; otherwise waits until it comes back. */
    suspend fun awaitForeground() {
        if (!visible.value) visible.first { it }
    }
}

/**
 * [delay] for a screen's refresh loop: also waits while the app is in the background, so
 * screens left open behind other apps stop polling (the engine service keeps trading and
 * alerting on its own) and pick up again the moment the app is back on screen.
 */
suspend fun visibleDelay(ms: Long) {
    delay(ms)
    AppVisibility.awaitForeground()
}
