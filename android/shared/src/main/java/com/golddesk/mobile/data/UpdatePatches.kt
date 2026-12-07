package com.golddesk.mobile.data

import kotlinx.coroutines.CancellationException
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.io.BufferedInputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.io.RandomAccessFile
import java.nio.channels.FileChannel

/**
 * A delta from one published APK to the release that names it
 * (deploy/android/build.sh): a zstd frame made with `--patch-from` the older
 * APK. A phone whose installed APK has [fromSha256] rebuilds the new APK from
 * its own copy and this patch, a fifth to a sixth of the full download.
 */
@Serializable
data class AppPatch(
    @SerialName("from_version") val fromVersion: String = "",
    @SerialName("from_sha256") val fromSha256: String = "",
    val url: String = "",
    val size: Long = 0,
    @SerialName("sha256") val sha256: String = "",
)

/** Rebuilds [out] from [base] (the installed APK) and [patch]. Throws when it cannot. */
fun interface PatchApplier {
    fun apply(base: File, patch: File, out: File)
}

/**
 * zstd with the installed APK as the raw-content dictionary, which is what
 * the zstd command line's `--patch-from` encodes against. The APK is memory
 * mapped and handed over by reference, so neither it nor the window sits on
 * the Java heap; [MAX_WINDOW_LOG] matches `--long=31` at publish time.
 */
object ZstdPatchApplier : PatchApplier {
    const val MAX_WINDOW_LOG = 31

    override fun apply(base: File, patch: File, out: File) {
        RandomAccessFile(base, "r").use { raf ->
            val mapped = raf.channel.map(FileChannel.MapMode.READ_ONLY, 0, raf.length())
            val dict = com.github.luben.zstd.ZstdDictDecompress(mapped, true, com.github.luben.zstd.ZstdDictContentType.RAW_CONTENT)
            try {
                com.github.luben.zstd.ZstdInputStreamNoFinalizer(BufferedInputStream(FileInputStream(patch), 64 * 1024))
                    .setDict(dict).setLongMax(MAX_WINDOW_LOG)
                    .use { input -> FileOutputStream(out).use { input.copyTo(it, 64 * 1024) } }
            } finally {
                dict.close()
            }
        }
    }
}

/** How a release reached the phone: rebuilt from a patch, or the whole APK. */
enum class UpdateRoute { Patch, Full }

/**
 * Downloads [release] into [apk], by a patch when one fits the installed APK
 * and by the whole APK otherwise. Every patch failure (download, checksum,
 * rebuild) falls back to the whole APK; the result is always checked against
 * the release's size and sha256 before it is moved to [apk].
 */
class UpdateFetcher(
    private val source: UpdateSource,
    private val dir: File,
    private val applier: PatchApplier,
    private val installedApk: () -> File?,
    private val installedSha: () -> String?,
    private val log: (String) -> Unit = {},
) {
    suspend fun fetch(release: AppRelease, apk: File): UpdateRoute {
        dir.mkdirs()
        clearStaleParts(release)
        val patch = choosePatch(release, installedSha())
        val base = installedApk()
        if (patch != null && base != null && base.isFile) {
            try {
                viaPatch(patch, base, release, apk)
                return UpdateRoute.Patch
            } catch (e: CancellationException) {
                throw e
            } catch (e: FeedRefused) {
                log("update patch from ${patch.fromVersion} refused, taking the full APK")
            } catch (e: IOException) {
                // The network, not the patch: the partial patch is kept and resumed on the next try.
                throw e
            } catch (e: Exception) {
                log("update patch from ${patch.fromVersion} failed, taking the full APK: ${e.message}")
            }
        }
        full(release, apk)
        return UpdateRoute.Full
    }

    private suspend fun viaPatch(patch: AppPatch, base: File, release: AppRelease, apk: File) {
        val patchFile = File(dir, patchPart(release))
        val rebuilt = File(dir, REBUILT_PART)
        source.download(patch.url, patchFile, resume = true)
        try {
            check(patch.size <= 0 || patchFile.length() == patch.size) { "patch was ${patchFile.length()} bytes, expected ${patch.size}" }
            check(patch.sha256.isBlank() || Updater.matches(patch.sha256, Updater.sha256Hex(patchFile))) { "patch checksum" }
            // zstd reports a damaged frame as an IOException: that is the patch, not the network.
            try { applier.apply(base, patchFile, rebuilt) } catch (e: IOException) { throw IllegalStateException("patch rebuild: ${e.message}", e) }
            verify(rebuilt, release)
            moveInto(rebuilt, apk)
        } finally {
            patchFile.delete(); rebuilt.delete()
        }
    }

    private suspend fun full(release: AppRelease, apk: File) {
        val partial = File(dir, fullPart(release))
        // A dropped connection leaves the partial file for the next try to resume.
        source.download(release.url, partial, resume = true)
        try {
            verify(partial, release)
            moveInto(partial, apk)
        } finally {
            partial.delete()
        }
    }

    /** Partial files of any other release are never resumed: drop them. */
    private fun clearStaleParts(release: AppRelease) {
        val keep = setOf(patchPart(release), fullPart(release))
        dir.listFiles()?.filter { it.name.endsWith(".part") && it.name !in keep }?.forEach { it.delete() }
    }

    private fun verify(file: File, release: AppRelease) {
        check(release.size <= 0 || file.length() == release.size) { "download was ${file.length()} bytes, expected ${release.size}" }
        check(release.sha256.isBlank() || Updater.matches(release.sha256, Updater.sha256Hex(file))) {
            "The download did not match what was published, so it was not installed. Try again."
        }
    }

    private fun moveInto(from: File, to: File) {
        to.delete()
        check(from.renameTo(to)) { "could not keep the download" }
    }

    companion object {
        const val REBUILT_PART = "talyon.rebuilt.part"

        /** Partial files are named for the release, so only the same build is ever resumed. */
        private fun key(release: AppRelease) = release.sha256.trim().lowercase().take(16).ifBlank { release.versionCode.toString() }
        fun patchPart(release: AppRelease) = "talyon-${key(release)}.patch.part"
        fun fullPart(release: AppRelease) = "talyon-${key(release)}.apk.part"

        /**
         * The patch to take, or null for the whole APK: only when the release
         * publishes its sha256 (the rebuilt APK is checked against it) and a
         * patch starts from exactly the APK installed. A patch no smaller than
         * the APK is never worth the rebuild.
         */
        fun choosePatch(release: AppRelease, installedSha: String?): AppPatch? {
            if (release.sha256.isBlank() || installedSha.isNullOrBlank()) return null
            return release.patches.firstOrNull {
                it.url.isNotBlank() && Updater.matches(it.fromSha256, installedSha) && (release.size <= 0 || it.size < release.size)
            }
        }
    }
}
