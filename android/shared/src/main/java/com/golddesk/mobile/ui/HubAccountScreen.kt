package com.golddesk.mobile.ui

import android.app.Activity
import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.Accounts
import com.golddesk.mobile.data.ConnectionConfig
import com.golddesk.mobile.data.ConnectionMode
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.TradingAccount
import com.golddesk.mobile.hub.AdminSection
import com.golddesk.mobile.hub.HubAccount
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubBrand
import com.golddesk.mobile.hub.HubChallenge
import com.golddesk.mobile.hub.HubSignIn
import com.golddesk.mobile.hub.HubPush
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.hub.HubWords
import com.golddesk.mobile.hub.NewHubAccount
import kotlinx.coroutines.launch

/**
 * The brand's hub from the app: sign in (or sign up, when the brand allows
 * it), the MT5 accounts registered with the brand, the signal stream,
 * wake-up pushes, and the way into
 * the brand admin for staff. Everything detailed is one level down.
 */
@Composable
fun HubAccountScreen(
    contentPadding: PaddingValues,
    onOpenAdmin: () -> Unit,
    onUseOnPhone: () -> Unit,
    onInfo: (String) -> Unit,
    onOpenSecurity: () -> Unit = {},
) {
    val context = LocalContext.current
    val changes by HubRuntime.changes.collectAsState()
    val hub = remember(changes) { HubRuntime.session(context) }
    Column(
        Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        if (hub == null) {
            Text("${BuildConfig.BRAND_NAME} account", style = MaterialTheme.typography.headlineMedium)
            Hint("${BuildConfig.BRAND_NAME} accounts are not available in this build.")
            return@Column
        }
        val auth by hub.auth.state.collectAsState()
        var brand by remember(hub) { mutableStateOf<HubBrand?>(null) }
        var logo by remember(hub) { mutableStateOf<ImageBitmap?>(null) }
        var brandError by remember(hub) { mutableStateOf<String?>(null) }
        var attempt by remember(hub) { mutableIntStateOf(0) }
        LaunchedEffect(hub, attempt) {
            runCatching { hub.brand() }
                .onSuccess { b ->
                    brand = b; brandError = null
                    logo = hub.logo(b)?.let { bytes -> BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap() }
                }
                .onFailure { brandError = HubWords.error(it, BuildConfig.BRAND_NAME) }
        }
        BrandHeader(brand, logo)
        brandError?.let {
            Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
            TextButton(onClick = { brandError = null; attempt++ }, modifier = Modifier.heightIn(min = MinTap)) { Text("Try again") }
        }
        when (val a = auth) {
            is HubAuthState.SignedIn -> SignedIn(hub, a, brand, onOpenAdmin, onUseOnPhone, onInfo, onOpenSecurity)
            is HubAuthState.Ended -> {
                Text(a.reason, style = MaterialTheme.typography.bodyLarge, color = WarnAmber)
                HubAuthForm(hub, brand, onDone = onInfo)
            }
            HubAuthState.SignedOut -> HubAuthForm(hub, brand, onDone = onInfo)
        }
    }
}

/**
 * Debug builds only (About › Developer): point this build at another hub.
 * Empty goes back to the built-in one. Release builds never show it.
 */
@Composable
internal fun DeveloperHubField(onSaved: (String) -> Unit) {
    if (!BuildConfig.DEVELOPER_OPTIONS) return
    val context = LocalContext.current
    var saved by remember { mutableStateOf(HubRuntime.hubUrl(context)) }
    var url by remember { mutableStateOf(saved) }
    var error by remember { mutableStateOf<String?>(null) }
    Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        OutlinedTextField(
            url, { url = it.trim(); error = null },
            label = { Text("Hub") }, placeholder = { Text(BuildConfig.HUB_URL) },
            singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri), modifier = Modifier.fillMaxWidth(),
        )
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
        Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            TextButton(
                enabled = url != saved,
                onClick = {
                    runCatching { HubRuntime.setDeveloperHubUrl(context, url) }
                        .onSuccess { saved = HubRuntime.hubUrl(context); url = saved; onSaved(saved) }
                        .onFailure { error = it.message }
                },
                modifier = Modifier.heightIn(min = MinTap),
            ) { Text("Save hub") }
            if (saved != HubRuntime.normalise(BuildConfig.HUB_URL)) TextButton(
                onClick = { HubRuntime.setDeveloperHubUrl(context, ""); saved = HubRuntime.hubUrl(context); url = saved; onSaved(saved) },
                modifier = Modifier.heightIn(min = MinTap),
            ) { Text("Use the built-in hub") }
        }
    }
}

/** The hub's accent, only when it passes the design's contrast checks on this theme; otherwise the build's own. */
internal fun hubAccent(hex: String?, dark: Boolean): Color? {
    val argb = hex?.removePrefix("#")?.takeIf { it.length == 6 }?.toLongOrNull(16) ?: return null
    val c = Color(0xFF000000 or argb)
    fun contrast(a: Color, b: Color): Float {
        val (x, y) = a.luminance() to b.luminance()
        return (maxOf(x, y) + 0.05f) / (minOf(x, y) + 0.05f)
    }
    val ground = if (dark) Color(0xFF0B0F14) else Color(0xFFFAFBFC)
    val onAccent = readableOn(c)
    return c.takeIf { contrast(it, ground) >= (if (dark) 3.0f else 4.5f) && contrast(onAccent, it) >= 4.5f }
}

@Composable
private fun BrandHeader(brand: HubBrand?, logo: ImageBitmap?) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
        logo?.let { Image(it, contentDescription = "${brand?.name ?: BuildConfig.BRAND_NAME} logo", modifier = Modifier.size(48.dp).clip(RoundedCornerShape(Radius.control))) }
        Column {
            Text(brand?.name ?: BuildConfig.BRAND_NAME, style = MaterialTheme.typography.headlineMedium)
            Hint(if (brand == null) "Loading ${BuildConfig.BRAND_NAME}…" else "Your ${brand.name} account")
        }
    }
}

/** What is wrong with each box of the sign-in forms, in the same words as the website. */
internal object AuthChecks {
    const val MIN_PASSWORD = 10
    private val EMAIL = Regex("[^\\s@]+@[^\\s@]+\\.[^\\s@]+")

    fun name(v: String) = if (v.isBlank()) "Enter your name." else null
    fun email(v: String) = if (EMAIL.matches(v.trim())) null else "Enter a full email address, like name@example.com."
    fun password(v: String) = if (v.isEmpty()) "Enter your password." else null
    fun newPassword(v: String): String? {
        val more = MIN_PASSWORD - v.length
        return if (more <= 0) null else "$more more ${if (more == 1) "character" else "characters"} needed."
    }
    fun newPasswordHelp(v: String) = if (v.isEmpty()) "At least $MIN_PASSWORD characters. Three unrelated words work well." else newPassword(v) ?: "Long enough."
}

private enum class AuthStep { SIGN_IN, CREATE, SECOND_STEP, FORGOT, RESET }

/**
 * Sign in, create an account, answer the second step, or reset a forgotten
 * password: one form that changes what it asks for. Create is always offered,
 * even before the brand has answered: a brand that has closed sign-up says so
 * when asked, and hiding the choice behind a slow network read as "there is
 * no way in".
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun HubAuthForm(hub: HubSession, brand: HubBrand?, startCreating: Boolean = false, onDone: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val name = brand?.name ?: BuildConfig.BRAND_NAME
    val canCreate = brand?.signUpOpen != false
    var step by remember(canCreate) { mutableStateOf(if (startCreating && canCreate) AuthStep.CREATE else AuthStep.SIGN_IN) }
    var email by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var fullName by remember { mutableStateOf("") }
    var whatsapp by remember { mutableStateOf("") }
    var telegram by remember { mutableStateOf("") }
    var showContacts by remember { mutableStateOf(false) }
    var code by remember { mutableStateOf("") }
    var challenge by remember { mutableStateOf<HubChallenge?>(null) }
    var method by remember { mutableStateOf("totp") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var info by remember { mutableStateOf<String?>(null) }
    var tried by remember { mutableStateOf(false) }
    val dark = MaterialTheme.colorScheme.background.luminance() < 0.5f
    val accent = hubAccent(brand?.accent, dark)
    val haptic = rememberHaptic()

    fun go(to: AuthStep) { step = to; error = null; info = null; code = ""; tried = false }
    fun run(block: suspend () -> Unit) {
        busy = true; error = null
        scope.launch {
            runCatching { block() }.onFailure { haptic(Haptic.Reject); error = HubWords.error(it, name) }
            busy = false
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
        if (canCreate && (step == AuthStep.SIGN_IN || step == AuthStep.CREATE)) {
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                val modes = listOf(AuthStep.CREATE to "Create account", AuthStep.SIGN_IN to "Sign in")
                modes.forEachIndexed { idx, (target, label) ->
                    SegmentedButton(
                        selected = step == target,
                        onClick = { if (step != target) go(target) },
                        shape = SegmentedButtonDefaults.itemShape(idx, modes.size),
                        modifier = Modifier.heightIn(min = MinTap),
                    ) { Text(label, maxLines = 1) }
                }
            }
        } else {
            Text(
                when (step) {
                    AuthStep.SIGN_IN -> "Sign in to $name"
                    AuthStep.CREATE -> "Create your $name account"
                    AuthStep.SECOND_STEP -> "Confirm it's you"
                    AuthStep.FORGOT -> "Reset your password"
                    AuthStep.RESET -> "Choose a new password"
                },
                style = MaterialTheme.typography.titleLarge,
            )
        }
        when (step) {
            AuthStep.SIGN_IN, AuthStep.CREATE -> {
                val creating = step == AuthStep.CREATE
                if (creating) OutlinedTextField(fullName, { fullName = it; error = null }, label = { Text("Your name") }, singleLine = true,
                    isError = tried && AuthChecks.name(fullName) != null,
                    supportingText = AuthChecks.name(fullName)?.takeIf { tried }?.let { { Text(it) } },
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Words, imeAction = ImeAction.Next),
                    modifier = Modifier.fillMaxWidth())
                EmailField(email, AuthChecks.email(email).takeIf { tried }) { email = it; error = null }
                PasswordField(
                    password, if (creating) "Choose a password" else "Password",
                    if (creating) AuthChecks.newPasswordHelp(password) else AuthChecks.password(password).takeIf { tried },
                    wrong = tried && (if (creating) AuthChecks.newPassword(password) else AuthChecks.password(password)) != null,
                ) { password = it; error = null }
                if (creating) {
                    if (!showContacts) {
                        TextButton(
                            onClick = { showContacts = true },
                            contentPadding = PaddingValues(horizontal = 4.dp, vertical = 0.dp),
                            modifier = Modifier.heightIn(min = 36.dp),
                        ) { Text("+ Add WhatsApp or Telegram (optional)", style = MaterialTheme.typography.labelLarge) }
                    } else {
                        OutlinedTextField(whatsapp, { whatsapp = it; error = null }, label = { Text("WhatsApp number (optional)") }, placeholder = { Text("+44 7700 900123") },
                            singleLine = true, keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = androidx.compose.ui.text.input.KeyboardType.Phone),
                            modifier = Modifier.fillMaxWidth())
                        OutlinedTextField(telegram, { telegram = it; error = null }, label = { Text("Telegram username (optional)") }, placeholder = { Text("@yourname") },
                            singleLine = true, modifier = Modifier.fillMaxWidth())
                    }
                }
                if (!creating) TextButton(onClick = { go(AuthStep.FORGOT) }, contentPadding = PaddingValues(horizontal = 4.dp, vertical = 0.dp), modifier = Modifier.heightIn(min = 36.dp)) { Text("Forgot password?") }
            }
            AuthStep.SECOND_STEP -> {
                val c = challenge
                val methods = c?.methods.orEmpty()
                Hint(when (method) {
                    "totp" -> "Enter the 6-digit code from your authenticator app."
                    "email" -> "Enter the 6-digit code we emailed to $email."
                    else -> "Enter one of the recovery codes you saved. Each works once."
                })
                CodeField(code, if (method == "recovery") "Recovery code" else "Code", numeric = method != "recovery") { code = it; error = null }
                for (m in methods.filter { it != method }) TextButton(
                    onClick = {
                        method = m; code = ""; error = null
                        if (m == "email" && c != null) run { hub.emailSignInCode(c); info = "Code sent to $email." }
                    },
                    modifier = Modifier.heightIn(min = MinTap),
                ) {
                    Text(when (m) { "totp" -> "Use my authenticator app"; "email" -> "Email me a code instead"; else -> "Use a recovery code" })
                }
            }
            AuthStep.FORGOT -> {
                Hint("We'll email you a code to set a new password.")
                EmailField(email, AuthChecks.email(email).takeIf { tried }) { email = it; error = null }
            }
            AuthStep.RESET -> {
                Hint("If $email has a $name account, a code is on its way. It works for 20 minutes.")
                CodeField(code, "Code from the email", numeric = true) { code = it; error = null }
                PasswordField(password, "New password", AuthChecks.newPasswordHelp(password), wrong = tried && AuthChecks.newPassword(password) != null) { password = it; error = null }
            }
        }
        info?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
        val ready = when (step) {
            AuthStep.SIGN_IN -> AuthChecks.email(email) == null && password.isNotEmpty()
            AuthStep.CREATE -> AuthChecks.name(fullName) == null && AuthChecks.email(email) == null && AuthChecks.newPassword(password) == null
            AuthStep.SECOND_STEP -> code.isNotBlank()
            AuthStep.FORGOT -> AuthChecks.email(email) == null
            AuthStep.RESET -> code.isNotBlank() && AuthChecks.newPassword(password) == null
        }
        Button(
            enabled = !busy && (ready || step != AuthStep.SECOND_STEP),
            colors = if (accent != null) ButtonDefaults.buttonColors(containerColor = accent, contentColor = readableOn(accent)) else ButtonDefaults.buttonColors(),
            shape = RoundedCornerShape(Radius.control),
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
            onClick = {
                if (!ready) { tried = true; haptic(Haptic.Reject) } else when (step) {
                    AuthStep.SIGN_IN -> run {
                        when (val r = hub.signIn(email, password)) {
                            is HubSignIn.Done -> { password = ""; onDone("Signed in to $name") }
                            is HubSignIn.NeedsCode -> {
                                challenge = r.challenge
                                method = r.challenge.methods.firstOrNull { it != "recovery" } ?: "recovery"
                                if (method == "email") { hub.emailSignInCode(r.challenge); info = "Code sent to $email." }
                                password = ""; step = AuthStep.SECOND_STEP; code = ""
                            }
                        }
                    }
                    AuthStep.CREATE -> run { hub.register(email, password, fullName, whatsapp, telegram); password = ""; onDone("Account created. Welcome to $name.") }
                    AuthStep.SECOND_STEP -> run {
                        val c = challenge ?: throw IllegalStateException("This sign-in has expired; sign in again")
                        hub.answer(c, method, code)
                        onDone("Signed in to $name")
                    }
                    AuthStep.FORGOT -> run { hub.forgot(email); go(AuthStep.RESET) }
                    AuthStep.RESET -> run {
                        hub.reset(email, code, password)
                        password = ""; go(AuthStep.SIGN_IN)
                        info = "Password changed, and every device signed out. Sign in with the new one."
                    }
                }
            },
        ) {
            Text(
                if (busy) "One moment…" else when (step) {
                    AuthStep.SIGN_IN -> "Sign in"
                    AuthStep.CREATE -> "Create account"
                    AuthStep.SECOND_STEP -> "Confirm"
                    AuthStep.FORGOT -> "Email me a code"
                    AuthStep.RESET -> "Set new password"
                },
            )
        }
        when (step) {
            AuthStep.SIGN_IN, AuthStep.CREATE -> if (!canCreate) Hint("$name gives out logins. Ask them for yours.")
            else -> TextButton(onClick = { challenge = null; go(AuthStep.SIGN_IN) }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                Text("Back to sign in")
            }
        }
        if (step == AuthStep.SIGN_IN || step == AuthStep.CREATE) Hint("Your $name account is for signals. Your MT5 password is never sent to $name.")
    }
}

@Composable
private fun EmailField(value: String, problem: String? = null, onChange: (String) -> Unit) {
    OutlinedTextField(value, { onChange(it.trim()) }, label = { Text("Email") }, singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email, imeAction = ImeAction.Next),
        isError = problem != null, supportingText = problem?.let { { Text(it) } }, modifier = Modifier.fillMaxWidth())
}

/**
 * The first sign-in with a one-time password: the member replaces it with
 * their own, here, before anything else opens.
 */
@Composable
private fun ChooseOwnPassword(hub: HubSession, who: HubAuthState.SignedIn, brand: String, onDone: () -> Unit) {
    val scope = rememberCoroutineScope()
    var current by remember { mutableStateOf("") }
    var next by remember { mutableStateOf("") }
    var again by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    Text("Choose your own password", style = MaterialTheme.typography.titleLarge)
    Hint("${who.email} was set up with a one-time password. Choose your own to finish signing in to $brand; the one-time password stops working.")
    error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
    PasswordField(current, "One-time password") { current = it }
    PasswordField(next, "New password", "At least 10 characters.") { next = it }
    PasswordField(again, "New password again") { again = it }
    val mismatch = again.isNotEmpty() && again != next
    if (mismatch) Text("The two new passwords are different.", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
    Button(
        onClick = {
            busy = true; error = null
            scope.launch {
                runCatching { hub.client.changePassword(current, next) }
                    .onSuccess { current = ""; next = ""; again = ""; HubRuntime.passwordChangeDue.value = false; onDone() }
                    .onFailure { error = HubWords.error(it, brand) }
                busy = false
            }
        },
        enabled = !busy && current.isNotEmpty() && next.isNotEmpty() && next == again,
        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
    ) { Text(if (busy) "Saving…" else "Save my password") }
    OutlinedButton(onClick = { scope.launch { hub.signOut() } }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Sign out") }
}

@Composable
internal fun PasswordField(value: String, label: String, help: String? = null, wrong: Boolean = false, onChange: (String) -> Unit) {
    var show by remember { mutableStateOf(false) }
    OutlinedTextField(value, onChange, label = { Text(label) }, singleLine = true,
        visualTransformation = if (show) androidx.compose.ui.text.input.VisualTransformation.None else PasswordVisualTransformation(),
        trailingIcon = { TextButton(onClick = { show = !show }) { Text(if (show) "Hide" else "Show") } },
        isError = wrong,
        supportingText = help?.let { { Text(it) } },
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password), modifier = Modifier.fillMaxWidth())
}

@Composable
internal fun CodeField(value: String, label: String, numeric: Boolean, onChange: (String) -> Unit) {
    OutlinedTextField(value, { onChange(if (numeric) it.filter(Char::isDigit).take(8) else it.take(12)) }, label = { Text(label) }, singleLine = true,
        textStyle = MaterialTheme.typography.headlineSmall,
        keyboardOptions = KeyboardOptions(keyboardType = if (numeric) KeyboardType.NumberPassword else KeyboardType.Ascii),
        modifier = Modifier.fillMaxWidth())
}

@Composable
private fun SignedIn(
    hub: HubSession,
    who: HubAuthState.SignedIn,
    brand: HubBrand?,
    onOpenAdmin: () -> Unit,
    onUseOnPhone: () -> Unit,
    onInfo: (String) -> Unit,
    onOpenSecurity: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val name = brand?.name ?: BuildConfig.BRAND_NAME
    var accounts by remember(who) { mutableStateOf<List<HubAccount>?>(null) }
    var sections by remember(who) { mutableStateOf<List<AdminSection>>(emptyList()) }
    var role by remember(who) { mutableStateOf("") }
    var error by remember(who) { mutableStateOf<String?>(null) }
    var adding by remember(who) { mutableStateOf(false) }
    var removing by remember(who) { mutableStateOf<HubAccount?>(null) }
    var fetching by remember(who) { mutableStateOf<Long?>(null) }
    val status by hub.streamStatus.collectAsState()
    val pushChanges by HubPush.changes.collectAsState()
    val pushStatus = remember(pushChanges) { HubPush.status(context) }

    // Signed in with a one-time password from staff: choosing their own comes
    // before anything else, and the hub refuses everything else until then.
    var mustChange by remember(who) { mutableStateOf<Boolean?>(null) }
    suspend fun reload() {
        runCatching { hub.client.accounts() }.onSuccess { accounts = it; error = null }.onFailure { error = HubWords.error(it, name) }
        runCatching { hub.client.capabilities() }.onSuccess { sections = AdminSection.visible(it.capabilities); role = it.roleName }
    }
    LaunchedEffect(who) {
        mustChange = runCatching { hub.client.me().mustChangePassword }.getOrDefault(HubRuntime.passwordChangeDue.value)
        HubRuntime.passwordChangeDue.value = mustChange == true
    }
    LaunchedEffect(who, mustChange) { if (mustChange == false) reload() }
    if (mustChange == true) {
        ChooseOwnPassword(hub, who, name, onDone = { mustChange = false; HubRuntime.touched(); onInfo("Password saved. Use it from now on.") })
        return
    }

    Text(who.name.ifBlank { who.email }, style = MaterialTheme.typography.titleLarge)
    Hint(listOf(who.email, role).filter { it.isNotBlank() }.joinToString(" · "))
    error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
    SettingsLink("Sign-in and security", "Password, two-step sign-in and recovery codes", onOpenSecurity)
    ContactDetails(hub, name, onInfo)
    YourData(hub, name, onInfo)
    // Shared charts: only when the brand lets its members share them.
    val shareGate by hub.charts.gate.collectAsState()
    LaunchedEffect(who) { hub.charts.refreshMe() }
    var people by remember(who) { mutableStateOf(false) }
    if (shareGate.seesShared) SettingsLink("People who share charts", "Follow traders to see the charts they share", { people = true })
    if (people) PeopleSheet(hub, onDismiss = { people = false }, onInfo = onInfo)

    SectionTitle("MT5 accounts")
    Hint("Add the accounts you trade with $name. Only login, server and broker are sent. Your MT5 password stays on this phone.")
    when {
        accounts == null -> Hint("Loading your accounts…")
        accounts!!.isEmpty() -> Hint("No accounts yet. Add the MT5 account you trade with $name.")
    }
    val prefs = remember { Prefs(context) }
    for (a in accounts.orEmpty()) {
        // One way to connect (owner, 29 Nov): an older choice of the web terminal no longer applies.
        val mode = ConnectionMode.NATIVE
        HubAccountRow(a, name, busy = fetching == a.id, onUse = {
            // Each account connects the way its owner chose. A missing native
            // profile is an error to read, never a quiet web-terminal login.
            if (mode == ConnectionMode.WEBTERM) {
                HubRuntime.pendingFromHub.value = TradingAccount(
                    id = Accounts.newId(), name = "${a.login} · ${a.server}", connectionMode = ConnectionMode.WEBTERM,
                    mtLogin = a.login, mtServer = a.server,
                )
                onUseOnPhone()
            } else {
                fetching = a.id
                scope.launch {
                    runCatching { ConnectionConfig.importNative(hub.client.nativeProfile(a.id)) }
                        .onSuccess { HubRuntime.pendingFromHub.value = it; onUseOnPhone() }
                        .onFailure { error = emulatorUnavailable(a.server, name, it) }
                    fetching = null
                }
            }
        }, onRemove = { removing = a })
    }
    if (adding) {
        AddHubAccountForm(name, onCancel = { adding = false }) { request ->
            runCatching { hub.client.addAccount(request) }
                .onSuccess { added -> adding = false; onInfo("Added ${added.login}"); reload() }
                .onFailure { throw IllegalStateException(HubWords.error(it, name)) }
        }
    } else {
        OutlinedButton(onClick = { adding = true }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Connect an MT5 account") }
    }
    removing?.let { a ->
        DestructiveConfirmSheet(
            title = "Remove ${a.login} from $name?",
            body = "$name stops sending you signals for this account. The broker account, its positions and its orders are not touched, and nothing on this phone changes.",
            confirm = "Remove ${a.login} from $name",
            onConfirm = {
                removing = null
                scope.launch { runCatching { hub.client.deleteAccount(a.id) }.onSuccess { reload() }.onFailure { error = HubWords.error(it, name) } }
            },
            onDismiss = { removing = null },
        )
    }

    SectionTitle("Signals")
    Hint(hubStreamWords(status))
    SettingsLink("Wake-up pushes", pushStatus, onClick = {
        val activity = context as? Activity ?: return@SettingsLink
        scope.launch {
            runCatching { HubPush.setUp(activity, hub) }.onFailure { HubPush.setStatus(context, HubWords.error(it, name)) }
        }
    })
    if (sections.isNotEmpty()) {
        SectionTitle("Brand admin")
        SettingsLink("Manage $name", sections.map { it.title }.distinct().joinToString(", "), onOpenAdmin)
    }
    Gap(8)
    OutlinedButton(onClick = { scope.launch { hub.signOut(); onInfo("Signed out of $name") } }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
        Text("Sign out of $name")
    }
}

/** UK GDPR: download everything the brand holds, or delete the account. */
@Composable
internal fun YourData(hub: HubSession, brand: String, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var open by remember(hub) { mutableStateOf(false) }
    var deleting by remember(hub) { mutableStateOf(false) }
    var busy by remember(hub) { mutableStateOf(false) }
    var error by remember(hub) { mutableStateOf<String?>(null) }
    var password by remember(hub) { mutableStateOf("") }
    var word by remember(hub) { mutableStateOf("") }
    var pending by remember(hub) { mutableStateOf<String?>(null) }
    val saver = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.CreateDocument("application/json"),
    ) { uri ->
        val text = pending
        pending = null
        if (uri == null || text == null) return@rememberLauncherForActivityResult
        runCatching { context.contentResolver.openOutputStream(uri)?.use { it.write(text.toByteArray()) } ?: throw java.io.IOException("could not open the file") }
            .onSuccess { onInfo("Your data was saved") }
            .onFailure { error = "Could not save the file: ${it.message}" }
    }
    SettingsLink("Your data", "Download a copy, or delete your account", onClick = { open = !open })
    if (!open) return
    Hint("Download everything $brand holds about you: your account, linked MT5 account numbers, journal, event bookings, alerts and more. Passwords are never included.")
    error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
    OutlinedButton(enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap), onClick = {
        busy = true
        scope.launch {
            runCatching { hub.client.myData() }
                .onSuccess { pending = it; error = null; saver.launch("my-data-${java.time.LocalDate.now()}.json") }
                .onFailure { error = HubWords.error(it, brand) }
            busy = false
        }
    }) { Text(if (busy) "Preparing…" else "Download my data") }
    Hint("Deleting your account removes your journal, charts, bookings, alerts and linked MT5 account numbers for good. Records the law makes $brand keep, such as introducing-broker rebates, stay without your name or email.")
    if (!deleting) {
        OutlinedButton(onClick = { deleting = true }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
            Text("Delete my account…", color = MaterialTheme.colorScheme.error)
        }
        return
    }
    PasswordField(password, "Your password") { password = it }
    OutlinedTextField(word, { word = it }, label = { Text("Type DELETE to confirm") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    Button(
        enabled = !busy && password.isNotEmpty() && word.trim() == "DELETE",
        colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error),
        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
        onClick = {
            busy = true
            scope.launch {
                runCatching { hub.deleteAccount(password, word) }
                    .onSuccess { onInfo("Your $brand account was deleted") }
                    .onFailure { error = HubWords.error(it, brand) }
                busy = false
            }
        },
    ) { Text(if (busy) "Deleting…" else "Delete my account") }
    OutlinedButton(enabled = !busy, onClick = { deleting = false; password = ""; word = "" }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
        Text("Keep my account")
    }
}

@Composable
private fun ContactDetails(hub: HubSession, brand: String, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var me by remember(hub) { mutableStateOf<com.golddesk.mobile.hub.HubUser?>(null) }
    var open by remember(hub) { mutableStateOf(false) }
    var whatsapp by remember(me) { mutableStateOf(me?.whatsapp.orEmpty()) }
    var telegram by remember(me) { mutableStateOf(me?.telegram.orEmpty()) }
    var error by remember(hub) { mutableStateOf<String?>(null) }
    LaunchedEffect(hub) { runCatching { hub.client.me() }.onSuccess { me = it } }
    val summary = me?.let {
        listOfNotNull(
            it.telegram.takeIf { t -> t.isNotBlank() }?.let { t -> "@" + t.removePrefix("@") },
            it.whatsapp.takeIf { w -> w.isNotBlank() },
        ).joinToString(" · ").ifBlank { "Add your WhatsApp and Telegram" }
    } ?: "Loading…"
    SettingsLink("Contact details", summary, onClick = { open = !open })
    if (!open) return
    error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
    OutlinedTextField(whatsapp, { whatsapp = it }, label = { Text("WhatsApp number") }, placeholder = { Text("+44 7700 900123") }, singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Phone), modifier = Modifier.fillMaxWidth())
    OutlinedTextField(telegram, { telegram = it }, label = { Text("Telegram username") }, placeholder = { Text("@yourname") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    Button(modifier = Modifier.fillMaxWidth().heightIn(min = MinTap), onClick = {
        scope.launch {
            runCatching { hub.client.updateProfile(whatsapp = whatsapp, telegram = telegram) }
                .onSuccess { me = it; error = null; onInfo("Contact details saved") }
                .onFailure { error = HubWords.error(it, brand) }
        }
    }) { Text("Save contact details") }
    OutlinedButton(modifier = Modifier.fillMaxWidth().heightIn(min = MinTap), onClick = {
        scope.launch {
            runCatching { hub.client.telegramLink() }
                .onSuccess { url -> context.startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(url)).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)) }
                .onFailure { error = HubWords.error(it, brand) }
        }
    }) { Text(if (me?.telegramId != null) "Telegram linked. Link again" else "Link Telegram") }
    Hint("Opens Telegram and asks $brand's bot to connect this login, so you can be let into the signal groups.")
}

@Composable
private fun HubAccountRow(
    a: HubAccount, brand: String, busy: Boolean,
    onUse: () -> Unit, onRemove: () -> Unit,
) {
    Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(Radius.card), color = MaterialTheme.colorScheme.surface,
        border = androidx.compose.foundation.BorderStroke(1.dp, MaterialTheme.colorScheme.outline)) {
        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            Text("${a.login} · ${a.server}", style = MaterialTheme.typography.titleMedium)
            Hint(HubWords.accountKind(a))
            Text("Connects this phone directly to your MT5 broker.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Row(Modifier.fillMaxWidth().padding(top = Space.xs), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                ActionButton(if (busy) "Fetching…" else "Use on this phone", Modifier.weight(1f), enabled = !busy, tag = "hub-use-${a.id}", onClick = onUse)
                ActionButton("Remove…", Modifier.weight(1f), danger = true, tag = "hub-remove-${a.id}", onClick = onRemove)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AddHubAccountForm(brand: String, onCancel: () -> Unit, onAdd: suspend (NewHubAccount) -> Unit) {
    val scope = rememberCoroutineScope()
    var login by remember { mutableStateOf("") }
    var server by remember { mutableStateOf("") }
    var broker by remember { mutableStateOf("Vantage") }
    var mode by remember { mutableStateOf("real") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
        OutlinedTextField(login, { login = it.filter(Char::isDigit) }, label = { Text("MT5 login") }, singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), modifier = Modifier.fillMaxWidth())
        ServerPicker(server) { server = it }
        OutlinedTextField(broker, { broker = it }, label = { Text("Broker") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            listOf("real" to "Real money", "demo" to "Demo").forEachIndexed { i, (m, label) ->
                SegmentedButton(selected = mode == m, onClick = { mode = m }, shape = SegmentedButtonDefaults.itemShape(i, 2), modifier = Modifier.heightIn(min = MinTap)) { Text(label) }
            }
        }
        Hint("No password here: $brand never needs it. The app asks for it only when you connect this account on this phone.")
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
        Button(
            enabled = !busy && login.isNotEmpty() && server.isNotBlank(),
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
            onClick = {
                busy = true; error = null
                scope.launch {
                    runCatching { onAdd(NewHubAccount(login = login.toLong(), server = server.trim(), broker = broker.trim(), mode = mode)) }
                        .onFailure { error = it.message }
                    busy = false
                }
            },
        ) { Text(if (busy) "Adding…" else "Add account") }
        TextButton(onClick = onCancel, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Cancel") }
    }
}
