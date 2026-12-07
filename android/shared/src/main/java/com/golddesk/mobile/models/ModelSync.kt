package com.golddesk.mobile.models

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.content.pm.PackageInfoCompat
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.Data
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.golddesk.mobile.BuildConfig
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import okhttp3.OkHttpClient
import java.util.concurrent.TimeUnit

/** What is going on right now, for Settings. In memory: the worker runs in this same process. */
object ModelSyncState {
    data class Progress(val done: Long, val total: Long, val waiting: Boolean)
    data class Snapshot(val progress: Map<String, Progress> = emptyMap(), val errors: Map<String, String> = emptyMap(), val generation: Int = 0)

    val snapshot = MutableStateFlow(Snapshot())

    fun progress(id: String, p: Progress) = snapshot.update { it.copy(progress = it.progress + (id to p), errors = it.errors - id) }
    fun finished(id: String, error: String? = null, changed: Boolean = false) = snapshot.update {
        it.copy(
            progress = it.progress - id,
            errors = if (error != null) it.errors + (id to error) else it.errors - id,
            generation = if (changed) it.generation + 1 else it.generation,
        )
    }
}

/**
 * Keeps the models on the phone current, in the background, through WorkManager.
 *  - Only models the person turned on (pressed Download for, or already had) are touched.
 *  - Silent runs wait for an unmetered network and a battery that is not low: once a day, after an app update, and
 *    once more when a model is turned on. A first download the person starts themselves runs at once on whatever
 *    network they allowed, shows a progress notification, and ignores the battery rule.
 */
object ModelSync {
    private const val PREFS = "model_sync"
    private const val PERIODIC = "model-sync-daily"
    private const val ONCE = "model-sync-once"
    private fun userWork(id: String) = "model-sync-user-$id"

    private const val KEY_ID = "id"
    private const val KEY_USER = "user"

    private fun prefs(c: Context) = c.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    fun store(c: Context, def: ModelDef) = ModelStore(c.applicationContext.filesDir, def)

    /** The person asked for this model, or had it from before models were synced. */
    fun optedIn(c: Context, def: ModelDef): Boolean = prefs(c).getBoolean("opted.${def.id}", false) || store(c, def).current() != null

    private fun setOptedIn(c: Context, def: ModelDef, on: Boolean) = prefs(c).edit().putBoolean("opted.${def.id}", on).apply()

    private val http by lazy { OkHttpClient.Builder().connectTimeout(30, TimeUnit.SECONDS).readTimeout(60, TimeUnit.SECONDS).build() }
    internal fun updater(c: Context) = ModelUpdater(c.applicationContext.filesDir, BuildConfig.HUB_URL, http)

    @Volatile private var manifestInMemory: Manifest? = null
    @Volatile private var manifestLoaded = false
    internal fun cachedManifest(c: Context): Manifest? {
        if (!manifestLoaded) { manifestInMemory = updater(c).cachedManifest(); manifestLoaded = true }
        return manifestInMemory
    }
    internal fun manifestFetched(m: Manifest) { manifestInMemory = m; manifestLoaded = true }

    fun status(c: Context, def: ModelDef, snap: ModelSyncState.Snapshot = ModelSyncState.snapshot.value): ModelStatus {
        val installed = store(c, def).current()
        val p = snap.progress[def.id]?.let { Triple(it.done, it.total, it.waiting) }
        return ModelStatus.of(installed?.version, installed?.files, ModelPlan.targetFor(def, cachedManifest(c)), p)
    }

    private fun silent(): Constraints = Constraints.Builder()
        .setRequiredNetworkType(NetworkType.UNMETERED)
        .setRequiresBatteryNotLow(true)
        .setRequiresStorageNotLow(true)
        .build()

    /** The Download button: turns the model on and fetches it now. [allowMobileData] says whether a metered network will do. */
    fun startUser(c: Context, def: ModelDef, allowMobileData: Boolean) {
        val app = c.applicationContext
        setOptedIn(app, def, true)
        ModelSyncState.progress(def.id, ModelSyncState.Progress(0, def.builtinFiles.sumOf { it.sizeBytes }, waiting = true))
        val req = OneTimeWorkRequestBuilder<ModelSyncWorker>()
            .setInputData(Data.Builder().putString(KEY_ID, def.id).putBoolean(KEY_USER, true).build())
            .setConstraints(Constraints.Builder().setRequiredNetworkType(if (allowMobileData) NetworkType.CONNECTED else NetworkType.UNMETERED).build())
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
            .build()
        WorkManager.getInstance(app).enqueueUniqueWork(userWork(def.id), ExistingWorkPolicy.REPLACE, req)
        schedulePeriodic(app)
    }

    /**
     * Pause: stops the download. A model that never finished is turned off again (nothing is held that was not
     * asked for); one that is only updating stays on and the next daily run carries on.
     */
    fun pause(c: Context, def: ModelDef) {
        val app = c.applicationContext
        WorkManager.getInstance(app).cancelUniqueWork(userWork(def.id))
        if (store(app, def).current() == null) setOptedIn(app, def, false)
        ModelSyncState.finished(def.id)
    }

    /** "Remove": the person does not want this model any more. */
    fun optOut(c: Context, def: ModelDef) {
        val app = c.applicationContext
        WorkManager.getInstance(app).cancelUniqueWork(userWork(def.id))
        setOptedIn(app, def, false)
        ModelSyncState.finished(def.id, changed = true)
    }

    /** Once a day, silently, for every model that is on. */
    fun schedulePeriodic(c: Context) {
        val req = PeriodicWorkRequestBuilder<ModelSyncWorker>(1, TimeUnit.DAYS, 6, TimeUnit.HOURS)
            .setConstraints(silent())
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 15, TimeUnit.MINUTES)
            .build()
        WorkManager.getInstance(c.applicationContext).enqueueUniquePeriodicWork(PERIODIC, ExistingPeriodicWorkPolicy.UPDATE, req)
    }

    /** One silent run now (still waiting for Wi-Fi and a healthy battery): after an app update. */
    fun enqueueOnce(c: Context) {
        val req = OneTimeWorkRequestBuilder<ModelSyncWorker>().setConstraints(silent()).build()
        WorkManager.getInstance(c.applicationContext).enqueueUniqueWork(ONCE, ExistingWorkPolicy.KEEP, req)
    }

    /** At app start: keep the daily run scheduled if any model is on, and sync once on the first start of a new version. */
    fun onAppStart(c: Context) {
        val app = c.applicationContext
        if (ModelCatalog.ALL.none { optedIn(app, it) }) return
        schedulePeriodic(app)
        val code = runCatching { PackageInfoCompat.getLongVersionCode(app.packageManager.getPackageInfo(app.packageName, 0)) }.getOrDefault(0L)
        val p = prefs(app)
        if (p.getLong("lastVersionCode", 0L) != code) {
            enqueueOnce(app)
            p.edit().putLong("lastVersionCode", code).apply()
        }
    }

    /** The voice and listening hold loaded copies of the files: let go of them so the next use opens the new version. */
    internal fun reloadLoaded(c: Context, id: String) {
        when (id) {
            ModelCatalog.TINY_VOCA.id -> com.golddesk.mobile.voice.TinyVocaVoice.of(c).reload()
            ModelCatalog.MOONSHINE.id -> com.golddesk.mobile.voice.OfflineListening.of(c).reload()
        }
    }

    /** One sync at a time per process: the daily run, the after-update run and a tapped Download must not share a stage folder. */
    internal val lock = Mutex()

    internal const val CHANNEL = "model_downloads"
    internal const val ARG_ID = KEY_ID
    internal const val ARG_USER = KEY_USER
}

/** After an app update, check for newer model files (silently, once the network and battery allow). */
class ModelSyncReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        ModelSync.onAppStart(context)
    }
}

class ModelSyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    private val userStarted get() = inputData.getBoolean(ModelSync.ARG_USER, false)

    override suspend fun doWork(): Result {
        val app = applicationContext
        val only = inputData.getString(ModelSync.ARG_ID)
        val defs = ModelCatalog.ALL.filter { (only == null || it.id == only) && ModelSync.optedIn(app, it) }
        if (defs.isEmpty()) return Result.success()
        val updater = ModelSync.updater(app)
        val manifest = updater.fetchManifest()?.also { ModelSync.manifestFetched(it) } ?: ModelSync.cachedManifest(app)
        var retry = false
        ModelSync.lock.withLock { for (def in defs) {
            val title = def.title
            var lastNote = 0L
            ModelSyncState.progress(def.id, ModelSyncState.Progress(0, 0, waiting = false))
            if (userStarted) startForeground(title)
            try {
                val r = updater.sync(def, manifest) { done, total ->
                    ModelSyncState.progress(def.id, ModelSyncState.Progress(done, total, waiting = false))
                    val now = System.nanoTime()
                    if (userStarted && now - lastNote > 1_000_000_000L) { lastNote = now; updateNotification(title, done, total) }
                }
                when (r) {
                    ModelUpdater.Result.UpToDate -> ModelSyncState.finished(def.id)
                    is ModelUpdater.Result.Updated -> { ModelSync.reloadLoaded(app, def.id); ModelSyncState.finished(def.id, changed = true) }
                    is ModelUpdater.Result.Failed -> { ModelSyncState.finished(def.id, r.message); if (r.retry) retry = true }
                }
            } catch (e: CancellationException) {
                ModelSyncState.finished(def.id)
                throw e
            }
        } }
        if (userStarted) app.getSystemService(NotificationManager::class.java).cancel(NOTE_ID)
        // A silent run that hit a network problem tries again later; a first download the person started tries a few times.
        return if (retry && runAttemptCount < 4) Result.retry() else Result.success()
    }

    override suspend fun getForegroundInfo(): ForegroundInfo = foregroundInfo("Downloading", 0, 0)

    private fun channel() {
        val nm = applicationContext.getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= 26 && nm.getNotificationChannel(ModelSync.CHANNEL) == null) {
            nm.createNotificationChannel(NotificationChannel(ModelSync.CHANNEL, "Model downloads", NotificationManager.IMPORTANCE_LOW))
        }
    }

    private fun foregroundInfo(title: String, done: Long, total: Long): ForegroundInfo {
        channel()
        val b = NotificationCompat.Builder(applicationContext, ModelSync.CHANNEL)
            .setContentTitle(title)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setProgress(if (total > 0) 100 else 0, if (total > 0) ((done * 100) / total).toInt() else 0, total <= 0)
        if (total > 0) b.setContentText("${(done * 100) / total}%")
        val n = b.build()
        return if (Build.VERSION.SDK_INT >= 29) ForegroundInfo(NOTE_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC) else ForegroundInfo(NOTE_ID, n)
    }

    /** Becomes a foreground worker so the first download survives the app being closed and shows its notification. */
    private suspend fun startForeground(title: String) {
        // This can be refused (the app may not be allowed to start a foreground service right now); the download goes on without the notification.
        try { setForeground(foregroundInfo(title, 0, 0)) } catch (e: CancellationException) { throw e } catch (e: Exception) { }
    }

    private fun updateNotification(title: String, done: Long, total: Long) {
        applicationContext.getSystemService(NotificationManager::class.java).notify(NOTE_ID, foregroundInfo(title, done, total).notification)
    }

    private companion object {
        const val NOTE_ID = 0x6d6f64 // "mod"
    }
}
