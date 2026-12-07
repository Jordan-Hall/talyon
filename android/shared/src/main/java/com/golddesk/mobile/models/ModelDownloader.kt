package com.golddesk.mobile.models

import com.golddesk.mobile.engine.ModelConfig
import com.golddesk.mobile.voice.VoiceFile
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.job
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile

/** Fetches one file into a temp file with HTTP Range resume, checks size and SHA-256, and only then puts it in place. */
class ModelDownloader(private val http: OkHttpClient) {
    sealed interface Outcome {
        data object Done : Outcome
        /** The bytes did not match the manifest; the partial file is deleted and [dest] is untouched. */
        data object Mismatch : Outcome
        /** The hub does not have the file (404): not published yet, or taken down. */
        data object NotFound : Outcome
        data class Failed(val message: String) : Outcome
    }

    /**
     * Downloads [url] to [part], carrying on from what [part] already holds, then checks it against [spec] and moves it to [dest].
     * [onBytes] gets the bytes of this file so far (including the resumed part).
     */
    suspend fun fetch(url: String, spec: VoiceFile, part: File, dest: File, onBytes: (Long) -> Unit): Outcome = withContext(Dispatchers.IO) {
        try {
            part.parentFile?.mkdirs()
            var have = ModelPlan.resumeOffset(part.length(), spec.sizeBytes)
            if (have == 0L) part.delete()
            if (have < spec.sizeBytes) {
                val req = Request.Builder().url(url).apply { ModelConfig.resumeRange(have)?.let { header("Range", it) } }.build()
                val call = http.newCall(req)
                val cancel = coroutineContext.job.invokeOnCompletion { call.cancel() }
                try {
                    call.execute().use { resp ->
                        when (resp.code) {
                            206 -> {
                                // The server must carry on exactly where we asked, or the bytes would land in the wrong place.
                                val start = resp.header("Content-Range")?.substringAfter("bytes ", "")?.substringBefore('-')?.trim()?.toLongOrNull()
                                if (start != have) { part.delete(); return@withContext Outcome.Failed("The server answered a different range. Try again.") }
                            }
                            200 -> have = 0 // the server ignored the range: start over
                            416 -> { part.delete(); return@withContext Outcome.Failed("The partial file did not fit. Try again.") }
                            404 -> return@withContext Outcome.NotFound
                            else -> return@withContext Outcome.Failed("The download failed (${resp.code}).")
                        }
                        val body = resp.body ?: return@withContext Outcome.Failed("The download failed.")
                        RandomAccessFile(part, "rw").use { out ->
                            out.setLength(have)
                            out.seek(have)
                            val buf = ByteArray(64 * 1024)
                            body.byteStream().use { input ->
                                while (true) {
                                    coroutineContext.ensureActive()
                                    val n = input.read(buf)
                                    if (n < 0) break
                                    out.write(buf, 0, n)
                                    have += n
                                    onBytes(have)
                                    if (have > spec.sizeBytes) break
                                }
                            }
                        }
                    }
                } finally {
                    cancel.dispose()
                }
            }
            onBytes(minOf(have, spec.sizeBytes))
            if (part.length() != spec.sizeBytes) {
                if (part.length() > spec.sizeBytes) { part.delete(); return@withContext Outcome.Mismatch }
                return@withContext Outcome.Failed("The download stopped. It carries on from where it got to.")
            }
            val actual = part.inputStream().use { ModelConfig.sha256Hex(it) }
            if (!ModelConfig.sameDigest(actual, spec.sha256)) {
                part.delete()
                return@withContext Outcome.Mismatch
            }
            dest.delete()
            if (!part.renameTo(dest)) return@withContext Outcome.Failed("The file could not be saved.")
            Outcome.Done
        } catch (e: IOException) {
            // The partial file stays, so the next try resumes.
            Outcome.Failed("The download stopped. It carries on from where it got to.")
        }
    }
}
