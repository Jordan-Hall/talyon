package com.golddesk.mobile.engine

import java.io.InputStream
import java.security.MessageDigest

/**
 * The on-device model and where it comes from, in one place. The file name
 * and checksum are fixed by the T6a spike; change them here only.
 *
 * The model runs ONLY on the phone (llama.cpp, CPU). No server ever runs it
 * for a user, and nothing typed for it is sent anywhere.
 */
/** One model: its file name on the hub, exact size and SHA-256 (lower-case hex). */
data class ModelSpec(val fileName: String, val sizeBytes: Long, val sha256: String)

/** Selectable open-weight on-device / local-server model catalog entry. */
data class OnDeviceTier(
    val id: String,
    val title: String,
    val fileName: String,
    val approxBytes: Long,
    val licence: String,
    val bestFor: String,
    val minRamGb: Int = 6,
    val isDefault: Boolean = false,
    val sha256: String = "",
    val defaultDownloadUrl: String = "",
    val localServerOnly: Boolean = false,
)

/** Bring Your Own Subscription / API Key (BYOK) configuration stored privately on-device. */
data class AiProviderSettings(
    val provider: String = "builtin", // "builtin" | "openai" | "anthropic" | "gemini" | "custom"
    val model: String = "",
    val baseUrl: String = "",
    val apiKey: String = "",
    val onDeviceModelId: String = ModelConfig.DEFAULT_TIER_ID,
    val onDeviceDownloadUrl: String = "",
) {
    fun isExternal(): Boolean = when (provider) {
        "openai", "anthropic", "gemini" -> apiKey.isNotBlank()
        "custom" -> baseUrl.isNotBlank()
        else -> false
    }

    fun resolvedModel(): String = model.trim().ifEmpty { defaultModelFor(provider) }

    fun displayLabel(): String = when (provider) {
        "openai" -> if (apiKey.isNotBlank()) "OpenAI · ${resolvedModel()}" else "Built-in Offline"
        "anthropic" -> if (apiKey.isNotBlank()) "Claude · ${resolvedModel()}" else "Built-in Offline"
        "gemini" -> if (apiKey.isNotBlank()) "Gemini · ${resolvedModel()}" else "Built-in Offline"
        "custom" -> if (baseUrl.isNotBlank()) "Custom · ${resolvedModel()}" else "Built-in Offline"
        else -> "Built-in Offline"
    }

    companion object {
        fun defaultModelFor(provider: String): String = when (provider) {
            "openai" -> "gpt-4.1-mini"
            "anthropic" -> "claude-sonnet-4-20250514"
            "gemini" -> "gemini-2.5-flash"
            "custom" -> "inkling-2-mini"
            else -> "offline-composer"
        }

        fun defaultBaseUrlFor(provider: String): String = when (provider) {
            "custom" -> "http://127.0.0.1:11434/v1"
            else -> ""
        }

        fun suggestedModelsFor(provider: String): List<String> = when (provider) {
            "openai" -> listOf("gpt-4.1-mini", "gpt-4.1", "o4-mini")
            "anthropic" -> listOf("claude-sonnet-4-20250514", "claude-3-5-haiku-latest")
            "gemini" -> listOf("gemini-2.5-flash", "gemini-2.5-pro")
            "custom" -> listOf("inkling-2-mini", "gemma4:e4b", "qwen2.5-coder:7b", "deepseek-chat")
            else -> emptyList()
        }
    }
}

/** Private on-device persistence for BYOK AI settings (never logged or synced). */
object AiSettingsStore {
    private const val PREFS = "golddesk_ai_byok"
    private const val K_PROVIDER = "provider"
    private const val K_MODEL = "model"
    private const val K_BASE_URL = "base_url"
    private const val K_API_KEY = "api_key"
    private const val K_ON_DEVICE = "on_device_model"
    private const val K_ON_DEVICE_URL = "on_device_download_url"

    fun load(context: android.content.Context): AiProviderSettings {
        val p = context.applicationContext.getSharedPreferences(PREFS, android.content.Context.MODE_PRIVATE)
        return AiProviderSettings(
            provider = p.getString(K_PROVIDER, "builtin") ?: "builtin",
            model = p.getString(K_MODEL, "") ?: "",
            baseUrl = p.getString(K_BASE_URL, "") ?: "",
            apiKey = p.getString(K_API_KEY, "") ?: "",
            onDeviceModelId = p.getString(K_ON_DEVICE, ModelConfig.DEFAULT_TIER_ID) ?: ModelConfig.DEFAULT_TIER_ID,
            onDeviceDownloadUrl = p.getString(K_ON_DEVICE_URL, "") ?: "",
        )
    }

    fun save(context: android.content.Context, s: AiProviderSettings) {
        context.applicationContext.getSharedPreferences(PREFS, android.content.Context.MODE_PRIVATE)
            .edit()
            .putString(K_PROVIDER, s.provider)
            .putString(K_MODEL, s.model.trim())
            .putString(K_BASE_URL, s.baseUrl.trim())
            .putString(K_API_KEY, s.apiKey.trim())
            .putString(K_ON_DEVICE, s.onDeviceModelId)
            .putString(K_ON_DEVICE_URL, s.onDeviceDownloadUrl.trim())
            .apply()
    }
}

object ModelConfig {
    /** Best all-round default on-device model for modern phones (Pine Script, strategy JSON & 128K context). */
    const val DEFAULT_TIER_ID = "gemma4-e2b"

    /**
     * Multi-tier catalog of modern open-weight models for on-device llama.cpp
     * and local desktop servers (e.g. Thinking Machines Lab Inkling 2 Mini).
     * First entry is the default mobile choice.
     */
    val CATALOG: List<OnDeviceTier> = listOf(
        OnDeviceTier(
            id = "gemma4-e2b",
            title = "Google Gemma 4 E2B (QAT Q4_K_M)",
            fileName = "gemma-4-E2B-it-Q4_K_M.gguf",
            approxBytes = 1_450_000_000L,
            licence = "Apache 2.0",
            bestFor = "Default mobile pick: balanced coding, Pine Script & strict JSON with 128K context.",
            minRamGb = 6,
            isDefault = true,
            defaultDownloadUrl = "https://huggingface.co/unsloth/gemma-4-E2B-it-GGUF/resolve/main/gemma-4-E2B-it-Q4_K_M.gguf",
        ),
        OnDeviceTier(
            id = "qwen25-coder-3b",
            title = "Qwen2.5-Coder 3B (Q4_K_M)",
            fileName = "qwen2.5-coder-3b-instruct-q4_k_m.gguf",
            approxBytes = 1_930_000_000L,
            licence = "Apache 2.0",
            bestFor = "Code-focused mobile Pine Script v5 & strategy builder for 6–8 GB RAM phones.",
            minRamGb = 6,
            defaultDownloadUrl = "https://huggingface.co/Qwen/Qwen2.5-Coder-3B-Instruct-GGUF/resolve/main/qwen2.5-coder-3b-instruct-q4_k_m.gguf",
        ),
        OnDeviceTier(
            id = "qwen25-coder-1.5b",
            title = "Qwen2.5-Coder 1.5B (Q4_K_M)",
            fileName = "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf",
            approxBytes = 986_000_000L,
            licence = "Apache 2.0",
            bestFor = "Fast Pine Script v5 & strategy coding on 4–6 GB RAM phones.",
            minRamGb = 4,
            defaultDownloadUrl = "https://huggingface.co/Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF/resolve/main/qwen2.5-coder-1.5b-instruct-q4_k_m.gguf",
        ),
        OnDeviceTier(
            id = "phi4-mini",
            title = "Microsoft Phi-4-mini 3.8B (Q4_K_M)",
            fileName = "Phi-4-mini-instruct-Q4_K_M.gguf",
            approxBytes = 2_490_000_000L,
            licence = "MIT",
            bestFor = "Strong logical reasoning & strict JSON adherence on 8 GB+ RAM phones (128K context).",
            minRamGb = 8,
            defaultDownloadUrl = "https://huggingface.co/bartowski/microsoft_Phi-4-mini-instruct-GGUF/resolve/main/microsoft_Phi-4-mini-instruct-Q4_K_M.gguf",
        ),
        OnDeviceTier(
            id = "lfm25-350m",
            title = "Liquid LFM2.5 350M (Q4_K_M)",
            fileName = "LFM2.5-350M-Q4_K_M.gguf",
            approxBytes = 229_312_224L,
            licence = "LFM Open License v1.0",
            bestFor = "Ultra-lightweight fallback for older low-memory devices.",
            minRamGb = 3,
            sha256 = "7e6f72643caafc9a68256686638c4d7916f2cec76d1df478d4c3ddcd95a6aed4",
        ),
        OnDeviceTier(
            id = "inkling-2-mini",
            title = "Thinking Machines — Inkling 2 Mini",
            fileName = "inkling-2-mini-Q4_K_M.gguf",
            approxBytes = 20_480_000_000L,
            licence = "Apache 2.0",
            bestFor = "Run on a 32 GB Mac / desktop via llama-server, then connect with Custom Server above.",
            minRamGb = 32,
            localServerOnly = true,
        ),
    )

    val DEFAULT_TIER: OnDeviceTier get() = tierById(DEFAULT_TIER_ID)

    fun tierById(id: String): OnDeviceTier = CATALOG.firstOrNull { it.id == id } ?: CATALOG.first()

    /** Resolves the download URL for [tier]: custom override -> tier's canonical open-weight URL -> hub /v1/models/. */
    fun urlFor(tier: OnDeviceTier, hubBase: String, customUrl: String = ""): String {
        val override = customUrl.trim()
        if (override.startsWith("https://") || override.startsWith("http://")) return override
        if (tier.defaultDownloadUrl.isNotBlank()) return tier.defaultDownloadUrl
        return hubBase.trim().trimEnd('/') + "/v1/models/" + tier.fileName
    }

    /** True when the first 4 bytes are the GGUF magic header ("GGUF"). */
    fun hasGgufHeader(header: ByteArray): Boolean =
        header.size >= 4 && header[0] == 'G'.code.toByte() && header[1] == 'G'.code.toByte() &&
            header[2] == 'U'.code.toByte() && header[3] == 'F'.code.toByte()

    /**
     * Whether the app offers the legacy 350M on-device GGUF auto-hook.
     * Kept false for the 350M rulebook auto-hook; Settings now exposes the
     * full BYOK + multi-tier AI page directly.
     */
    const val OFFERED = false

    /** THE config entry. Switching to a larger LFM model is a change to this one value. */
    val SPEC = ModelSpec(
        fileName = "LFM2.5-350M-Q4_K_M.gguf",
        sizeBytes = 229_312_224L,
        sha256 = "7e6f72643caafc9a68256686638c4d7916f2cec76d1df478d4c3ddcd95a6aed4",
    )

    val FILE_NAME: String get() = SPEC.fileName

    /** SHA-256 of [FILE_NAME]. While blank, no download is accepted. */
    val SHA256: String get() = SPEC.sha256

    /** The file's size, for the size shown before downloading. */
    val APPROX_BYTES: Long get() = SPEC.sizeBytes

    /** Threads for generation. */
    const val THREADS = 4

    const val MAX_TOKENS_JSON = 200
    const val MAX_TOKENS_REWRITE = 60
    const val TEMPERATURE = 0.1f

    /** Where the grammar for JSON mode is bundled. */
    const val GRAMMAR_ASSET = "rules.gbnf"

    /** The model's licence, shown in Settings. */
    const val LICENCE_NOTE = "Model: Liquid AI LFM2.5-350M, used under the LFM Open License v1.0."

    fun url(hubBase: String): String = hubBase.trim().trimEnd('/') + "/v1/models/" + FILE_NAME

    fun configured(): Boolean = SHA256.length == 64

    /** True when [actual] is the expected checksum, ignoring case and spaces. */
    fun sameDigest(actual: String, expected: String): Boolean =
        expected.trim().isNotEmpty() && actual.trim().equals(expected.trim(), ignoreCase = true)

    fun sha256Hex(input: InputStream): String {
        val md = MessageDigest.getInstance("SHA-256")
        val buf = ByteArray(64 * 1024)
        while (true) {
            val n = input.read(buf)
            if (n < 0) break
            md.update(buf, 0, n)
        }
        return md.digest().joinToString("") { "%02x".format(it) }
    }

    fun sha256Hex(bytes: ByteArray): String = sha256Hex(bytes.inputStream())

    /** The Range header that resumes a download that already has [have] bytes, or null to start over. */
    fun resumeRange(have: Long): String? = if (have > 0) "bytes=$have-" else null

    /** "230 MB" for a byte count. */
    fun sizeWords(bytes: Long): String = if (bytes >= 1_000_000) "${(bytes + 500_000) / 1_000_000} MB" else "${bytes / 1_000} KB"
}
