package com.golddesk.mobile.orderflow.sources

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Encrypts and decrypts small secrets. [aad] binds a ciphertext to the name it is stored under. */
interface SecretCipher {
    fun encrypt(plain: ByteArray, aad: ByteArray): ByteArray
    fun decrypt(blob: ByteArray, aad: ByteArray): ByteArray
}

/** Where ciphertext is kept: text by key. */
interface VaultStore {
    fun get(key: String): String?
    fun put(key: String, value: String)
    fun remove(key: String)
    fun keys(): Set<String>
}

/**
 * AES-256-GCM with a key that lives in the Android Keystore and never leaves
 * it. A fresh 12-byte IV per encryption, stored in front of the ciphertext.
 */
class KeystoreCipher(private val alias: String = ALIAS) : SecretCipher {
    private fun key(): SecretKey {
        val ks = KeyStore.getInstance(PROVIDER).apply { load(null) }
        (ks.getKey(alias, null) as? SecretKey)?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER)
        gen.init(
            KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return gen.generateKey()
    }

    override fun encrypt(plain: ByteArray, aad: ByteArray): ByteArray {
        val c = Cipher.getInstance(TRANSFORM)
        c.init(Cipher.ENCRYPT_MODE, key())
        c.updateAAD(aad)
        val iv = c.iv
        check(iv.size == IV_BYTES)
        return iv + c.doFinal(plain)
    }

    override fun decrypt(blob: ByteArray, aad: ByteArray): ByteArray {
        require(blob.size > IV_BYTES)
        val c = Cipher.getInstance(TRANSFORM)
        c.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, blob, 0, IV_BYTES))
        c.updateAAD(aad)
        return c.doFinal(blob, IV_BYTES, blob.size - IV_BYTES)
    }

    companion object {
        const val ALIAS = "talyon-gold-data"
        private const val PROVIDER = "AndroidKeyStore"
        private const val TRANSFORM = "AES/GCM/NoPadding"
        private const val IV_BYTES = 12
    }
}

/** Plain preferences holding only ciphertext. The app sets allowBackup="false", so it is never copied off the phone. */
class PrefsVaultStore(private val prefs: SharedPreferences) : VaultStore {
    override fun get(key: String): String? = prefs.getString(key, null)
    override fun put(key: String, value: String) { prefs.edit().putString(key, value).apply() }
    override fun remove(key: String) { prefs.edit().remove(key).apply() }
    override fun keys(): Set<String> = prefs.all.keys.toSet()
}

/** What reading the vault found. */
sealed interface VaultRead {
    data object Empty : VaultRead
    data class Found(val credentials: GoldCredentials) : VaultRead
    /** Stored but no longer readable (the phone's key changed, say): cleared, enter it again. */
    data class Lost(val why: String) : VaultRead
}

/**
 * The member's provider credentials, on this phone only. Every field is
 * encrypted on its own, tied to its provider and field name. Nothing here is
 * logged, sent to the hub or copied anywhere else.
 */
class CredentialVault(private val store: VaultStore, private val cipher: SecretCipher) {

    fun save(c: GoldCredentials) {
        clear(c.provider)
        for (f in c.provider.fields) {
            val v = c.values[f.key]?.trim().orEmpty()
            if (v.isEmpty()) continue
            val name = keyFor(c.provider, f.key)
            val blob = cipher.encrypt(v.toByteArray(Charsets.UTF_8), name.toByteArray(Charsets.UTF_8))
            store.put(name, VERSION + Base64.getEncoder().encodeToString(blob))
        }
    }

    fun read(p: GoldProvider): VaultRead {
        val out = HashMap<String, String>()
        for (f in p.fields) {
            val name = keyFor(p, f.key)
            val stored = store.get(name) ?: continue
            val plain = runCatching {
                require(stored.startsWith(VERSION))
                val blob = Base64.getDecoder().decode(stored.substring(VERSION.length))
                String(cipher.decrypt(blob, name.toByteArray(Charsets.UTF_8)), Charsets.UTF_8)
            }.getOrNull()
            if (plain == null) {
                clear(p)
                return VaultRead.Lost("Your saved ${p.title} details could no longer be read on this phone, so they were removed. Please enter them again.")
            }
            out[f.key] = plain
        }
        return if (out.isEmpty()) VaultRead.Empty else VaultRead.Found(GoldCredentials(p, out))
    }

    /**
     * Every stored field, decrypted, by its key: only for handing this
     * phone's vault to the same brand's app under a new id (AppHandoff.kt),
     * whose own Keystore key encrypts it again in [importPlain]. A field that
     * no longer decrypts is left out.
     */
    fun exportPlain(): Map<String, String> = store.keys().filter { it.startsWith("cred.") }.mapNotNull { name ->
        val stored = store.get(name) ?: return@mapNotNull null
        runCatching {
            require(stored.startsWith(VERSION))
            val blob = Base64.getDecoder().decode(stored.substring(VERSION.length))
            name to String(cipher.decrypt(blob, name.toByteArray(Charsets.UTF_8)), Charsets.UTF_8)
        }.getOrNull()
    }.toMap()

    /** What [exportPlain] gave, encrypted with this app's key. */
    fun importPlain(fields: Map<String, String>) {
        for ((name, v) in fields) {
            if (!name.startsWith("cred.") || v.isEmpty()) continue
            val blob = cipher.encrypt(v.toByteArray(Charsets.UTF_8), name.toByteArray(Charsets.UTF_8))
            store.put(name, VERSION + Base64.getEncoder().encodeToString(blob))
        }
    }

    fun has(p: GoldProvider): Boolean = p.fields.any { store.get(keyFor(p, it.key)) != null }

    fun clear(p: GoldProvider) {
        val prefix = "cred.${p.id}."
        for (k in store.keys()) if (k.startsWith(prefix)) store.remove(k)
    }

    companion object {
        private const val VERSION = "v1:"
        const val PREFS = "gold-data-vault"

        fun keyFor(p: GoldProvider, field: String) = "cred.${p.id}.$field"

        fun create(context: Context): CredentialVault = CredentialVault(
            PrefsVaultStore(context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)),
            KeystoreCipher(),
        )
    }
}
