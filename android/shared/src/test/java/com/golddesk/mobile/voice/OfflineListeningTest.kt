package com.golddesk.mobile.voice

import com.golddesk.mobile.engine.ModelConfig
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OfflineListeningTest {
    @Test fun titleShowsTheSizeOfTheThreeFiles() {
        assertEquals(44_243_206L, MoonshineConfig.TOTAL_BYTES)
        assertEquals("Offline listening (44 MB)", MoonshineConfig.title())
    }

    @Test fun filesAreServedFromTheHubModelsRoute() {
        assertEquals("https://hub.example/v1/models/moonshine-v2-encoder.ort", MoonshineConfig.url("https://hub.example/", MoonshineConfig.ENCODER))
        assertEquals("https://hub.example/v1/models/moonshine-v2-decoder.ort", MoonshineConfig.url(" https://hub.example ", MoonshineConfig.DECODER))
        assertEquals("https://hub.example/v1/models/moonshine-v2-tokens.txt", MoonshineConfig.url("https://hub.example", MoonshineConfig.TOKENS))
    }

    @Test fun checksumsAreSha256HexAndDistinct() {
        for (f in MoonshineConfig.FILES) assertTrue(f.name, Regex("[0-9a-f]{64}").matches(f.sha256))
        assertEquals(3, MoonshineConfig.FILES.map { it.sha256 }.toSet().size)
        assertEquals(3, MoonshineConfig.FILES.map { it.name }.toSet().size)
    }

    @Test fun theSharedChecksumHelperAgreesWithTheConfigFormat() {
        val digest = ModelConfig.sha256Hex("abc".toByteArray())
        assertEquals("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", digest)
        assertTrue(ModelConfig.sameDigest(digest.uppercase(), digest))
    }

    @Test fun theRecordingStopsAtTenSeconds() {
        val pcm = PcmBuffer()
        assertEquals(160_000, pcm.capacity)
        val chunk = ShortArray(1_600) { 1 }
        var chunks = 0
        while (!pcm.full) { assertEquals(1_600, pcm.append(chunk)); chunks++ }
        assertEquals(100, chunks)
        assertEquals(10_000L, pcm.millis)
        // Anything more is dropped, never an overflow.
        assertEquals(0, pcm.append(chunk))
        assertEquals(160_000, pcm.size)
    }

    @Test fun aChunkThatDoesNotFitIsCutAtTheMaximum() {
        val pcm = PcmBuffer(sampleRate = 1_000, maxSeconds = 1)
        assertEquals(600, pcm.append(ShortArray(600)))
        assertEquals(400, pcm.append(ShortArray(600)))
        assertTrue(pcm.full)
    }

    @Test fun onlyTheReadCountOfAChunkIsKept() {
        val pcm = PcmBuffer()
        assertEquals(3, pcm.append(shortArrayOf(1, 2, 3, 9, 9), 3))
        assertEquals(0, pcm.append(shortArrayOf(1), -5))
        assertEquals(3, pcm.size)
    }

    @Test fun samplesBecomeFloatsInMinusOneToOne() {
        val pcm = PcmBuffer()
        pcm.append(shortArrayOf(0, 16384, -16384, Short.MAX_VALUE, Short.MIN_VALUE))
        val f = pcm.floats()
        assertArrayEquals(floatArrayOf(0f, 0.5f, -0.5f, 32767f / 32768f, -1f), f, 1e-6f)
        assertTrue(f.all { it >= -1f && it <= 1f })
    }

    @Test fun aTapIsNotSpeech() {
        val pcm = PcmBuffer()
        assertFalse(pcm.isUsable())
        pcm.append(ShortArray(4_000)) // 0.25 s
        assertFalse(pcm.isUsable())
        pcm.append(ShortArray(1_000)) // 0.3125 s
        assertTrue(pcm.isUsable())
        pcm.clear()
        assertEquals(0, pcm.size)
        assertFalse(pcm.isUsable())
    }

    @Test fun theMicHintPointsToSettings() {
        val hint = VOICE_PACK_HINT_FOR_TEST + MoonshineConfig.SETTINGS_HINT
        assertTrue(hint.endsWith("or download offline listening in Settings"))
    }

    private companion object {
        const val VOICE_PACK_HINT_FOR_TEST = "Voice needs Android's offline speech pack (Settings > System)"
    }
}
