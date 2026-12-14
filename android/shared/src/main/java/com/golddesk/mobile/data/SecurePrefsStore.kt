package com.golddesk.mobile.data

import android.content.Context
import android.content.SharedPreferences
import android.util.Log
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import java.io.File
import java.security.KeyStore
import java.util.concurrent.ConcurrentHashMap

/**
 * Background coroutine scope with a [SupervisorJob] and [CoroutineExceptionHandler]
 * so an unexpected failure in background sync, widget refresh, or telemetry never
 * crashes the host Android process.
 */
internal fun safeBackgroundScope(
    tag: String,
    dispatcher: CoroutineDispatcher = Dispatchers.IO,
): CoroutineScope {
    val handler = CoroutineExceptionHandler { _, error ->
        Log.e(tag, "Uncaught background coroutine error", error)
    }
    return CoroutineScope(SupervisorJob() + dispatcher + handler)
}

/**
 * Process-wide cache and Keystore-corruption recovery for [EncryptedSharedPreferences].
 *
 * Opening [EncryptedSharedPreferences] concurrently from multiple threads (UI, foreground
 * service, widgets, WorkManager) or after an Android Keystore hiccup/backup restore can
 * throw [GeneralSecurityException] / Tink protobuf exceptions and trap the app in a
 * startup crash loop. Caching one instance per file per process prevents concurrent
 * keyset races and repeated main-thread decryption, while bounded recovery prevents
 * permanent boot loops.
 */
object SecurePrefsStore {
    private const val TAG = "SecurePrefsStore"
    private const val ANDROID_KEYSTORE = "AndroidKeyStore"
    private const val MASTER_KEY_ALIAS = "_androidx_security_master_key_"

    private val lock = Any()
    private val cache = ConcurrentHashMap<String, SharedPreferences>()

    /** Open (or return the cached) encrypted [SharedPreferences] named [name]. */
    fun open(context: Context, name: String): SharedPreferences {
        cache[name]?.let { return it }
        val app = context.applicationContext ?: context
        return synchronized(lock) {
            cache[name]?.let { return@synchronized it }
            val prefs = openWithRecovery(
                name = name,
                openEncrypted = { createEncrypted(app, name) },
                clearCorrupted = { resetEncryptedStore(app, name) },
                openFallback = { app.getSharedPreferences("${name}-fallback", Context.MODE_PRIVATE) },
                onWarn = { msg, err -> Log.w(TAG, msg, err) },
            )
            cache[name] = prefs
            prefs
        }
    }

    /**
     * Pure recovery state machine (tested off-device in [SecurePrefsStoreTest]):
     * 1. Try opening the encrypted store.
     * 2. On failure, retry once directly (survives transient Keystore IPC hiccups without data loss).
     * 3. If still failing, clear the corrupted prefs/keyset and recreate the encrypted store.
     * 4. If the device Keystore itself refuses creation, fall back to a private store so the app stays usable.
     */
    internal fun <T> openWithRecovery(
        name: String,
        openEncrypted: () -> T,
        clearCorrupted: () -> Unit,
        openFallback: () -> T,
        onWarn: (String, Throwable) -> Unit = { _, _ -> },
    ): T {
        val first = runCatching(openEncrypted)
        if (first.isSuccess) return first.getOrThrow()
        onWarn("Encrypted prefs '$name' failed on first open; retrying once", first.exceptionOrNull()!!)

        val retry = runCatching(openEncrypted)
        if (retry.isSuccess) return retry.getOrThrow()
        onWarn("Encrypted prefs '$name' failed after retry; resetting corrupted store", retry.exceptionOrNull()!!)

        runCatching(clearCorrupted).onFailure {
            onWarn("Failed clearing corrupted encrypted prefs '$name'", it)
        }
        val recreated = runCatching(openEncrypted)
        if (recreated.isSuccess) return recreated.getOrThrow()
        onWarn("Encrypted prefs '$name' unavailable after reset; using private fallback", recreated.exceptionOrNull()!!)
        return openFallback()
    }

    private fun createEncrypted(context: Context, name: String): SharedPreferences {
        val key = MasterKey.Builder(context)
            .setKeyScheme(MasterKey.KeyScheme.AES256_GCM)
            .build()
        return EncryptedSharedPreferences.create(
            context,
            name,
            key,
            EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
            EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM,
        )
    }

    private fun resetEncryptedStore(context: Context, name: String) {
        runCatching { context.deleteSharedPreferences(name) }
        runCatching {
            val prefsFile = File(context.applicationInfo.dataDir, "shared_prefs/$name.xml")
            if (prefsFile.exists()) prefsFile.delete()
            val bakFile = File(context.applicationInfo.dataDir, "shared_prefs/$name.xml.bak")
            if (bakFile.exists()) bakFile.delete()
        }
        runCatching {
            val ks = KeyStore.getInstance(ANDROID_KEYSTORE)
            ks.load(null)
            if (ks.containsAlias(MASTER_KEY_ALIAS)) {
                ks.deleteEntry(MASTER_KEY_ALIAS)
            }
        }
    }
}
