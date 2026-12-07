package com.golddesk.mobile.data

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import java.io.IOException
import java.util.concurrent.TimeUnit

/**
 * Fetches a published update in the background, on Wi-Fi or another
 * unmetered network only: the patch when one fits the installed APK, else the
 * whole APK, resumed where it stopped when the network drops or the job is
 * stopped. Once the checked APK is in place, [Updater.installWhenReady]
 * installs it quietly when nothing is trading, or posts "Update ready, tap to
 * install".
 */
class UpdateWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val prefs = Prefs(applicationContext)
        if (!prefs.autoUpdateCheck) return Result.success()
        val desk = prefs.coreUrl.takeIf { it.isNotBlank() }?.let { CoreClient(it, prefs.coreToken) }
        val source = updateSource(applicationContext, desk) ?: return Result.success()
        val updater = Updater(applicationContext)
        val release = updater.check(source) ?: return Result.success()
        return try {
            updater.download(source, release)
            updater.installWhenReady(release)
            Result.success()
        } catch (e: FeedRefused) {
            Result.success()
        } catch (e: IOException) {
            // Kept partial files resume on the next attempt.
            if (runAttemptCount < MAX_ATTEMPTS) Result.retry() else Result.failure()
        } catch (e: Exception) {
            android.util.Log.w("UpdateWorker", "update not downloaded: ${e.message}")
            if (runAttemptCount < MAX_ATTEMPTS) Result.retry() else Result.failure()
        }
    }

    companion object {
        private const val NOW = "app-update-download"
        private const val PERIODIC = "app-update-periodic"
        private const val MAX_ATTEMPTS = 6

        private val unmetered = Constraints.Builder().setRequiredNetworkType(NetworkType.UNMETERED).setRequiresStorageNotLow(true).build()

        /** Fetch now (when the network allows): a check found a newer build. */
        fun enqueue(context: Context) {
            val request = OneTimeWorkRequestBuilder<UpdateWorker>()
                .setConstraints(unmetered)
                .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 2, TimeUnit.MINUTES)
                .build()
            WorkManager.getInstance(context).enqueueUniqueWork(NOW, ExistingWorkPolicy.KEEP, request)
        }

        /** Look for a newer build every six hours, whether or not the engine runs. */
        fun schedule(context: Context) {
            val request = PeriodicWorkRequestBuilder<UpdateWorker>(6, TimeUnit.HOURS).setConstraints(unmetered).build()
            WorkManager.getInstance(context).enqueueUniquePeriodicWork(PERIODIC, ExistingPeriodicWorkPolicy.KEEP, request)
        }

        fun cancel(context: Context) {
            WorkManager.getInstance(context).cancelUniqueWork(NOW)
            WorkManager.getInstance(context).cancelUniqueWork(PERIODIC)
        }
    }
}
