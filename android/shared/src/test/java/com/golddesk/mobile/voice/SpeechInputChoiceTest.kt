package com.golddesk.mobile.voice

import com.golddesk.mobile.models.ManifestCheck
import com.golddesk.mobile.models.ModelCatalog
import com.golddesk.mobile.models.ModelPlan
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SpeechInputChoiceTest {
    private fun pick(mode: SpeechInputMode, platform: Boolean, installed: Boolean, supported: Boolean = true) =
        SpeechInputChoice.pick(mode, platform, installed, supported)

    @Test fun automaticPrefersThePhonesOwnRecogniser() {
        assertEquals(SpeechEngine.PLATFORM, pick(SpeechInputMode.AUTOMATIC, platform = true, installed = false))
        assertEquals(SpeechEngine.PLATFORM, pick(SpeechInputMode.AUTOMATIC, platform = true, installed = true))
    }

    @Test fun automaticFallsBackToTheOfflineModel() {
        assertEquals(SpeechEngine.OFFLINE, pick(SpeechInputMode.AUTOMATIC, platform = false, installed = true))
        assertEquals(SpeechEngine.OFFLINE_NEEDS_DOWNLOAD, pick(SpeechInputMode.AUTOMATIC, platform = false, installed = false))
    }

    @Test fun offlineModeUsesTheModelEvenWhenThePhoneHasARecogniser() {
        assertEquals(SpeechEngine.OFFLINE, pick(SpeechInputMode.OFFLINE, platform = true, installed = true))
        assertEquals(SpeechEngine.OFFLINE_NEEDS_DOWNLOAD, pick(SpeechInputMode.OFFLINE, platform = true, installed = false))
        assertEquals(SpeechEngine.OFFLINE, pick(SpeechInputMode.OFFLINE, platform = false, installed = true))
    }

    @Test fun aProcessorWithoutTheOfflineLibraryUsesThePhoneOrNothing() {
        assertEquals(SpeechEngine.PLATFORM, pick(SpeechInputMode.OFFLINE, platform = true, installed = false, supported = false))
        assertEquals(SpeechEngine.NONE, pick(SpeechInputMode.AUTOMATIC, platform = false, installed = false, supported = false))
        assertEquals(SpeechEngine.NONE, pick(SpeechInputMode.OFFLINE, platform = false, installed = true, supported = false))
    }

    @Test fun theLibraryShipsForArm64AndTheEmulator() {
        assertTrue(SpeechInputChoice.abiSupported(listOf("arm64-v8a", "armeabi-v7a", "armeabi")))
        assertTrue(SpeechInputChoice.abiSupported(listOf("x86_64", "x86")))
        assertFalse(SpeechInputChoice.abiSupported(listOf("armeabi-v7a", "armeabi")))
        assertFalse(SpeechInputChoice.abiSupported(emptyList()))
    }

    @Test fun theSettingIsAutomaticUnlessOfflineWasPicked() {
        assertEquals(SpeechInputMode.AUTOMATIC, SpeechInputMode.of(null))
        assertEquals(SpeechInputMode.AUTOMATIC, SpeechInputMode.of("something else"))
        assertEquals(SpeechInputMode.OFFLINE, SpeechInputMode.of(SpeechInputMode.OFFLINE.key))
        assertEquals(SpeechInputMode.AUTOMATIC, SpeechInputMode.of(SpeechInputMode.AUTOMATIC.key))
    }

    // ---- the hub listing for Moonshine ------------------------------------------------------------------

    private fun listing(vararg files: VoiceFile) = (
        "{\"format\":1,\"models\":[{\"id\":\"moonshine\",\"version\":\"2\",\"files\":[" +
            files.joinToString(",") { "{\"name\":\"${it.name}\",\"size\":${it.sizeBytes},\"sha256\":\"${it.sha256}\"}" } +
            "]}]}"
        ).toByteArray()

    @Test fun aListingWithTheThreeMoonshineFilesIsUsedWithItsSizesAndChecksums() {
        val m = ManifestCheck.parse(listing(*MoonshineConfig.FILES.toTypedArray()))
        val (version, files) = ModelPlan.targetFor(ModelCatalog.MOONSHINE, m)!!
        assertEquals("2", version)
        assertEquals(MoonshineConfig.FILES.map { it.name }, files.map { it.name })
        assertEquals(MoonshineConfig.FILES.map { it.sha256 }, files.map { it.sha256 })
        assertEquals(MoonshineConfig.FILES.map { it.sizeBytes }, files.map { it.sizeBytes })
        assertEquals(MoonshineConfig.FILES.map { it.name }, files.map { it.servedAs })
    }

    @Test fun aListingWithoutEveryMoonshineFileIsIgnoredForTheBuiltInOnes() {
        val m = ManifestCheck.parse(listing(MoonshineConfig.ENCODER, MoonshineConfig.DECODER))
        assertNull(ModelPlan.targetFor(ModelCatalog.MOONSHINE, m))
    }

    @Test fun theBuiltInMoonshineFilesSayWhenTheHubDoesNotHaveThem() {
        assertEquals("Offline voice input is not available yet.", ModelCatalog.MOONSHINE.notOnHub)
        assertEquals("Offline voice is not available yet.", ModelCatalog.TINY_VOCA.notOnHub)
    }
}
