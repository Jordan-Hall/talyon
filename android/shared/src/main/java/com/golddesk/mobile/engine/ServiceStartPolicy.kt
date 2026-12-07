package com.golddesk.mobile.engine

/** Background jobs are not user interaction and cannot clear a lifecycle pause. */
object ServiceStartPolicy {
    fun allowBackgroundStart(sdkInt: Int, paused: Boolean): Boolean = !paused && sdkInt < 31
}
