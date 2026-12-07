package com.golddesk.mobile.engine

import com.golddesk.mobile.BuildConfig

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationManagerCompat
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.Prefs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

/**
 * Answering a signal from the notification, without opening the app.
 *
 * A signal is worth what it is worth at the moment it arrives; ten seconds of
 * launching an app, waiting for a stream to connect and finding the right screen
 * is ten seconds of the entry walking away. So the notification's two buttons
 * go straight to the engine over HTTP and nothing else happens on the way.
 *
 * Approving places the whole basket — every layer of it — because the layers
 * are the trade, not three trades.
 */
class SignalActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getStringExtra(EXTRA_ID) ?: return
        val approve = intent.action == ACTION_APPROVE
        val strategyPlace = intent.action == ACTION_STRATEGY_PLACE
        val strategyDismiss = intent.action == ACTION_STRATEGY_DISMISS
        val label = intent.getStringExtra(EXTRA_LABEL).orEmpty()
        val notificationId = intent.getIntExtra(EXTRA_NOTIFICATION, 0)
        val raisedFor = intent.getStringExtra(EXTRA_ENGINE_KEY).orEmpty()
        val app = context.applicationContext

        // The notification goes now, not when the request comes back: the tap
        // has been made and leaving it on screen invites a second one.
        PendingSignalRegistry.markResolved(app, id)
        if (notificationId != 0) {
            NotificationManagerCompat.from(app).cancel(notificationId)
        }

        // Not goAsync: the broker can take 30 s to confirm, and a broadcast
        // held that long is reported as the app not responding. The engine
        // service keeps the process alive while this finishes.
        work.launch {
            val alerts = EngineAlerts(app)
            try {
                val prefs = Prefs(app)
                val engine = EngineService.phoneEngine.value
                // Several accounts at once: never acted on for another account than it was raised for.
                if (!SeveralAccounts.mayAct(raisedFor, engine.key)) {
                    alerts.signalResult(label.ifBlank { "Not sent" }, SeveralAccounts.OTHER_ACCOUNT)
                    return@launch
                }
                val client = when (val e = com.golddesk.mobile.data.sessionEndpoint(prefs.engineMode, prefs.coreUrl, prefs.coreToken, engine.running, engine.url, engine.token)) {
                    null -> {
                        alerts.signalResult("Signal not placed", "No account is connected. Open ${BuildConfig.BRAND_NAME} and connect your MT5 account.")
                        return@launch
                    }
                    else -> CoreClient(e.url, e.token)
                }
                if (strategyPlace) {
                    // The broker's answer, in the same three words as everywhere:
                    // confirmed, refused with the reason, or not confirmed yet.
                    val state = try { com.golddesk.mobile.data.SendState.of(client.placeStrategyAlert(id)) }
                        catch (e: kotlinx.coroutines.CancellationException) { throw e }
                        catch (e: Exception) { com.golddesk.mobile.data.SendState.of(e) }
                    val head = label.ifBlank { "Strategy trade" }
                    val outcome = when (state) {
                        is com.golddesk.mobile.data.SendState.Confirmed -> "placed"
                        is com.golddesk.mobile.data.SendState.Refused -> "not placed"
                        else -> "sent, not confirmed yet"
                    }
                    alerts.signalResult("$head \u2014 $outcome", state.words())
                    return@launch
                }
                if (strategyDismiss) {
                    runCatching { client.dismissStrategyAlert(id) }
                    return@launch
                }
                if (approve) {
                    val (title, body) = TradeWords.named(label, TradeWords.approved(client.approveSignal(id)))
                    alerts.signalResult(title, body, id, null)
                } else {
                    client.rejectSignal(id)
                    alerts.signalResult("Signal turned down", "Nothing was placed.")
                }
            } catch (e: Exception) {
                // A failed approval is the one case that must never be silent:
                // the trade you think you took is not on. A leg the broker has
                // not answered yet is not that: it was sent, and says so.
                if (strategyPlace) {
                    alerts.signalResult("${label.ifBlank { "Strategy trade" }} \u2014 not confirmed yet", "No answer: ${e.message ?: e}. Check your trades before placing it again.")
                } else if (approve) {
                    val (title, body) = TradeWords.named(label, TradeWords.approveFailed(e))
                    val core = e as? com.golddesk.mobile.data.CoreError
                    alerts.signalResult(title, body, id, TradeWords.fixFor(core?.error.orEmpty(), core?.detail ?: e.message.orEmpty()))
                } else {
                    alerts.signalResult("Could not turn the signal down", "It may still be waiting. The desk said: ${e.message ?: e}")
                }
            }
        }
    }

    companion object {
        private val work = CoroutineScope(kotlinx.coroutines.SupervisorJob() + Dispatchers.IO)
        const val ACTION_APPROVE = "com.golddesk.mobile.SIGNAL_APPROVE"
        const val ACTION_REJECT = "com.golddesk.mobile.SIGNAL_REJECT"
        const val ACTION_STRATEGY_PLACE = "com.golddesk.mobile.STRATEGY_PLACE"
        const val ACTION_STRATEGY_DISMISS = "com.golddesk.mobile.STRATEGY_DISMISS"
        /** What the result names: "Omegas Pulses · ▼ Sell gold 2651.40". */
        const val EXTRA_LABEL = "signal_label"
        const val EXTRA_ENGINE_KEY = "engine_key"
        const val EXTRA_ID = "signal_id"
        const val EXTRA_NOTIFICATION = "notification_id"
    }
}
