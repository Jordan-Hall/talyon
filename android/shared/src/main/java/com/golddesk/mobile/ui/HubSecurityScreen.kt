package com.golddesk.mobile.ui

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.view.WindowManager
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.hub.HubSecurity
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.hub.HubTotpSetup
import com.golddesk.mobile.hub.HubWords
import kotlinx.coroutines.launch

/** Keeps screenshots and the app switcher from capturing the screen while a secret is on it. */
@Composable
internal fun SecretOnScreen() {
    val activity = LocalContext.current as? Activity ?: return
    DisposableEffect(Unit) {
        activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        onDispose { activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
    }
}

private fun copy(context: Context, label: String, text: String) {
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(label, text))
}

private sealed interface Editing {
    data object Password : Editing
    data object StartAuthenticator : Editing
    data class Authenticator(val setup: HubTotpSetup) : Editing
    data object StartEmail : Editing
    data object ConfirmEmail : Editing
    data class TurnOff(val method: String) : Editing
    data object NewRecovery : Editing
    data object NewToken : Editing
    data object NewComputer : Editing
    data class ShowRecovery(val codes: List<String>) : Editing
}

/**
 * Sign-in and security for the brand account: the password, and the second
 * step at sign-in (an authenticator app, codes by email, recovery codes).
 * Each change asks for the password again and signs out other devices.
 */
@Composable
fun HubSecurityScreen(contentPadding: PaddingValues, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val hub = remember { HubRuntime.session(context) } ?: return
    val brand = BuildConfig.BRAND_NAME
    var security by remember { mutableStateOf<HubSecurity?>(null) }
    var editing by remember { mutableStateOf<Editing?>(null) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val haptic = rememberHaptic()

    suspend fun reload() {
        runCatching { hub.client.security() }.onSuccess { security = it }.onFailure { error = HubWords.error(it, brand) }
    }
    LaunchedEffect(Unit) { reload() }

    fun run(block: suspend () -> Unit) {
        busy = true; error = null
        scope.launch {
            runCatching { block() }.onFailure { haptic(Haptic.Reject); error = HubWords.error(it, brand) }
            busy = false
        }
    }
    fun done(message: String, next: Editing? = null) { editing = next; onInfo(message); scope.launch { reload() } }

    Column(
        Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState()).padding(horizontal = Space.xl, vertical = Space.m),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        SettingsSearch(SettingsIndex.page("Sign-in and security"), spacing = Space.m, field = editing == null) {
        val s = security
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
        when (val e = editing) {
            null -> {
                SectionTitle("Password")
                SettingsLink("Change password", "Signs out your other devices", { editing = Editing.Password })

                SectionTitle("Two-step sign-in")
                Hint(if (s?.twoStep == true) "Signing in asks for your password and then a code." else "Off. Signing in asks for your password only. Add a second step so a stolen password is not enough.")
                if (s == null) Hint("Loading your sign-in settings…") else {
                    StatusRow(
                        "Authenticator app",
                        if (s.totp) "On. Codes from an app such as Aegis, Google Authenticator or 1Password." else "The strongest option. Works with no signal.",
                        on = s.totp,
                        onTurnOn = { editing = Editing.StartAuthenticator },
                        onTurnOff = { editing = Editing.TurnOff("totp") },
                    )
                    StatusRow(
                        "Codes by email",
                        when {
                            s.emailCodes -> "On. A code is emailed at each sign-in."
                            !s.emailReady -> "Not available yet: $brand has not set up email."
                            else -> "A code emailed at each sign-in. Only as safe as your email account."
                        },
                        on = s.emailCodes,
                        enabled = s.emailReady || s.emailCodes,
                        onTurnOn = { editing = Editing.StartEmail },
                        onTurnOff = { editing = Editing.TurnOff("email") },
                    )
                    if (s.twoStep) SettingsLink(
                        "Recovery codes",
                        "${s.recoveryLeft} left. Each gets you in once if you lose your phone.",
                        { editing = Editing.NewRecovery },
                    )
                }
                AccessTokensSection(hub.client, onInfo) { editing = Editing.NewToken }
                ComputersSection(hub.client, onInfo) { editing = Editing.NewComputer }
            }
            Editing.NewToken -> NewAccessToken(hub.client, onInfo) { editing = null }
            Editing.NewComputer -> AddComputer(hub.client, onInfo) { editing = null }
            Editing.Password -> {
                var current by remember { mutableStateOf("") }
                var next by remember { mutableStateOf("") }
                Text("Change password", style = MaterialTheme.typography.titleLarge)
                PasswordField(current, "Current password") { current = it }
                PasswordField(next, "New password", "At least 10 characters.") { next = it }
                Actions("Change password", busy, current.isNotEmpty() && next.isNotEmpty(), onCancel = { editing = null }) {
                    run { hub.client.changePassword(current, next); com.golddesk.mobile.hub.HubRuntime.passwordChangeDue.value = false; done("Password changed. Other devices are signed out.") }
                }
            }
            Editing.StartAuthenticator, Editing.StartEmail, Editing.NewRecovery, is Editing.TurnOff -> {
                var password by remember { mutableStateOf("") }
                Text(
                    when (e) {
                        Editing.StartAuthenticator -> "Set up an authenticator app"
                        Editing.StartEmail -> "Turn on codes by email"
                        Editing.NewRecovery -> "Make new recovery codes"
                        else -> "Turn this off"
                    },
                    style = MaterialTheme.typography.titleLarge,
                )
                Hint(when (e) {
                    Editing.NewRecovery -> "Your old recovery codes stop working."
                    is Editing.TurnOff -> "Other devices are signed out."
                    else -> "Enter your $brand password to continue."
                })
                PasswordField(password, "$brand password") { password = it }
                Actions("Continue", busy, password.isNotEmpty(), onCancel = { editing = null }) {
                    run {
                        when (e) {
                            Editing.StartAuthenticator -> editing = Editing.Authenticator(hub.client.startAuthenticator(password))
                            Editing.StartEmail -> { hub.client.startEmailCodes(password); editing = Editing.ConfirmEmail }
                            Editing.NewRecovery -> editing = Editing.ShowRecovery(hub.client.newRecoveryCodes(password))
                            is Editing.TurnOff -> { hub.client.turnOff(password, e.method); done("Turned off. Other devices are signed out.") }
                            else -> Unit
                        }
                    }
                }
            }
            is Editing.Authenticator -> {
                SecretOnScreen()
                var code by remember { mutableStateOf("") }
                Text("Add $brand to your authenticator app", style = MaterialTheme.typography.titleLarge)
                OutlinedButton(
                    onClick = {
                        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(e.setup.uri))) }
                            .onFailure { error = "No authenticator app on this phone. Install one, such as Aegis, or scan the code from another phone." }
                    },
                    shape = RoundedCornerShape(Radius.control),
                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                ) { Text("Add to an authenticator app on this phone") }
                Hint("Or scan this with the app on another phone:")
                QrImage(e.setup.uri, "Authenticator setup code")
                Hint("Or type this key into the app:")
                Text(e.setup.secret.chunked(4).joinToString(" "), fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.titleMedium)
                TextButton(onClick = { copy(context, "Authenticator key", e.setup.secret); onInfo("Key copied") }, modifier = Modifier.heightIn(min = MinTap)) { Text("Copy key") }
                Hint("Then enter the 6-digit code the app shows:")
                CodeField(code, "Code", numeric = true) { code = it }
                Actions("Turn on", busy, code.length == 6, onCancel = { editing = null }) {
                    run {
                        val codes = hub.client.confirmAuthenticator(code)
                        if (codes.isNullOrEmpty()) done("Authenticator app on") else { onInfo("Authenticator app on"); editing = Editing.ShowRecovery(codes) }
                    }
                }
            }
            Editing.ConfirmEmail -> {
                var code by remember { mutableStateOf("") }
                Text("Check your email", style = MaterialTheme.typography.titleLarge)
                Hint("Enter the 6-digit code we sent to your $brand email.")
                CodeField(code, "Code", numeric = true) { code = it }
                Actions("Turn on", busy, code.length == 6, onCancel = { editing = null }) {
                    run {
                        val codes = hub.client.confirmEmailCodes(code)
                        if (codes.isNullOrEmpty()) done("Codes by email on") else { onInfo("Codes by email on"); editing = Editing.ShowRecovery(codes) }
                    }
                }
            }
            is Editing.ShowRecovery -> {
                SecretOnScreen()
                Text("Save your recovery codes", style = MaterialTheme.typography.titleLarge)
                Hint("If you lose your phone, each of these gets you in once. Keep them somewhere safe, like a password manager. They are shown only now.")
                Text(e.codes.chunked(2).joinToString("\n") { it.joinToString("    ") }, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.titleMedium)
                OutlinedButton(
                    onClick = { copy(context, "$brand recovery codes", e.codes.joinToString("\n")); onInfo("Recovery codes copied") },
                    shape = RoundedCornerShape(Radius.control),
                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                ) { Text("Copy all") }
                Button(onClick = { done("Recovery codes saved") }, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                    Text("I've saved them")
                }
            }
        }
        }
    }
}

@Composable
private fun StatusRow(title: String, detail: String, on: Boolean, enabled: Boolean = true, onTurnOn: () -> Unit, onTurnOff: () -> Unit) {
    Row(Modifier.fillMaxWidth().settingSpot(title).padding(vertical = Space.xs), verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text((if (on) "● " else "○ ") + title, style = MaterialTheme.typography.titleMedium)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (on) TextButton(onClick = onTurnOff, modifier = Modifier.heightIn(min = MinTap)) { Text("Turn off") }
        else FilledTonalButton(onClick = onTurnOn, enabled = enabled, modifier = Modifier.heightIn(min = MinTap)) { Text("Turn on") }
    }
}

@Composable
private fun Actions(label: String, busy: Boolean, ready: Boolean, onCancel: () -> Unit, onGo: () -> Unit) {
    Button(onClick = onGo, enabled = !busy && ready, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
        Text(if (busy) "One moment…" else label)
    }
    TextButton(onClick = onCancel, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Cancel") }
}
