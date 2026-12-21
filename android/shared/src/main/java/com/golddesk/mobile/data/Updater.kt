package com.golddesk.mobile.data

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import com.golddesk.mobile.BuildConfig
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import okhttp3.OkHttpClient
import okhttp3.Request

/** What the engine is offering. */
@Serializable
data class AppRelease(
    val available: Boolean = false,
    @SerialName("version_code") val versionCode: Long = 0,
    @SerialName("version_name") val versionName: String = "",
    val size: Long = 0,
    val url: String = "/app/apk",
    /** The application id the APK installs as. Older feeds leave it out. */
    @SerialName("app_id") val appId: String = "",
    /** SHA-256 of the APK, in hex. Older feeds and the GitHub feed leave it out: nothing is checked then. */
    @SerialName("sha256") val sha256: String = "",
    /** Deltas from recent builds to this one (UpdatePatches.kt). Older feeds have none. */
    val patches: List<AppPatch> = emptyList(),
    /**
     * The oldest build still supported, as the Android version code (the N
     * of 1.0.N, the version code build_on_server.sh is given), not the build
     * stamp [versionCode] carries. A phone running an older one must update:
     * the offer stays on every screen. 0 or left out: no minimum.
     */
    @SerialName("min_version_code") val minVersionCode: Long = 0,
    /** Per cent of phones offered this release (1-100). Left out: every phone. See [Updater.inRollout]. */
    @SerialName("rollout_percent") val rolloutPercent: Int = 100,
    /**
     * The same brand's releases for its other application ids. While a
     * brand moves to a new id, the top of its feed is for the phones still
     * on the old one (which read only the top), and the new id's release is
     * here. See [Updater.pick].
     */
    val releases: List<AppRelease> = emptyList(),
)

/** Where this app's updates come from. */
interface UpdateSource {
    suspend fun latest(): AppRelease
    /** The file at [url] into [into]; with [resume], appended to what [into] already holds where the server can. */
    suspend fun download(url: String, into: File, resume: Boolean = false)
}

/** The desk: it publishes the APK it built, to every phone pointed at it. */
class DeskUpdates(private val client: CoreClient) : UpdateSource {
    override suspend fun latest(): AppRelease = client.appLatest()
    override suspend fun download(url: String, into: File, resume: Boolean) = client.download(url, into)
}

/** The hub refused a test feed: signed out, or the capability was taken away. */
class FeedRefused(val code: Int) : IOException("update feed: HTTP $code")

/**
 * A published feed, for a brand with no desk behind it: `latest.json` names
 * the release and where its APK is. Partner Brand reads its GitHub
 * releases. A test feed on the hub needs the hub's sign-in: [auth] gives it,
 * and it goes only to addresses on [hub].
 */
class FeedUpdates(
    private val feedUrl: String,
    private val auth: FeedAuth? = null,
    private val hub: String = "",
    private val http: OkHttpClient = defaultHttp,
) : UpdateSource {
    private val json = Json { ignoreUnknownKeys = true }

    override suspend fun latest(): AppRelease = withContext(Dispatchers.IO) {
        signed(feedUrl, null) { resp ->
            if (resp.code == 401 || resp.code == 403) throw FeedRefused(resp.code)
            check(resp.isSuccessful) { "update feed: HTTP ${resp.code}" }
            json.decodeFromString(AppRelease.serializer(), resp.body?.string().orEmpty()).copy(available = true)
        }
    }

    /** The bytes at [url], with the hub's sign-in when it needs one (a test bundle manifest). */
    suspend fun text(url: String): String = withContext(Dispatchers.IO) {
        signed(url, null) { resp ->
            if (resp.code == 401 || resp.code == 403) throw FeedRefused(resp.code)
            check(resp.isSuccessful) { "update feed: HTTP ${resp.code}" }
            resp.body?.string().orEmpty()
        }
    }

    /**
     * One request, signed when it goes to the hub and this feed has a
     * sign-in. A 401 is asked once more with a fresh token, so an access
     * token that expired between two retries is not a failure.
     */
    private suspend fun <T> signed(url: String, range: String?, read: (okhttp3.Response) -> T): T {
        val sign = auth?.takeIf { UpdateFeeds.onHub(url, hub) }
        fun build(token: String?) = Request.Builder().url(url).apply {
            if (range != null) header("Range", range)
            if (token != null) header("Authorization", "Bearer $token")
        }.build()
        val token = sign?.token()
        val first = http.newCall(build(token)).execute()
        if (first.code != 401 || sign == null || token == null) return first.use { read(it) }
        first.close()
        val fresh = sign.refreshed(token)
        return http.newCall(build(fresh)).execute().use { read(it) }
    }

    /**
     * A dropped connection (a weak signal, the hub restarting) is picked up
     * where it stopped: the rest is asked for and appended, up to
     * [DOWNLOAD_TRIES] times with a growing pause. A server that sends the
     * whole file again gets it written from the start. With [resume] a file
     * kept from an earlier run (the background job was stopped, the phone
     * left Wi-Fi) is continued the same way; one already whole gets a 416,
     * and the caller's size and checksum checks say whether it is right.
     */
    override suspend fun download(url: String, into: File, resume: Boolean): Unit = withContext(Dispatchers.IO) {
        if (!resume) into.delete()
        var tries = 0
        while (true) {
            val have = into.length()
            try {
                val done = signed(url, if (have > 0) "bytes=$have-" else null) { resp ->
                    if (resp.code == 416 && have > 0) return@signed true
                    if (resp.code >= 500) throw IOException("update download: HTTP ${resp.code}")
                    if (resp.code == 401 || resp.code == 403) throw FeedRefused(resp.code)
                    check(resp.isSuccessful) { "update download: HTTP ${resp.code}" }
                    val body = resp.body ?: error("empty response")
                    FileOutputStream(into, have > 0 && resp.code == 206).use { out -> body.byteStream().copyTo(out) }
                    true
                }
                if (done) return@withContext
            } catch (e: FeedRefused) {
                throw e
            } catch (e: IOException) {
                if (++tries >= DOWNLOAD_TRIES) throw e
                delay(3_000L * tries)
            }
        }
    }

    companion object {
        const val DOWNLOAD_TRIES = 5
        val defaultHttp: OkHttpClient = OkHttpClient.Builder().connectTimeout(15, TimeUnit.SECONDS).readTimeout(60, TimeUnit.SECONDS).build()
    }
}

/**
 * The test channel with the stable one behind it. When the hub refuses the
 * test feed (signed out, or `app.test_builds` taken away) [onRefused] hides
 * the switch and the stable feed answers instead, as if it had never been on.
 * If stable is newer than test, stable wins so testers never get stuck behind.
 */
class ChannelUpdates(
    private val test: FeedUpdates,
    private val stable: UpdateSource?,
    private val onRefused: () -> Unit,
) : UpdateSource {
    @Volatile private var useStable = false

    override suspend fun latest(): AppRelease = try {
        val t = test.latest()
        val s = stable?.let { runCatching { it.latest() }.getOrNull() }
        if (s != null && s.versionCode > t.versionCode) {
            useStable = true
            s
        } else {
            useStable = false
            t
        }
    } catch (e: FeedRefused) {
        onRefused()
        useStable = true
        stable?.latest() ?: throw e
    }

    override suspend fun download(url: String, into: File, resume: Boolean) =
        if (useStable && stable != null) stable.download(url, into, resume) else test.download(url, into, resume)
}

/**
 * This app's update source: its own kind's feed on the channel chosen in
 * Settings, else (the native app only) the desk it talks to.
 */
fun updateSource(context: Context, client: CoreClient?): UpdateSource? {
    val kind = AppKind.running(context)
    val hub = com.golddesk.mobile.hub.HubRuntime.hubUrl(context)
    val session = com.golddesk.mobile.hub.HubRuntime.session(context)
    val tests = TestBuilds(context)
    val tenant = BuildConfig.HUB_TENANT
    val stable = UpdateFeeds.feedUrl(hub, tenant, kind, ReleaseChannel.Stable, BuildConfig.UPDATE_FEED_URL)
        ?.let { FeedUpdates(it) } ?: client?.takeIf { kind == AppKind.Native }?.let(::DeskUpdates)
    if (session == null || tests.channel(session.auth.signedIn) != ReleaseChannel.Test) return stable
    val test = UpdateFeeds.feedUrl(hub, tenant, kind, ReleaseChannel.Test, BuildConfig.UPDATE_FEED_URL) ?: return stable
    return ChannelUpdates(FeedUpdates(test, HubFeedAuth(session), hub), stable) { tests.allowed = false }
}

/**
 * Updates come from the hub or the desk, not a store: every phone of the
 * brand is offered the build published for it. The install goes through
 * Android's PackageInstaller (UpdateInstaller.kt): on Android 12+ without a
 * dialog when Android allows it, and only at a moment [InstallGate] allows.
 *
 * "Newer" is the engine's build stamp against the one this APK recorded when it
 * was published, so a phone can never be talked into installing the build it is
 * already running, nor an older one.
 */
class Updater(private val context: Context) {

    init {
        clearInstalled()
    }

    /**
     * Delete a downloaded update once it is the build running. The APK is
     * about 40 MB and was kept in the cache after installing until the next
     * update overwrote it. One that was downloaded but not yet installed stays,
     * and so do partial downloads: the background job resumes them, and the
     * fetcher drops those of any other release.
     */
    private fun clearInstalled() {
        val prefs = context.getSharedPreferences("gold-desk-update", Context.MODE_PRIVATE)
        val downloaded = prefs.getLong(KEY_STAMP, 0L)
        // The bridge's download is the successor, whose stamp says nothing about this build: kept until it is installed.
        val successor = BuildConfig.SUCCESSOR_APP_ID
        val forSuccessor = successor.isNotBlank() && prefs.getString(KEY_CACHED_RELEASE, null)?.contains("\"$successor\"") == true
        if (forSuccessor && !AppHandoff.installed(context, successor)) return
        if (forSuccessor || downloaded <= BuildConfig.BUILD_STAMP) {
            runCatching { File(File(context.cacheDir, "updates"), "talyon.apk").delete() }
        }
    }

    /** False when an app's manifest sets the [SELF_UPDATE] meta-data to false. */
    private fun selfUpdates(): Boolean = runCatching {
        @Suppress("DEPRECATION")
        context.packageManager.getApplicationInfo(context.packageName, android.content.pm.PackageManager.GET_META_DATA)
            .metaData?.getBoolean(SELF_UPDATE, true) ?: true
    }.getOrDefault(true)

    suspend fun check(source: UpdateSource): AppRelease? {
        // An app that says it updates some other way, in its manifest, is never offered a build.
        if (!selfUpdates()) return null
        val release = runCatching { source.latest() }.getOrElse {
            // Network unreachable or transient glitch: keep offering any verified APK already cached on disk.
            return cachedOffer()
        }
        val offer = forThisApp(release)
        // Nothing to offer (the update is in): drop a notification left from before, the required one stays put otherwise.
        if (offer == null) {
            clearCachedRelease()
            runCatching { com.golddesk.mobile.engine.EngineAlerts(context).cancelUpdate() }
        }
        return offer
    }

    private val releaseJson = Json { ignoreUnknownKeys = true }

    /**
     * A downloaded release still waiting in cache that is newer than the running
     * build. Used so backing out of Android's install confirmation or resuming
     * offline never hides an already-downloaded update.
     */
    fun cachedOffer(): AppRelease? {
        if (!selfUpdates()) return null
        val raw = context.getSharedPreferences("gold-desk-update", Context.MODE_PRIVATE).getString(KEY_CACHED_RELEASE, null) ?: return null
        val release = runCatching { releaseJson.decodeFromString(AppRelease.serializer(), raw) }.getOrNull() ?: return null
        val apk = File(File(context.cacheDir, "updates"), "talyon.apk")
        if (!readyFor(release, apk)) return null
        return forThisApp(release)
    }

    /**
     * The release in [feed] this app should install, when it is newer: its
     * own, or (the bridge build) the app it moves to. The successor's id is
     * the one it is checked against, so it can never be another brand's.
     */
    private fun forThisApp(feed: AppRelease): AppRelease? {
        val successor = BuildConfig.SUCCESSOR_APP_ID
        if (successor.isNotBlank()) {
            // The bridge build: its one job is the move. Once the successor is
            // there it offers nothing; until then the successor's release,
            // whatever its stamp next to this build's (they are built apart).
            if (AppHandoff.installed(context, successor)) return null
            pick(feed, context.packageName, successor).takeIf { it.appId == successor }?.let { next ->
                return next.takeIf { offered(it, successor, 0L, BuildConfig.APP_VERSION_CODE, installId()) }
            }
        }
        return pick(feed, context.packageName).takeIf { offered(it, context.packageName, BuildConfig.BUILD_STAMP, BuildConfig.APP_VERSION_CODE, installId()) }
    }

    /** Whether [release] must be installed: this build is below its minimum. */
    fun required(release: AppRelease?): Boolean = release != null && required(release, BuildConfig.APP_VERSION_CODE)

    /**
     * A random id for this install, made once and kept in prefs: the staged
     * rollout hashes it, so the same phone stays in or out of a release.
     */
    private fun installId(): String {
        val prefs = context.getSharedPreferences("gold-desk-update", Context.MODE_PRIVATE)
        prefs.getString(KEY_INSTALL_ID, null)?.takeIf { it.isNotBlank() }?.let { return it }
        return java.util.UUID.randomUUID().toString().also { prefs.edit().putString(KEY_INSTALL_ID, it).apply() }
    }

    /**
     * The checked APK of [release] in this app's cache, downloading it (by
     * patch when one fits) unless it is already there. Partial downloads are
     * kept and resumed: the background job may be stopped at any point.
     */
    suspend fun download(source: UpdateSource, release: AppRelease): File = downloading.withLock {
        val dir = File(context.cacheDir, "updates").apply { mkdirs() }
        // Only a checked, complete download is ever named talyon.apk: the
        // fetcher works in .part files and moves the result in last.
        val apk = File(dir, "talyon.apk")
        if (!readyFor(release, apk)) {
            apk.delete()
            UpdateFetcher(source, dir, ZstdPatchApplier, ::installedApk, ::installedSha) { android.util.Log.w("Updater", it) }
                .fetch(release, apk)
            saveStamp(release.versionCode)
        }
        saveCachedRelease(release)
        apk
    }

    /** Downloaded already, and the install was left or failed. */
    private fun readyFor(release: AppRelease, apk: File): Boolean =
        apk.exists() && downloadedStamp() == release.versionCode && (release.size <= 0 || apk.length() == release.size)

    /**
     * After a background download: installed at once, with no dialog, when
     * [InstallGate] finds nothing trading and the app out of sight; else the
     * user is told it is ready, and the tap opens the app to install it from
     * the file already here.
     */
    fun installWhenReady(release: AppRelease) {
        val apk = File(File(context.cacheDir, "updates"), "talyon.apk")
        val step = InstallGate.decide(
            android.os.Build.VERSION.SDK_INT, userTapped = false,
            appForeground = com.golddesk.mobile.engine.AppVisibility.foreground,
            engineRunning = com.golddesk.mobile.engine.EngineService.phoneEngine.value.running,
            writesInFlight = WritesInFlight.count,
        )
        val alerts = com.golddesk.mobile.engine.EngineAlerts(context)
        if (step == InstallStep.Install && readyFor(release, apk) && runCatching { SessionInstaller.install(context, apk, installsAs(release)) }.isSuccess) {
            alerts.cancelUpdate()
        } else {
            alerts.notifyUpdate(release, downloaded = readyFor(release, apk))
        }
    }

    /**
     * The user chose to install: download unless already here, wait for any
     * order or setting still on the wire (up to half a minute), then install
     * through a session. Android 12+ installs without asking where it can;
     * where it cannot, its own confirmation comes up. Should the session
     * itself fail, the APK goes to the system installer screen as before.
     */
    suspend fun downloadAndInstall(source: UpdateSource, release: AppRelease): Result<Unit> = runCatching {
        val apk = download(source, release)
        var waited = 0
        while (InstallGate.decide(android.os.Build.VERSION.SDK_INT, true, true, false, WritesInFlight.count) == InstallStep.Wait) {
            check(waited < 30) { "An order is still being sent. Install again in a moment." }
            delay(1_000); waited++
        }
        try {
            SessionInstaller.install(context, apk, installsAs(release))
        } catch (e: Exception) {
            android.util.Log.w("Updater", "session install failed, opening the installer: ${e.message}")
            val uri: Uri = FileProvider.getUriForFile(context, "${context.packageName}.updates", apk)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            context.startActivity(intent)
        }
    }

    /** The package [release] installs: this app, or the one the bridge build moves to. */
    private fun installsAs(release: AppRelease): String = release.appId.ifBlank { context.packageName }

    /** The APK this app runs from, when it is one file (a sideloaded build; never split). */
    private fun installedApk(): File? = runCatching {
        val info = context.applicationInfo
        File(info.sourceDir).takeIf { info.splitSourceDirs.isNullOrEmpty() && it.canRead() }
    }.getOrNull()

    /**
     * SHA-256 of [installedApk], which says which patch fits. Hashing 35-90 MB
     * takes a second or so, so it is kept until the app is next updated.
     */
    private fun installedSha(): String? = runCatching {
        val apk = installedApk() ?: return@runCatching null
        @Suppress("DEPRECATION")
        val updated = context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime
        val key = "$updated:${apk.length()}"
        val prefs = context.getSharedPreferences("gold-desk-update", Context.MODE_PRIVATE)
        prefs.getString(KEY_BASE_SHA_FOR, null)?.takeIf { it == key }?.let { prefs.getString(KEY_BASE_SHA, null) }
            ?: sha256Hex(apk).also { prefs.edit().putString(KEY_BASE_SHA_FOR, key).putString(KEY_BASE_SHA, it).apply() }
    }.getOrNull()

    /**
     * The stamp of the update last downloaded. Only for reusing the file: what
     * is running is BuildConfig.BUILD_STAMP, the number the release feed
     * publishes. This stamp once stood for "installed", so an install that
     * stalled or was cancelled left the app believing it was up to date and
     * never offering the update again (30 Sep).
     */
    private fun downloadedStamp(): Long =
        context.getSharedPreferences("gold-desk-update", Context.MODE_PRIVATE).getLong(KEY_STAMP, 0L)

    private fun saveStamp(code: Long) {
        context.getSharedPreferences("gold-desk-update", Context.MODE_PRIVATE).edit().putLong(KEY_STAMP, code).apply()
    }

    private fun saveCachedRelease(release: AppRelease) {
        val encoded = runCatching { Json.encodeToString(AppRelease.serializer(), release.copy(available = true)) }.getOrNull() ?: return
        context.getSharedPreferences("gold-desk-update", Context.MODE_PRIVATE).edit().putString(KEY_CACHED_RELEASE, encoded).apply()
    }

    private fun clearCachedRelease() {
        context.getSharedPreferences("gold-desk-update", Context.MODE_PRIVATE).edit().remove(KEY_CACHED_RELEASE).apply()
    }

    companion object {
        private const val SELF_UPDATE = "com.golddesk.mobile.SELF_UPDATE"
        /** The background job and the menu's Install share one set of files: one download at a time. */
        private val downloading = kotlinx.coroutines.sync.Mutex()
        private const val KEY_STAMP = "installed_stamp"
        private const val KEY_CACHED_RELEASE = "cached_release_json"
        private const val KEY_BASE_SHA = "base_apk_sha256"
        private const val KEY_BASE_SHA_FOR = "base_apk_sha256_for"
        private const val KEY_INSTALL_ID = "install_id"

        /** SHA-256 of a file as lower-case hex, read in chunks. */
        internal fun sha256Hex(file: File): String {
            val digest = java.security.MessageDigest.getInstance("SHA-256")
            file.inputStream().use { input ->
                val buf = ByteArray(64 * 1024)
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    digest.update(buf, 0, n)
                }
            }
            return digest.digest().joinToString("") { "%02x".format(it) }
        }

        /** Whether [actual] is the published checksum [expected], ignoring case and surrounding space. A blank [expected] never matches; callers skip the check for it. */
        internal fun matches(expected: String, actual: String): Boolean =
            expected.isNotBlank() && expected.trim().equals(actual.trim(), ignoreCase = true)

        /**
         * Which of a feed's releases is for this app. The top one, unless it
         * names another id and [AppRelease.releases] has one for this app.
         * The bridge build (an old id moving to [successor]) takes the
         * successor's release until the successor is installed.
         */
        fun pick(feed: AppRelease, packageName: String, successor: String = "", successorInstalled: Boolean = false): AppRelease {
            val all = listOf(feed.copy(releases = emptyList())) + feed.releases.map { it.copy(available = feed.available, releases = emptyList()) }
            if (successor.isNotBlank() && !successorInstalled) all.firstOrNull { it.appId == successor }?.let { return it }
            return all.firstOrNull { it.appId == packageName } ?: all.firstOrNull { it.appId.isBlank() } ?: all.first()
        }

        /**
         * Whether a release is one to offer: newer than the build running, and
         * for this app. A feed that names another application id (the React
         * Native APK reaching the native app, or the reverse) is never offered;
         * a feed from before `app_id` existed names none.
         */
        fun offered(release: AppRelease, packageName: String, runningStamp: Long): Boolean =
            release.available && release.versionCode > runningStamp && (release.appId.isBlank() || release.appId == packageName)

        /**
         * [offered], and this phone is in the release's rollout, or it must
         * update anyway: a build below the minimum is always offered.
         */
        fun offered(release: AppRelease, packageName: String, runningStamp: Long, runningCode: Long, installId: String): Boolean =
            offered(release, packageName, runningStamp) &&
                (required(release, runningCode) || inRollout(release.rolloutPercent, installId, release.versionCode))

        /** Whether the build running ([runningCode], its Android version code) is below the release's minimum. */
        fun required(release: AppRelease, runningCode: Long): Boolean =
            release.minVersionCode > 0 && runningCode < release.minVersionCode

        /**
         * This install's place in a release, 0-99: the first four bytes of
         * SHA-256 over the install id and the release's version code. The
         * same phone gets the same place for a release, and another for the next.
         */
        fun rolloutBucket(installId: String, versionCode: Long): Int {
            val d = java.security.MessageDigest.getInstance("SHA-256").digest("$installId:$versionCode".toByteArray())
            val n = ((d[0].toLong() and 0xff) shl 24) or ((d[1].toLong() and 0xff) shl 16) or
                ((d[2].toLong() and 0xff) shl 8) or (d[3].toLong() and 0xff)
            return (n % 100).toInt()
        }

        /**
         * Whether this install is in a rollout of [percent] per cent. The
         * place is fixed per release, so raising the percent only adds phones.
         */
        fun inRollout(percent: Int, installId: String, versionCode: Long): Boolean =
            rolloutBucket(installId, versionCode) < percent.coerceIn(0, 100)
    }
}
