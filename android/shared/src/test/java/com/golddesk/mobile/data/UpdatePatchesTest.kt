package com.golddesk.mobile.data

import com.github.luben.zstd.ZstdCompressCtx
import com.github.luben.zstd.ZstdDictContentType
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.security.MessageDigest
import kotlin.random.Random

class UpdatePatchesTest {
    private fun sha(b: ByteArray) = MessageDigest.getInstance("SHA-256").digest(b).joinToString("") { "%02x".format(it) }

    private val oldApk = Random(1).nextBytes(200_000)
    private val newApk = oldApk.copyOf().also { b -> for (i in 50_000 until 50_400) b[i] = (b[i] + 1).toByte() } + Random(2).nextBytes(3_000)
    private val patchBytes = byteArrayOf(1, 2, 3, 4)
    private val patch = AppPatch("1.0.1", sha(oldApk), "https://hub/v1/app/t/patch/p.zst", patchBytes.size.toLong(), sha(patchBytes))
    private val release = AppRelease(true, 9, "1.0.9", newApk.size.toLong(), "https://hub/v1/app/t/app.apk", "", sha(newApk), listOf(patch))

    /**
     * Serves fixed bytes per address, as the hub does: the rest of a kept
     * partial file on resume, and a dropped connection after [dropAfter] bytes.
     */
    private class Fake(val files: Map<String, ByteArray>, var dropAfter: Int = Int.MAX_VALUE) : UpdateSource {
        val asked = mutableListOf<String>()
        val resumedFrom = mutableListOf<Long>()
        override suspend fun latest(): AppRelease = error("unused")
        override suspend fun download(url: String, into: File, resume: Boolean) {
            asked += url
            val bytes = files[url] ?: error("update download: HTTP 404")
            if (!resume) into.delete()
            val have = into.length().toInt()
            resumedFrom += have.toLong()
            val end = minOf(bytes.size.toLong(), have.toLong() + dropAfter).toInt()
            into.appendBytes(bytes.copyOfRange(have, end))
            if (end < bytes.size) throw IOException("connection dropped")
        }
    }

    private fun run(source: Fake, applier: PatchApplier, installedSha: String? = sha(oldApk)): Pair<UpdateRoute, ByteArray> {
        val dir = Files.createTempDirectory("upd").toFile()
        val base = File(dir, "base.apk").apply { writeBytes(oldApk) }
        File(dir, "out").mkdirs()
        File(dir, "out/talyon-0123456789abcdef.apk.part").writeBytes(byteArrayOf(7)) // another release's leftover
        val apk = File(dir, "out/talyon.apk")
        val fetcher = UpdateFetcher(source, File(dir, "out"), applier, { base }, { installedSha })
        return try {
            val route = runBlocking { fetcher.fetch(release, apk) }
            assertFalse("no part file is left", File(dir, "out").list()!!.any { it.endsWith(".part") })
            route to apk.readBytes()
        } finally {
            dir.deleteRecursively()
        }
    }

    private val rebuilds = PatchApplier { _, _, out -> out.writeBytes(newApk) }

    @Test fun `a patch is chosen only for the installed APK and a release with a checksum`() {
        assertEquals(patch, UpdateFetcher.choosePatch(release, sha(oldApk)))
        assertEquals("checksums ignore case", patch, UpdateFetcher.choosePatch(release, sha(oldApk).uppercase()))
        assertNull("another build installed", UpdateFetcher.choosePatch(release, sha(newApk)))
        assertNull("installed APK unknown", UpdateFetcher.choosePatch(release, null))
        assertNull("nothing to check the rebuild against", UpdateFetcher.choosePatch(release.copy(sha256 = ""), sha(oldApk)))
        assertNull("no patches published", UpdateFetcher.choosePatch(release.copy(patches = emptyList()), sha(oldApk)))
        assertNull("a patch as big as the APK", UpdateFetcher.choosePatch(release.copy(patches = listOf(patch.copy(size = release.size))), sha(oldApk)))
        assertNull("a patch with no address", UpdateFetcher.choosePatch(release.copy(patches = listOf(patch.copy(url = ""))), sha(oldApk)))
    }

    @Test fun `feeds from before patches still read and offer no patch`() {
        val json = Json { ignoreUnknownKeys = true }
        val old = json.decodeFromString(AppRelease.serializer(), """{"version_code":5,"version_name":"1.0.5","size":10,"url":"u","sha256":"ab"}""")
        assertEquals(emptyList<AppPatch>(), old.patches)
        val new = json.decodeFromString(AppRelease.serializer(),
            """{"version_code":5,"sha256":"ab","patches":[{"from_version":"1.0.4","from_sha256":"cd","url":"p","size":3,"sha256":"ef"}]}""")
        assertEquals(listOf(AppPatch("1.0.4", "cd", "p", 3, "ef")), new.patches)
    }

    @Test fun `a fitting patch is downloaded and rebuilt instead of the APK`() {
        val source = Fake(mapOf(patch.url to patchBytes, release.url to newApk))
        val (route, bytes) = run(source, rebuilds)
        assertEquals(UpdateRoute.Patch, route)
        assertArrayEquals(newApk, bytes)
        assertEquals(listOf(patch.url), source.asked)
    }

    @Test fun `any build other than the patch's base takes the full APK`() {
        val source = Fake(mapOf(patch.url to patchBytes, release.url to newApk))
        val (route, bytes) = run(source, rebuilds, installedSha = sha(byteArrayOf(9)))
        assertEquals(UpdateRoute.Full, route)
        assertArrayEquals(newApk, bytes)
        assertEquals(listOf(release.url), source.asked)
    }

    @Test fun `a patch that fails anywhere falls back to the full APK`() {
        val cases = mapOf(
            "patch missing" to (Fake(mapOf(release.url to newApk)) to rebuilds),
            "patch damaged" to (Fake(mapOf(patch.url to byteArrayOf(1, 2, 3, 5), release.url to newApk)) to rebuilds),
            "rebuild throws" to (Fake(mapOf(patch.url to patchBytes, release.url to newApk)) to PatchApplier { _, _, _ -> throw IOException("corrupt") }),
            "rebuild differs" to (Fake(mapOf(patch.url to patchBytes, release.url to newApk)) to PatchApplier { _, _, out -> out.writeBytes(newApk.copyOf().also { it[0] = 0 }) }),
        )
        for ((name, case) in cases) {
            val (route, bytes) = run(case.first, case.second)
            assertEquals(name, UpdateRoute.Full, route)
            assertArrayEquals(name, newApk, bytes)
            assertEquals(name, release.url, case.first.asked.last())
        }
    }

    @Test fun `a dropped download keeps its partial file and the next run resumes it`() {
        val dir = Files.createTempDirectory("upd").toFile()
        try {
            val source = Fake(mapOf(release.url to newApk), dropAfter = 100_000)
            val apk = File(dir, "talyon.apk")
            val fetcher = UpdateFetcher(source, dir, rebuilds, { null }, { null })
            val first = runCatching { runBlocking { fetcher.fetch(release, apk) } }
            assertTrue("a network failure is reported for a retry", first.exceptionOrNull() is IOException)
            assertEquals(100_000L, File(dir, UpdateFetcher.fullPart(release)).length())
            assertFalse(apk.exists())
            source.dropAfter = Int.MAX_VALUE
            assertEquals(UpdateRoute.Full, runBlocking { fetcher.fetch(release, apk) })
            assertEquals(listOf(0L, 100_000L), source.resumedFrom)
            assertArrayEquals(newApk, apk.readBytes())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test fun `a dropped patch download is retried later, not swapped for the full APK`() {
        val dir = Files.createTempDirectory("upd").toFile()
        try {
            val base = File(dir, "base.apk").apply { writeBytes(oldApk) }
            val source = Fake(mapOf(patch.url to patchBytes, release.url to newApk), dropAfter = 2)
            val fetcher = UpdateFetcher(source, File(dir, "out"), rebuilds, { base }, { sha(oldApk) })
            assertTrue(runCatching { runBlocking { fetcher.fetch(release, File(dir, "out/talyon.apk")) } }.exceptionOrNull() is IOException)
            assertEquals(listOf(patch.url), source.asked)
            source.dropAfter = Int.MAX_VALUE
            assertEquals(UpdateRoute.Patch, runBlocking { fetcher.fetch(release, File(dir, "out/talyon.apk")) })
            assertEquals(listOf(0L, 2L), source.resumedFrom)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test fun `a full APK that does not match the release is refused`() {
        val source = Fake(mapOf(release.url to newApk.copyOf().also { it[10] = 0 }))
        val result = runCatching { run(source, rebuilds, installedSha = null) }
        assertTrue(result.exceptionOrNull()?.message.orEmpty().contains("did not match"))
    }

    @Test fun `zstd rebuilds the new APK from the installed one and a patch-from frame`() {
        // What build.sh's `zstd --patch-from=old new` writes: a frame against the old APK as raw content.
        val frame = ZstdCompressCtx().use { ctx ->
            ctx.setLevel(19).setLong(27).loadDict(oldApk, ZstdDictContentType.RAW_CONTENT).compress(newApk)
        }
        assertTrue("the patch is far smaller than the APK: ${frame.size}", frame.size < newApk.size / 10)
        val dir = Files.createTempDirectory("zst").toFile()
        try {
            val base = File(dir, "base.apk").apply { writeBytes(oldApk) }
            val p = File(dir, "p.zst").apply { writeBytes(frame) }
            val out = File(dir, "out.apk")
            ZstdPatchApplier.apply(base, p, out)
            assertArrayEquals(newApk, out.readBytes())
            val wrongBase = File(dir, "other.apk").apply { writeBytes(newApk) }
            assertTrue("the wrong base fails or rebuilds something else",
                runCatching { ZstdPatchApplier.apply(wrongBase, p, out); out.readBytes().contentEquals(newApk) }.getOrDefault(false).not())
        } finally {
            dir.deleteRecursively()
        }
    }
}
