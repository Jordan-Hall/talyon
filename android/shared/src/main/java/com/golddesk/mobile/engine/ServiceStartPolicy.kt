package com.golddesk.mobile.engine

/**
 * Background jobs are not user interaction and cannot clear a lifecycle pause.
 *
 * Android 12+ refuses a foreground service started from the background, except for an app the
 * owner has let run without battery limits ([unrestricted]). The app asks for that on opening.
 * Not using it left the engine off after Android ended the app until the owner next looked:
 * 8.4 h on 10 Dec 2026, 6.2 h on 14 Dec, 4.2 h on 22 Dec.
 */
object ServiceStartPolicy {
    fun allowBackgroundStart(sdkInt: Int, paused: Boolean, unrestricted: Boolean): Boolean = !paused && (sdkInt < 31 || unrestricted)

    /** Whether Android should bring the service straight back when it ends the process, not at the next 15-minute check. */
    fun restartAtOnce(sdkInt: Int, unrestricted: Boolean): Boolean = allowBackgroundStart(sdkInt, paused = false, unrestricted)
}
