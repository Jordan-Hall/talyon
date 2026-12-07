package com.golddesk.mobile.models

import com.golddesk.mobile.voice.VoiceFile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ModelPlanTest {
    private fun f(name: String, size: Long = 10, sha: Char = 'a') = VoiceFile(name, size, sha.toString().repeat(64))
    private val def = ModelDef("m", "M", "m", "1", listOf(f("a.bin"), f("b.bin")))

    @Test fun nothingInstalledMeansEverything() {
        assertEquals(listOf(f("a.bin"), f("b.bin")), ModelPlan.filesToDownload(null, def.builtinFiles))
    }

    @Test fun onlyChangedFilesAreDownloaded() {
        val target = listOf(f("a.bin"), f("b.bin", sha = 'c'))
        assertEquals(listOf(f("b.bin", sha = 'c')), ModelPlan.filesToDownload(def.builtinFiles, target))
        assertEquals(listOf(f("b.bin", size = 11)), ModelPlan.filesToDownload(def.builtinFiles, listOf(f("a.bin"), f("b.bin", size = 11))))
        assertEquals(emptyList<VoiceFile>(), ModelPlan.filesToDownload(def.builtinFiles, def.builtinFiles))
        // a file the installed set never had
        assertEquals(listOf(f("c.bin")), ModelPlan.filesToDownload(def.builtinFiles, def.builtinFiles + f("c.bin")))
    }

    @Test fun checksumCaseDoesNotMatter() {
        val upper = VoiceFile("a.bin", 10, "A".repeat(64))
        assertTrue(ModelPlan.filesToDownload(listOf(f("a.bin")), listOf(upper)).isEmpty())
    }

    @Test fun resumeOffsetCarriesOnOrStartsOver() {
        assertEquals(0L, ModelPlan.resumeOffset(0, 100))
        assertEquals(40L, ModelPlan.resumeOffset(40, 100))
        assertEquals(100L, ModelPlan.resumeOffset(100, 100)) // complete: only check it
        assertEquals(0L, ModelPlan.resumeOffset(101, 100)) // longer than the file can be: start over
    }

    @Test fun versionsCompareNumerically() {
        assertTrue(ModelVersions.compare("10", "2") > 0)
        assertTrue(ModelVersions.compare("1.1", "1") > 0)
        assertEquals(0, ModelVersions.compare("1.0", "1"))
        assertTrue(ModelVersions.compare("1", "2") < 0)
        assertTrue(ModelVersions.valid("1.2.3"))
        assertFalse(ModelVersions.valid("1..2"))
        assertFalse(ModelVersions.valid("v2"))
    }

    @Test fun neverGoesBackToAnOlderVersion() {
        assertFalse(ModelPlan.updateNeeded("3", def.builtinFiles, "2", listOf(f("a.bin", sha = 'z'), f("b.bin"))))
        assertTrue(ModelPlan.updateNeeded("1", def.builtinFiles, "2", def.builtinFiles))
        assertFalse(ModelPlan.updateNeeded("2", def.builtinFiles, "2", def.builtinFiles))
        assertTrue(ModelPlan.updateNeeded("2", def.builtinFiles, "2", listOf(f("a.bin", sha = 'z'), f("b.bin"))))
    }

    private fun manifest(vararg names: String) =
        Manifest(1, listOf(ManifestModel("m", "2", names.map { ManifestFile(it, 10, "b".repeat(64)) })))

    @Test fun aManifestEntryWithoutTheNamesTheAppNeedsIsIgnored() {
        assertNull(ModelPlan.targetFor(def, manifest("a.bin")))
        assertNull(ModelPlan.targetFor(def, null))
        assertEquals("2", ModelPlan.targetFor(def, manifest("a.bin", "b.bin"))!!.first)
    }

    @Test fun statusWords() {
        val inst = def.builtinFiles
        val newer = "2" to listOf(f("a.bin", sha = 'q'), f("b.bin"))
        assertEquals("Not downloaded", ModelStatus.of(null, null, newer, null).words())
        assertEquals("Downloading 42%", ModelStatus.of(null, null, null, Triple(42L, 100L, false)).words())
        assertEquals("Waiting for Wi-Fi", ModelStatus.of(null, null, null, Triple(0L, 100L, true)).words())
        assertEquals("Ready (version 1)", ModelStatus.of("1", inst, null, null).words())
        assertEquals("Ready (version 1)", ModelStatus.of("1", inst, "1" to inst, null).words())
        assertEquals("Update pending (version 2; version 1 in use)", ModelStatus.of("1", inst, newer, null).words())
        // an update that is being fetched shows as downloading, not as pending
        assertTrue(ModelStatus.of("1", inst, newer, Triple(5L, 10L, false)) is ModelStatus.Downloading)
    }
}
