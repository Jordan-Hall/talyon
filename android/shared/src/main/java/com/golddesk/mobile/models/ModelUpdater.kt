package com.golddesk.mobile.models

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.CacheControl
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.IOException

/**
 * The sync itself, with no Android types so the tests can run it against a local server and a temp folder:
 * fetch and verify the manifest, work out what a model needs, download it, swap it in.
 */
class ModelUpdater(
    private val root: File,
    private val hubBase: String,
    private val http: OkHttpClient,
    private val publicKey: ByteArray = ModelManifestKey.bytes(),
) {
    private val downloader = ModelDownloader(http)
    private val cacheDir = File(root, "model-manifest")

    sealed interface Result {
        data object UpToDate : Result
        data class Updated(val version: String) : Result
        /** The old version (if any) is still in use. [retry] is true when a later try can succeed (network, not a bad file). */
        data class Failed(val message: String, val retry: Boolean) : Result
    }

    private fun base() = hubBase.trim().trimEnd('/') + "/v1/models/"

    /** Fetches manifest.json and its signature. A manifest that is missing, unsigned or badly signed gives null and changes nothing. */
    suspend fun fetchManifest(): Manifest? = withContext(Dispatchers.IO) {
        try {
            val data = get(base() + "manifest.json") ?: return@withContext null
            val sig = get(base() + "manifest.json.sig") ?: return@withContext null
            val m = ManifestCheck.parseVerified(data, sig, publicKey) ?: return@withContext null
            cacheDir.mkdirs()
            File(cacheDir, "manifest.json").writeBytes(data)
            File(cacheDir, "manifest.json.sig").writeBytes(sig)
            m
        } catch (e: IOException) {
            null
        }
    }

    private fun get(url: String): ByteArray? {
        val req = Request.Builder().url(url).cacheControl(CacheControl.FORCE_NETWORK).header("Cache-Control", "no-cache").build()
        return http.newCall(req).execute().use { r -> if (r.isSuccessful) r.body?.bytes()?.takeIf { it.size <= 1_000_000 } else null }
    }

    /** The last manifest that verified, checked again against the key (so a changed cache file is not trusted). */
    fun cachedManifest(): Manifest? = runCatching {
        ManifestCheck.parseVerified(File(cacheDir, "manifest.json").readBytes(), File(cacheDir, "manifest.json.sig").readBytes(), publicKey)
    }.getOrNull()

    /**
     * Brings [def] up to what [manifest] says (or to the built-in files when the manifest is absent, does not list the model, or
     * lists it without the file names the app needs). Does nothing when the model is already current. A failed or
     * mismatched file leaves the version in use untouched. [onProgress] gets (bytes done, bytes total) over the files to fetch.
     */
    suspend fun sync(def: ModelDef, manifest: Manifest?, onProgress: (Long, Long) -> Unit): Result {
        val store = ModelStore(root, def)
        val (version, files) = ModelPlan.targetFor(def, manifest) ?: (def.builtinVersion to def.builtinFiles)
        val current = withContext(Dispatchers.IO) { store.current() }
        if (current != null && !ModelPlan.updateNeeded(current.version, current.files, version, files)) return Result.UpToDate

        val need = ModelPlan.filesToDownload(current?.files, files)
        withContext(Dispatchers.IO) { store.stage.mkdirs(); store.cleanStage(files) }
        val total = need.sumOf { it.sizeBytes }
        var finished = 0L
        for (spec in files) {
            if (spec !in need) {
                // Unchanged: carried over from the version in use.
                if (current == null || !withContext(Dispatchers.IO) { store.stageFrom(current, spec) }) return Result.Failed("A file could not be carried over.", retry = false)
                continue
            }
            val staged = store.stagedFile(spec)
            if (staged.isFile && staged.length() == spec.sizeBytes) { finished += spec.sizeBytes; continue }
            val url = base() + spec.servedAs
            when (val r = downloader.fetch(url, spec, store.partFile(spec), staged) { done -> onProgress(finished + done, total) }) {
                ModelDownloader.Outcome.Done -> finished += spec.sizeBytes
                ModelDownloader.Outcome.Mismatch -> return Result.Failed("A downloaded file did not match its checksum, so it was thrown away. The current version stays in use.", retry = false)
                is ModelDownloader.Outcome.Failed -> return Result.Failed(r.message, retry = true)
                // Nothing on the phone yet: the model is not on the hub. With a version in use, a missing file is most
                // likely an upload still in progress, so it is tried again later.
                ModelDownloader.Outcome.NotFound ->
                    return if (current == null) Result.Failed(def.notOnHub, retry = false) else Result.Failed("The download failed (404).", retry = true)
            }
            onProgress(finished, total)
        }
        val installed = withContext(Dispatchers.IO) { store.install(version, files) } ?: return Result.Failed("The new files could not be put in place.", retry = false)
        return Result.Updated(installed.version)
    }
}
