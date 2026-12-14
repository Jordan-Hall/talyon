package com.golddesk.mobile.voice

import ai.onnxruntime.OnnxTensor
import ai.onnxruntime.OrtEnvironment
import ai.onnxruntime.OrtSession
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.engine.ModelConfig
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.nio.FloatBuffer
import java.nio.LongBuffer

/**
 * The offline voice on this phone: download (resumable, Wi-Fi only unless allowed, SHA-256 checked), removal, and
 * reading text aloud one sentence at a time with tiny-voca through ONNX Runtime and an AudioTrack. Used only when
 * the phone has no offline platform voice. The text is never sent anywhere.
 */
class TinyVocaVoice private constructor(context: Context, private val hubBase: String = BuildConfig.HUB_URL) {
    private val app = context.applicationContext
    private val store = com.golddesk.mobile.models.ModelStore(app.filesDir, com.golddesk.mobile.models.ModelCatalog.TINY_VOCA)
    private val scope = com.golddesk.mobile.data.safeBackgroundScope("TinyVocaVoice", Dispatchers.Default)
    private val lock = Mutex()

    companion object {
        @Volatile private var instance: TinyVocaVoice? = null

        /** The one voice for the app: it owns the loaded session. */
        fun of(context: Context): TinyVocaVoice = instance ?: synchronized(this) {
            instance ?: TinyVocaVoice(context).also { instance = it }
        }
    }

    /** The files of the version in use (the built-in ones until a synced version replaces them). */
    private fun files(): List<VoiceFile> = store.current()?.files ?: TinyVocaConfig.FILES
    private fun file(f: VoiceFile) = File(store.current()?.dir ?: store.dir, f.name)

    /** True when the files are on the phone, at their exact size (the checksum is checked when it loads). */
    val installed: Boolean get() = store.current() != null

    /** Bytes on the phone now: the version in use and anything partly downloaded. */
    val sizeBytes: Long get() = store.bytesOnDisk()

    @Volatile private var verified = false

    private fun checkFiles(): Boolean {
        if (!installed) return false
        if (verified) return true
        val ok = files().all { f -> ModelConfig.sameDigest(file(f).inputStream().use { ModelConfig.sha256Hex(it) }, f.sha256) }
        if (ok) verified = true else store.deleteAll()
        return ok
    }

    // ---- loaded voice ---------------------------------------------------------------------------------

    private var env: OrtEnvironment? = null
    private var session: OrtSession? = null
    private var phonemizer: TinyVocaPhonemizer? = null
    private var job: Job? = null
    @Volatile private var track: AudioTrack? = null

    /** Loads (and checks) the model and dictionary once; false when they cannot be used. */
    private suspend fun load(): Boolean = lock.withLock {
        if (session != null && phonemizer != null) return true
        withContext(Dispatchers.IO) {
            if (!checkFiles()) return@withContext false
            runCatching {
                val lexicon = file(TinyVocaConfig.LEXICON).useLines(Charsets.UTF_8) { TinyVocaPhonemizer.parseLexicon(it) }
                val e = OrtEnvironment.getEnvironment()
                val options = OrtSession.SessionOptions().apply { setIntraOpNumThreads(TinyVocaConfig.THREADS) }
                session = e.createSession(file(TinyVocaConfig.MODEL).absolutePath, options)
                env = e
                phonemizer = TinyVocaPhonemizer(lexicon)
            }.isSuccess
        }
    }

    /** One utterance to 24 kHz samples, clipped to the range of the output. */
    private fun synthesise(p: Phonemized): FloatArray? {
        val e = env ?: return null
        val s = session ?: return null
        val n = p.size.toLong()
        val inputs = HashMap<String, OnnxTensor>()
        try {
            inputs["tokens"] = OnnxTensor.createTensor(e, LongBuffer.wrap(LongArray(p.size) { p.ids[it].toLong() }), longArrayOf(1, n))
            inputs["stress"] = OnnxTensor.createTensor(e, LongBuffer.wrap(LongArray(p.size) { p.stress[it].toLong() }), longArrayOf(1, n))
            inputs["voice"] = OnnxTensor.createTensor(e, LongBuffer.wrap(longArrayOf(TinyVocaConfig.VOICE_F2)), longArrayOf(1))
            inputs["speed"] = OnnxTensor.createTensor(e, FloatBuffer.wrap(floatArrayOf(1f)), longArrayOf(1))
            inputs["pitch_shift"] = OnnxTensor.createTensor(e, FloatBuffer.wrap(floatArrayOf(0f)), longArrayOf(1))
            inputs["pitch_range"] = OnnxTensor.createTensor(e, FloatBuffer.wrap(floatArrayOf(1f)), longArrayOf(1))
            return s.run(inputs).use { result ->
                val audio = result.get("audio").get() as OnnxTensor
                val fb = audio.floatBuffer
                FloatArray(fb.remaining()).also { samples -> fb.get(samples); for (i in samples.indices) samples[i] = samples[i].coerceIn(-1f, 1f) }
            }
        } finally {
            inputs.values.forEach { it.close() }
        }
    }

    private fun newTrack(): AudioTrack {
        val minimum = AudioTrack.getMinBufferSize(TinyVocaConfig.SAMPLE_RATE, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_FLOAT)
        return AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_FLOAT).setSampleRate(TinyVocaConfig.SAMPLE_RATE).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
            .setBufferSizeInBytes(maxOf(minimum, TinyVocaConfig.SAMPLE_RATE * 4))
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
    }

    private suspend fun play(text: String) {
        if (!load()) return
        val speaker = phonemizer ?: return
        val out = newTrack()
        track = out
        try {
            out.play()
            var frames = 0L
            for (sentence in SpeechText.sentencesFor(text)) {
                for (utterance in speaker.fit(sentence)) {
                    val audio = synthesise(utterance) ?: continue
                    var offset = 0
                    while (offset < audio.size) {
                        currentCoroutineContext().ensureActive()
                        val wrote = out.write(audio, offset, minOf(4800, audio.size - offset), AudioTrack.WRITE_BLOCKING)
                        if (wrote <= 0) return
                        offset += wrote
                    }
                    frames += audio.size
                }
            }
            // Let the last of it play out before the track is released.
            var waited = 0
            while (currentCoroutineContext().isActive && out.playbackHeadPosition < frames && waited < 600) { delay(50); waited++ }
        } finally {
            runCatching { out.pause(); out.flush() }
            runCatching { out.release() }
            if (track === out) track = null
        }
    }

    /** Reads [text] aloud, replacing anything still being read (like a flush). */
    fun speak(text: String) {
        if (text.isBlank()) return
        job?.cancel()
        job = scope.launch { runCatching { play(text.take(600)) }.onFailure { if (it is CancellationException) throw it } }
    }

    fun stop() {
        job?.cancel()
        runCatching { track?.pause(); track?.flush() }
    }

    /** Frees the session and the dictionary from memory (the files stay). */
    fun release() {
        stop()
        scope.launch {
            job?.join()
            lock.withLock {
                runCatching { session?.close() }
                session = null; phonemizer = null
            }
        }
    }

    /** A new version of the files was put in place: drop the loaded copy so the next use opens the new one. */
    fun reload() {
        scope.launch {
            lock.withLock {
                runCatching { session?.close() }
                session = null; phonemizer = null; verified = false
            }
        }
    }

    /** "Remove voice": stops, frees the memory and deletes both files. */
    suspend fun remove() {
        stop()
        job?.join()
        lock.withLock {
            runCatching { session?.close() }
            session = null; phonemizer = null; verified = false
        }
        withContext(Dispatchers.IO) { store.deleteAll() }
    }
}
