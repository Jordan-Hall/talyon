package com.golddesk.mobile.ui

import android.content.Context
import android.content.ContextWrapper
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Fingerprint
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.Prefs
import java.security.MessageDigest
import java.security.SecureRandom

/** Pure helpers for App Lock PIN hashing, verification, and lock-delay math (unit-tested). */
object AppLockCrypto {
    const val MODE_EITHER = "either"
    const val MODE_PIN = "pin"
    const val MODE_BIOMETRIC = "biometric"
    const val PIN_LENGTH = 4

    fun isValidPin(pin: String): Boolean = pin.length == PIN_LENGTH && pin.all { it.isDigit() }

    fun generateSalt(): String {
        val bytes = ByteArray(16)
        SecureRandom().nextBytes(bytes)
        return bytes.joinToString("") { "%02x".format(it) }
    }

    fun hashPin(pin: String, salt: String): String {
        val digest = MessageDigest.getInstance("SHA-256")
            .digest("$salt:$pin:gd-applock-v1".toByteArray(Charsets.UTF_8))
        return digest.joinToString("") { "%02x".format(it) }
    }

    fun verifyPin(pin: String, salt: String, expectedHash: String): Boolean {
        if (!isValidPin(pin) || salt.isBlank() || expectedHash.isBlank()) return false
        val actual = hashPin(pin, salt)
        return MessageDigest.isEqual(actual.toByteArray(Charsets.UTF_8), expectedHash.toByteArray(Charsets.UTF_8))
    }

    fun shouldRelock(enabled: Boolean, backgroundedAtMs: Long, nowMs: Long, graceSeconds: Int): Boolean {
        if (!enabled || backgroundedAtMs <= 0L) return false
        val elapsedMs = (nowMs - backgroundedAtMs).coerceAtLeast(0L)
        return elapsedMs >= graceSeconds.coerceAtLeast(0) * 1000L
    }

    fun modeLabel(mode: String): String = when (mode) {
        MODE_PIN -> "PIN only"
        MODE_BIOMETRIC -> "Biometric only"
        else -> "Biometric + PIN"
    }

    fun summary(enabled: Boolean, mode: String, hasPin: Boolean): String {
        if (!enabled) return "Off"
        val base = modeLabel(mode)
        return if (mode != MODE_BIOMETRIC && !hasPin) "$base (PIN not set)" else "On · $base"
    }
}

internal fun Context.findFragmentActivity(): FragmentActivity? {
    var cur: Context? = this
    while (cur is ContextWrapper) {
        if (cur is FragmentActivity) return cur
        cur = cur.baseContext
    }
    return cur as? FragmentActivity
}

private fun biometricWithDeviceCredentialFlags(): Int =
    if (android.os.Build.VERSION.SDK_INT >= 30) {
        BiometricManager.Authenticators.BIOMETRIC_STRONG or
            BiometricManager.Authenticators.BIOMETRIC_WEAK or
            BiometricManager.Authenticators.DEVICE_CREDENTIAL
    } else {
        BiometricManager.Authenticators.BIOMETRIC_WEAK or
            BiometricManager.Authenticators.DEVICE_CREDENTIAL
    }

internal fun canUseBiometrics(context: Context): Boolean {
    val bm = BiometricManager.from(context)
    return bm.canAuthenticate(biometricWithDeviceCredentialFlags()) == BiometricManager.BIOMETRIC_SUCCESS
}

internal fun showAppLockBiometricPrompt(
    activity: FragmentActivity,
    title: String,
    subtitle: String,
    allowDeviceCredential: Boolean,
    onSuccess: () -> Unit,
    onError: (String) -> Unit,
) {
    val executor = ContextCompat.getMainExecutor(activity)
    val prompt = BiometricPrompt(
        activity,
        executor,
        object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                onSuccess()
            }

            override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                if (errorCode != BiometricPrompt.ERROR_USER_CANCELED &&
                    errorCode != BiometricPrompt.ERROR_NEGATIVE_BUTTON
                ) {
                    onError(errString.toString())
                }
            }
        },
    )
    val builder = BiometricPrompt.PromptInfo.Builder()
        .setTitle(title)
        .setSubtitle(subtitle)
    if (allowDeviceCredential) {
        builder.setAllowedAuthenticators(biometricWithDeviceCredentialFlags())
    } else {
        builder.setAllowedAuthenticators(
            BiometricManager.Authenticators.BIOMETRIC_STRONG or
                BiometricManager.Authenticators.BIOMETRIC_WEAK,
        )
        builder.setNegativeButtonText("Use PIN")
    }
    runCatching { prompt.authenticate(builder.build()) }
        .onFailure { onError(it.message ?: "Biometric prompt unavailable") }
}

/**
 * Full-screen lock gate mounted at the root of DeskApp.
 * Locks on cold launch and whenever returning from background (past the chosen grace window)
 * whenever the user has turned App Lock on in Settings.
 */
@Composable
internal fun AppLockHost(
    activity: FragmentActivity,
    prefs: Prefs,
) {
    val lifecycleOwner = LocalLifecycleOwner.current
    var locked by remember { mutableStateOf(prefs.appLockEnabled) }
    var backgroundedAtMs by remember { mutableLongStateOf(0L) }
    var promptRound by remember { mutableIntStateOf(0) }

    DisposableEffect(lifecycleOwner, prefs) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_STOP -> {
                    if (prefs.appLockEnabled) {
                        backgroundedAtMs = System.currentTimeMillis()
                    }
                }
                Lifecycle.Event.ON_START -> {
                    if (prefs.appLockEnabled) {
                        if (AppLockCrypto.shouldRelock(
                                enabled = true,
                                backgroundedAtMs = backgroundedAtMs,
                                nowMs = System.currentTimeMillis(),
                                graceSeconds = prefs.appLockGraceSeconds,
                            )
                        ) {
                            locked = true
                            promptRound++
                        }
                        backgroundedAtMs = 0L
                    } else {
                        locked = false
                    }
                }
                else -> {}
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    if (!locked || !prefs.appLockEnabled) return

    val mode = prefs.appLockMode
    val hasPin = prefs.appLockPinHash.isNotBlank() && prefs.appLockPinSalt.isNotBlank()
    val biometricAllowed = mode == AppLockCrypto.MODE_BIOMETRIC || mode == AppLockCrypto.MODE_EITHER
    val pinAllowed = (mode == AppLockCrypto.MODE_PIN || mode == AppLockCrypto.MODE_EITHER) && hasPin
    val biometricReady = remember(activity) { canUseBiometrics(activity) }

    var pinEntry by remember { mutableStateOf("") }
    var errorMsg by remember { mutableStateOf<String?>(null) }
    var failedAttempts by remember { mutableIntStateOf(0) }

    fun triggerBiometric() {
        errorMsg = null
        showAppLockBiometricPrompt(
            activity = activity,
            title = "Unlock ${BuildConfig.BRAND_NAME}",
            subtitle = "Confirm your identity to open your trading workspace",
            allowDeviceCredential = !pinAllowed,
            onSuccess = {
                locked = false
                pinEntry = ""
                failedAttempts = 0
                errorMsg = null
            },
            onError = { msg -> errorMsg = msg },
        )
    }

    LaunchedEffect(locked, promptRound) {
        if (locked && biometricAllowed && biometricReady) {
            triggerBiometric()
        }
    }

    Surface(
        modifier = Modifier.fillMaxSize().zIndex(100f),
        color = MaterialTheme.colorScheme.background,
    ) {
        Column(
            modifier = Modifier.fillMaxSize().padding(horizontal = 24.dp, vertical = 40.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.SpaceBetween,
        ) {
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Spacer(Modifier.height(24.dp))
                Box(
                    modifier = Modifier
                        .size(60.dp)
                        .clip(CircleShape)
                        .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.14f)),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Filled.Lock,
                        contentDescription = "Locked",
                        tint = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.size(30.dp),
                    )
                }
                Spacer(Modifier.height(14.dp))
                Text(
                    text = "${BuildConfig.BRAND_NAME} is locked",
                    style = MaterialTheme.typography.headlineSmall,
                    fontWeight = FontWeight.Bold,
                )
                Spacer(Modifier.height(6.dp))
                Text(
                    text = if (pinAllowed) "Enter your 4-digit PIN or use biometrics" else "Verify with fingerprint, face, or device lock",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
                errorMsg?.let { msg ->
                    Spacer(Modifier.height(10.dp))
                    Text(msg, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
                }
            }

            if (pinAllowed) {
                Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(18.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        repeat(AppLockCrypto.PIN_LENGTH) { idx ->
                            val filled = idx < pinEntry.length
                            Box(
                                modifier = Modifier
                                    .size(16.dp)
                                    .clip(CircleShape)
                                    .background(if (filled) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceVariant)
                                    .border(1.5.dp, MaterialTheme.colorScheme.outline, CircleShape),
                            )
                        }
                    }

                    val rows = listOf(
                        listOf("1", "2", "3"),
                        listOf("4", "5", "6"),
                        listOf("7", "8", "9"),
                        listOf("CLR", "0", "⌫"),
                    )
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        for (row in rows) {
                            Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                                for (key in row) {
                                    OutlinedButton(
                                        onClick = {
                                            errorMsg = null
                                            when (key) {
                                                "CLR" -> pinEntry = ""
                                                "⌫" -> if (pinEntry.isNotEmpty()) pinEntry = pinEntry.dropLast(1)
                                                else -> if (pinEntry.length < AppLockCrypto.PIN_LENGTH) {
                                                    val next = pinEntry + key
                                                    pinEntry = next
                                                    if (next.length == AppLockCrypto.PIN_LENGTH) {
                                                        if (AppLockCrypto.verifyPin(next, prefs.appLockPinSalt, prefs.appLockPinHash)) {
                                                            locked = false
                                                            pinEntry = ""
                                                            failedAttempts = 0
                                                        } else {
                                                            failedAttempts++
                                                            pinEntry = ""
                                                            errorMsg = "Incorrect PIN (attempt $failedAttempts)"
                                                        }
                                                    }
                                                }
                                            }
                                        },
                                        shape = RoundedCornerShape(14.dp),
                                        modifier = Modifier.size(width = 84.dp, height = 56.dp),
                                    ) {
                                        Text(key, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                                    }
                                }
                            }
                        }
                    }
                }
            }

            Column(modifier = Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                if (biometricAllowed && biometricReady) {
                    Button(
                        onClick = { triggerBiometric() },
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                    ) {
                        Icon(Icons.Filled.Fingerprint, contentDescription = null)
                        Spacer(Modifier.size(8.dp))
                        Text("Unlock with biometrics")
                    }
                } else if (!pinAllowed && !biometricReady) {
                    // Fallback if device removed biometrics after enabling biometric-only lock
                    OutlinedButton(
                        onClick = {
                            prefs.appLockEnabled = false
                            locked = false
                        },
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                    ) {
                        Text("Biometrics unavailable on device — turn off lock")
                    }
                }
            }
        }
    }
}

/** Settings -> Account section to toggle App Lock on/off, choose PIN/Biometric mode, and set PIN. */
@Composable
internal fun ColumnScope.AppLockSettingsSection(
    prefs: Prefs,
    onInfo: (String) -> Unit,
) {
    val context = LocalContext.current
    val activity = remember(context) { context.findFragmentActivity() }
    val biometricReady = remember(context) { canUseBiometrics(context) }

    var enabled by remember { mutableStateOf(prefs.appLockEnabled) }
    var mode by remember { mutableStateOf(prefs.appLockMode) }
    var grace by remember { mutableIntStateOf(prefs.appLockGraceSeconds) }
    var hasPin by remember { mutableStateOf(prefs.appLockPinHash.isNotBlank()) }
    var showPinDialog by remember { mutableStateOf(false) }
    var enableAfterPin by remember { mutableStateOf(false) }

    SectionTitle("App lock (PIN & biometrics)")
    Hint("Protect balances and trading actions when opening ${BuildConfig.BRAND_NAME}. Turn on or off any time.")

    Row(
        modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(modifier = Modifier.weight(1f).padding(end = 12.dp)) {
            Text("Require PIN or biometric on open", style = MaterialTheme.typography.titleSmall)
            Text(
                AppLockCrypto.summary(enabled, mode, hasPin),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Switch(
            checked = enabled,
            onCheckedChange = { wantOn ->
                if (wantOn) {
                    if (mode == AppLockCrypto.MODE_BIOMETRIC && biometricReady) {
                        prefs.appLockEnabled = true
                        enabled = true
                        onInfo("App lock enabled (Biometric)")
                    } else if (hasPin) {
                        prefs.appLockEnabled = true
                        enabled = true
                        onInfo("App lock enabled")
                    } else {
                        enableAfterPin = true
                        showPinDialog = true
                    }
                } else {
                    prefs.appLockEnabled = false
                    enabled = false
                    onInfo("App lock turned off")
                }
            },
        )
    }

    if (enabled || hasPin) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            listOf(
                AppLockCrypto.MODE_EITHER to "Biometric + PIN",
                AppLockCrypto.MODE_PIN to "PIN only",
                AppLockCrypto.MODE_BIOMETRIC to "Biometric",
            ).forEach { (value, label) ->
                val selectable = value != AppLockCrypto.MODE_BIOMETRIC || biometricReady
                FilterChip(
                    selected = mode == value,
                    enabled = selectable,
                    onClick = {
                        if (value != AppLockCrypto.MODE_BIOMETRIC && !hasPin) {
                            mode = value
                            prefs.appLockMode = value
                            showPinDialog = true
                        } else {
                            mode = value
                            prefs.appLockMode = value
                            onInfo("Unlock method: $label")
                        }
                    },
                    label = { Text(label) },
                )
            }
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Re-lock:", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            listOf(0 to "Immediately", 30 to "30s", 60 to "1 min").forEach { (sec, label) ->
                FilterChip(
                    selected = grace == sec,
                    onClick = {
                        grace = sec
                        prefs.appLockGraceSeconds = sec
                    },
                    label = { Text(label) },
                )
            }
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            OutlinedButton(
                onClick = {
                    enableAfterPin = false
                    showPinDialog = true
                },
                modifier = Modifier.weight(1f).heightIn(min = MinTap),
            ) {
                Text(if (hasPin) "Change 4-digit PIN" else "Set 4-digit PIN")
            }
            if (biometricReady && activity != null) {
                OutlinedButton(
                    onClick = {
                        showAppLockBiometricPrompt(
                            activity = activity,
                            title = "Test biometric unlock",
                            subtitle = "Confirm fingerprint or face works for ${BuildConfig.BRAND_NAME}",
                            allowDeviceCredential = true,
                            onSuccess = { onInfo("Biometric unlock verified") },
                            onError = { onInfo(it) },
                        )
                    },
                    modifier = Modifier.weight(1f).heightIn(min = MinTap),
                ) {
                    Text("Test biometric")
                }
            }
        }
    }

    if (showPinDialog) {
        var firstPin by remember { mutableStateOf("") }
        var confirmPin by remember { mutableStateOf("") }
        var pinError by remember { mutableStateOf<String?>(null) }

        AlertDialog(
            onDismissRequest = {
                showPinDialog = false
                enableAfterPin = false
            },
            title = { Text(if (hasPin) "Change 4-digit PIN" else "Set a 4-digit PIN") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        "Stored encrypted on this phone only. Used when opening ${BuildConfig.BRAND_NAME}.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    OutlinedTextField(
                        value = firstPin,
                        onValueChange = { s -> firstPin = s.filter { it.isDigit() }.take(AppLockCrypto.PIN_LENGTH); pinError = null },
                        label = { Text("4-digit PIN") },
                        singleLine = true,
                        visualTransformation = PasswordVisualTransformation(),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedTextField(
                        value = confirmPin,
                        onValueChange = { s -> confirmPin = s.filter { it.isDigit() }.take(AppLockCrypto.PIN_LENGTH); pinError = null },
                        label = { Text("Confirm PIN") },
                        singleLine = true,
                        visualTransformation = PasswordVisualTransformation(),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    pinError?.let {
                        Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                    }
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        when {
                            !AppLockCrypto.isValidPin(firstPin) -> pinError = "Enter exactly 4 digits."
                            firstPin != confirmPin -> pinError = "PINs do not match."
                            else -> {
                                val salt = AppLockCrypto.generateSalt()
                                prefs.appLockPinSalt = salt
                                prefs.appLockPinHash = AppLockCrypto.hashPin(firstPin, salt)
                                hasPin = true
                                if (enableAfterPin) {
                                    prefs.appLockEnabled = true
                                    enabled = true
                                }
                                showPinDialog = false
                                enableAfterPin = false
                                onInfo(if (enabled) "PIN saved and App lock enabled" else "App lock PIN updated")
                            }
                        }
                    },
                ) { Text("Save PIN") }
            },
            dismissButton = {
                TextButton(
                    onClick = {
                        showPinDialog = false
                        enableAfterPin = false
                    },
                ) { Text("Cancel") }
            },
        )
    }
}
