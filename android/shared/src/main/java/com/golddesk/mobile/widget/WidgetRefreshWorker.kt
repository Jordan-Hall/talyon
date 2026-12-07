package com.golddesk.mobile.widget

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.sessionEndpoint
import com.golddesk.mobile.engine.EngineService
import kotlinx.coroutines.CancellationException
import java.util.concurrent.TimeUnit

/**
 * The fallback when neither the app nor the engine service is running (WidgetLive draws the
 * widgets in real time then). Every 15 minutes: read the engine's state the way the app does and publish it
 * for the widgets. Always succeeds, so a failed read never turns into retries.
 */
class WidgetRefreshWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        try {
            // The live stream is drawing the widgets: nothing to do.
            if (WidgetLive.active()) return Result.success()
            val prefs = Prefs(applicationContext)
            if (!prefs.isCoreConfigured) return Result.success()
            val phone = EngineService.phoneEngine.value
            val endpoint = sessionEndpoint(prefs.engineMode, prefs.coreUrl, prefs.coreToken, phone.running, phone.url, phone.token)
                ?: return Result.success()
            val client = CoreClient(endpoint.url, endpoint.token, prefs.connection)
            val state = client.state()
            WidgetData.publish(applicationContext, state, connected = true)
            // Candles and the strategy watch, in the worker's own time (stored bars only).
            WidgetData.fetchExtras(applicationContext, client)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // Engine not reachable or answered badly: keep the last snapshot, but draw the
            // widgets again so they say how old it is ("Stale · updated 40 min ago").
            WidgetData.refreshWidgets(applicationContext)
        }
        return Result.success()
    }

    companion object {
        private const val NAME = "widget-refresh"

        fun schedule(context: Context) {
            val request = PeriodicWorkRequestBuilder<WidgetRefreshWorker>(15, TimeUnit.MINUTES).build()
            WorkManager.getInstance(context).enqueueUniquePeriodicWork(NAME, ExistingPeriodicWorkPolicy.KEEP, request)
        }

        /** One refresh as soon as it can run: a widget was just set up and wants its candles. */
        fun now(context: Context) {
            WorkManager.getInstance(context).enqueueUniqueWork(
                "$NAME-now",
                ExistingWorkPolicy.REPLACE,
                OneTimeWorkRequestBuilder<WidgetRefreshWorker>().build(),
            )
        }

        fun cancel(context: Context) {
            WorkManager.getInstance(context).cancelUniqueWork(NAME)
        }
    }
}
