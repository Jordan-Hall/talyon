package com.golddesk.mobile.data

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.database.Cursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.util.Log
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.orderflow.sources.CredentialVault
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.io.File
import java.io.FileNotFoundException
import java.io.InputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream

/**
 * Moving an install to a new application id without setting it up again.
 *
 * Android cannot change an installed app's id: the app under the new id is a
 * different app, with empty storage. So the move takes two builds:
 *
 * 1. The bridge, built under the old id (-PbridgeApplicationId). It updates
 *    the old install in place, as any update does. Its [HandoffProvider]
 *    gives its settings to [BuildConfig.SUCCESSOR_APP_ID], and only to that
 *    app signed with the same key; its updater offers the successor's
 *    release from the same feed ([Updater.pick]).
 * 2. The app under the new id. On its first start [importIfNeeded] reads
 *    the bridge's settings and writes them as its own, then the old app is
 *    offered for removal ([askToRemoveLegacy]) so two engines never trade.
 *
 * What travels: plain preferences, the two encrypted stores and the
 * provider credentials (decrypted by the bridge, encrypted again here with
 * this app's own Keystore key: a Keystore key never leaves its app) and the
 * app's files. Not the update state, device logs, crash spool or downloaded
 * models (fetched again).
 */
object AppHandoff {
    private const val TAG = "AppHandoff"
    private const val STATE = "gd-handoff"
    private const val KEY_DONE = "done"
    private const val KEY_TRIES = "tries"
    private const val KEY_HANDED_OFF = "handed_off"
    const val DONE = "done"
    private const val MAX_TRIES = 3

    /** The encrypted stores (SecurePrefsStore): carried as values, never as their files. */
    val SECURE_STORES = listOf("gold-desk-secure", "gd-hub-secure")

    private val json = Json { ignoreUnknownKeys = true }

    fun authority(packageName: String) = "$packageName.handoff"

    fun installed(context: Context, packageName: String): Boolean = runCatching {
        @Suppress("DEPRECATION")
        context.packageManager.getPackageInfo(packageName, 0)
        true
    }.getOrDefault(false)

    // ---- the bridge: export ----

    /** The bridge build, once its successor has taken its settings: it no longer trades or signs in. */
    fun handedOff(context: Context): Boolean =
        BuildConfig.SUCCESSOR_APP_ID.isNotBlank() &&
            context.getSharedPreferences(STATE, Context.MODE_PRIVATE).getBoolean(KEY_HANDED_OFF, false)

    /**
     * Stop the engine and background work without recording a pause: the
     * settings handed over must say what the user chose, so the successor's
     * engine starts as this one did.
     */
    internal fun quietStop(context: Context) {
        runCatching { context.stopService(Intent(context, com.golddesk.mobile.engine.EngineService::class.java)) }
        runCatching { androidx.work.WorkManager.getInstance(context).cancelAllWork() }
    }

    /**
     * The successor has the settings. This app forgets its hub sign-in on the
     * phone only (no sign-out call: that would end the successor's session
     * too, and the hub ends a whole sign-in family when a used refresh token
     * comes back), stops and never trades again, and its process ends.
     */
    internal fun finishHandoff(context: Context) {
        context.getSharedPreferences(STATE, Context.MODE_PRIVATE).edit().putBoolean(KEY_HANDED_OFF, true).commit()
        runCatching { SecurePrefsStore.open(context, "gd-hub-secure").edit().clear().commit() }
        quietStop(context)
        android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({ android.os.Process.killProcess(android.os.Process.myPid()) }, 500)
    }

    /** The bridge after the move, opened by hand: open the successor instead. True when it did. */
    fun openSuccessorInstead(activity: android.app.Activity): Boolean {
        if (!handedOff(activity)) return false
        val launch = activity.packageManager.getLaunchIntentForPackage(BuildConfig.SUCCESSOR_APP_ID) ?: return false
        return runCatching { activity.startActivity(launch) }.isSuccess
    }

    /** This app's settings as one zip in its cache, for [HandoffProvider]. */
    fun export(context: Context): File {
        val out = File(context.cacheDir, "handoff-${System.nanoTime()}.zip")
        ZipOutputStream(out.outputStream().buffered()).use { zip ->
            fun put(name: String, bytes: ByteArray) {
                zip.putNextEntry(ZipEntry(name)); zip.write(bytes); zip.closeEntry()
            }
            val prefsDir = File(context.applicationInfo.dataDir, "shared_prefs")
            for (f in prefsDir.listFiles().orEmpty().sortedBy { it.name }) {
                val name = f.name.removeSuffix(".xml")
                if (!f.name.endsWith(".xml") || HandoffRules.skipPrefs(name)) continue
                val all = context.getSharedPreferences(name, Context.MODE_PRIVATE).all
                put("prefs/$name.json", HandoffRules.encodePrefs(all).toString().toByteArray())
            }
            for (name in SECURE_STORES) {
                val all = runCatching { SecurePrefsStore.open(context, name).all }.getOrElse {
                    Log.w(TAG, "store $name unreadable, left behind", it); emptyMap()
                }
                put("secure/$name.json", HandoffRules.encodePrefs(all).toString().toByteArray())
            }
            val vault = runCatching { CredentialVault.create(context).exportPlain() }.getOrDefault(emptyMap())
            put("vault.json", JsonObject(vault.mapValues { JsonPrimitive(it.value) }).toString().toByteArray())
            val root = context.filesDir
            root.walkTopDown().filter { it.isFile }.forEach { f ->
                val rel = f.relativeTo(root).invariantSeparatorsPath
                if (HandoffRules.skipFile(rel)) return@forEach
                zip.putNextEntry(ZipEntry("files/$rel"))
                runCatching { f.inputStream().use { it.copyTo(zip) } }
                zip.closeEntry()
            }
        }
        return out
    }

    // ---- the new app: import ----

    /**
     * On the first start of an app that replaces [BuildConfig.LEGACY_APP_ID]:
     * take the old app's settings, once. Runs before anything reads them.
     * True when it imported now.
     */
    fun importIfNeeded(context: Context): Boolean {
        val legacy = BuildConfig.LEGACY_APP_ID.takeIf { it.isNotBlank() } ?: return false
        val state = context.getSharedPreferences(STATE, Context.MODE_PRIVATE)
        if (state.getBoolean(KEY_DONE, false)) return false
        if (!installed(context, legacy)) {
            // A phone that never had the old app: nothing to take, now or later.
            state.edit().putBoolean(KEY_DONE, true).commit()
            return false
        }
        // The old app before the bridge build has nothing to give: wait for it to update.
        if (context.packageManager.resolveContentProvider(authority(legacy), 0) == null) return false
        val tries = state.getInt(KEY_TRIES, 0)
        if (tries >= MAX_TRIES) return false
        state.edit().putInt(KEY_TRIES, tries + 1).commit()
        return runCatching {
            val uri = Uri.parse("content://${authority(legacy)}/export")
            val input = context.contentResolver.openInputStream(uri) ?: error("no export")
            input.use { take(context, it) }
            state.edit().putBoolean(KEY_DONE, true).commit()
            tellLegacyDone(context, legacy)
            Log.i(TAG, "settings taken from $legacy")
            true
        }.getOrElse {
            Log.w(TAG, "taking settings from $legacy failed (try ${tries + 1})", it)
            false
        }
    }

    private fun take(context: Context, input: InputStream) {
        val root = context.filesDir.canonicalFile
        ZipInputStream(input.buffered()).use { zip ->
            while (true) {
                val e = zip.nextEntry ?: break
                val name = e.name
                when {
                    e.isDirectory -> Unit
                    name.startsWith("prefs/") -> {
                        val store = name.removePrefix("prefs/").removeSuffix(".json")
                        if (HandoffRules.skipPrefs(store) || store.contains('/')) continue
                        val obj = json.parseToJsonElement(zip.readBytes().decodeToString()).jsonObject
                        val edit = context.getSharedPreferences(store, Context.MODE_PRIVATE).edit().clear()
                        HandoffRules.applyPrefs(obj, edit)
                        edit.commit()
                    }
                    name.startsWith("secure/") -> {
                        val store = name.removePrefix("secure/").removeSuffix(".json")
                        if (store !in SECURE_STORES) continue
                        val obj = json.parseToJsonElement(zip.readBytes().decodeToString()).jsonObject
                        val edit = SecurePrefsStore.open(context, store).edit()
                        HandoffRules.applyPrefs(obj, edit)
                        edit.commit()
                    }
                    name == "vault.json" -> {
                        val obj = json.parseToJsonElement(zip.readBytes().decodeToString()).jsonObject
                        CredentialVault.create(context).importPlain(obj.mapValues { it.value.jsonPrimitive.contentOrNull.orEmpty() })
                    }
                    name.startsWith("files/") -> {
                        val rel = name.removePrefix("files/")
                        if (HandoffRules.skipFile(rel)) continue
                        val dest = File(root, rel).canonicalFile
                        // Never outside filesDir, whatever the entry's name says.
                        if (!dest.path.startsWith(root.path + File.separator)) continue
                        dest.parentFile?.mkdirs()
                        dest.outputStream().use { zip.copyTo(it) }
                    }
                }
            }
        }
    }

    /** The old app may let go: see [finishHandoff]. Only when it is the bridge (has the provider). */
    private fun tellLegacyDone(context: Context, legacy: String) {
        if (context.packageManager.resolveContentProvider(authority(legacy), 0) == null) return
        runCatching { context.contentResolver.call(Uri.parse("content://${authority(legacy)}"), DONE, null, null) }
            .onFailure { Log.w(TAG, "could not tell $legacy the move is done", it) }
    }

    /**
     * After the move: offer to remove the old app, so it and this one never
     * both run an engine. Android asks the user; asked again at each start
     * while the old app is still there.
     */
    fun askToRemoveLegacy(context: Context) {
        val legacy = BuildConfig.LEGACY_APP_ID.takeIf { it.isNotBlank() } ?: return
        if (!context.getSharedPreferences(STATE, Context.MODE_PRIVATE).getBoolean(KEY_DONE, false)) return
        if (!installed(context, legacy)) return
        // Again at each start while it is there, in case the first time did not reach it.
        tellLegacyDone(context, legacy)
        runCatching {
            @Suppress("DEPRECATION")
            context.startActivity(Intent(Intent.ACTION_DELETE, Uri.parse("package:$legacy")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }.onFailure { Log.w(TAG, "could not offer removing $legacy", it) }
    }
}

/** What is carried and how, apart from Android so it is tested on the JVM (AppHandoffTest). */
object HandoffRules {
    /** Preferences never carried: per-install state, logs, stores carried as values, library state. */
    fun skipPrefs(name: String): Boolean =
        // gd-hub-push: a push endpoint belongs to one package; the new app registers its own.
        name in setOf("gold-desk-update", "gd-device-logs", "gd-handoff", "gd-hub-push", CredentialVault.PREFS) ||
            name in AppHandoff.SECURE_STORES ||
            name.startsWith("__androidx_security") ||
            name.startsWith("androidx.") || name.startsWith("com.google.") || name.startsWith("WebView")

    /** Files never carried: downloaded models (fetched again), logs and crash reports of the old app. */
    fun skipFile(rel: String): Boolean {
        val parts = rel.split('/')
        if (rel.isEmpty() || parts.any { it == ".." || it.isEmpty() }) return true
        return parts.first() in setOf("models", "crash-hub", "device-logs.json")
    }

    /** A preferences map as typed JSON: {"key": {"t": "s|b|i|l|f|ss", "v": ...}}. */
    fun encodePrefs(all: Map<String, *>): JsonObject = buildJsonObject {
        for ((k, v) in all) {
            val typed = when (v) {
                is String -> buildJsonObject { put("t", "s"); put("v", v) }
                is Boolean -> buildJsonObject { put("t", "b"); put("v", v) }
                is Int -> buildJsonObject { put("t", "i"); put("v", v) }
                is Long -> buildJsonObject { put("t", "l"); put("v", v) }
                is Float -> buildJsonObject { put("t", "f"); put("v", v.toString()) }
                is Set<*> -> buildJsonObject { put("t", "ss"); put("v", JsonArray(v.filterIsInstance<String>().map(::JsonPrimitive))) }
                else -> null
            }
            if (typed != null) put(k, typed)
        }
    }

    /** [encodePrefs] back into [edit]. An entry it cannot read is skipped. */
    fun applyPrefs(obj: JsonObject, edit: SharedPreferences.Editor) {
        for ((k, e) in obj) runCatching {
            val o = e.jsonObject
            val v = o["v"] ?: return@runCatching
            when (o["t"]?.jsonPrimitive?.contentOrNull) {
                "s" -> edit.putString(k, v.jsonPrimitive.content)
                "b" -> edit.putBoolean(k, v.jsonPrimitive.booleanOrNull ?: return@runCatching)
                "i" -> edit.putInt(k, v.jsonPrimitive.content.toInt())
                "l" -> edit.putLong(k, v.jsonPrimitive.content.toLong())
                "f" -> edit.putFloat(k, v.jsonPrimitive.content.toFloat())
                "ss" -> edit.putStringSet(k, v.jsonArray.map { it.jsonPrimitive.content }.toSet())
            }
        }
    }
}

/**
 * The bridge build's settings, for its successor alone: the caller must be
 * [BuildConfig.SUCCESSOR_APP_ID] and signed with this app's key. Every other
 * build has no successor and gives nothing.
 */
class HandoffProvider : ContentProvider() {
    override fun onCreate(): Boolean = true

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val context = context ?: throw FileNotFoundException()
        if (mode != "r") throw FileNotFoundException()
        checkSuccessor(context)
        // The engine is stopped first, so its files are not copied mid-write.
        AppHandoff.quietStop(context)
        Thread.sleep(800)
        val zip = AppHandoff.export(context)
        // Open, then unlink: the reader keeps the file through its descriptor and nothing is left behind.
        return ParcelFileDescriptor.open(zip, ParcelFileDescriptor.MODE_READ_ONLY).also { zip.delete() }
    }

    override fun call(method: String, arg: String?, extras: android.os.Bundle?): android.os.Bundle? {
        val context = context ?: return null
        if (method != AppHandoff.DONE) return null
        checkSuccessor(context)
        AppHandoff.finishHandoff(context)
        return android.os.Bundle()
    }

    private fun checkSuccessor(context: Context) {
        val successor = BuildConfig.SUCCESSOR_APP_ID
        if (successor.isBlank()) throw FileNotFoundException()
        val caller = callingPackage
        if (caller != successor || context.packageManager.checkSignatures(context.packageName, caller) != PackageManager.SIGNATURE_MATCH) {
            throw SecurityException("not this app's successor")
        }
    }

    override fun query(uri: Uri, p: Array<out String>?, s: String?, a: Array<out String>?, o: String?): Cursor? = null
    override fun getType(uri: Uri): String? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, s: String?, a: Array<out String>?): Int = 0
    override fun update(uri: Uri, values: ContentValues?, s: String?, a: Array<out String>?): Int = 0
}
