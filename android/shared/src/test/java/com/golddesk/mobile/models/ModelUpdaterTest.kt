package com.golddesk.mobile.models

import com.golddesk.mobile.engine.ModelConfig
import com.golddesk.mobile.voice.VoiceFile
import com.google.crypto.tink.subtle.Ed25519Sign
import kotlinx.coroutines.runBlocking
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.io.File
import java.nio.file.Files

class ModelUpdaterTest {
    private val server = MockWebServer()
    private val served = HashMap<String, ByteArray>()
    private val seen = ArrayList<Pair<String, String?>>() // path, Range header
    private var ignoreRange = false
    private lateinit var root: File
    private val keys = Ed25519Sign.KeyPair.newKeyPair()

    private fun bytes(seed: Int, n: Int) = ByteArray(n) { ((it * 31 + seed) % 251).toByte() }
    private fun spec(name: String, data: ByteArray, servedAs: String = name) =
        VoiceFile(name, data.size.toLong(), ModelConfig.sha256Hex(data), servedAs)

    private val a1 = bytes(1, 50_000)
    private val b1 = bytes(2, 70_000)
    private val b2 = bytes(3, 80_000)
    private val def = ModelDef("m", "M", "mdir", "1", listOf(spec("a.bin", a1), spec("b.bin", b1)))

    @Before fun start() {
        root = Files.createTempDirectory("models").toFile()
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val name = request.path!!.removePrefix("/v1/models/")
                seen.add(name to request.getHeader("Range"))
                val all = served[name] ?: return MockResponse().setResponseCode(404)
                val range = request.getHeader("Range")?.takeIf { !ignoreRange }
                if (range == null) return MockResponse().setBody(Buffer().write(all))
                val from = range.removePrefix("bytes=").removeSuffix("-").toLong()
                if (from >= all.size) return MockResponse().setResponseCode(416)
                return MockResponse().setResponseCode(206)
                    .setHeader("Content-Range", "bytes $from-${all.size - 1}/${all.size}")
                    .setBody(Buffer().write(all.copyOfRange(from.toInt(), all.size)))
            }
        }
        server.start()
    }

    @After fun done() {
        server.shutdown()
        root.deleteRecursively()
    }

    private fun updater() = ModelUpdater(root, server.url("/").toString(), OkHttpClient(), keys.publicKey)
    private fun store() = ModelStore(root, def)
    private fun sync(manifest: Manifest?, onProgress: (Long, Long) -> Unit = { _, _ -> }) = runBlocking { updater().sync(def, manifest, onProgress) }

    private fun manifestV2(b: ByteArray = b2, claimed: ByteArray = b) = Manifest(
        1,
        listOf(ManifestModel("m", "2", listOf(
            ManifestFile("a.bin", a1.size.toLong(), ModelConfig.sha256Hex(a1)),
            ManifestFile("b.bin", claimed.size.toLong(), ModelConfig.sha256Hex(claimed), path = "b-v2.bin"),
        ))),
    )

    private fun content(i: ModelStore.Installed, name: String) = File(i.dir, name).readBytes().toList()

    @Test fun firstDownloadUsesTheBuiltInFilesWhenThereIsNoManifest() {
        served["a.bin"] = a1; served["b.bin"] = b1
        val progress = ArrayList<Pair<Long, Long>>()
        val r = sync(null) { d, t -> progress.add(d to t) }
        assertEquals(ModelUpdater.Result.Updated("1"), r)
        val cur = store().current()!!
        assertEquals("1", cur.version)
        assertEquals(a1.toList(), content(cur, "a.bin"))
        assertEquals((a1.size + b1.size).toLong(), progress.last().second)
        assertEquals(progress.last().second, progress.last().first)
        // nothing is left in the stage and a second run does nothing
        assertFalse(store().stage.exists())
        assertEquals(ModelUpdater.Result.UpToDate, sync(null))
    }

    @Test fun aPhoneWithTheOldLayoutKeepsWorking() {
        File(root, "mdir").mkdirs()
        File(root, "mdir/a.bin").writeBytes(a1)
        File(root, "mdir/b.bin").writeBytes(b1)
        val cur = store().current()!!
        assertEquals("1", cur.version)
        assertEquals(File(root, "mdir"), cur.dir)
        assertEquals(ModelUpdater.Result.UpToDate, sync(null))
        assertTrue(seen.isEmpty())
    }

    @Test fun anUpdateDownloadsOnlyTheChangedFileAndRemovesTheOldVersion() {
        File(root, "mdir").mkdirs()
        File(root, "mdir/a.bin").writeBytes(a1)
        File(root, "mdir/b.bin").writeBytes(b1)
        served["b-v2.bin"] = b2
        val r = sync(manifestV2())
        assertEquals(ModelUpdater.Result.Updated("2"), r)
        assertEquals(listOf<Pair<String, String?>>("b-v2.bin" to null), seen)
        val cur = store().current()!!
        assertEquals("2", cur.version)
        assertEquals(a1.toList(), content(cur, "a.bin"))
        assertEquals(b2.toList(), content(cur, "b.bin"))
        assertEquals("b-v2.bin", cur.files.first { it.name == "b.bin" }.servedAs)
        // the old files are gone, only the new version's folder and the pointer remain
        assertFalse(File(root, "mdir/a.bin").exists())
        assertFalse(File(root, "mdir/b.bin").exists())
        assertEquals(setOf(cur.dir.name, "current.json"), File(root, "mdir").list()!!.toSet())
        // and a later run with the same manifest does nothing
        assertEquals(ModelUpdater.Result.UpToDate, sync(manifestV2()))
        // a manifest from the past never takes the phone back
        val older = manifestV2().let { Manifest(1, listOf(it.models[0].copy(version = "1"))) }
        assertEquals(ModelUpdater.Result.UpToDate, sync(older))
    }

    @Test fun aChecksumMismatchKeepsTheOldFilesInUse() {
        File(root, "mdir").mkdirs()
        File(root, "mdir/a.bin").writeBytes(a1)
        File(root, "mdir/b.bin").writeBytes(b1)
        // the manifest promises b2 but the server hands out different bytes of the same length
        val tampered = b2.copyOf().also { it[100] = (it[100] + 1).toByte() }
        served["b-v2.bin"] = tampered
        val r = sync(manifestV2(b2))
        assertTrue(r is ModelUpdater.Result.Failed)
        assertFalse((r as ModelUpdater.Result.Failed).retry)
        val cur = store().current()!!
        assertEquals("1", cur.version)
        assertEquals(b1.toList(), content(cur, "b.bin"))
        assertEquals(a1.toList(), content(cur, "a.bin"))
        // the bad download is thrown away
        assertEquals(emptyList<String>(), File(root, "mdir/.stage").list()?.filter { it.endsWith(".part") || it == "b.bin" } ?: emptyList<String>())
        assertFalse(File(root, "mdir/current.json").exists())
    }

    @Test fun aWrongSizeIsAMismatchToo() {
        served["a.bin"] = a1; served["b.bin"] = b1 + byteArrayOf(1, 2, 3)
        val r = sync(null)
        assertTrue(r is ModelUpdater.Result.Failed)
        assertNull(store().current())
    }

    @Test fun aDroppedDownloadResumesFromWhereItGot() {
        served["a.bin"] = a1; served["b.bin"] = b1
        val spec = def.builtinFiles[0]
        val st = store()
        st.stage.mkdirs()
        st.partFile(spec).writeBytes(a1.copyOf(12_345))
        val r = sync(null)
        assertEquals(ModelUpdater.Result.Updated("1"), r)
        assertEquals("a.bin" to "bytes=12345-", seen.first { it.first == "a.bin" })
        assertEquals(a1.toList(), content(store().current()!!, "a.bin"))
    }

    @Test fun aServerThatIgnoresRangeStartsOver() {
        ignoreRange = true
        served["a.bin"] = a1; served["b.bin"] = b1
        val spec = def.builtinFiles[0]
        val st = store()
        st.stage.mkdirs()
        st.partFile(spec).writeBytes(ByteArray(12_345) { 9 }) // junk that must not survive
        assertEquals(ModelUpdater.Result.Updated("1"), sync(null))
        assertEquals(a1.toList(), content(store().current()!!, "a.bin"))
    }

    @Test fun aPartialFileOfAnOldTargetIsNotResumedIntoTheNewOne() {
        served["a.bin"] = a1; served["b-v2.bin"] = b2
        val st = store()
        st.stage.mkdirs()
        val stale = spec("b.bin", b1) // a partial for the old content of b.bin
        st.partFile(stale).writeBytes(b1.copyOf(5_000))
        val r = sync(manifestV2())
        assertEquals(ModelUpdater.Result.Updated("2"), r)
        assertEquals("b-v2.bin" to null, seen.first { it.first == "b-v2.bin" })
        assertEquals(b2.toList(), content(store().current()!!, "b.bin"))
    }

    @Test fun aNetworkFailureIsRetriedLaterAndLeavesTheOldVersion() {
        File(root, "mdir").mkdirs()
        File(root, "mdir/a.bin").writeBytes(a1)
        File(root, "mdir/b.bin").writeBytes(b1)
        // b-v2.bin is not served: 404
        val r = sync(manifestV2())
        assertTrue(r is ModelUpdater.Result.Failed)
        assertEquals("1", store().current()!!.version)
        assertTrue((r as ModelUpdater.Result.Failed).retry)
    }

    @Test fun aModelTheHubDoesNotHaveYetSaysSoAndIsNotRetried() {
        // Nothing served and nothing on the phone: every file is a 404.
        val r = sync(null)
        assertEquals(ModelUpdater.Result.Failed("M is not available yet.", retry = false), r)
        assertNull(store().current())
        val moonshine = runBlocking { updater().sync(ModelCatalog.MOONSHINE, null) { _, _ -> } }
        assertEquals(ModelUpdater.Result.Failed("Offline voice input is not available yet.", retry = false), moonshine)
    }

    // ---- the manifest itself ------------------------------------------------------------------------------

    private val goodManifest = ("{\"format\":1,\"models\":[{\"id\":\"m\",\"version\":\"2\",\"files\":[" +
        "{\"name\":\"a.bin\",\"size\":10,\"sha256\":\"" + "a".repeat(64) + "\"}]}]}").toByteArray()

    @Test fun aSignedManifestIsFetchedAndCached() = runBlocking {
        served["manifest.json"] = goodManifest
        served["manifest.json.sig"] = Ed25519Sign(keys.privateKey).sign(goodManifest)
        val m = updater().fetchManifest()
        assertNotNull(m)
        assertEquals("2", m!!.model("m")!!.version)
        assertEquals("2", updater().cachedManifest()!!.model("m")!!.version)
    }

    @Test fun anUnsignedOrBadlySignedManifestIsRefusedAndNothingIsCached() = runBlocking {
        served["manifest.json"] = goodManifest
        assertNull(updater().fetchManifest()) // no signature file (404)
        served["manifest.json.sig"] = Ed25519Sign(Ed25519Sign.KeyPair.newKeyPair().privateKey).sign(goodManifest)
        assertNull(updater().fetchManifest()) // signed by someone else
        served["manifest.json.sig"] = Ed25519Sign(keys.privateKey).sign(goodManifest + byteArrayOf(10))
        assertNull(updater().fetchManifest()) // signature of different bytes
        assertNull(updater().cachedManifest())
    }

    @Test fun aTamperedCacheIsNotTrusted() = runBlocking {
        served["manifest.json"] = goodManifest
        served["manifest.json.sig"] = Ed25519Sign(keys.privateKey).sign(goodManifest)
        updater().fetchManifest()
        File(root, "model-manifest/manifest.json").writeBytes(String(goodManifest).replace("\"2\"", "\"9\"").toByteArray())
        assertNull(updater().cachedManifest())
    }
}
