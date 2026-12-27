package com.golddesk.mobile.voice

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.engine.ModelConfig
import com.k2fsa.sherpa.onnx.OfflineModelConfig
import com.k2fsa.sherpa.onnx.OfflineMoonshineModelConfig
import com.k2fsa.sherpa.onnx.OfflineRecognizer
import com.k2fsa.sherpa.onnx.OfflineRecognizerConfig
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File

/**
 * Offline listening on this phone: the files (resumable download, Wi-Fi only unless allowed, SHA-256 checked,
 * removal) and push-to-talk: record up to 10 s of 16 kHz mono sound, then recognise it with Moonshine through
 * sherpa-onnx. Used only when Android has no offline recogniser of its own. The sound stays in memory, is never
 * written to disk and is never sent anywhere.
 */
class OfflineListening private constructor(context: Context, private val hubBase: String = BuildConfig.HUB_URL) {
    private val app = context.applicationContext
    private val store = com.golddesk.mobile.models.ModelStore(app.filesDir, com.golddesk.mobile.models.ModelCatalog.MOONSHINE)
    private val scope = com.golddesk.mobile.data.safeBackgroundScope("OfflineListening", Dispatchers.Default)
    private val lock = Mutex()

    companion object {
        @Volatile private var instance: OfflineListening? = null

        fun of(context: Context): OfflineListening = instance ?: synchronized(this) {
            instance ?: OfflineListening(context).also { instance = it }
        }
    }

    /** The files of the version in use (the built-in ones until a synced version replaces them). */
    private fun files(): List<VoiceFile> = store.current()?.files ?: MoonshineConfig.FILES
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

    // ---- push-to-talk ---------------------------------------------------------------------------------

    private var recognizer: OfflineRecognizer? = null
    private var job: Job? = null
    @Volatile private var stopRequested = false
    /** Nothing like speech was in the last recording, whether it ran out of time or was stopped by hand. */
    @Volatile private var heardNothing = false

    /** True while the mic is open. */
    var listening by mutableStateOf(false)
        private set

    /** True while what was heard is being turned into words. */
    var working by mutableStateOf(false)
        private set

    private val levelNow = MutableStateFlow(0f)
    private val smoother = LevelSmoother()

    /** How loud the microphone is while it is open, 0..1 (MicLevel), from the recording itself; 0 when it is closed. */
    val level: StateFlow<Float> = levelNow.asStateFlow()

    private fun clearLevel() { smoother.reset(); levelNow.value = 0f }

    private suspend fun load(): Boolean = lock.withLock {
        if (recognizer != null) return true
        withContext(Dispatchers.IO) {
            if (!checkFiles()) return@withContext false
            runCatching {
                recognizer = OfflineRecognizer(
                    null,
                    OfflineRecognizerConfig(
                        modelConfig = OfflineModelConfig(
                            moonshine = OfflineMoonshineModelConfig(
                                encoder = file(MoonshineConfig.ENCODER).absolutePath,
                                mergedDecoder = file(MoonshineConfig.DECODER).absolutePath,
                            ),
                            tokens = file(MoonshineConfig.TOKENS).absolutePath,
                            numThreads = MoonshineConfig.THREADS,
                            debug = false,
                            provider = "cpu",
                        ),
                    ),
                )
            }.isSuccess
        }
    }

    /** Records into [PcmBuffer] until [stop], the maximum length or an error; null when the mic could not be used. */
    @SuppressLint("MissingPermission") // the caller checks RECORD_AUDIO before start()
    private suspend fun record(): PcmBuffer? = withContext(Dispatchers.IO) {
        val rate = MoonshineConfig.SAMPLE_RATE
        val minimum = AudioRecord.getMinBufferSize(rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        if (minimum <= 0) return@withContext null
        val rec = try {
            AudioRecord(MediaRecorder.AudioSource.MIC, rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, maxOf(minimum, rate))
        } catch (e: SecurityException) { return@withContext null } catch (e: IllegalArgumentException) { return@withContext null }
        if (rec.state != AudioRecord.STATE_INITIALIZED) { rec.release(); return@withContext null }
        val pcm = PcmBuffer()
        val end = EndOfSpeech(rate)
        heardNothing = false
        try {
            rec.startRecording()
            // 20 ms at a time, so the sound waves move with the voice (EndOfSpeech and PcmBuffer do not mind the size).
            val chunk = ShortArray(rate / 50)
            // Stops on the mic being tapped again, the maximum length, or a pause after speech (EndOfSpeech).
            while (!stopRequested && !pcm.full && !end.done) {
                ensureActive()
                val n = rec.read(chunk, 0, chunk.size)
                if (n < 0) return@withContext if (pcm.size > 0) pcm else null
                pcm.append(chunk, n)
                end.feed(chunk, n)
                levelNow.value = smoother.next(MicLevel.fromPcm(chunk, n))
            }
            heardNothing = !end.heardSpeech
            pcm
        } finally {
            clearLevel()
            runCatching { rec.stop() }
            rec.release()
        }
    }

    private fun recognise(pcm: PcmBuffer): String? {
        val r = recognizer ?: return null
        val stream = r.createStream()
        try {
            stream.acceptWaveform(pcm.floats(), pcm.sampleRate)
            r.decode(stream)
            return r.getResult(stream).text.trim().takeIf { it.isNotEmpty() }
        } finally {
            stream.release()
        }
    }

    /**
     * Opens the mic; [stop] (or 10 s) ends it and the words arrive in [onText] (on the main thread). Anything that
     * goes wrong arrives in [onProblem] as a sentence for the screen; [onWorking] says the mic has closed and the
     * recording is being recognised. The caller has checked RECORD_AUDIO.
     */
    fun start(onText: (String) -> Unit, onProblem: (String) -> Unit, onWorking: () -> Unit = {}) {
        if (listening || working) return
        if (!installed) { onProblem("Offline listening is not installed. Download it in Settings."); return }
        stopRequested = false
        clearLevel()
        listening = true
        job = scope.launch {
            var text: String? = null
            var problem: String? = null
            try {
                val pcm = record()
                withContext(Dispatchers.Main) { listening = false }
                when {
                    pcm == null -> problem = "The microphone could not be used just now. Type it instead."
                    heardNothing || !pcm.isUsable() -> problem = "I did not catch that. Try again, or type it."
                    else -> {
                        withContext(Dispatchers.Main) { working = true; onWorking() }
                        if (!load()) problem = "Offline listening could not start. Download it again in Settings."
                        else {
                            text = recognise(pcm)
                            if (text == null) problem = "I did not catch that. Try again, or type it."
                        }
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                problem = "Listening did not work just now. Type it instead."
            } finally {
                withContext(kotlinx.coroutines.NonCancellable + Dispatchers.Main) { listening = false; working = false }
            }
            withContext(Dispatchers.Main) { text?.let(onText) ?: onProblem(problem ?: "I did not catch that. Try again, or type it.") }
        }
    }

    /** Ends the recording; what was heard so far is recognised. */
    fun stop() { stopRequested = true }

    /** Drops a recording or recognition in progress: nothing arrives in onText or onProblem. The model stays loaded. */
    fun cancel() {
        stopRequested = true
        job?.cancel()
        clearLevel()
    }

    /** Drops a recording or recognition in progress without a result, and frees the model from memory (files stay). */
    fun release() {
        stopRequested = true
        job?.cancel()
        scope.launch {
            job?.join()
            lock.withLock { runCatching { recognizer?.release() }; recognizer = null }
        }
    }

    /** A new version of the files was put in place: drop the loaded copy so the next use opens the new one. */
    fun reload() {
        scope.launch { lock.withLock { runCatching { recognizer?.release() }; recognizer = null; verified = false } }
    }

    /** "Remove": stops, frees the memory and deletes the files. */
    suspend fun remove() {
        stopRequested = true
        job?.cancel()
        job?.join()
        lock.withLock { runCatching { recognizer?.release() }; recognizer = null; verified = false }
        withContext(Dispatchers.IO) { store.deleteAll() }
    }
}
