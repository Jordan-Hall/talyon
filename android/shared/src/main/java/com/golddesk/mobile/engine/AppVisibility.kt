package com.golddesk.mobile.engine

/** Whether the app is on screen, for alerts raised outside the UI. */
object AppVisibility {
    @Volatile var foreground: Boolean = false
}
