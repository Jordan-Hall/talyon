package com.golddesk.mobile.hub

import android.app.Activity
import android.content.Context
import android.util.Log
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.engine.EngineAlerts
import kotlinx.coroutines.suspendCancellableCoroutine
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.UnifiedPush
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage
import kotlin.coroutines.resume

/**
 * Wake-up pushes through UnifiedPush (docs/HUB.md, Push): no Google, the
 * user's own distributor (ntfy or another). A push carries only an event id
 * and a summary; the app then fetches `/v1/signals?since=` itself. The stream
 * in the foreground service stays the primary path.
 */
object HubPush {
    const val INSTANCE = "gd-hub"

    private fun state(context: Context) = context.applicationContext.getSharedPreferences("gd-hub-push", Context.MODE_PRIVATE)

    /** What push is doing, in a sentence for Settings. */
    fun status(context: Context): String = state(context).getString("status", null) ?: "Not set up. Signals still arrive while the app's service runs."

    internal fun setStatus(context: Context, text: String) {
        state(context).edit().putString("status", text).apply()
        changes.value = changes.value + 1
    }

    /**
     * Bumped on every status change, so Settings shows the push app's answer
     * (which comes after the tap, from the distributor or the worker) live.
     */
    val changes = kotlinx.coroutines.flow.MutableStateFlow(0)

    /**
     * Pick the user's distributor (it may ask) and register with the hub's
     * VAPID key. Needs an Activity: choosing a distributor can open a screen.
     */
    suspend fun setUp(activity: Activity, session: HubSession): String {
        val config = session.client.pushConfig()
        val webpush = config.webpush ?: return "This server does not send wake-up pushes yet. Signals still arrive while the app's service runs.".also { setStatus(activity, it) }
        state(activity).edit().putString(SERVERS, webpush.allowedOrigins.joinToString(" ")).apply()
        val chosen = suspendCancellableCoroutine { cont ->
            UnifiedPush.tryUseCurrentOrDefaultDistributor(activity) { ok -> if (cont.isActive) cont.resume(ok) }
        }
        if (!chosen) {
            return PushWords.install(webpush.allowedOrigins.firstOrNull()).also { setStatus(activity, it) }
        }
        val s = state(activity)
        // The last address came from another ntfy server: drop that registration
        // so ntfy makes a new one on the server the member has set since.
        val retry = s.getBoolean(WRONG_SERVER, false)
        s.edit()
            .putBoolean(WANTED, true)
            .putString(DISTRIBUTOR, UnifiedPush.getSavedDistributor(activity))
            .putBoolean(QUIET_UNREGISTER, retry)
            .putBoolean(WRONG_SERVER, false)
            .apply()
        if (retry) {
            val distributor = UnifiedPush.getSavedDistributor(activity)
            runCatching { UnifiedPush.unregister(activity, INSTANCE) }
            distributor?.let { UnifiedPush.saveDistributor(activity, it) }
        }
        UnifiedPush.register(activity, INSTANCE, "${BuildConfig.BRAND_NAME} signals", webpush.vapidPublicKey)
        return "Asked the push app for an address. It is registered with ${BuildConfig.BRAND_NAME} as soon as it answers.".also { setStatus(activity, it) }
    }

    /** The user turned push off: it stays off, signed in or not, until set up again. */
    fun turnOff(context: Context) {
        state(context).edit().putBoolean(WANTED, false).remove(DEVICE).apply()
        UnifiedPush.unregister(context, INSTANCE)
        setStatus(context, "Off. Signals still arrive while the app's service runs.")
    }

    /** Whether the user set push up (an install from before this was kept: its distributor is acknowledged). */
    private fun wanted(context: Context): Boolean {
        val s = state(context)
        return if (s.contains(WANTED)) s.getBoolean(WANTED, false) else UnifiedPush.getAckDistributor(context) != null
    }

    /** The hub's id for this phone's push registration, for removing it at sign-out. */
    fun deviceId(context: Context): Long? = state(context).getLong(DEVICE, 0).takeIf { it != 0L }

    internal fun registered(context: Context, id: Long) {
        state(context).edit().putLong(DEVICE, id).apply()
    }

    /**
     * Signed out (here, or the hub ended the session): the distributor stops
     * sending to this app and the hub's registration is forgotten. The user's
     * choice to have push is kept, so signing in turns it back on ([resume]).
     * The caller removes the device at the hub first while it still can.
     */
    fun signedOut(context: Context) {
        val s = state(context)
        val wanted = wanted(context)
        val distributor = UnifiedPush.getAckDistributor(context) ?: UnifiedPush.getSavedDistributor(context) ?: s.getString(DISTRIBUTOR, null)
        s.edit()
            .putBoolean(WANTED, wanted)
            .putString(DISTRIBUTOR, distributor)
            .remove(DEVICE)
            .putBoolean(QUIET_UNREGISTER, true)
            .apply()
        runCatching { UnifiedPush.unregister(context, INSTANCE) }
        setStatus(context, if (wanted) "Off while signed out. It turns back on when you sign in." else "Not set up. Signals still arrive while the app's service runs.")
    }

    /**
     * Signed in with push wanted and no registration for this session yet:
     * register again with the distributor chosen before (no screen needed).
     * Its new address reaches [HubPushService.onNewEndpoint], which binds it
     * to this session at the hub.
     */
    suspend fun resume(context: Context, session: HubSession) {
        if (!session.auth.signedIn || !wanted(context) || deviceId(context) != null) return
        val s = state(context)
        val distributor = UnifiedPush.getSavedDistributor(context) ?: s.getString(DISTRIBUTOR, null)
        if (distributor == null || distributor !in UnifiedPush.getDistributors(context)) {
            setStatus(context, "The push app is not set up. Set it up again from Settings.")
            return
        }
        val vapid = runCatching { session.client.pushConfig().webpush?.vapidPublicKey }.getOrNull() ?: return
        s.edit().putBoolean(QUIET_UNREGISTER, false).apply()
        UnifiedPush.saveDistributor(context, distributor)
        UnifiedPush.register(context, INSTANCE, "${BuildConfig.BRAND_NAME} signals", vapid)
    }

    /** True once, after [signedOut] asked the distributor to stop: that answer is expected, not news. */
    internal fun expectedUnregister(context: Context): Boolean {
        val s = state(context)
        if (!s.getBoolean(QUIET_UNREGISTER, false)) return false
        s.edit().putBoolean(QUIET_UNREGISTER, false).apply()
        return true
    }

    /**
     * The address the push app gave is on a server this brand does not send
     * to (ntfy's default is ntfy.sh): tell the member which server to set.
     * False when it is fine, or when the allowed servers are not known yet.
     */
    internal fun refuseEndpoint(context: Context, endpoint: String): Boolean {
        val servers = state(context).getString(SERVERS, null)?.split(' ')?.filter { it.isNotBlank() }.orEmpty()
        if (servers.isEmpty() || PushWords.allowed(endpoint, servers)) return false
        wrongServer(context, servers.first())
        return true
    }

    /** The hub refused the push app's address: the next set-up starts a fresh registration. */
    internal fun wrongServer(context: Context, server: String?) {
        state(context).edit().putBoolean(WRONG_SERVER, true).apply()
        setStatus(context, PushWords.wrongServer(server))
    }

    private const val WANTED = "wanted"
    private const val SERVERS = "servers"
    private const val WRONG_SERVER = "wrong_server"
    private const val DISTRIBUTOR = "distributor"
    private const val DEVICE = "device_id"
    private const val QUIET_UNREGISTER = "quiet_unregister"

    internal fun enqueue(context: Context, task: String, extras: Map<String, String> = emptyMap()) {
        val data = workDataOf("task" to task, *extras.map { it.key to it.value }.toTypedArray())
        val request = OneTimeWorkRequestBuilder<HubPushWorker>().setInputData(data).build()
        // A push during a catch-up queues another behind it rather than cancelling it.
        // Two live calls' reminders close together must both be shown.
        val policy = if (task == "catchup" || task == "live_call" || task == "event") ExistingWorkPolicy.APPEND_OR_REPLACE else ExistingWorkPolicy.REPLACE
        WorkManager.getInstance(context).enqueueUniqueWork("hub-push-$task", policy, request)
    }
}

/** Receives from the distributor. Network work is handed to [HubPushWorker]. */
class HubPushService : PushService() {
    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        val keys = endpoint.pubKeySet
        if (keys == null) {
            HubPush.setStatus(this, "The push app gave no encryption keys; it cannot be used for signals.")
            return
        }
        if (HubPush.refuseEndpoint(this, endpoint.url)) return
        HubPush.enqueue(this, "register", mapOf("endpoint" to endpoint.url, "p256dh" to keys.pubKey, "auth" to keys.auth))
    }

    override fun onMessage(message: PushMessage, instance: String) {
        // A price alert the hub's backstop fired (and already claimed): its
        // own notification, never a signal catch-up.
        val alert = String(message.content, Charsets.UTF_8).let(com.golddesk.mobile.data.FiredPriceAlert::fromPush)
        if (alert != null) {
            EngineAlerts(this).priceAlert(alert)
            return
        }
        // Order-flow alerts paused for a stopped live feed: one notice, no catch-up.
        val pause = com.golddesk.mobile.data.PriceAlertWords.pausePush(String(message.content, Charsets.UTF_8))
        if (pause != null) {
            EngineAlerts(this).alertPause(pause.first, pause.second)
            return
        }
        // A live-call reminder is not a signal: its event id is the call's,
        // so it becomes its own notification instead of a signal catch-up.
        val live = com.golddesk.mobile.ui.CommunityWords.livePush(message.content)
        if (live != null) {
            HubPush.enqueue(this, "live_call", mapOf("id" to live.id.toString(), "title" to live.title, "body" to live.body))
            return
        }
        // So is an event notice: its event id is the event's.
        val event = com.golddesk.mobile.ui.CommunityWords.eventPush(message.content)
        if (event != null) {
            HubPush.enqueue(this, "event", mapOf("id" to event.id.toString(), "kind" to event.kind, "title" to event.title, "body" to event.body))
            return
        }
        HubPush.enqueue(this, "catchup")
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        Log.w("HubPush", "registration failed: $reason")
        HubPush.setStatus(this, "The push app could not register (${reason.name.lowercase().replace('_', ' ')}). Try again from Settings.")
    }

    override fun onUnregistered(instance: String) {
        if (HubPush.expectedUnregister(this)) return
        HubPush.setStatus(this, "The push app stopped sending. Set it up again from Settings.")
    }
}

class HubPushWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val session = HubRuntime.session(applicationContext) ?: return Result.success()
        if (!session.auth.signedIn) return Result.success()
        return try {
            when (inputData.getString("task")) {
                "register" -> {
                    val id = session.client.registerWebPush(
                        inputData.getString("endpoint").orEmpty(),
                        inputData.getString("p256dh").orEmpty(),
                        inputData.getString("auth").orEmpty(),
                    )
                    HubPush.registered(applicationContext, id)
                    HubPush.setStatus(applicationContext, "On. ${BuildConfig.BRAND_NAME} wakes this phone when a signal arrives.")
                }
                "catchup" -> { session.wakeStream(true); session.catchUp(EngineAlerts(applicationContext)) }
                "live_call" -> {
                    val id = inputData.getString("id")?.toLongOrNull() ?: return Result.success()
                    // The call as it is now (it may have moved); the push's own words if that read fails.
                    val line = runCatching { Community(session.client).call(id) }.getOrNull()?.let { call ->
                        com.golddesk.mobile.ui.CommunityWords.reminder(call.title, com.golddesk.mobile.ui.CommunityWords.minutesUntil(call.startsMs, System.currentTimeMillis()))
                    } ?: listOf(inputData.getString("body").orEmpty(), inputData.getString("title").orEmpty()).filter { it.isNotBlank() }.joinToString(" · ").ifBlank { "A live call starts soon" }
                    session.liveReminder(EngineAlerts(applicationContext), id, line)
                }
                "event" -> {
                    val id = inputData.getString("id")?.toLongOrNull() ?: return Result.success()
                    // The push's own words; the hub writes them for this member.
                    val line = listOf(inputData.getString("title").orEmpty(), inputData.getString("body").orEmpty())
                        .filter { it.isNotBlank() }.joinToString(": ").ifBlank { "News about one of your events" }
                    EngineAlerts(applicationContext).eventNotice(id, "Hubs & events", line)
                }
            }
            Result.success()
        } catch (e: HubError) {
            if (e.code == 0) Result.retry() else {
                val wrongServer = inputData.getString("task") == "register" && e.code == 400 && "not allowed" in e.error
                if (wrongServer) {
                    val server = runCatching { session.client.pushConfig().webpush?.allowedOrigins?.firstOrNull() }.getOrNull()
                    HubPush.wrongServer(applicationContext, server)
                    return Result.failure()
                }
                HubPush.setStatus(applicationContext, "Push could not be set up: ${HubWords.error(e, BuildConfig.BRAND_NAME)}")
                Result.failure()
            }
        }
    }
}

/** What a member is told about setting up wake-up pushes. Plain steps, no jargon. */
object PushWords {
    /** The scheme, host and port of [url], as the hub compares them. */
    fun origin(url: String): String? = runCatching {
        val u = java.net.URI(url.trim())
        val scheme = u.scheme?.lowercase() ?: return null
        val host = u.host?.lowercase() ?: return null
        if (scheme != "https" && scheme != "http") return null
        val port = if (u.port == -1 || (scheme == "https" && u.port == 443) || (scheme == "http" && u.port == 80)) "" else ":${u.port}"
        "$scheme://$host$port"
    }.getOrNull()

    fun allowed(endpoint: String, servers: List<String>): Boolean {
        val o = origin(endpoint) ?: return false
        return servers.any { origin(it) == o }
    }

    fun install(server: String?): String =
        "Install the free ntfy app from Google Play or F-Droid. " + pointAt(server) + " Then come back and tap Wake-up pushes again."

    fun wrongServer(server: String?): String =
        "ntfy is using another server. " + pointAt(server) + " Then tap Wake-up pushes again."

    private fun pointAt(server: String?): String =
        if (server == null) "In ntfy, open Settings and set Default server to the one your brand gave you."
        else "In ntfy, open Settings, tap Default server and enter $server."
}
