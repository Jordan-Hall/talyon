package com.golddesk.mobile.engine

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.golddesk.mobile.data.Prefs

/** Reboot is not permission to bypass foreground-service launch restrictions. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val boot = intent.action == Intent.ACTION_BOOT_COMPLETED
        // An update replaced the app (and ended its process): pick up as after a restart,
        // unless the engine was stopped on purpose.
        val updated = intent.action == Intent.ACTION_MY_PACKAGE_REPLACED
        if (!boot && !updated) return
        runCatching {
            val prefs = Prefs(context)
            if ((prefs.engineMode == "phone" && prefs.isCoreConfigured) || (prefs.notifyTrades && prefs.coreUrl.isNotBlank()) || com.golddesk.mobile.hub.HubRuntime.wantsStream(context)) {
                if (boot) EngineService.start(context, userInitiated = false) else EngineService.recoverFromBackground(context)
            }
        }
    }
}
