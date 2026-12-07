package com.golddesk.mobile.models

import com.golddesk.mobile.voice.VoiceFile
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption

/**
 * One model's files on this phone, under `<filesDir>/<dirName>/`:
 *  - Phones that downloaded before the manifest existed have the built-in files directly in that folder (version
 *    [ModelDef.builtinVersion]). That keeps working.
 *  - A synced version is a whole folder `v-<version>-<hash>/` with a `current.json` beside it naming it. The
 *    folder is built in `.stage/`, checked in full, renamed into place, and only then does `current.json` change
 *    (written aside and renamed over the old one), so a reader sees the old set or the new set, never a mix. The
 *    old version is deleted after that.
 */
class ModelStore(root: File, val def: ModelDef) {
    val dir = File(root, def.dirName)
    val stage = File(dir, ".stage")
    private val pointer = File(dir, "current.json")

    data class Installed(val version: String, val dir: File, val files: List<VoiceFile>)

    @Serializable
    private data class RecordFile(val name: String, val size: Long, val sha256: String, val servedAs: String)

    @Serializable
    private data class Record(val version: String, val dir: String, val files: List<RecordFile>)

    private val json = Json { ignoreUnknownKeys = true }

    private fun intact(folder: File, files: List<VoiceFile>) = files.all { f -> File(folder, f.name).let { it.isFile && it.length() == f.sizeBytes } }

    /** The version in use: the synced one if complete on disk, else the built-in files if all there, else null. */
    fun current(): Installed? {
        readRecord()?.let { r ->
            val folder = File(dir, r.dir)
            val files = r.files.map { VoiceFile(it.name, it.size, it.sha256, it.servedAs) }
            if (folder.isDirectory && intact(folder, files)) return Installed(r.version, folder, files)
        }
        return if (intact(dir, def.builtinFiles)) Installed(def.builtinVersion, dir, def.builtinFiles) else null
    }

    private fun readRecord(): Record? = runCatching { json.decodeFromString(Record.serializer(), pointer.readText()) }.getOrNull()

    /** Bytes held now: the version in use plus anything staged. */
    fun bytesOnDisk(): Long {
        val inUse = current()?.let { i -> i.files.sumOf { File(i.dir, it.name).length() } } ?: 0L
        return inUse + (stage.listFiles()?.sumOf { it.length() } ?: 0L)
    }

    fun partFile(f: VoiceFile) = File(stage, f.name + "." + f.sha256.take(12) + ".part")
    fun stagedFile(f: VoiceFile) = File(stage, f.name)

    /** Removes stage files that are not for [target] (a left-over from an earlier target); keeps matching partials for resume. */
    fun cleanStage(target: List<VoiceFile>) {
        val keep = target.flatMap { listOf(it.name, partFile(it).name) }.toSet()
        stage.listFiles()?.filter { it.name !in keep }?.forEach { it.deleteRecursively() }
    }

    /** Puts an installed file into the stage (hard link, or a copy) so the new version is complete in one folder. */
    fun stageFrom(installed: Installed, f: VoiceFile): Boolean {
        val src = File(installed.dir, f.name)
        val dst = stagedFile(f)
        stage.mkdirs()
        dst.delete()
        return try {
            Files.createLink(dst.toPath(), src.toPath())
            true
        } catch (e: Exception) {
            try { src.copyTo(dst, overwrite = true); true } catch (e2: java.io.IOException) { false }
        }
    }

    /**
     * Makes the staged set the version in use. Every file of [files] must be in the stage already, at its exact size.
     * Returns null if it could not be done (the old version is then untouched).
     */
    fun install(version: String, files: List<VoiceFile>): Installed? {
        if (!intact(stage, files)) return null
        val old = current()
        val name = "v-$version-" + ModelHashes.short(files)
        val target = File(dir, name)
        if (target.exists()) target.deleteRecursively()
        stage.listFiles()?.filter { f -> files.none { it.name == f.name } }?.forEach { it.deleteRecursively() }
        if (!stage.renameTo(target)) return null
        val record = Record(version, name, files.map { RecordFile(it.name, it.sizeBytes, it.sha256, it.servedAs) })
        val tmp = File(dir, "current.json.tmp")
        tmp.writeText(json.encodeToString(Record.serializer(), record))
        try {
            Files.move(tmp.toPath(), pointer.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        } catch (e: Exception) {
            tmp.delete()
            target.deleteRecursively()
            return null
        }
        // The new version is live. Now the old one can go.
        if (old != null && old.dir != dir) old.dir.deleteRecursively()
        def.builtinFiles.forEach { File(dir, it.name).delete() }
        dir.listFiles()?.filter { it.isFile && it.name.endsWith(".part") }?.forEach { it.delete() }
        dir.listFiles()?.filter { it.isDirectory && it.name.startsWith("v-") && it.name != name }?.forEach { it.deleteRecursively() }
        return Installed(version, target, files)
    }

    /** "Remove": everything of this model. */
    fun deleteAll() {
        dir.listFiles()?.forEach { it.deleteRecursively() }
    }
}

object ModelHashes {
    /** Eight hex characters naming a set of files by their checksums, so two different sets never share a folder. */
    fun short(files: List<VoiceFile>): String {
        val md = java.security.MessageDigest.getInstance("SHA-256")
        files.sortedBy { it.name }.forEach { md.update((it.name + ":" + it.sha256 + ";").toByteArray()) }
        return md.digest().joinToString("") { "%02x".format(it) }.take(8)
    }
}
