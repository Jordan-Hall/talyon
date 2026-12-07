package com.golddesk.mobile.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.PixelCopy
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.Reporter
import com.golddesk.mobile.hub.DeviceLog
import com.golddesk.mobile.hub.DeviceLogs
import com.golddesk.mobile.hub.HubSession
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.io.File
import java.util.UUID
import kotlin.math.sqrt

/**
 * Pure deterministic shake detector over accelerometer readings (m/s^2).
 *
 * Isolates linear acceleration by filtering out 1g static gravity, requires
 * [REQUIRED_REVERSALS] deliberate back-and-forth acceleration spikes above
 * [LINEAR_G_THRESHOLD] with actual direction reversals within [WINDOW_MS],
 * suppresses triggers for [RESUME_GRACE_MS] after the app returns to the
 * foreground, and enforces [COOLDOWN_MS] after firing. Normal phone handling,
 * unlocking, picking up the device, or single bumps will not trigger it.
 */
class ShakeDetector(
    private val linearGThreshold: Float = LINEAR_G_THRESHOLD,
    private val windowMs: Long = WINDOW_MS,
    private val cooldownMs: Long = COOLDOWN_MS,
    private val resumeGraceMs: Long = RESUME_GRACE_MS,
    private val requiredSpikes: Int = REQUIRED_SPIKES,
) {
    private var gravityInitialized = false
    private var gx = 0f
    private var gy = 0f
    private var gz = 0f

    private var lastSpikeMs = 0L
    private var lastDirX = 0f
    private var lastDirY = 0f
    private var lastDirZ = 0f
    private var spikeCount = 0
    private var lastTriggeredMs = 0L
    private var ignoreUntilMs = 0L

    /** Clear pending spikes and suppress shake detection for [resumeGraceMs] after foregrounding. */
    fun reset(resumeAtMs: Long = 0L) {
        gravityInitialized = false
        gx = 0f
        gy = 0f
        gz = 0f
        lastSpikeMs = 0L
        lastDirX = 0f
        lastDirY = 0f
        lastDirZ = 0f
        spikeCount = 0
        ignoreUntilMs = if (resumeAtMs > 0L) resumeAtMs + resumeGraceMs else 0L
    }

    fun onSample(x: Float, y: Float, z: Float, nowMs: Long): Boolean {
        if (!gravityInitialized) {
            gx = x
            gy = y
            gz = z
            gravityInitialized = true
            return false
        }
        // Low-pass filter isolates static gravity; subtracting it leaves pure linear motion.
        gx = GRAVITY_ALPHA * gx + (1f - GRAVITY_ALPHA) * x
        gy = GRAVITY_ALPHA * gy + (1f - GRAVITY_ALPHA) * y
        gz = GRAVITY_ALPHA * gz + (1f - GRAVITY_ALPHA) * z

        if (ignoreUntilMs > 0L && nowMs < ignoreUntilMs) return false
        if (lastTriggeredMs > 0L && nowMs - lastTriggeredMs < cooldownMs) return false

        val lx = x - gx
        val ly = y - gy
        val lz = z - gz
        val mag = sqrt((lx * lx + ly * ly + lz * lz).toDouble()).toFloat()
        val linearG = mag / SensorManager.GRAVITY_EARTH
        if (linearG < linearGThreshold || mag <= 1e-3f) return false

        val dx = lx / mag
        val dy = ly / mag
        val dz = lz / mag

        if (spikeCount == 0 || nowMs - lastSpikeMs > windowMs) {
            spikeCount = 1
            lastSpikeMs = nowMs
            lastDirX = dx
            lastDirY = dy
            lastDirZ = dz
            return false
        }

        if (nowMs - lastSpikeMs < MIN_SPIKE_GAP_MS) return false

        // Require an actual direction reversal (back-and-forth shake, not a single jolt/drop).
        val dot = dx * lastDirX + dy * lastDirY + dz * lastDirZ
        if (dot > MAX_REVERSAL_DOT) return false

        spikeCount += 1
        lastSpikeMs = nowMs
        lastDirX = dx
        lastDirY = dy
        lastDirZ = dz

        if (spikeCount >= requiredSpikes) {
            spikeCount = 0
            lastTriggeredMs = nowMs
            return true
        }
        return false
    }

    companion object {
        const val GRAVITY_ALPHA = 0.8f
        const val LINEAR_G_THRESHOLD = 2.4f
        const val REQUIRED_SPIKES = 3
        const val WINDOW_MS = 850L
        const val MIN_SPIKE_GAP_MS = 110L
        const val MAX_REVERSAL_DOT = -0.35f
        const val RESUME_GRACE_MS = 2_000L
        const val COOLDOWN_MS = 6_000L
    }
}

private fun captureWindowBitmap(activity: Activity?, onDone: (Bitmap?) -> Unit) {
    if (activity == null) {
        onDone(null)
        return
    }
    val decor = activity.window?.decorView?.rootView ?: run {
        onDone(null)
        return
    }
    val w = decor.width
    val h = decor.height
    if (w <= 0 || h <= 0) {
        onDone(null)
        return
    }
    val bmp = runCatching { Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888) }.getOrNull() ?: run {
        onDone(null)
        return
    }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        runCatching {
            PixelCopy.request(
                activity.window,
                bmp,
                { result ->
                    if (result == PixelCopy.SUCCESS) onDone(bmp)
                    else {
                        bmp.recycle()
                        onDone(null)
                    }
                },
                Handler(Looper.getMainLooper()),
            )
        }.onFailure {
            bmp.recycle()
            onDone(null)
        }
    } else {
        runCatching {
            decor.draw(Canvas(bmp))
            onDone(bmp)
        }.onFailure {
            bmp.recycle()
            onDone(null)
        }
    }
}

/**
 * Global shake-to-report host mounted once in [DeskApp].
 * Detects a firm shake, plays a crisp double haptic pulse, captures a screenshot
 * of the current screen, and opens [ReportIssueSheet].
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ShakeIssueHost(
    activity: Activity?,
    prefs: Prefs,
    screenName: String,
    session: CoreSession?,
    hub: HubSession?,
    reporter: Reporter,
    onInfo: (String) -> Unit,
) {
    val context = LocalContext.current
    val view = LocalView.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val scope = rememberCoroutineScope()
    var enabled by remember { mutableStateOf(prefs.shakeToReport) }
    var sheetOpen by remember { mutableStateOf(false) }
    var screenshot by remember { mutableStateOf<Bitmap?>(null) }
    var capturedScreen by remember { mutableStateOf(screenName) }
    var isResumed by remember(lifecycleOwner) {
        mutableStateOf(lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED))
    }

    // Track foreground/background strictly so the accelerometer is NEVER registered in the background.
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_RESUME -> isResumed = true
                Lifecycle.Event.ON_PAUSE,
                Lifecycle.Event.ON_STOP,
                Lifecycle.Event.ON_DESTROY -> isResumed = false
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    // Keep local flag in sync if toggled from SettingsScreen or on foreground return.
    LaunchedEffect(screenName, isResumed) { enabled = prefs.shakeToReport }

    DisposableEffect(context, lifecycleOwner, enabled, sheetOpen, isResumed) {
        if (!enabled || sheetOpen || !isResumed) {
            return@DisposableEffect onDispose {}
        }
        val sm = context.getSystemService(Context.SENSOR_SERVICE) as? SensorManager
        val accel = sm?.getDefaultSensor(Sensor.TYPE_ACCELEROMETER)
        if (sm == null || accel == null) {
            return@DisposableEffect onDispose {}
        }
        val detector = ShakeDetector().apply {
            // Suppress motion for 2s after foregrounding/reopening so picking up the phone never fires.
            reset(resumeAtMs = System.currentTimeMillis())
        }
        val listener = object : SensorEventListener {
            override fun onSensorChanged(event: SensorEvent) {
                if (event.values.size < 3) return
                if (!lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) return
                // Ignore while lock screen, notification shade, or system dialog has focus.
                if (activity?.window?.decorView?.hasWindowFocus() == false) return
                val fired = detector.onSample(
                    event.values[0],
                    event.values[1],
                    event.values[2],
                    System.currentTimeMillis(),
                )
                if (fired) {
                    Haptics.play(view, Haptic.Signal)
                    capturedScreen = screenName
                    captureWindowBitmap(activity) { bmp ->
                        screenshot?.recycle()
                        screenshot = bmp
                        sheetOpen = true
                    }
                }
            }
            override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}
        }
        sm.registerListener(listener, accel, SensorManager.SENSOR_DELAY_GAME)
        onDispose { sm.unregisterListener(listener) }
    }

    if (sheetOpen) {
        var category by remember { mutableStateOf("Bug") }
        var note by remember { mutableStateOf("") }
        var includeScreenshot by remember { mutableStateOf(screenshot != null) }
        var sending by remember { mutableStateOf(false) }

        fun closeSheet() {
            sheetOpen = false
            screenshot?.recycle()
            screenshot = null
        }

        ModalBottomSheet(onDismissRequest = { if (!sending) closeSheet() }) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 18.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text("Report an issue", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                Text(
                    "Detected shake on $capturedScreen · ${BuildConfig.BRAND_NAME} ${BuildConfig.APP_VERSION_NAME}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )

                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    for (cat in listOf("Bug", "Chart / UI", "Order / Fill", "Signals", "Idea")) {
                        FilterChip(
                            selected = category == cat,
                            onClick = { Haptics.play(view, Haptic.Tick); category = cat },
                            label = { Text(cat) },
                        )
                    }
                }

                OutlinedTextField(
                    value = note,
                    onValueChange = { note = it },
                    label = { Text("What happened?") },
                    placeholder = { Text("Describe what you tapped or expected to see…") },
                    minLines = 3,
                    maxLines = 6,
                    modifier = Modifier.fillMaxWidth(),
                )

                screenshot?.let { bmp ->
                    Surface(
                        Modifier.fillMaxWidth(),
                        shape = RoundedCornerShape(Radius.card),
                        color = MaterialTheme.colorScheme.surfaceContainerLow,
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                    ) {
                        Row(
                            Modifier.padding(10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Image(
                                bitmap = bmp.asImageBitmap(),
                                contentDescription = "Captured screen",
                                contentScale = ContentScale.Crop,
                                modifier = Modifier
                                    .size(width = 56.dp, height = 96.dp)
                                    .clip(RoundedCornerShape(8.dp)),
                            )
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text("Screen snapshot captured", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold)
                                Text(
                                    "Attached if you share via WhatsApp/Telegram; text diagnostics are sent straight to the support log.",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            Switch(checked = includeScreenshot, onCheckedChange = { includeScreenshot = it })
                        }
                    }
                }

                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(
                        enabled = !sending,
                        modifier = Modifier.weight(1f),
                        onClick = {
                            val summary = buildString {
                                append("[${BuildConfig.BRAND_NAME} ${BuildConfig.APP_VERSION_NAME}] ")
                                append("$category on $capturedScreen\n")
                                append("Device: ${Build.MANUFACTURER} ${Build.MODEL} (Android ${Build.VERSION.RELEASE})\n")
                                session?.state?.let { st ->
                                    append("Account: ${st.login} @ ${st.server} (connected=${session.connected}, armed=${st.engine.armed})\n")
                                }
                                if (note.isNotBlank()) append("\n$note")
                            }
                            val shareIntent = Intent(Intent.ACTION_SEND).apply {
                                putExtra(Intent.EXTRA_TEXT, summary)
                                val bmp = screenshot
                                if (includeScreenshot && bmp != null) {
                                    val dir = File(context.cacheDir, "issue_reports").apply { mkdirs() }
                                    val png = File(dir, "issue-${System.currentTimeMillis()}.png")
                                    runCatching {
                                        png.outputStream().use { out -> bmp.compress(Bitmap.CompressFormat.PNG, 90, out) }
                                        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", png)
                                        type = "image/png"
                                        putExtra(Intent.EXTRA_STREAM, uri)
                                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                                    }.onFailure { type = "text/plain" }
                                } else {
                                    type = "text/plain"
                                }
                            }
                            runCatching {
                                context.startActivity(Intent.createChooser(shareIntent, "Share issue report"))
                            }
                        },
                    ) { Text("Share") }

                    Button(
                        enabled = !sending && note.isNotBlank(),
                        modifier = Modifier.weight(1.3f),
                        onClick = {
                            sending = true
                            scope.launch {
                                val summaryText = "[$category · $capturedScreen] ${note.trim()}"
                                val detailJson = buildJsonObject {
                                    put("category", category)
                                    put("screen", capturedScreen)
                                    put("brand", BuildConfig.BRAND_NAME)
                                    put("version", BuildConfig.APP_VERSION_NAME)
                                    put("device", "${Build.MANUFACTURER} ${Build.MODEL} (SDK ${Build.VERSION.SDK_INT})")
                                    put("connected", session?.connected == true)
                                    put("armed", session?.state?.engine?.armed == true)
                                    put("note", note.trim())
                                }
                                reporter.warn(summaryText, detailJson.toString())
                                val signedInHub = hub?.takeIf { it.auth.signedIn }
                                if (signedInHub != null) {
                                    val row = DeviceLog(
                                        id = UUID.randomUUID().toString(),
                                        atMs = System.currentTimeMillis(),
                                        level = "warning",
                                        kind = "user_issue",
                                        message = DeviceLogs.clip(summaryText),
                                        account = session?.state?.login ?: 0L,
                                        currency = session?.state?.currency.orEmpty(),
                                        detail = detailJson,
                                    )
                                    val sp = context.applicationContext.getSharedPreferences("gd-device-logs", Context.MODE_PRIVATE)
                                    val devId = sp.getString("device_id", null) ?: UUID.randomUUID().toString()
                                    runCatching {
                                        signedInHub.client.send(
                                            "/v1/me/device-logs",
                                            "POST",
                                            DeviceLogs.body(listOf(row), devId, Build.MODEL.orEmpty(), BuildConfig.APP_VERSION_NAME),
                                        )
                                    }
                                }
                                Haptics.play(view, Haptic.Confirm)
                                sending = false
                                closeSheet()
                                onInfo("Issue report sent — thank you")
                            }
                        },
                    ) { Text(if (sending) "Sending…" else "Send report") }
                }

                TextButton(
                    modifier = Modifier.align(Alignment.CenterHorizontally),
                    onClick = {
                        prefs.shakeToReport = false
                        enabled = false
                        closeSheet()
                        onInfo("Shake-to-report turned off (re-enable anytime in Settings)")
                    },
                ) { Text("Turn off shake to report") }
                Spacer(Modifier.height(14.dp))
            }
        }
    }
}
