package com.golddesk.mobile.orderflow.sources

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import javax.crypto.AEADBadTagException

class CredentialVaultTest {
    /** Stands in for the Keystore: binds each blob to its name and scrambles the text. */
    private class FakeCipher : SecretCipher {
        var encryptions = 0
        override fun encrypt(plain: ByteArray, aad: ByteArray): ByteArray {
            encryptions++
            return aad + byteArrayOf(0) + plain.map { (it.toInt() xor 0x5A).toByte() }.toByteArray()
        }

        override fun decrypt(blob: ByteArray, aad: ByteArray): ByteArray {
            if (blob.size <= aad.size || !blob.copyOfRange(0, aad.size).contentEquals(aad) || blob[aad.size] != 0.toByte()) throw AEADBadTagException()
            return blob.copyOfRange(aad.size + 1, blob.size).map { (it.toInt() xor 0x5A).toByte() }.toByteArray()
        }
    }

    private class MapStore : VaultStore {
        val map = LinkedHashMap<String, String>()
        override fun get(key: String) = map[key]
        override fun put(key: String, value: String) { map[key] = value }
        override fun remove(key: String) { map.remove(key) }
        override fun keys(): Set<String> = map.keys.toSet()
    }

    private val creds = GoldCredentials(GoldProvider.DXFEED, mapOf("endpoint" to "wss://feed.example/dxlink-ws", "token" to "s3cret-token", "order_source" to "GLBX"))

    @Test fun savesOnlyCiphertextAndReadsItBack() {
        val store = MapStore()
        val cipher = FakeCipher()
        val v = CredentialVault(store, cipher)
        v.save(creds)
        assertEquals(3, cipher.encryptions)
        assertTrue(store.map.values.none { it.contains("s3cret-token") })
        assertTrue(store.map.keys.all { it.startsWith("cred.dxfeed.") })
        assertTrue(v.has(GoldProvider.DXFEED))
        assertEquals(VaultRead.Found(creds), v.read(GoldProvider.DXFEED))
        assertEquals(VaultRead.Empty, v.read(GoldProvider.DATABENTO))
    }

    @Test fun savingAgainReplacesAndBlankFieldsAreNotKept() {
        val store = MapStore()
        val v = CredentialVault(store, FakeCipher())
        v.save(creds)
        v.save(GoldCredentials(GoldProvider.DXFEED, mapOf("endpoint" to "wss://other", "token" to "t2", "order_source" to " ")))
        val read = v.read(GoldProvider.DXFEED) as VaultRead.Found
        assertEquals(mapOf("endpoint" to "wss://other", "token" to "t2"), read.credentials.values)
        assertEquals("glbx", read.credentials["order_source"])
    }

    @Test fun unreadableCiphertextIsClearedNotCrashed() {
        val store = MapStore()
        val v = CredentialVault(store, FakeCipher())
        v.save(creds)
        // A blob moved to another field's name no longer verifies (as after a Keystore key is lost).
        store.map["cred.dxfeed.token"] = store.map.getValue("cred.dxfeed.endpoint")
        val read = v.read(GoldProvider.DXFEED)
        assertTrue(read is VaultRead.Lost)
        assertFalse(v.has(GoldProvider.DXFEED))
        assertTrue(store.map.isEmpty())
        // Not even base64.
        store.map["cred.dxfeed.token"] = "v1:@@@"
        assertTrue(v.read(GoldProvider.DXFEED) is VaultRead.Lost)
    }

    @Test fun clearingOneProviderLeavesTheOther() {
        val store = MapStore()
        val v = CredentialVault(store, FakeCipher())
        v.save(creds)
        v.save(GoldCredentials(GoldProvider.DATABENTO, mapOf("api_key" to "db-ABCDEFGHIJKLMNOPQRSTUVWXYZ123")))
        v.clear(GoldProvider.DXFEED)
        assertFalse(v.has(GoldProvider.DXFEED))
        assertTrue(v.has(GoldProvider.DATABENTO))
        assertFalse(VaultRead.Found(creds).toString().contains("s3cret-token"))
    }
}
