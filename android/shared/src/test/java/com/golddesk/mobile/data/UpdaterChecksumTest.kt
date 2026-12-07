package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class UpdaterChecksumTest {
    private val abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"

    @Test
    fun sameChecksumMatchesInAnyCase() {
        assertTrue(Updater.matches(abc, abc))
        assertTrue(Updater.matches(abc.uppercase(), abc))
        assertTrue(Updater.matches(abc, abc.uppercase()))
    }

    @Test
    fun differentChecksumDoesNotMatch() {
        assertFalse(Updater.matches(abc, abc.replaceFirst('b', 'c')))
        assertFalse(Updater.matches(abc, ""))
    }

    @Test
    fun blankExpectedNeverMatches() {
        // "Not checked" is decided by the caller (blank sha256 skips the check); matches itself is strict.
        assertFalse(Updater.matches("", abc))
        assertFalse(Updater.matches("  ", abc))
    }

    @Test
    fun sha256HexOfKnownContent() {
        val f = File.createTempFile("sha", ".bin")
        try {
            f.writeText("abc")
            assertEquals(abc, Updater.sha256Hex(f))
        } finally {
            f.delete()
        }
    }

    @Test
    fun sha256HexReadsFilesLargerThanOneChunk() {
        val f = File.createTempFile("sha", ".bin")
        try {
            val bytes = ByteArray(200_000) { (it % 251).toByte() }
            f.writeBytes(bytes)
            val expected = java.security.MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
            assertEquals(expected, Updater.sha256Hex(f))
        } finally {
            f.delete()
        }
    }

    @Test
    fun feedWithoutSha256StillParses() {
        val json = Json { ignoreUnknownKeys = true }
        val old = json.decodeFromString(AppRelease.serializer(), """{"version_code": 7, "version_name": "1.0.7", "size": 10, "url": "u"}""")
        assertEquals("", old.sha256)
        assertEquals(7L, old.versionCode)
        val new = json.decodeFromString(AppRelease.serializer(), """{"version_code": 7, "size": 10, "sha256": "$abc", "url": "u"}""")
        assertEquals(abc, new.sha256)
    }
}
