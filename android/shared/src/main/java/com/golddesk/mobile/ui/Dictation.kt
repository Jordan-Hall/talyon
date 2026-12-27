package com.golddesk.mobile.ui

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.MicOff
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import com.golddesk.mobile.engine.ModelConfig
import com.golddesk.mobile.models.ModelCatalog
import com.golddesk.mobile.models.ModelSync
import com.golddesk.mobile.models.ModelSyncState
import com.golddesk.mobile.voice.LevelHistory
import com.golddesk.mobile.voice.ListeningFlow
import com.golddesk.mobile.voice.MicEvent
import com.golddesk.mobile.voice.MicPanel
import com.golddesk.mobile.voice.MoonshineConfig
import com.golddesk.mobile.voice.OfflineListening
import com.golddesk.mobile.voice.SpeechEngine
import com.golddesk.mobile.voice.SpeechInputChoice
import com.golddesk.mobile.voice.SpeechInputSettings

internal const val MIC_DENIED = "Allow the microphone in Settings to talk. Typing still works."

/**
 * One way of turning speech into words on this phone: Android's on-device recogniser ([VoiceInput]) or Moonshine
 * through sherpa-onnx ([MoonshineInput]). Each delivers through the callbacks it was made with. The caller has checked
 * RECORD_AUDIO before [start].
 */
internal interface SpeechInput {
    /** True while the mic is open. */
    val listening: Boolean
    /** True while what was heard is being turned into words (after the mic closed). */
    val working: Boolean
    /** How to stop, shown under the sound waves while listening. */
    val listeningHint: String
    /** How loud the microphone is right now, 0..1 (voice/MicLevel), smoothed; 0 when it is closed. */
    val level: Float
    fun start()
    /** Ends listening; what was heard so far arrives as the final words. */
    fun stop()
    /** Drops listening without a result. */
    fun cancel()
    fun release()
}

/** Moonshine (OfflineListening) behind [SpeechInput]: no partial words, the whole recording is recognised at the end. */
internal class MoonshineInput(
    private val offline: OfflineListening,
    private val onFinal: (String) -> Unit,
    private val onProblem: (String) -> Unit,
    private val onClosed: () -> Unit = {},
) : SpeechInput {
    val installed: Boolean get() = offline.installed
    override val listening: Boolean get() = offline.listening
    override val working: Boolean get() = offline.working
    override val listeningHint: String
        get() = "It stops when you pause, or tap the mic. Up to ${MoonshineConfig.MAX_SECONDS} seconds."
    override val level: Float get() = offline.level.value
    override fun start() = offline.start(onText = onFinal, onProblem = onProblem, onWorking = onClosed)
    override fun stop() = offline.stop()
    override fun cancel() = offline.cancel()
    override fun release() = offline.release()
}

/**
 * The mic, on this phone only, through one of two [SpeechInput]s picked by [SpeechInputChoice]: Android's on-device
 * recogniser (offline preferred, never the network one) when the phone has one, otherwise Moonshine; or always
 * Moonshine when "Offline voice input" is on in Settings. When Moonshine is wanted but not on the phone, the mic
 * downloads it (Wi-Fi, checked against its SHA-256, from the hub like the offline voice) and [downloadLine] says how
 * far it has got. No sound is sent anywhere.
 * [onFinal] gets what was heard once listening ends; [onPartial] what has been heard so far (Android's recogniser only).
 * [panel] is what the [ListeningPanel] shows, driven by what the engines report (voice/ListeningFlow).
 */
internal class OnDeviceMic(
    private val context: Context,
    private val onPartial: (String) -> Unit,
    private val onFinal: (String) -> Unit,
    private val onProblem: (String) -> Unit,
) {
    /** Listening, working out the words, or what went wrong; Idle and Filled show the text box. */
    var panel: MicPanel by mutableStateOf(MicPanel.Idle)
        private set

    private fun send(e: MicEvent) { panel = ListeningFlow.next(panel, e) }

    private fun partial(said: String) {
        send(MicEvent.Partial(said))
        if (panel is MicPanel.Listening) onPartial(said)
    }

    private fun heard(said: String) {
        val before = panel
        send(MicEvent.Heard(said))
        val now = panel
        when {
            now is MicPanel.Filled && before != now -> onFinal(now.text)
            now is MicPanel.Problem && before != now -> onProblem(now.message)
        }
    }

    /** A problem from an engine, or the permission refused: shown in the panel. */
    fun problem(message: String) {
        send(MicEvent.Failed(message))
        onProblem(message)
    }

    private val platform = VoiceInput(context, ::partial, ::heard, ::problem, onClosed = { send(MicEvent.Closed) })
    private val offline = MoonshineInput(OfflineListening.of(context), ::heard, ::problem, onClosed = { send(MicEvent.Closed) })
    private val platformOk = VoiceInput.available(context)
    private val offlineSupported = SpeechInputChoice.abiSupported(android.os.Build.SUPPORTED_ABIS.toList())

    // Whether the files are on the phone is read from disk, so only again when a download has finished.
    private var installedNow = offline.installed
    private var generation = -1

    /** The download state, as Compose state: whichever scope reads [downloadLine] or [engine] recomposes when it changes. */
    internal var syncState: State<ModelSyncState.Snapshot> = mutableStateOf(ModelSyncState.Snapshot())

    private val sync: ModelSyncState.Snapshot get() = syncState.value

    private val installed: Boolean
        get() {
            val g = sync.generation
            if (g != generation) { generation = g; installedNow = offline.installed }
            return installedNow
        }

    val engine: SpeechEngine get() = SpeechInputChoice.pick(SpeechInputSettings.mode(context), platformOk, installed, offlineSupported)

    /** False hides the mic; [UNAVAILABLE] says why. */
    val available: Boolean get() = engine != SpeechEngine.NONE

    val listening: Boolean get() = platform.listening || offline.listening

    /** What was heard being turned into words. */
    val working: Boolean get() = platform.working || offline.working

    val listeningHint: String get() = if (offline.listening) offline.listeningHint else platform.listeningHint

    /** How loud the microphone is right now, 0..1. Read every frame by the sound waves, not by composition. */
    fun level(): Float = if (offline.listening) offline.level else platform.level

    /** The offline model's download, while the mic needs it: what to do, how far it has got, or why it cannot. */
    val downloadLine: String?
        get() {
            if (engine != SpeechEngine.OFFLINE_NEEDS_DOWNLOAD) return null
            val id = ModelCatalog.MOONSHINE.id
            sync.errors[id]?.let { return it }
            val p = sync.progress[id]
            val size = ModelConfig.sizeWords(MoonshineConfig.TOTAL_BYTES)
            return when {
                p == null -> "Tap the mic to download offline voice input ($size, on Wi-Fi). It runs only on this phone."
                p.waiting -> "Offline voice input: waiting for Wi-Fi to download ($size)."
                else -> "Downloading offline voice input: ${AssistantWords.progress(p.done, p.total)}"
            }
        }

    /** What to say when the mic is tapped before it can listen: that its files are being fetched. Null when it can. */
    val notYet: String?
        get() {
            if (engine != SpeechEngine.OFFLINE_NEEDS_DOWNLOAD) return null
            val id = ModelCatalog.MOONSHINE.id
            return if (sync.progress[id] != null || sync.errors[id] != null) downloadLine
            else "Downloading offline voice input (${ModelConfig.sizeWords(MoonshineConfig.TOTAL_BYTES)}, on Wi-Fi). Tap again when it has finished."
        }

    internal var askPermission: (() -> Unit)? = null

    internal fun begin() {
        when (engine) {
            SpeechEngine.PLATFORM -> { send(MicEvent.Started); platform.start() }
            SpeechEngine.OFFLINE -> { send(MicEvent.Started); offline.start() }
            SpeechEngine.OFFLINE_NEEDS_DOWNLOAD -> download()
            SpeechEngine.NONE -> problem(UNAVAILABLE)
        }
    }

    /** First use: fetch Moonshine in the background (it carries on if the screen closes). A tap while it runs does nothing. */
    private fun download() {
        if (ModelSyncState.snapshot.value.progress.containsKey(ModelCatalog.MOONSHINE.id)) return
        ModelSync.startUser(context, ModelCatalog.MOONSHINE, allowMobileData = false)
    }

    /** Starts listening (asking for the microphone the first time), or ends it; what was heard so far goes to [onFinal]. */
    fun toggle() {
        if (offline.listening) { send(MicEvent.Closed); offline.stop(); return }
        if (offline.working || platform.working) return
        if (platform.listening) { platform.stop(); return }
        // Downloading needs no microphone.
        if (engine == SpeechEngine.OFFLINE_NEEDS_DOWNLOAD) { download(); return }
        val granted = ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        if (granted) begin() else askPermission?.invoke()
    }

    /** Drops listening (or recognising) without a result. */
    fun cancel() { platform.cancel(); offline.cancel(); send(MicEvent.Cancelled) }

    /** "Type instead": the problem goes and the text box shows again. */
    fun dismiss() = send(MicEvent.Dismissed)

    fun release() { platform.release(); offline.release() }

    companion object {
        const val UNAVAILABLE = VOICE_PACK_HINT
    }
}

/** An [OnDeviceMic] for this screen, released when it leaves. */
@Composable
internal fun rememberOnDeviceMic(onPartial: (String) -> Unit = {}, onFinal: (String) -> Unit, onProblem: (String) -> Unit = {}): OnDeviceMic {
    val context = LocalContext.current
    val mic = remember { OnDeviceMic(context, onPartial, onFinal, onProblem) }
    mic.syncState = ModelSyncState.snapshot.collectAsState()
    DisposableEffect(Unit) { onDispose { mic.release() } }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) mic.begin() else mic.problem(MIC_DENIED)
    }
    mic.askPermission = { permission.launch(Manifest.permission.RECORD_AUDIO) }
    return mic
}

/** True when the phone's animations are off (Settings › Accessibility › Remove animations). */
@Composable
internal fun rememberReducedMotion(): Boolean {
    val context = LocalContext.current
    return remember { Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f }
}

private const val WAVE_BARS = 32
private const val WAVE_STEP_MS = 45L

/**
 * While the mic is in use this takes the place of the text box, like an online assistant: a large mic in the brand
 * accent that pulses with your voice, sound waves that move with the real microphone level, the words heard so far
 * (when the engine gives them), how to stop, and Cancel. Then "Working out what you said…" while the offline model
 * reads the recording, or what went wrong with what to do. Shown only while [OnDeviceMic.panel] covers the box.
 * [tag] prefixes the test tags: "$tag-listening", "$tag-stop", "$tag-mic-cancel".
 */
@Composable
internal fun ListeningPanel(mic: OnDeviceMic, tag: String, modifier: Modifier = Modifier) {
    val state = mic.panel
    if (!state.covers) return
    val scheme = MaterialTheme.colorScheme
    val reducedMotion = rememberReducedMotion()
    Surface(
        color = scheme.surfaceVariant, shape = RoundedCornerShape(Radius.panel),
        modifier = modifier.fillMaxWidth().testTag("listening-panel"),
    ) {
        Column(
            Modifier.fillMaxWidth().padding(Space.l).testTag("$tag-listening"),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            when (state) {
                is MicPanel.Listening -> {
                    MicPulse(level = mic::level, reducedMotion = reducedMotion, onStop = { mic.toggle() }, tag = "$tag-stop")
                    Text(
                        "Listening", style = MaterialTheme.typography.titleLarge, color = scheme.primary,
                        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    )
                    SoundWaves(level = mic::level, reducedMotion = reducedMotion, modifier = Modifier.testTag("$tag-waves"))
                    if (state.heard.isNotBlank()) Text(
                        state.heard, style = MaterialTheme.typography.bodyLarge, color = scheme.onSurface,
                        textAlign = TextAlign.Center, modifier = Modifier.testTag("$tag-heard"),
                    )
                    Text(mic.listeningHint, style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant, textAlign = TextAlign.Center)
                    TextButton(onClick = { mic.cancel() }, modifier = Modifier.testTag("$tag-mic-cancel")) { Text("Cancel") }
                }
                MicPanel.Recognising -> {
                    CircularProgressIndicator(color = scheme.primary, modifier = Modifier.size(40.dp))
                    Text(
                        "Working out what you said…", style = MaterialTheme.typography.titleMedium, color = scheme.onSurface,
                        textAlign = TextAlign.Center, modifier = Modifier.testTag("$tag-working").semantics { liveRegion = LiveRegionMode.Polite },
                    )
                    Text("It stays on this phone.", style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant)
                    TextButton(onClick = { mic.cancel() }, modifier = Modifier.testTag("$tag-mic-cancel")) { Text("Cancel") }
                }
                is MicPanel.Problem -> {
                    val context = LocalContext.current
                    Icon(Icons.Filled.MicOff, null, tint = WarnAmber, modifier = Modifier.size(40.dp))
                    Text(
                        state.message, style = MaterialTheme.typography.bodyLarge, color = scheme.onSurface, textAlign = TextAlign.Center,
                        modifier = Modifier.testTag("$tag-problem").semantics { liveRegion = LiveRegionMode.Polite },
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalAlignment = Alignment.CenterVertically) {
                        if (state.message == MIC_DENIED) FilledTonalButton(onClick = {
                            mic.dismiss()
                            runCatching {
                                context.startActivity(
                                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
                                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                                )
                            }
                        }, modifier = Modifier.testTag("$tag-mic-settings")) { Text("Open Settings") }
                        else if (state.message != OnDeviceMic.UNAVAILABLE) FilledTonalButton(
                            onClick = { mic.dismiss(); mic.toggle() }, modifier = Modifier.testTag("$tag-mic-retry"),
                        ) { Text("Try again") }
                        TextButton(onClick = { mic.dismiss() }, modifier = Modifier.testTag("$tag-mic-type")) { Text("Type instead") }
                    }
                }
                else -> Unit
            }
        }
    }
}

/** The large mic: filled in the brand accent, with a ring that grows with the voice. Tapping it stops listening. */
@Composable
private fun MicPulse(level: () -> Float, reducedMotion: Boolean, onStop: () -> Unit, tag: String) {
    val accent = MaterialTheme.colorScheme.primary
    // Read only while drawing, so a new level redraws the ring without recomposing.
    val now = remember { mutableFloatStateOf(0f) }
    LaunchedEffect(Unit) { while (true) withFrameMillis { now.floatValue = level() } }
    // A slow breath while quiet, so the mic never looks frozen; none with animations off.
    val breath: State<Float>? = if (reducedMotion) null else rememberInfiniteTransition(label = "mic").animateFloat(
        0f, 1f, infiniteRepeatable(tween(1_200, easing = LinearEasing), RepeatMode.Reverse), label = "breath",
    )
    Box(Modifier.size(112.dp), contentAlignment = Alignment.Center) {
        Canvas(Modifier.size(112.dp)) {
            val base = 32.dp.toPx()
            val grow = (size.minDimension / 2 - base) * maxOf(now.floatValue, (breath?.value ?: 0f) * 0.25f)
            drawCircle(accent.copy(alpha = 0.18f), radius = base + grow)
            drawCircle(accent.copy(alpha = 0.28f), radius = base + grow * 0.55f)
        }
        Surface(
            onClick = onStop, shape = CircleShape, color = accent,
            modifier = Modifier.size(64.dp).testTag(tag).semantics { contentDescription = "Stop listening" },
        ) {
            Box(contentAlignment = Alignment.Center) {
                Icon(Icons.Filled.Mic, null, tint = readableOn(accent), modifier = Modifier.size(32.dp))
            }
        }
    }
}

/**
 * Sound waves: a row of bars that follow the microphone level, the newest on the right, scrolling left. With
 * animations off they stand still and only their height follows the level.
 */
@Composable
private fun SoundWaves(level: () -> Float, reducedMotion: Boolean, modifier: Modifier = Modifier) {
    val accent = MaterialTheme.colorScheme.primary
    val history = remember { LevelHistory(WAVE_BARS) }
    var tick by remember { mutableIntStateOf(0) }
    LaunchedEffect(Unit) {
        var last = 0L
        while (true) withFrameMillis { t ->
            if (t - last >= WAVE_STEP_MS) { last = t; history.push(level()); tick++ }
        }
    }
    Canvas(modifier.fillMaxWidth().height(56.dp).semantics { contentDescription = "Sound level from the microphone" }) {
        if (tick < 0) return@Canvas // read here so each new level redraws the bars only
        val values = history.values()
        val n = values.size
        val gap = 4.dp.toPx()
        val w = ((size.width - gap * (n - 1)) / n).coerceAtLeast(1f)
        val minH = 4.dp.toPx()
        val latest = values.last()
        for (i in 0 until n) {
            // Taller in the middle, so the row reads as a wave rather than a block.
            val shape = 0.55f + 0.45f * kotlin.math.sin(Math.PI * (i + 0.5) / n).toFloat()
            val v = (if (reducedMotion) latest else values[i]) * shape
            val h = minH + (size.height - minH) * v
            drawRoundRect(
                color = accent.copy(alpha = 0.45f + 0.55f * v),
                topLeft = Offset(i * (w + gap), (size.height - h) / 2),
                size = Size(w, h),
                cornerRadius = CornerRadius(w / 2, w / 2),
            )
        }
    }
}

/** Spoken words added to what is already in a box. Pure, so it is tested on the JVM. */
internal object DictationText {
    /**
     * [base] (what the box held when the mic opened) with [heard] after it, as a new sentence: the rule reader reads
     * sentence by sentence, so a spoken rule never runs on into a typed one. Capped at [max] characters.
     */
    fun join(base: String, heard: String, max: Int = Int.MAX_VALUE): String {
        val h = heard.trim()
        if (h.isEmpty()) return base.take(max)
        val b = base.trimEnd()
        val joined = when {
            b.isEmpty() -> h
            b.last() in ".!?;" -> "$b $h"
            else -> "$b. $h"
        }
        return joined.take(max)
    }
}
