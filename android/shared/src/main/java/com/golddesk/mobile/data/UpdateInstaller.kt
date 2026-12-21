package com.golddesk.mobile.data

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** In-process signal when Android's confirmation dialog is cancelled or closed without installing. */
object UpdateInstallEvents {
    private val _aborted = MutableStateFlow(0L)
    val aborted: StateFlow<Long> = _aborted.asStateFlow()
    fun noteAborted() { _aborted.value = _aborted.value + 1L }
}

/** What to do with an update that is downloaded and checked. */
enum class InstallStep {
    /** Install now: quietly where Android allows it, else Android asks. */
    Install,
    /** Leave it: post "Update ready, tap to install" and let the user choose the moment. */
    Notify,
    /** The user asked, but a write is on the wire: try again in a moment. */
    Wait,
}

/**
 * When an update may replace the running app. An install ends this process,
 * and with it the phone's engine; Android 12 and later do not let the engine
 * start again until the app is opened. The engine says nothing about an order
 * it is placing, so "not mid-order" can only be known as "not running".
 *
 * - The user tapped install: now, once no write is on the wire.
 * - On its own (the background job): only below the user's notice and away
 *   from any trading. The app must be in the background (never closed under
 *   the user's hands), the phone's engine not running, no write on the wire,
 *   and Android 12 or later (before 12 every install asks, and a background
 *   app cannot show the question). Anything else is a notification.
 */
object InstallGate {
    fun decide(sdkInt: Int, userTapped: Boolean, appForeground: Boolean, engineRunning: Boolean, writesInFlight: Int): InstallStep = when {
        writesInFlight > 0 -> if (userTapped) InstallStep.Wait else InstallStep.Notify
        userTapped -> InstallStep.Install
        sdkInt < Build.VERSION_CODES.S -> InstallStep.Notify
        appForeground || engineRunning -> InstallStep.Notify
        else -> InstallStep.Install
    }
}

/**
 * Installs through a PackageInstaller session. On Android 12+ the session asks
 * for no user action (setRequireUserAction USER_ACTION_NOT_REQUIRED): an app
 * updating itself, holding REQUEST_INSTALL_PACKAGES and
 * UPDATE_PACKAGES_WITHOUT_USER_ACTION, with a targetSdk recent enough for the
 * Android version, then updates without a dialog. Where Android still wants
 * the user (an older phone, another installer owning the app, a targetSdk too
 * old for a newer Android), the session reports STATUS_PENDING_USER_ACTION and
 * [InstallResultReceiver] shows Android's own confirmation.
 */
object SessionInstaller {
    /** [packageName]: the package [apk] is; another than this app's only for the bridge build (AppHandoff.kt). */
    fun install(context: Context, apk: File, packageName: String = context.packageName) {
        val installer = context.packageManager.packageInstaller
        // A session left from an earlier try (declined, or the phone restarted) is dropped first.
        installer.mySessions.forEach { runCatching { installer.abandonSession(it.sessionId) } }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(packageName)
            setSize(apk.length())
            setInstallReason(android.content.pm.PackageManager.INSTALL_REASON_USER)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
            }
        }
        val id = installer.createSession(params)
        try {
            installer.openSession(id).use { session ->
                session.openWrite("base.apk", 0, apk.length()).use { out ->
                    apk.inputStream().use { it.copyTo(out, 256 * 1024) }
                    session.fsync(out)
                }
                val status = Intent(context, InstallResultReceiver::class.java).setPackage(context.packageName)
                // Mutable: the installer adds the status and the confirmation intent to it.
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0)
                session.commit(PendingIntent.getBroadcast(context, id, status, flags).intentSender)
            }
        } catch (e: Exception) {
            runCatching { installer.abandonSession(id) }
            throw e
        }
    }
}

/** The session's answer: Android's confirmation when it wants one, or why it failed. */
class InstallResultReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION")
                val confirm = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT) ?: return
                confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                // In front, Android's question is shown at once; from the background it can only be a notification.
                val shown = com.golddesk.mobile.engine.AppVisibility.foreground && runCatching { context.startActivity(confirm) }.isSuccess
                if (!shown) com.golddesk.mobile.engine.EngineAlerts(context).notifyUpdateConfirm(confirm)
            }
            PackageInstaller.STATUS_SUCCESS -> {
                // This process is replaced and the new build says hello on its own, unless the
                // install was another app: the bridge's successor (AppHandoff.kt), opened here.
                val installed = intent.getStringExtra(PackageInstaller.EXTRA_PACKAGE_NAME)
                if (installed != null && installed != context.packageName) runCatching {
                    context.packageManager.getLaunchIntentForPackage(installed)?.let {
                        context.startActivity(it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                    }
                }
            }
            else -> {
                val why = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE).orEmpty()
                android.util.Log.w("Updater", "install failed ($status): $why")
                // Declined or backed out of Android's question: the download is kept and the
                // offer comes back, so a missed confirmation never loses the update (6 Dec).
                val alerts = com.golddesk.mobile.engine.EngineAlerts(context)
                if (status == PackageInstaller.STATUS_FAILURE_ABORTED) {
                    UpdateInstallEvents.noteAborted()
                    alerts.notifyUpdateNotConfirmed()
                } else {
                    alerts.notifyUpdateFailed(why)
                }
            }
        }
    }
}
