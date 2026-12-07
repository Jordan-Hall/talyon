package com.golddesk.mobile.engine

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import com.golddesk.mobile.BuildConfig
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile
import java.util.concurrent.TimeUnit

/**
 * On-device GGUF model storage on this phone: resumable Wi-Fi download (unless
 * mobile data is allowed), integrity check (SHA-256 when pinned, else GGUF
 * magic header + minimum file size), dynamic loading and removal for whichever
 * catalog tier is selected (defaulting to Google Gemma 4 E2B). Files live in
 * private app storage and nothing else reads them.
 */
class ModelManager(context: Context, private val hubBase: String = BuildConfig.HUB_URL) {
    private val app = context.applicationContext
    private val dir = File(app.filesDir, "models")
    private val http = OkHttpClient.Builder().connectTimeout(30, TimeUnit.SECONDS).readTimeout(60, TimeUnit.SECONDS).build()

    companion object {
        @Volatile private var instance: ModelManager? = null
        private const val MIN_VALID_GGUF_BYTES = 1_000_000L

        /** The one manager for the app: it owns the loaded model. */
        fun of(context: Context): ModelManager = instance ?: synchronized(this) {
            instance ?: ModelManager(context).also { instance = it }
        }
    }

    /** Currently selected on-device tier (defaults to best mobile model: Gemma 4 E2B). */
    fun activeTier(): OnDeviceTier {
        val chosen = ModelConfig.tierById(AiSettingsStore.load(app).onDeviceModelId)
        return if (chosen.localServerOnly) ModelConfig.DEFAULT_TIER else chosen
    }

    private fun fileFor(tier: OnDeviceTier): File = File(dir, tier.fileName)
    private fun partFor(tier: OnDeviceTier): File = File(dir, tier.fileName + ".part")

    val path: String get() = fileFor(activeTier()).absolutePath
    val installed: Boolean get() = isInstalled(activeTier())
    val sizeBytes: Long get() = sizeBytes(activeTier())

    fun isInstalled(tier: OnDeviceTier): Boolean {
        val f = fileFor(tier)
        return f.isFile && f.length() > 0
    }

    fun sizeBytes(tier: OnDeviceTier): Long {
        val f = fileFor(tier)
        val p = partFor(tier)
        return if (isInstalled(tier)) f.length() else p.length().takeIf { it > 0 } ?: 0L
    }

    private val verifiedTiers = mutableSetOf<String>()
    private val lock = Mutex()
    private var handle = 0L
    private var loadedTierId: String? = null

    /** True on Wi-Fi or any other unmetered network. */
    fun onUnmeteredNetwork(): Boolean {
        val cm = app.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return false
        val caps = cm.getNetworkCapabilities(cm.activeNetwork ?: return false) ?: return false
        return caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
    }

    sealed interface Result {
        data object Done : Result
        data class Failed(val message: String) : Result
    }

    /** Downloads the active on-device tier (default: Google Gemma 4 E2B). */
    suspend fun download(allowMobileData: Boolean, onProgress: (Long, Long) -> Unit): Result =
        download(activeTier(), allowMobileData, AiSettingsStore.load(app).onDeviceDownloadUrl, onProgress)

    /**
     * Downloads [tier], resuming a partial file, and checks it. [onProgress]
     * gets (bytes so far, total or -1). A file that fails integrity checks is deleted.
     */
    suspend fun download(
        tier: OnDeviceTier,
        allowMobileData: Boolean,
        customUrl: String = "",
        onProgress: (Long, Long) -> Unit,
    ): Result = withContext(Dispatchers.IO) {
        if (tier.localServerOnly) return@withContext Result.Failed("This model runs on a desktop or Mac via Custom Server.")
        if (!allowMobileData && !onUnmeteredNetwork()) return@withContext Result.Failed("Connect to Wi-Fi to download it, or allow mobile data.")
        val file = fileFor(tier)
        val part = partFor(tier)
        dir.mkdirs()
        try {
            var have = part.length()
            val url = ModelConfig.urlFor(tier, hubBase, customUrl)
            val req = Request.Builder().url(url).apply {
                ModelConfig.resumeRange(have)?.let { header("Range", it) }
            }.build()
            http.newCall(req).execute().use { resp ->
                when {
                    resp.code == 416 -> { /* already complete: verify below */ }
                    resp.code == 206 -> {}
                    resp.code == 200 -> have = 0 // the server ignored the range: start over
                    else -> return@withContext Result.Failed("The download failed (HTTP ${resp.code}).")
                }
                if (resp.code != 416) {
                    val body = resp.body ?: return@withContext Result.Failed("The download failed.")
                    val total = body.contentLength().let { if (it > 0) it + have else tier.approxBytes }
                    RandomAccessFile(part, "rw").use { out ->
                        out.setLength(have)
                        out.seek(have)
                        val buf = ByteArray(64 * 1024)
                        var last = 0L
                        body.byteStream().use { input ->
                            while (true) {
                                ensureActive()
                                val n = input.read(buf)
                                if (n < 0) break
                                out.write(buf, 0, n)
                                have += n
                                val now = System.nanoTime()
                                if (now - last > 200_000_000L) { onProgress(have, total); last = now }
                            }
                        }
                        onProgress(have, total)
                    }
                }
            }
            if (!checkIntegrity(part, tier)) {
                part.delete(); file.delete(); verifiedTiers.remove(tier.id)
                return@withContext Result.Failed("The downloaded file was not a valid GGUF model, so it was deleted. Try again.")
            }
            file.delete()
            if (!part.renameTo(file)) return@withContext Result.Failed("The file could not be saved.")
            verifiedTiers.add(tier.id)
            Result.Done
        } catch (e: CancellationException) {
            throw e // the partial file stays, so the next try resumes
        } catch (e: IOException) {
            Result.Failed("The download stopped. Try again to carry on from where it got to.")
        }
    }

    private fun checkIntegrity(target: File, tier: OnDeviceTier): Boolean {
        if (!target.isFile || target.length() < MIN_VALID_GGUF_BYTES) return false
        val header = ByteArray(4)
        val read = target.inputStream().use { it.read(header) }
        if (read < 4 || !ModelConfig.hasGgufHeader(header)) return false
        if (tier.sha256.length == 64) {
            val actual = target.inputStream().use { ModelConfig.sha256Hex(it) }
            return ModelConfig.sameDigest(actual, tier.sha256)
        }
        return true
    }

    /** Checks the active tier against its checksum / GGUF header; a bad file is deleted. */
    suspend fun verify(tier: OnDeviceTier = activeTier()): Boolean = withContext(Dispatchers.IO) {
        if (!isInstalled(tier)) return@withContext false
        if (tier.id in verifiedTiers) return@withContext true
        val f = fileFor(tier)
        val ok = checkIntegrity(f, tier)
        if (ok) verifiedTiers.add(tier.id) else f.delete()
        ok
    }

    /** The loaded model's handle, loading (and checking) the selected tier first when needed; 0 when unavailable. */
    suspend fun handle(tier: OnDeviceTier = activeTier()): Long = lock.withLock {
        if (handle != 0L && loadedTierId == tier.id) return handle
        if (handle != 0L) {
            LocalModel.unload(handle)
            handle = 0L
            loadedTierId = null
        }
        if (!LocalModel.available || !verify(tier)) return 0L
        handle = LocalModel.load(fileFor(tier).absolutePath, ModelConfig.THREADS)
        if (handle != 0L) loadedTierId = tier.id
        handle
    }

    /** Frees the model's memory. */
    suspend fun unload() = lock.withLock {
        LocalModel.unload(handle)
        handle = 0L
        loadedTierId = null
    }

    /** "Remove model": frees the memory and the storage for [tier]. */
    suspend fun remove(tier: OnDeviceTier = activeTier()) {
        if (loadedTierId == tier.id) unload()
        withContext(Dispatchers.IO) {
            fileFor(tier).delete()
            partFor(tier).delete()
            verifiedTiers.remove(tier.id)
        }
    }

    /** The grammar for JSON mode, bundled with the app; empty when the build has none. */
    fun grammar(): String = runCatching {
        app.assets.open(ModelConfig.GRAMMAR_ASSET).bufferedReader().use { it.readText() }
    }.getOrDefault("")
}
