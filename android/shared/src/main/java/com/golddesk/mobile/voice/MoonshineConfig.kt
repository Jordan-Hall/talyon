package com.golddesk.mobile.voice

/**
 * Offline listening: the fallback for the assistant's mic when the phone has no offline speech recognition of its
 * own. Moonshine tiny English v2, quantized (MIT, Useful Sensors), run by sherpa-onnx (Apache-2.0). The three
 * files are unchanged copies of the "sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27" archive in the
 * k2-fsa/sherpa-onnx "asr-models" release, served by the hub at /v1/models/<name>:
 *  - moonshine-v2-encoder.ort = encoder_model.ort
 *  - moonshine-v2-decoder.ort = decoder_model_merged.ort
 *  - moonshine-v2-tokens.txt  = tokens.txt
 *
 * Recognition runs only on the phone; audio is never sent anywhere and never kept. The only network use is
 * downloading these files.
 */
object MoonshineConfig {
    val ENCODER = VoiceFile(
        name = "moonshine-v2-encoder.ort",
        sizeBytes = 13_281_600L,
        sha256 = "94e90a4654fc45cdfedb77c4c08e1739f48862998e58fada384b25118134f221",
    )
    val DECODER = VoiceFile(
        name = "moonshine-v2-decoder.ort",
        sizeBytes = 30_412_256L,
        sha256 = "cf524c4862d36e9e5ab032eddc73637efd822d70e868ac575cf1a46e1e4708a0",
    )
    val TOKENS = VoiceFile(
        name = "moonshine-v2-tokens.txt",
        sizeBytes = 549_350L,
        sha256 = "2870d843e14c1e187bf1913a521562a63b53933814bd7f2145120468f494a049",
    )
    val FILES = listOf(ENCODER, DECODER, TOKENS)
    val TOTAL_BYTES: Long get() = FILES.sumOf { it.sizeBytes }

    const val SAMPLE_RATE = 16_000
    const val MAX_SECONDS = 10
    /** Anything shorter than this (0.3 s) is a tap, not speech. */
    const val MIN_MILLIS = 300
    const val THREADS = 2

    const val WHAT = "Used only when your phone has no offline speech recognition of its own. Stays on this phone."
    const val LICENCE_NOTE = "Listening: Moonshine tiny (MIT), run with sherpa-onnx (Apache-2.0)."
    const val SETTINGS_HINT = " or download offline listening in Settings"
    const val NOT_AVAILABLE = "Offline voice input is not available yet."

    fun url(hubBase: String, file: VoiceFile): String = hubBase.trim().trimEnd('/') + "/v1/models/" + file.servedAs

    /** The title of the Settings section, with the size computed from the files: "Offline listening (44 MB)". */
    fun title(): String = "Offline listening (${com.golddesk.mobile.engine.ModelConfig.sizeWords(TOTAL_BYTES)})"
}
