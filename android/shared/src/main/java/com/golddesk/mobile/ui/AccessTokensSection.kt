package com.golddesk.mobile.ui

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.PersistableBundle
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.hub.HubAccessToken
import com.golddesk.mobile.hub.HubClient
import com.golddesk.mobile.hub.HubWords
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** What an assistant may be allowed to do; reading is always included. The website's words. */
private val PERMISSIONS = listOf(
    Triple("settings", "Change settings, strategies and channels", "An armed device follows these changes, so they can lead to trades."),
    Triple("views", "Save and open chart views", ""),
    Triple("alerts", "Add and change price alerts", ""),
    Triple("disarm", "Ask a device to disarm", "It can never arm one, or place or close a trade."),
)
private val LASTS = listOf(7 to "1 week", 30 to "1 month", 90 to "3 months", 365 to "1 year")
private val NAMES = mapOf("views" to "chart views", "computer" to "your computer's AI")

internal fun accessTokenWords(t: HubAccessToken, zone: ZoneId = ZoneId.systemDefault()): String {
    fun day(ms: Long) = DateTimeFormatter.ofPattern("d MMM yyyy").format(Instant.ofEpochMilli(ms).atZone(zone))
    val used = t.lastUsedMs?.takeIf { it > 0 }?.let { "Last used ${day(it)}." } ?: "Not used yet."
    return "${t.scopes.joinToString(", ") { NAMES[it] ?: it }}. Ends ${day(t.expiresMs)}. $used".replaceFirstChar(Char::uppercase)
}

/** Keeps a copied secret out of the keyboard's and the system's previews. */
private fun copySecret(context: Context, label: String, text: String) {
    val clip = ClipData.newPlainText(label, text)
    clip.description.extras = PersistableBundle().apply {
        putBoolean(if (android.os.Build.VERSION.SDK_INT >= 33) ClipDescription.EXTRA_IS_SENSITIVE else "android.content.extra.IS_SENSITIVE", true)
    }
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
}

/** Tokens a member gives to their own AI assistant: listed, created and deleted, as on the website. */
@Composable
internal fun AccessTokensSection(client: HubClient, onInfo: (String) -> Unit, onCreate: () -> Unit) {
    val scope = rememberCoroutineScope()
    val brand = BuildConfig.BRAND_NAME
    var tokens by remember { mutableStateOf<List<HubAccessToken>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var asked by remember { mutableStateOf<Long?>(null) }
    var busy by remember { mutableStateOf(false) }

    suspend fun load() {
        try { tokens = client.accessTokens(); error = null } catch (e: CancellationException) { throw e } catch (e: Exception) {
            error = "Your access tokens could not be loaded. ${HubWords.error(e, brand)}"
        }
    }
    LaunchedEffect(client) { load() }

    SectionTitle("AI assistants")
    Hint("Let an assistant that supports MCP read your account, and change only what you allow. Give it this address and an access token.")
    val context = LocalContext.current
    val address = client.base + "/v1/mcp"
    SelectionContainer { Text(address, style = MaterialTheme.typography.bodyMedium, fontFamily = FontFamily.Monospace) }
    TextButton(onClick = {
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("MCP address", address))
        onInfo("Address copied")
    }, modifier = Modifier.heightIn(min = MinTap)) { Text("Copy address") }
    error?.let {
        Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
        TextButton(onClick = { scope.launch { load() } }, modifier = Modifier.heightIn(min = MinTap)) { Text("Try again") }
    }
    if (tokens == null && error == null) Hint("Loading your access tokens…")
    for (t in tokens.orEmpty()) {
        Column(Modifier.fillMaxWidth().padding(vertical = Space.xs)) {
            Text(t.name, style = MaterialTheme.typography.titleMedium)
            Text(accessTokenWords(t), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Row {
                if (asked == t.id) TextButton(onClick = { asked = null }, enabled = !busy, modifier = Modifier.heightIn(min = MinTap)) { Text("Keep it") }
                TextButton(enabled = !busy, modifier = Modifier.heightIn(min = MinTap), onClick = {
                    if (asked != t.id) asked = t.id else {
                        busy = true
                        scope.launch {
                            try {
                                client.deleteAccessToken(t.id)
                                onInfo("${t.name} can no longer use your account.")
                                asked = null
                                load()
                            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                                error = "The token was not deleted. ${HubWords.error(e, brand)}"
                            } finally { busy = false }
                        }
                    }
                }) { Text(if (asked == t.id) "Delete it" else "Delete", color = MaterialTheme.colorScheme.error) }
            }
        }
    }
    FilledTonalButton(onClick = onCreate, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Create access token") }
    Hint("Changing your password or signing out everywhere deletes every token.")
}

@Composable
internal fun ColumnScope.NewAccessToken(client: HubClient, onInfo: (String) -> Unit, onDone: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val brand = BuildConfig.BRAND_NAME
    // Never saved with the screen's state: the secret lives only while it is shown.
    var made by remember { mutableStateOf<String?>(null) }
    var name by remember { mutableStateOf("") }
    var scopes by remember { mutableStateOf(emptySet<String>()) }
    var days by remember { mutableStateOf(90) }
    var password by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    made?.let { secret ->
        SecretOnScreen()
        Text("Copy your token now", style = MaterialTheme.typography.titleLarge)
        Hint("It is shown only here; keep it as private as your password.")
        SelectionContainer { Text(secret, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodyLarge) }
        OutlinedButton(
            onClick = { copySecret(context, "$brand access token", secret); onInfo("Token copied") },
            shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
        ) { Text("Copy token") }
        Button(onClick = { made = null; onDone() }, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("I have saved it") }
        return
    }

    Text("Create access token", style = MaterialTheme.typography.titleLarge)
    OutlinedTextField(name, { name = it.take(60) }, label = { Text("Name") }, placeholder = { Text("What will use it") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    Text("It can read your account. Also allow it to:", style = MaterialTheme.typography.bodyMedium)
    for ((scopeName, label, hint) in PERMISSIONS) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = MinTap).toggleable(scopeName in scopes, role = Role.Checkbox) { on -> scopes = if (on) scopes + scopeName else scopes - scopeName },
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Checkbox(scopeName in scopes, onCheckedChange = null)
            Column(Modifier.weight(1f)) {
                Text(label, style = MaterialTheme.typography.bodyLarge)
                if (hint.isNotEmpty()) Hint(hint)
            }
        }
    }
    Text("Lasts", style = MaterialTheme.typography.bodyMedium)
    Column(Modifier.selectableGroup()) {
        for ((d, label) in LASTS) Row(
            Modifier.fillMaxWidth().heightIn(min = MinTap).selectable(days == d, role = Role.RadioButton) { days = d },
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            RadioButton(days == d, onClick = null)
            Text(label, style = MaterialTheme.typography.bodyLarge)
        }
    }
    PasswordField(password, "Current $brand password") { password = it }
    error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
    Button(
        enabled = !busy && name.isNotBlank() && password.isNotEmpty(),
        shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
        onClick = {
            busy = true
            error = null
            scope.launch {
                try {
                    made = client.createAccessToken(password, name.trim(), PERMISSIONS.map { it.first }.filter { it in scopes }, days)
                    password = ""
                } catch (e: CancellationException) { throw e } catch (e: Exception) { error = HubWords.error(e, brand) } finally { busy = false }
            }
        },
    ) { Text(if (busy) "Creating…" else "Create access token") }
    TextButton(onClick = onDone, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Cancel") }
}
