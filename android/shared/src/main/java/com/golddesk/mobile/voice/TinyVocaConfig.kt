package com.golddesk.mobile.voice

/** One file of an offline model: its name on the phone (and on the hub unless [servedAs] differs), exact size and SHA-256 (lower-case hex). */
data class VoiceFile(val name: String, val sizeBytes: Long, val sha256: String, val servedAs: String = name)

/**
 * The offline voice (tiny-voca, https://github.com/n4ze3m/tiny-voca, Apache-2.0) and where it comes from, in one
 * place. Two files, both served by the hub next to the assistant model at /v1/models/<name>, unchanged copies of
 * the files on Hugging Face (n4ze3m/tiny-voca):
 *  - tiny-voca-model.onnx    = onnx/model.onnx
 *  - tiny-voca-lexicon.tsv   = phonemizer/lexicon.tsv (the CMUdict-derived dictionary of dizione)
 *
 * The voice runs only on the phone. Nothing that is read aloud is sent anywhere; the only network use is
 * downloading these two files.
 */
object TinyVocaConfig {
    val MODEL = VoiceFile(
        name = "tiny-voca-model.onnx",
        sizeBytes = 21_386_372L,
        sha256 = "fe6d918791a15b82e37465981d7f27a070e46b46635e5a3482fc8dff87a1ae46",
    )
    val LEXICON = VoiceFile(
        name = "tiny-voca-lexicon.tsv",
        sizeBytes = 3_454_357L,
        sha256 = "3fc930345c6b3cabc533981c4b212fa309eec83913fcdbd42919338270d64b06",
    )
    val FILES = listOf(MODEL, LEXICON)
    val TOTAL_BYTES: Long get() = FILES.sumOf { it.sizeBytes }

    const val SAMPLE_RATE = 24_000
    const val VOICE_F2 = 0L
    const val THREADS = 2

    fun url(hubBase: String, file: VoiceFile): String = hubBase.trim().trimEnd('/') + "/v1/models/" + file.servedAs

    /** The title of the Settings section, with the size computed from the files. */
    fun title(): String = "Offline voice (${com.golddesk.mobile.engine.ModelConfig.sizeWords(TOTAL_BYTES)})"

    const val LICENCE_NOTE = "Voice: tiny-voca (Apache-2.0), phonemizer dizione (Apache-2.0), pronunciations from CMUdict."
}
