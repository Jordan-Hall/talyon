package com.golddesk.mobile.models

import com.golddesk.mobile.voice.VoiceFile

object ModelVersions {
    fun valid(v: String): Boolean = v.isNotEmpty() && v.split('.').all { it.isNotEmpty() && it.length <= 9 && it.all(Char::isDigit) }

    /** Numeric, part by part: "2" < "10", "1.1" > "1". Negative when [a] is older. */
    fun compare(a: String, b: String): Int {
        val x = a.split('.').map { it.toLongOrNull() ?: 0L }
        val y = b.split('.').map { it.toLongOrNull() ?: 0L }
        for (i in 0 until maxOf(x.size, y.size)) {
            val c = x.getOrElse(i) { 0L }.compareTo(y.getOrElse(i) { 0L })
            if (c != 0) return c
        }
        return 0
    }
}

/** The decisions of a model sync, as plain functions. */
object ModelPlan {
    /** The target files that are not already installed byte-for-byte (same name, size and checksum). */
    fun filesToDownload(installed: List<VoiceFile>?, target: List<VoiceFile>): List<VoiceFile> =
        target.filter { t ->
            installed == null || installed.none { it.name == t.name && it.sizeBytes == t.sizeBytes && it.sha256.equals(t.sha256, true) }
        }

    /**
     * Where to carry on a partial download of a file of [expectedSize] bytes that has [partLength] bytes: the partial
     * length when it is shorter than the file, the whole size when it is already complete (nothing to fetch, just
     * check it), and 0 (start over) when it is empty or longer than the file could be.
     */
    fun resumeOffset(partLength: Long, expectedSize: Long): Long = if (partLength in 1..expectedSize) partLength else 0L

    /** Does the manifest's target replace what is installed? Never goes back to an older version. */
    fun updateNeeded(installedVersion: String, installed: List<VoiceFile>, targetVersion: String, target: List<VoiceFile>): Boolean {
        val c = ModelVersions.compare(targetVersion, installedVersion)
        return when {
            c < 0 -> false
            c > 0 -> true
            else -> filesToDownload(installed, target).isNotEmpty() || installed.size != target.size
        }
    }

    /** True when [files] provide every name the app looks up for [def]. */
    fun providesRequired(def: ModelDef, files: List<VoiceFile>): Boolean = files.map { it.name }.containsAll(def.requiredNames)

    /** The manifest's entry for [def] (version, files) if the app can use it, else null (the built-in files are used). */
    fun targetFor(def: ModelDef, manifest: Manifest?): Pair<String, List<VoiceFile>>? {
        val m = manifest?.model(def.id) ?: return null
        val files = m.files.map { it.toSpec() }
        return if (providesRequired(def, files)) m.version to files else null
    }
}

/** What Settings shows for a model. */
sealed interface ModelStatus {
    data object NotDownloaded : ModelStatus

    data class Downloading(val done: Long, val total: Long, val waiting: Boolean) : ModelStatus {
        val percent: Int get() = if (total > 0) ((done * 100) / total).toInt().coerceIn(0, 100) else 0
    }

    data class Ready(val version: String) : ModelStatus
    data class UpdatePending(val version: String, val newVersion: String) : ModelStatus

    fun words(): String = when (this) {
        NotDownloaded -> "Not downloaded"
        is Downloading -> if (waiting) "Waiting for Wi-Fi" else "Downloading $percent%"
        is Ready -> "Ready (version $version)"
        is UpdatePending -> "Update pending (version $newVersion; version $version in use)"
    }

    companion object {
        fun of(
            installedVersion: String?,
            installedFiles: List<VoiceFile>?,
            manifestTarget: Pair<String, List<VoiceFile>>?,
            progress: Triple<Long, Long, Boolean>?,
        ): ModelStatus = when {
            progress != null -> Downloading(progress.first, progress.second, progress.third)
            installedVersion == null || installedFiles == null -> NotDownloaded
            manifestTarget != null && ModelPlan.updateNeeded(installedVersion, installedFiles, manifestTarget.first, manifestTarget.second) ->
                UpdatePending(installedVersion, manifestTarget.first)
            else -> Ready(installedVersion)
        }
    }
}
