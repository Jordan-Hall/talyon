package com.golddesk.mobile.models

import com.google.crypto.tink.subtle.Ed25519Sign
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.util.Base64

class ModelManifestTest {
    private val sha = "a".repeat(64)

    private fun manifest(version: String = "2", name: String = "m.bin", sh: String = sha, extra: String = ""): ByteArray =
        ("{\"format\":1,\"models\":[{\"id\":\"tiny-voca\",\"version\":\"$version\"," +
            "\"files\":[{\"name\":\"$name\",\"size\":10,\"sha256\":\"$sh\"$extra}]}]}").toByteArray()

    private fun hex(s: String) = s.chunked(2).map { it.toInt(16).toByte() }.toByteArray()

    @Test fun parsesAManifest() {
        val m = ManifestCheck.parse(manifest(extra = ",\"path\":\"m-v2.bin\""))
        val f = m.model("tiny-voca")!!
        assertEquals("2", f.version)
        assertEquals("m.bin", f.files[0].name)
        assertEquals("m-v2.bin", f.files[0].toSpec().servedAs)
        assertNull(m.model("nope"))
    }

    @Test fun refusesWhatTheAppShouldNotActOn() {
        listOf(
            manifest(version = "2.x"),
            manifest(version = ""),
            manifest(name = "../evil"),
            manifest(name = "a/b"),
            manifest(sh = "xyz"),
            manifest(sh = "A".repeat(64)),
            "not json".toByteArray(),
            "{\"format\":2,\"models\":[]}".toByteArray(),
            "{\"format\":1,\"models\":[{\"id\":\"a\",\"version\":\"1\",\"files\":[]}]}".toByteArray(),
        ).forEach { bytes ->
            try {
                ManifestCheck.parse(bytes)
                fail("accepted " + String(bytes))
            } catch (e: ManifestException) {
                // expected
            }
        }
    }

    @Test fun acceptsAGoodSignature() {
        val kp = Ed25519Sign.KeyPair.newKeyPair()
        val data = manifest()
        val sig = Ed25519Sign(kp.privateKey).sign(data)
        assertTrue(ManifestCheck.signatureValid(data, sig, kp.publicKey))
        assertNotNull(ManifestCheck.parseVerified(data, sig, kp.publicKey))
        // The signature may also be served as base64 text.
        assertTrue(ManifestCheck.signatureValid(data, (Base64.getEncoder().encodeToString(sig) + "\n").toByteArray(), kp.publicKey))
    }

    @Test fun rejectsBadSignatures() {
        val kp = Ed25519Sign.KeyPair.newKeyPair()
        val other = Ed25519Sign.KeyPair.newKeyPair()
        val data = manifest()
        val sig = Ed25519Sign(kp.privateKey).sign(data)
        // changed manifest
        assertFalse(ManifestCheck.signatureValid(manifest(version = "3"), sig, kp.publicKey))
        // somebody else's key
        assertFalse(ManifestCheck.signatureValid(data, Ed25519Sign(other.privateKey).sign(data), kp.publicKey))
        // damaged, truncated, empty, zeroes
        assertFalse(ManifestCheck.signatureValid(data, sig.copyOf().also { it[5] = (it[5] + 1).toByte() }, kp.publicKey))
        assertFalse(ManifestCheck.signatureValid(data, sig.copyOf(10), kp.publicKey))
        assertFalse(ManifestCheck.signatureValid(data, ByteArray(0), kp.publicKey))
        assertNull(ManifestCheck.parseVerified(data, ByteArray(64), kp.publicKey))
        // a manifest signed by some other key fails against the key built into the app
        assertNull(ManifestCheck.parseVerified(data, sig))
    }

    @Test fun signedButMalformedIsStillRefused() {
        val kp = Ed25519Sign.KeyPair.newKeyPair()
        val data = manifest(sh = "short")
        assertNull(ManifestCheck.parseVerified(data, Ed25519Sign(kp.privateKey).sign(data), kp.publicKey))
    }

    /** RFC 8032 section 7.1, test 1 (empty message): a signature made by another implementation. */
    @Test fun matchesRfc8032Vector() {
        val pk = hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
        val sig = hex("e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b")
        assertTrue(ManifestCheck.signatureValid(ByteArray(0), sig, pk))
        assertFalse(ManifestCheck.signatureValid(byteArrayOf(1), sig, pk))
    }

    @Test fun theKeyInTheAppIsAnEd25519PublicKey() {
        assertEquals(32, ModelManifestKey.bytes().size)
    }
}
