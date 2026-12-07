package com.golddesk.mobile.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ModelConfigTest {
    @Test fun sha256OfKnownBytes() {
        assertEquals("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", ModelConfig.sha256Hex("abc".toByteArray()))
        assertEquals("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", ModelConfig.sha256Hex(ByteArray(0)))
    }

    @Test fun digestsCompareIgnoringCaseAndNeverMatchBlank() {
        assertTrue(ModelConfig.sameDigest("ABC123", " abc123 "))
        assertFalse(ModelConfig.sameDigest("abc123", "abc124"))
        assertFalse(ModelConfig.sameDigest("", ""))
    }

    @Test fun urlJoinsTheHubAndTheFileName() {
        assertEquals("https://hub.example/v1/models/${ModelConfig.FILE_NAME}", ModelConfig.url("https://hub.example/"))
        assertEquals("https://hub.example/v1/models/${ModelConfig.FILE_NAME}", ModelConfig.url(" https://hub.example "))
    }

    @Test fun theFileNameIsAGgufAndTheChecksumIsEmptyOrSixtyFourHex() {
        assertTrue(ModelConfig.FILE_NAME.endsWith(".gguf"))
        assertTrue(ModelConfig.SHA256.isEmpty() || Regex("[0-9a-f]{64}").matches(ModelConfig.SHA256))
    }

    @Test fun theSpecIsTheOneEntry() {
        assertEquals("LFM2.5-350M-Q4_K_M.gguf", ModelConfig.SPEC.fileName)
        assertEquals(229_312_224L, ModelConfig.SPEC.sizeBytes)
        assertEquals("7e6f72643caafc9a68256686638c4d7916f2cec76d1df478d4c3ddcd95a6aed4", ModelConfig.SPEC.sha256)
        assertTrue(ModelConfig.configured())
    }

    @Test fun resumeAsksForTheRestOnly() {
        assertNull(ModelConfig.resumeRange(0))
        assertEquals("bytes=1024-", ModelConfig.resumeRange(1024))
    }

    @Test fun sizeWords() {
        assertEquals("230 MB", ModelConfig.sizeWords(230_000_000))
        assertEquals("12 KB", ModelConfig.sizeWords(12_345))
    }

    @Test fun catalogListsModernOnDeviceAndLocalServerModels() {
        val ids = ModelConfig.CATALOG.map { it.id }
        assertEquals("gemma4-e2b", ModelConfig.DEFAULT_TIER_ID)
        assertEquals("gemma4-e2b", ModelConfig.DEFAULT_TIER.id)
        assertTrue(ModelConfig.DEFAULT_TIER.isDefault)
        assertEquals("gemma4-e2b", AiProviderSettings().onDeviceModelId)
        assertTrue(ids.contains("gemma4-e2b"))
        assertTrue(ids.contains("qwen25-coder-1.5b"))
        assertTrue(ids.contains("qwen25-coder-3b"))
        assertTrue(ids.contains("phi4-mini"))
        assertTrue(ids.contains("inkling-2-mini"))
        assertTrue(ModelConfig.tierById("inkling-2-mini").localServerOnly)
    }

    @Test fun urlForRespectsCustomOverrideAndOpenWeightDefault() {
        val gemma = ModelConfig.tierById("gemma4-e2b")
        assertTrue(ModelConfig.urlFor(gemma, "https://hub.example").contains("gemma-4-E2B-it-Q4_K_M.gguf"))
        assertEquals(
            "https://my-mirror.example/custom.gguf",
            ModelConfig.urlFor(gemma, "https://hub.example", " https://my-mirror.example/custom.gguf "),
        )
        val legacy = ModelConfig.tierById("lfm25-350m")
        assertEquals("https://hub.example/v1/models/LFM2.5-350M-Q4_K_M.gguf", ModelConfig.urlFor(legacy, "https://hub.example/"))
        assertTrue(ModelConfig.hasGgufHeader(byteArrayOf('G'.code.toByte(), 'G'.code.toByte(), 'U'.code.toByte(), 'F'.code.toByte())))
        assertFalse(ModelConfig.hasGgufHeader("HTML".toByteArray()))
    }

    @Test fun byokProviderDefaultsAndExternalChecks() {
        assertFalse(AiProviderSettings().isExternal())
        assertFalse(AiProviderSettings(provider = "openai", apiKey = "").isExternal())
        assertTrue(AiProviderSettings(provider = "openai", apiKey = "sk-test").isExternal())
        assertTrue(AiProviderSettings(provider = "custom", baseUrl = "http://127.0.0.1:8080/v1").isExternal())
        assertEquals("gemini-2.5-flash", AiProviderSettings(provider = "gemini").resolvedModel())
    }
}
