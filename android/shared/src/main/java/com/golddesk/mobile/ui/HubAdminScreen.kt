package com.golddesk.mobile.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.hub.AdminPowers
import com.golddesk.mobile.hub.AdminSection
import com.golddesk.mobile.hub.HubAuditRow
import com.golddesk.mobile.hub.HubOffer
import com.golddesk.mobile.hub.HubRole
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.hub.HubSwitches
import com.golddesk.mobile.hub.HubUser
import com.golddesk.mobile.hub.HubWords
import kotlinx.coroutines.launch
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * The brand's administration, for staff: only the sections the signed-in
 * role holds (read from the hub now, not remembered), each a plain list with
 * one action per row. The hub checks every action again; when it refuses,
 * its reason is shown as it gave it.
 */
@Composable
fun HubAdminScreen(
    contentPadding: PaddingValues,
    onBack: () -> Unit,
    onInfo: (String) -> Unit,
    initialSection: AdminSection? = null,
) {
    val context = LocalContext.current
    val changes by HubRuntime.changes.collectAsState()
    val hub = remember(changes) { HubRuntime.session(context) } ?: return
    var powers by remember(hub) { mutableStateOf<AdminPowers?>(null) }
    var error by remember(hub) { mutableStateOf<String?>(null) }
    var open by remember(hub, initialSection) { mutableStateOf(initialSection) }
    LaunchedEffect(hub) {
        runCatching { hub.client.capabilities() }
            .onSuccess { powers = AdminPowers(it.capabilities.toSet(), owner = it.owner) }
            .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
    }
    OnPageStart(Screen.HubAdmin::class) { part -> open = AdminSection.entries.firstOrNull { it.name == part } }
    androidx.activity.compose.BackHandler(enabled = open != null) { open = null }
    Column(Modifier.fillMaxSize().padding(contentPadding).padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        TextButton(onClick = { if (open != null) open = null else onBack() }, modifier = Modifier.heightIn(min = MinTap)) {
            Text(if (open != null) "‹ Brand admin" else "‹ ${BuildConfig.BRAND_NAME} account")
        }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        val p = powers
        val sections = p?.let { AdminSection.visible(it.capabilities) }.orEmpty()
        when {
            p == null && error == null -> Hint("Loading what you may manage…")
            // The role could not be read: the reason is above, and no section opens on a guess.
            p == null && open != null && open != AdminSection.Health -> {}
            open == null -> {
                Column(Modifier.verticalScroll(androidx.compose.foundation.rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    Text("Brand admin", style = MaterialTheme.typography.headlineMedium)
                    if (sections.isEmpty()) Hint("Your role has nothing to manage here.")
                    for (s in sections) SettingsLink(s.title, sectionSummary(s, p!!), { open = s })
                }
            }
            else -> when (open!!) {
                AdminSection.Users -> UsersSection(hub, p!!, onInfo)
                AdminSection.Accounts -> AccountsSection(hub)
                AdminSection.Channels -> ChannelsSection(hub, p!!, onInfo)
                AdminSection.Audit -> AuditSection(hub)
                AdminSection.Branding -> BrandingSection(hub, p!!, onInfo)
                AdminSection.Members -> MembersSection(hub, p!!, onInfo)
                AdminSection.TelegramBot -> TelegramBotSection(hub, onInfo)
                AdminSection.Profiles -> ProfilesSection(hub, onInfo)
                AdminSection.Health -> HealthSection(hub)
                AdminSection.PlatformBrands -> PlatformBrandsSection(hub, "channels.manage" in p!!.capabilities, onInfo)
                AdminSection.PlatformChannels -> PlatformChannelsSection(hub, onInfo)
            }
        }
    }
}

private fun sectionSummary(s: AdminSection, p: AdminPowers): String = when (s) {
    AdminSection.Users -> if (p.changeRoles) "See users, change their role and channels" else if (p.grantChannels) "See users and their channels" else "See who can sign in"
    AdminSection.Accounts -> "See the MT5 accounts members have added"
    AdminSection.Channels -> "Which channels are offered, and to whom"
    AdminSection.Audit -> "Who changed what, newest first"
    AdminSection.Branding -> "Name, colour and logo"
    AdminSection.Members -> if (p.manageUsers) "Add, edit and remove members; their contacts and accounts" else "Who your members are"
    AdminSection.TelegramBot -> "Your bot, and the signal groups it lets members into"
    AdminSection.Profiles -> "What phones need to connect to each broker server"
    AdminSection.Health -> "Which services are running, and how fast signals and orders go through"
    AdminSection.PlatformBrands -> "Every brand on the platform, its status and its channels"
    AdminSection.PlatformChannels -> "Every signal channel the platform reads"
}

@Composable
internal fun <T> rememberLoad(key: Any?, load: suspend () -> T): Triple<T?, String?, () -> Unit> {
    var value by remember(key) { mutableStateOf<T?>(null) }
    var error by remember(key) { mutableStateOf<String?>(null) }
    var round by remember(key) { mutableIntStateOf(0) }
    LaunchedEffect(key, round) {
        runCatching { load() }.onSuccess { value = it; error = null }.onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
    }
    return Triple(value, error, { round++ })
}

@Composable
internal fun AdminRow(title: String, detail: String, trailing: (@Composable RowScope.() -> Unit)? = null, onClick: (() -> Unit)? = null) {
    Surface(
        Modifier.fillMaxWidth().then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier).heightIn(min = MinTap),
        shape = RoundedCornerShape(Radius.panel), color = MaterialTheme.colorScheme.surface, border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
    ) {
        Row(Modifier.padding(horizontal = 14.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            trailing?.invoke(this)
            if (onClick != null) Text("›", style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.primary)
        }
    }
}

// ---- users -----------------------------------------------------------------

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun UsersSection(hub: HubSession, p: AdminPowers, onInfo: (String) -> Unit) {
    var query by remember { mutableStateOf("") }
    val (users, error, reload) = rememberLoad(query) { hub.client.adminUsers(query) }
    var picked by remember { mutableStateOf<HubUser?>(null) }
    Text("Users", style = MaterialTheme.typography.headlineMedium)
    OutlinedTextField(query, { query = it }, label = { Text("Search by email or name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    if (users == null && error == null) Hint("Loading users…")
    if (users?.isEmpty() == true) Hint("No user matches. Customers appear here when they sign up in the app.")
    LazyColumn(verticalArrangement = Arrangement.spacedBy(Space.s)) {
        items(users.orEmpty(), key = { it.id }) { u ->
            AdminRow(u.name.ifBlank { u.email }, "${u.email} · ${u.roleName.ifBlank { u.role }}" + if (u.status != "active") " · disabled" else "", onClick = { picked = u })
        }
    }
    picked?.let { u ->
        ModalBottomSheet(onDismissRequest = { picked = null }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
            UserSheet(hub, u, p, onDone = { msg -> onInfo(msg); picked = null; reload() })
        }
    }
}

@Composable
private fun UserSheet(hub: HubSession, u: HubUser, p: AdminPowers, onDone: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    var error by remember { mutableStateOf<String?>(null) }
    var bulkBusy by remember { mutableStateOf(false) }
    val (roles) = rememberLoad(u.id) { hub.client.adminRoles() }
    val (accounts) = rememberLoad(u.id) { runCatching { hub.client.adminAccounts().filter { it.userId == u.id } }.getOrDefault(emptyList()) }
    val (offers) = rememberLoad(u.id) { if (p.grantChannels) hub.client.adminChannels() else emptyList() }
    val (grants, _, reloadGrants) = rememberLoad(u.id) { if (p.grantChannels) hub.client.grants(u.id) else null }
    var role by remember(u.id) { mutableStateOf(u.role) }
    Column(Modifier.fillMaxWidth().verticalScroll(androidx.compose.foundation.rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Text(u.name.ifBlank { u.email }, style = MaterialTheme.typography.headlineSmall)
        Hint("${u.email} · ${u.roleName.ifBlank { u.role }}")
        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        if (!accounts.isNullOrEmpty()) {
            SectionTitle("Linked MT5 accounts")
            for (a in accounts) {
                AdminRow("${a.login} · ${a.server}", HubWords.accountKind(a))
            }
        }
        if (p.changeRoles) {
            SectionTitle("Role")
            val choices: List<HubRole> = roles.orEmpty().filter { it.editableByYou }
            if (roles != null && choices.isEmpty()) Hint("No role you may give.")
            for (r in choices) ChoiceTile(r.name.ifBlank { r.key }, roleWords(r), selected = role == r.key, onClick = { role = r.key })
            Button(
                enabled = role != u.role, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                onClick = {
                    scope.launch {
                        runCatching { hub.client.setRole(u.id, role) }
                            .onSuccess { onDone("${u.email} is now ${it.roleName.ifBlank { it.role }}") }
                            .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
                    }
                },
            ) { Text("Give this role") }
        }
        if (p.grantChannels) {
            SectionTitle("Signal channels")
            val entitled = grants?.entitledChannels.orEmpty().toSet()
            val explicit = grants?.grants.orEmpty().associate { it.channelId to it.allow }
            val offerList = offers.orEmpty()
            if (offers?.isEmpty() == true) Hint("No channels are offered to ${BuildConfig.BRAND_NAME} yet.")
            if (offerList.size > 1) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    OutlinedButton(
                        enabled = !bulkBusy,
                        onClick = {
                            bulkBusy = true; error = null
                            scope.launch {
                                runCatching { for (o in offerList) hub.client.setGrant(u.id, o.channelId, true) }
                                    .onSuccess { reloadGrants() }
                                    .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
                                bulkBusy = false
                            }
                        },
                        modifier = Modifier.weight(1f).heightIn(min = MinTap),
                    ) { Text("Grant all") }
                    OutlinedButton(
                        enabled = !bulkBusy,
                        onClick = {
                            bulkBusy = true; error = null
                            scope.launch {
                                runCatching { for (o in offerList) hub.client.removeGrant(u.id, o.channelId) }
                                    .onSuccess { reloadGrants() }
                                    .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
                                bulkBusy = false
                            }
                        },
                        modifier = Modifier.weight(1f).heightIn(min = MinTap),
                    ) { Text("Revoke all") }
                }
            }
            for (o in offerList) {
                val granted = explicit[o.channelId] == true
                AdminRow(
                    o.name,
                    (if (o.channelId in entitled) "✓ Receives it" else "○ Does not receive it") + " · " + accessWords(o),
                    trailing = {
                        Switch(checked = granted, enabled = !bulkBusy, onCheckedChange = { allow ->
                            scope.launch {
                                runCatching { if (allow) hub.client.setGrant(u.id, o.channelId, true) else hub.client.removeGrant(u.id, o.channelId) }
                                    .onSuccess { reloadGrants() }
                                    .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
                            }
                        })
                    },
                )
            }
            Hint("The switch is a grant: a customer receives a channel only once granted it.")
        }
        if (p.manageUsers) ProviderSwitch(hub, u)
        if (p.manageUsers) {
            var confirmReset by remember(u.id) { mutableStateOf(false) }
            SectionTitle("Signing in")
            ActionButton("Email a password reset code", Modifier.fillMaxWidth(), tag = "send-reset-${u.id}") {
                scope.launch {
                    runCatching { hub.client.sendReset(u.id) }
                        .onSuccess { onDone("Reset code sent to ${u.email}") }
                        .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
                }
            }
            ActionButton("Reset two-step sign-in…", Modifier.fillMaxWidth(), danger = true, tag = "reset-2fa-${u.id}") { confirmReset = true }
            Hint("For a lost phone: turns off their authenticator app and email codes and signs them out everywhere. They sign in with their password alone, then set it up again.")
            if (confirmReset) DestructiveConfirmSheet(
                title = "Reset ${u.email}'s two-step sign-in?",
                body = "Their authenticator app, email codes and recovery codes stop working, and every device they use is signed out. Only do this once you are sure it is them asking.",
                confirm = "Reset two-step sign-in",
                onConfirm = {
                    confirmReset = false
                    scope.launch {
                        runCatching { hub.client.resetTwoStep(u.id) }
                            .onSuccess { onDone("Two-step sign-in reset for ${u.email}") }
                            .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
                    }
                },
                onDismiss = { confirmReset = false },
            )
            UserPrivacy(hub, u.id, u.email, onDone = onDone, onError = { error = it })
        }
    }
}

/**
 * UK GDPR requests made to staff: a copy of the user's data (subject access),
 * saved where the owner chooses, and erasure (docs/DATA_RETENTION.md).
 */
@Composable
private fun UserPrivacy(hub: HubSession, userId: Long, email: String, onDone: (String) -> Unit, onError: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var pending by remember(userId) { mutableStateOf<String?>(null) }
    var confirmErase by remember(userId) { mutableStateOf(false) }
    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { uri ->
        val text = pending
        pending = null
        if (uri == null || text == null) return@rememberLauncherForActivityResult
        runCatching { context.contentResolver.openOutputStream(uri)?.use { it.write(text.toByteArray()) } ?: throw java.io.IOException("could not open the file") }
            .onSuccess { onDone("Saved $email's data") }
            .onFailure { onError("Could not save the file: ${it.message}") }
    }
    SectionTitle("Data requests (UK GDPR)")
    ActionButton("Download their data", Modifier.fillMaxWidth(), tag = "user-data-$userId") {
        scope.launch {
            runCatching { hub.client.userData(userId) }
                .onSuccess { pending = it; saver.launch("user-$userId-data.json") }
                .onFailure { onError(HubWords.error(it, BuildConfig.BRAND_NAME)) }
        }
    }
    ActionButton("Erase this user…", Modifier.fillMaxWidth(), danger = true, tag = "erase-$userId") { confirmErase = true }
    Hint("Answer a request only once you are sure it is them asking. Send their data to them securely.")
    if (confirmErase) DestructiveConfirmSheet(
        title = "Erase $email?",
        body = "Their login, journal, charts, bookings, alerts and linked MT5 account numbers are deleted for good. Introducing-broker rebate records are kept without their name or email. This cannot be undone.",
        confirm = "Erase this user",
        onConfirm = {
            confirmErase = false
            scope.launch {
                runCatching { hub.client.eraseUser(userId) }
                    .onSuccess { onDone("$email was erased") }
                    .onFailure { onError(HubWords.error(it, BuildConfig.BRAND_NAME)) }
            }
        },
        onDismiss = { confirmErase = false },
    )
}

private fun roleWords(r: HubRole): String =
    if (r.capabilities.isEmpty()) "Receives signals; manages nothing" else "${r.capabilities.size} permission${if (r.capabilities.size == 1) "" else "s"} · ${r.users} user${if (r.users == 1L) "" else "s"}"

@Suppress("UNUSED_PARAMETER")
private fun accessWords(o: HubOffer): String = "only customers granted it"

// ---- accounts --------------------------------------------------------------

@Composable
private fun AccountsSection(hub: HubSession) {
    val (accounts, error) = rememberLoad(Unit) { hub.client.adminAccounts() }
    Text("MT5 accounts", style = MaterialTheme.typography.headlineMedium)
    error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    if (accounts == null && error == null) Hint("Loading accounts…")
    if (accounts != null && accounts.isEmpty()) Hint("No accounts yet. A customer's account shows here when they add it in the app.")
    LazyColumn(verticalArrangement = Arrangement.spacedBy(Space.s)) {
        items(accounts.orEmpty(), key = { it.id }) { a ->
            Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(Radius.panel), color = MaterialTheme.colorScheme.surface, border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline)) {
                Column(Modifier.padding(horizontal = 14.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                    Text("${a.login} · ${a.server}", style = MaterialTheme.typography.titleSmall)
                    Hint(listOf(HubWords.accountKind(a), "user ${a.userId}").filter { it.isNotBlank() }.joinToString(" · "))
                }
            }
        }
    }
}

// ---- channels, audit, branding ---------------------------------------------

@Composable
private fun ChannelsSection(hub: HubSession, p: AdminPowers, onInfo: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val (offers, error) = rememberLoad(Unit) { hub.client.adminChannels() }
    // The switch shows what the hub last confirmed, by channel id.
    val trailing = remember { mutableStateMapOf<Long, Boolean>() }
    var busy by remember { mutableStateOf<Long?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    Text("Channel access", style = MaterialTheme.typography.headlineMedium)
    Hint("The channels offered to ${BuildConfig.BRAND_NAME}. Grant one to a customer from Users.")
    error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    failure?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    if (offers?.isEmpty() == true) Hint("No channels are offered yet. The platform offers them.")
    LazyColumn(verticalArrangement = Arrangement.spacedBy(Space.s)) {
        items(offers.orEmpty(), key = { it.channelId }) { o -> Column {
            AdminRow(o.name, "Goes to ${accessWords(o)}" + if (o.live) "" else " · ○ switched off by the platform")
            if (p.channelTrailing) {
                val allowed = trailing[o.channelId] ?: o.trailingAllowed
                SwitchRow("Allow trailing stops", "Off: members' phones will not trail stops on trades from this channel.", allowed, enabled = busy == null) { want ->
                    busy = o.channelId; failure = null
                    scope.launch {
                        runCatching { hub.client.setChannelTrailing(o.channelId, want) }
                            .onSuccess {
                                trailing[o.channelId] = want
                                onInfo(if (want) "Trailing allowed on ${o.name}" else "Trailing off on ${o.name}")
                            }
                            .onFailure { failure = HubWords.error(it, BuildConfig.BRAND_NAME) }
                        busy = null
                    }
                }
            }
        } }
    }
}

private val auditTime = SimpleDateFormat("d MMM HH:mm", Locale.UK)

@Composable
private fun AuditSection(hub: HubSession) {
    val (rows, error) = rememberLoad(Unit) { hub.client.audit() }
    Text("Audit log", style = MaterialTheme.typography.headlineMedium)
    error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    if (rows?.isEmpty() == true) Hint("Nothing recorded yet. Every sign-in and change is listed here.")
    LazyColumn(verticalArrangement = Arrangement.spacedBy(Space.s)) {
        items(rows.orEmpty(), key = { it.id }) { r: HubAuditRow ->
            AdminRow(r.action.replace('.', ' ').replace('_', ' ').replaceFirstChar { it.uppercase() },
                "${auditTime.format(Date(r.atMs))} · ${r.target}" + (r.actor?.let { " · by user $it" } ?: ""))
        }
    }
}

/**
 * Staff mark a member as a provider: when the owner lets providers share,
 * they can share their charts with followers or the whole brand.
 */
@Composable
private fun ProviderSwitch(hub: HubSession, u: HubUser) {
    val scope = rememberCoroutineScope()
    var provider by remember(u.id) { mutableStateOf(u.provider) }
    var busy by remember(u.id) { mutableStateOf(false) }
    var error by remember(u.id) { mutableStateOf<String?>(null) }
    SectionTitle("Chart sharing")
    AdminRow(
        "Provider",
        if (provider) "Can share their charts when providers are allowed to" else "Cannot share charts unless every member can",
        trailing = {
            Switch(checked = provider, enabled = !busy, onCheckedChange = { on ->
                busy = true; error = null
                scope.launch {
                    runCatching { hub.client.setProvider(u.id, on) }
                        .onSuccess { provider = on }
                        .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
                    busy = false
                }
            })
        },
    )
    error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    Hint("Providers post signals and mark charts. Only their lines are shared, never their trades.")
}

/** The owner's switches for chart sharing. Others with branding rights see them but cannot change them. */
@Composable
private fun SharingSwitches(hub: HubSession, canSet: Boolean, onInfo: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val (loaded, loadError, reload) = rememberLoad(Unit) { hub.client.meWithBrand().tenant?.switches ?: HubSwitches() }
    var switches by remember(loaded) { mutableStateOf(loaded) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    SectionTitle("Chart sharing")
    (error ?: loadError)?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    val now = switches
    if (now == null) {
        if (loadError == null) Hint("Loading…")
        return
    }
    fun set(next: HubSwitches, words: String) {
        busy = true; error = null
        scope.launch {
            // The hub takes the whole set of switches at once, never one alone.
            runCatching { hub.client.setSwitches(next) }
                .onSuccess { switches = next; onInfo(words); hub.charts.refreshMe() }
                .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME); reload() }
            busy = false
        }
    }
    SwitchRow("Providers can share charts", "Members you mark as providers can share their lines", now.providersCanShare, canSet && !busy) {
        set(now.copy(providersCanShare = it), if (it) "Providers can now share charts" else "Providers can no longer share charts")
    }
    SwitchRow("Every member can share charts", "Any member can share their lines with followers or everyone", now.membersCanShare, canSet && !busy) {
        set(now.copy(membersCanShare = it), if (it) "Every member can now share charts" else "Members can no longer share charts")
    }
    SwitchRow("Live charts", "A shared chart set to live shows each change as it is made", now.liveStreaming, canSet && !busy) {
        set(now.copy(liveStreaming = it), if (it) "Live charts are on" else "Live charts are off")
    }
    SwitchRow("Copy lines", "Members can copy a shared chart's lines onto their own chart", now.copyMarkup, canSet && !busy) {
        set(now.copy(copyMarkup = it), if (it) "Members can now copy shared lines" else "Copying shared lines is off")
    }
    SwitchRow("Bitcoin order flow", "Members can show resting orders, traded volume, delta and a depth ladder on the Bitcoin chart, from public exchange data", now.orderflow, canSet && !busy) {
        set(now.copy(orderflow = it), if (it) "Bitcoin order flow is on" else "Bitcoin order flow is off")
    }
    Hint(
        if (canSet) "Turning sharing off hides shared charts at once. Only lines, zones and labels are ever shared, never trades."
        else "Only the brand's owner can change these.",
    )
}

@Composable
private fun SwitchRow(title: String, detail: String, checked: Boolean, enabled: Boolean, onChange: (Boolean) -> Unit) {
    AdminRow(title, detail, trailing = { Switch(checked = checked, enabled = enabled, onCheckedChange = onChange) })
}

@Composable
private fun BrandingSection(hub: HubSession, p: AdminPowers, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val (brand, loadError, reload) = rememberLoad(Unit) { hub.brand() }
    var name by remember(brand) { mutableStateOf(brand?.name.orEmpty()) }
    var accent by remember(brand) { mutableStateOf(brand?.accent.orEmpty()) }
    var error by remember { mutableStateOf<String?>(null) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            runCatching {
                val type = context.contentResolver.getType(uri) ?: "image/png"
                val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: error("Cannot open this file")
                require(bytes.size <= 256 * 1024) { "The logo must be 256 KB or less" }
                hub.client.putLogo(bytes, type)
            }.onSuccess { onInfo("Logo saved"); reload() }.onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
        }
    }
    Text("Branding", style = MaterialTheme.typography.headlineMedium)
    (error ?: loadError)?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    OutlinedTextField(name, { name = it }, label = { Text("Brand name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    OutlinedTextField(accent, { accent = it.trim() }, label = { Text("Accent colour (#rrggbb)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    val dark = MaterialTheme.colorScheme.background.luminance() < 0.5f
    val usable = hubAccent(accent, dark)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        Box(Modifier.size(28.dp).background(usable ?: MaterialTheme.colorScheme.outline, RoundedCornerShape(Radius.chip)))
        Text(
            if (usable != null) "✓ Readable on this theme" else "▲ Too faint or unreadable here: the app keeps its own colour",
            style = MaterialTheme.typography.bodySmall, color = if (usable != null) MaterialTheme.colorScheme.onSurfaceVariant else WarnAmber,
        )
    }
    Button(
        enabled = brand != null && (name != brand.name || accent != brand.accent),
        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
        onClick = {
            scope.launch {
                runCatching { hub.client.updateBranding(name = name.takeIf { it != brand?.name }, accent = accent.takeIf { it != brand?.accent }) }
                    .onSuccess { onInfo("Branding saved"); error = null; reload() }
                    .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
            }
        },
    ) { Text("Save branding") }
    OutlinedButton(onClick = { picker.launch(arrayOf("image/png", "image/jpeg", "image/webp")) }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
        Text(if (brand?.logoUrl != null) "Replace the logo" else "Choose a logo")
    }
    Hint("PNG, JPEG or WebP, 256 KB or less. The sign-in screen shows it.")
    SharingSwitches(hub, canSet = p.setSwitches, onInfo = onInfo)
}

