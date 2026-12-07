package com.golddesk.mobile.engine

import android.content.Context
import android.os.PowerManager

/** Battery saver can pause the engine in the background, so say so wherever trading is shown. */
object BatterySaver {
    const val WORDS = "Battery saver is on. It can pause the app in the background, so trades may wait. Turn it off while you trade."

    fun isOn(context: Context): Boolean {
        val manager = context.getSystemService(Context.POWER_SERVICE) as? PowerManager ?: return false
        return manager.isPowerSaveMode
    }

    /** The notification body with the battery saver note appended when it is on. */
    fun notificationBody(base: String, saverOn: Boolean): String =
        if (saverOn) "$base · Battery saver is on" else base
}
