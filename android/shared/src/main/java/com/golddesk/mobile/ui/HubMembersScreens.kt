package com.golddesk.mobile.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.hub.AdminPowers
import com.golddesk.mobile.hub.HubBotTokenAction
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.hub.HubBotGroup
import com.golddesk.mobile.hub.HubMember
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.hub.HubWords
import kotlinx.coroutines.launch
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

// ---- members ---------------------------------------------------------------

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun MembersSection(hub: HubSession, p: AdminPowers, onInfo: (String) -> Unit) {
    var query by remember { mutableStateOf("") }
    val (members, error, reload) = rememberLoad(query) { hub.client.members(query) }
    var picked by remember { mutableStateOf<HubMember?>(null) }
    var adding by remember { mutableStateOf(false) }
    Text("Members", style = MaterialTheme.typography.headlineMedium)
    OutlinedTextField(query, { query = it }, label = { Text("Search name, email or Telegram") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    if (p.manageUsers) Button(onClick = { adding = true }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Add a member") }
    error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    if (members == null && error == null) Hint("Loading members…")
    if (members?.isEmpty() == true) Hint("No member matches. Members appear when they sign up, or when you add them.")
    LazyColumn(verticalArrangement = Arrangement.spacedBy(Space.s)) {
        items(members.orEmpty(), key = { it.id }) { m ->
            AdminRow(m.name.ifBlank { m.email }, memberLine(m), onClick = { picked = m })
        }
    }
    picked?.let { m ->
        ModalBottomSheet(onDismissRequest = { picked = null }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
            MemberSheet(hub, m, p, onDone = { msg -> onInfo(msg); picked = null; reload() })
        }
    }
    if (adding) {
        ModalBottomSheet(onDismissRequest = { adding = false }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
            AddMemberSheet(hub, onDone = { msg -> onInfo(msg); reload() }, onClose = { adding = false })
        }
    }
}

private fun memberLine(m: HubMember): String {
    val signals = when {
        m.memberStatus == "removed" -> "Removed"
        m.entitled -> "✓ Gets signals"
        else -> "○ No signals"
    }
    val n = m.accounts.size
    val contact = listOf(m.telegram.takeIf { it.isNotBlank() }?.let { "@" + it.removePrefix("@") }, m.whatsapp.takeIf { it.isNotBlank() }).filterNotNull()
    return (listOf(signals, "$n account${if (n == 1) "" else "s"}") + contact).joinToString(" · ")
}

@Composable
private fun ContactFields(name: String, onName: (String) -> Unit, whatsapp: String, onWhatsapp: (String) -> Unit, telegram: String, onTelegram: (String) -> Unit) {
    OutlinedTextField(name, onName, label = { Text("Name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    OutlinedTextField(whatsapp, onWhatsapp, label = { Text("WhatsApp number") }, placeholder = { Text("+44 7700 900123") }, singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Phone), modifier = Modifier.fillMaxWidth())
    OutlinedTextField(telegram, onTelegram, label = { Text("Telegram username") }, placeholder = { Text("@name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
}

@Composable
private fun MemberSheet(hub: HubSession, m: HubMember, p: AdminPowers, onDone: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    var error by remember { mutableStateOf<String?>(null) }
    var name by remember(m.id) { mutableStateOf(m.name) }
    var whatsapp by remember(m.id) { mutableStateOf(m.whatsapp) }
    var telegram by remember(m.id) { mutableStateOf(m.telegram) }
    var confirmRemove by remember(m.id) { mutableStateOf(false) }
    val removed = m.memberStatus == "removed"
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Text(m.name.ifBlank { m.email }, style = MaterialTheme.typography.headlineSmall)
        Hint(listOf(m.email.takeIf { !it.endsWith("@members.invalid") }, if (m.telegramLinked) "Telegram linked" else "Telegram not linked yet").filterNotNull().joinToString(" · "))
        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        if (p.manageUsers) {
            ContactFields(name, { name = it }, whatsapp, { whatsapp = it }, telegram, { telegram = it })
            Button(modifier = Modifier.fillMaxWidth().heightIn(min = MinTap), onClick = {
                scope.launch {
                    runCatching { hub.client.updateMember(m.id, name, whatsapp, telegram) }
                        .onSuccess { onDone("Saved ${name.ifBlank { m.email }}") }
                        .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
                }
            }) { Text("Save") }
        } else {
            Hint(listOf(m.whatsapp, m.telegram.takeIf { it.isNotBlank() }?.let { "@" + it.removePrefix("@") }).filter { !it.isNullOrBlank() }.joinToString(" · ").ifBlank { "No contact details given." })
        }
        SectionTitle("MT5 accounts")
        if (m.accounts.isEmpty()) Hint("No accounts added yet.")
        for (a in m.accounts) {
            AdminRow("${a.login} · ${a.server}", HubWords.accountKind(a))
        }
        if (p.grantChannels) {
            var bulkBusy by remember(m.id) { mutableStateOf(false) }
            val (offers) = rememberLoad(m.id) { hub.client.adminChannels() }
            val (grants, _, reloadGrants) = rememberLoad(m.id) { hub.client.grants(m.id) }
            val entitled = grants?.entitledChannels.orEmpty().toSet()
            val explicit = grants?.grants.orEmpty().associate { it.channelId to it.allow }
            val offerList = offers.orEmpty()
            SectionTitle("Signal channels")
            if (offers?.isEmpty() == true) Hint("No signal channels are offered to ${BuildConfig.BRAND_NAME} yet.")
            if (offerList.size > 1) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    OutlinedButton(
                        enabled = !bulkBusy,
                        onClick = {
                            bulkBusy = true; error = null
                            scope.launch {
                                runCatching { for (o in offerList) hub.client.setGrant(m.id, o.channelId, true) }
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
                                runCatching { for (o in offerList) hub.client.removeGrant(m.id, o.channelId) }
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
                    if (o.channelId in entitled) "✓ Receives signals" else "○ Not granted",
                    trailing = {
                        Switch(checked = granted, enabled = !bulkBusy, onCheckedChange = { allow ->
                            scope.launch {
                                runCatching { if (allow) hub.client.setGrant(m.id, o.channelId, true) else hub.client.removeGrant(m.id, o.channelId) }
                                    .onSuccess { reloadGrants() }
                                    .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
                            }
                        })
                    },
                )
            }
            Hint("Grant channels individually per member once you verify their MT5 account.")
        }
        if (p.manageUsers) {
            SectionTitle("Access")
            if (removed) {
                Hint("Removed. No signals, and out of the Telegram groups.")
                ActionButton("Restore ${m.name.ifBlank { m.email }}", Modifier.fillMaxWidth(), tag = "restore-${m.id}") {
                    scope.launch {
                        runCatching { hub.client.restoreMember(m.id) }
                            .onSuccess { onDone("Restored ${m.name.ifBlank { m.email }}") }
                            .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
                    }
                }
            } else {
                ActionButton("Remove from ${BuildConfig.BRAND_NAME}…", Modifier.fillMaxWidth(), danger = true, tag = "remove-${m.id}") { confirmRemove = true }
                Hint("They stop getting signals and are taken out of the Telegram groups. Restore them here at any time.")
            }
        }
    }
    if (confirmRemove) DestructiveConfirmSheet(
        title = "Remove ${m.name.ifBlank { m.email }}?",
        body = "Their signals stop and they are taken out of ${BuildConfig.BRAND_NAME}'s Telegram groups. Their broker accounts are not touched.",
        confirm = "Remove ${m.name.ifBlank { m.email }}",
        onConfirm = {
            confirmRemove = false
            scope.launch {
                runCatching { hub.client.removeMember(m.id) }
                    .onSuccess { onDone("Removed ${m.name.ifBlank { m.email }}") }
                    .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
            }
        },
        onDismiss = { confirmRemove = false },
    )
}

@Composable
private fun AddMemberSheet(hub: HubSession, onDone: (String) -> Unit, onClose: () -> Unit) {
    val scope = rememberCoroutineScope()
    var error by remember { mutableStateOf<String?>(null) }
    var name by remember { mutableStateOf("") }
    var email by remember { mutableStateOf("") }
    var whatsapp by remember { mutableStateOf("") }
    var telegram by remember { mutableStateOf("") }
    var accounts by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var temporary by remember { mutableStateOf<String?>(null) }
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Text("Add a member", style = MaterialTheme.typography.headlineSmall)
        if (temporary != null) {
            SecretOnScreen()
            Hint("Added. Give them this password once. The first time they sign in, ${BuildConfig.BRAND_NAME} makes them choose their own before anything else.")
            Text(temporary!!, style = MaterialTheme.typography.titleLarge)
            Button(onClick = onClose, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Done") }
            return@Column
        }
        Hint("Enough to know who they are. Email is optional; without one, staff hand over the sign-in details.")
        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        ContactFields(name, { name = it }, whatsapp, { whatsapp = it }, telegram, { telegram = it })
        OutlinedTextField(email, { email = it }, label = { Text("Email (optional)") }, singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email), modifier = Modifier.fillMaxWidth())
        OutlinedTextField(accounts, { accounts = it }, label = { Text("MT5 account numbers (optional)") }, placeholder = { Text("1000001, 1000002") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        Button(enabled = name.isNotBlank() && !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap), onClick = {
            busy = true
            scope.launch {
                val logins = accounts.split(',', ' ', ';').mapNotNull { it.trim().toLongOrNull() }
                runCatching { hub.client.addMember(name, email, whatsapp, telegram, logins) }
                    .onSuccess { pw -> onDone("Added ${name.trim()}"); if (pw != null) temporary = pw else onClose() }
                    .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
                busy = false
            }
        }) { Text("Add ${name.trim().ifBlank { "member" }}") }
    }
}

// ---- Telegram bot -----------------------------------------------------------

private data class ReviewedBotWrite(val source: Triple<com.golddesk.mobile.hub.HubBot, String, String>, val action: HubBotTokenAction, val token: String, val groups: List<HubBotGroup>)

@Composable
internal fun TelegramBotSection(hub: HubSession, onInfo: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val (loaded, loadError, reload) = rememberLoad(hub.auth.reviewSessionNonce) {
        val nonce = hub.auth.reviewSessionNonce
        val permissions = hub.client.capabilities()
        val member = (hub.auth.state.value as? HubAuthState.SignedIn)?.userId ?: error("Sign in first")
        require(permissions.memberId == member.toString() && "branding.manage" in permissions.capabilities)
        val bot = hub.client.bot()
        require(hub.auth.reviewSessionNonce == nonce && HubRuntime.session(context) === hub)
        Triple(bot, nonce, permissions.tenant?.id ?: error("Brand is unavailable"))
    }
    val bot = loaded?.first
    var token by remember { mutableStateOf("") }
    var groups by remember(bot) { mutableStateOf(bot?.groups.orEmpty()) }
    var chatId by remember { mutableStateOf("") }
    var title by remember { mutableStateOf("") }
    var link by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var reviewedWrite by remember { mutableStateOf<ReviewedBotWrite?>(null) }
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle) {
        val observer = androidx.lifecycle.LifecycleEventObserver { _, event -> if (event == androidx.lifecycle.Lifecycle.Event.ON_STOP) { token = ""; reviewedWrite = null } }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer); token = ""; reviewedWrite = null }
    }
    fun save(review: ReviewedBotWrite) {
        val captured = review.source
        val secret = review.token
        val reviewedGroups = review.groups
        busy = true; error = null; token = ""
        scope.launch {
            runCatching {
                val permissions = hub.client.capabilities()
                val member = (hub.auth.state.value as? HubAuthState.SignedIn)?.userId
                require(hub.auth.reviewSessionNonce == captured.second && HubRuntime.session(context) === hub && permissions.memberId == member?.toString() && permissions.tenant?.id == captured.third && "branding.manage" in permissions.capabilities) { "The reviewed member or brand changed" }
                hub.client.saveBot(review.action, secret, reviewedGroups, captured.first.version).also { require(hub.auth.reviewSessionNonce == captured.second && HubRuntime.session(context) === hub) { "Refresh the current Telegram configuration" } }
            }
                .onSuccess { token = ""; onInfo("Telegram bot saved"); reload() }
                .onFailure { error = HubWords.error(it, BuildConfig.BRAND_NAME) }
            busy = false
        }
    }
    Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Text("Telegram bot", style = MaterialTheme.typography.headlineMedium)
        (error ?: loadError)?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        Hint(bot?.username?.let { "Your bot is @$it. It lets in only members who get signals and takes out anyone who no longer does." } ?: "No bot yet. Create one with @BotFather in Telegram, then paste its token here.")
        OutlinedTextField(token, { token = it.trim() }, label = { Text(if (bot?.username != null) "New bot token (leave blank to keep)" else "Bot token") }, singleLine = true, visualTransformation = androidx.compose.ui.text.input.PasswordVisualTransformation(), modifier = Modifier.fillMaxWidth())
        SectionTitle("Signal groups")
        Hint("Add the bot to each group as an admin, then enter the group's chat ID. Members get its join link once they link their Telegram.")
        if (groups.isEmpty()) Hint("No groups yet.")
        for (g in groups) {
            AdminRow(g.title.ifBlank { g.chatId.toString() }, "Chat ID ${g.chatId}" + if (g.inviteLink.isNotBlank()) " · join link set" else "",
                trailing = { TextButton(onClick = { groups = groups.filter { it.chatId != g.chatId } }, modifier = Modifier.heightIn(min = MinTap)) { Text("Remove") } })
        }
        OutlinedTextField(chatId, { chatId = it.filter { c -> c.isDigit() || c == '-' } }, label = { Text("Chat ID") }, placeholder = { Text("-1001234567890") }, singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), modifier = Modifier.fillMaxWidth())
        OutlinedTextField(title, { title = it }, label = { Text("Group name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(link, { link = it.trim() }, label = { Text("Join-request link (t.me/+…)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedButton(enabled = chatId.toLongOrNull() != null, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap), onClick = {
            val id = chatId.toLong()
            groups = groups.filter { it.chatId != id } + HubBotGroup(id, title.trim(), link)
            chatId = ""; title = ""; link = ""
        }) { Text("Add this group") }
        Button(enabled = !busy && (token.isNotBlank() || bot?.username != null), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap), onClick = {
            val source = loaded ?: return@Button
            reviewedWrite = ReviewedBotWrite(source, if (token.isBlank()) HubBotTokenAction.Preserve else HubBotTokenAction.Change, token.trim(), groups.toList())
            token = ""
        }) {
            Text(if (busy) "Saving…" else "Review bot and groups")
        }
        if (bot != null && bot.version > 0) OutlinedButton(enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap), onClick = {
            loaded?.let { reviewedWrite = ReviewedBotWrite(it, HubBotTokenAction.Clear, "", emptyList()); token = "" }
        }) { Text("Review removing bot and links") }
    }
    reviewedWrite?.let { review -> AlertDialog(
        onDismissRequest = { reviewedWrite = null; token = "" },
        title = { Text(if (review.action == HubBotTokenAction.Clear) "Remove Telegram bot?" else "Review Telegram configuration") },
        text = { Text((if (review.action == HubBotTokenAction.Clear) "Remove the bot token and every group link." else "${if (review.action == HubBotTokenAction.Change) "Replace" else "Keep"} the token and save ${review.groups.size} groups:\n${review.groups.joinToString("\n") { "${it.title} · ${it.chatId}" }}") + "\nReviewed revision ${review.source.first.version}") },
        confirmButton = { TextButton(onClick = { reviewedWrite = null; save(review) }) { Text("Confirm") } },
        dismissButton = { TextButton(onClick = { reviewedWrite = null; token = "" }) { Text("Cancel") } },
    ) }
}
