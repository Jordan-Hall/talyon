package com.golddesk.mobile.ui

import android.content.Intent
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.hub.ComputerEvent
import com.golddesk.mobile.hub.ComputerThread
import com.golddesk.mobile.hub.HubClient
import com.golddesk.mobile.hub.HubError
import com.golddesk.mobile.hub.HubWords
import com.golddesk.mobile.hub.OwnComputer
import com.golddesk.mobile.hub.Suggestion
import com.golddesk.mobile.hub.Suggestions
import com.golddesk.mobile.hub.computerInstallCommands
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** The AI's own name for a model it offers: "Sonnet". */
private fun modelName(m: String) = m.replaceFirstChar(Char::uppercase)

/** Reads of the account, in words; the rest are shown as suggestions. */
internal fun computerToolWords(name: String): String? =
    if (name.startsWith("propose_")) null else "Looked up ${name.removePrefix("get_").removePrefix("list_").replace('_', ' ')}"

/**
 * A conversation with the AI on the member's own computer. Anything it suggests waits for a tap
 * here, and an order only ever opens the ticket. [context] is read when a message is sent.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ComputerChatSheet(
    client: HubClient,
    studies: Map<String, String>,
    symbols: List<String>,
    price: (String, Double) -> String,
    context: () -> JsonObject,
    onSuggestion: (Suggestion) -> Unit,
    onDismiss: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val brand = BuildConfig.BRAND_NAME
    var computers by remember { mutableStateOf<List<OwnComputer>?>(null) }
    var chosen by remember { mutableStateOf<Long?>(null) }
    var threads by remember { mutableStateOf<List<ComputerThread>>(emptyList()) }
    var thread by remember { mutableStateOf<String?>(null) }
    var providerId by remember { mutableStateOf<String?>(null) }
    var model by remember { mutableStateOf<String?>(null) }
    var effort by remember { mutableStateOf<String?>(null) }
    var events by remember { mutableStateOf<List<ComputerEvent>>(emptyList()) }
    var live by remember { mutableStateOf("") }
    var running by remember { mutableStateOf(false) }
    var text by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var adding by remember { mutableStateOf(false) }
    var past by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf<String?>(null) }
    val list = rememberLazyListState()

    fun run(block: suspend () -> Unit) {
        busy = true
        error = null
        scope.launch {
            try { block() } catch (e: CancellationException) { throw e } catch (e: Exception) { error = HubWords.error(e, brand) } finally { busy = false }
        }
    }
    suspend fun load() {
        computers = client.ownComputers()
        val ready = computers.orEmpty().filter { it.ready != null }
        if (ready.none { it.id == chosen }) { chosen = ready.firstOrNull()?.id; thread = null }
        threads = chosen?.let { client.ownComputerThreads(it) }.orEmpty()
    }
    LaunchedEffect(client) {
        while (true) {
            try { load(); error = null } catch (e: CancellationException) { throw e } catch (e: Exception) { error = HubWords.error(e, brand) }
            // A computer being switched on appears without reopening this sheet.
            if (chosen != null) break
            com.golddesk.mobile.engine.visibleDelay(5_000)
        }
    }
    LaunchedEffect(chosen, thread) {
        events = emptyList(); live = ""; running = false
        val c = chosen ?: return@LaunchedEffect
        val t = thread ?: return@LaunchedEffect
        var seq = 0L
        var seen = 0L
        var failing = false
        var first = true
        while (true) {
            try {
                val e = client.ownComputerEvents(c, t, seq, seen, running, if (first) 0 else 10)
                first = false
                val have = events.lastOrNull()?.seq ?: 0
                events = events + e.events.filter { it.seq > have }
                live = e.live; running = e.running; seq = e.seq; seen = e.liveLen
                if (failing) { error = null; failing = false }
                delay(if (e.running) 500 else 1_000)
            } catch (e: CancellationException) { throw e } catch (e: Exception) {
                failing = true
                error = HubWords.error(e, brand)
                if (e is HubError && e.code in 400..499 && e.code !in listOf(408, 409, 429)) break
                delay(5_000)
            }
        }
    }
    LaunchedEffect(events.size, live.length / 200) {
        val n = list.layoutInfo.totalItemsCount
        if (n > 0) list.animateScrollToItem(n - 1)
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().fillMaxHeight(0.92f).imePadding().padding(horizontal = Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            val mine = computers
            val ready = mine.orEmpty().filter { it.ready != null }
            val on = ready.firstOrNull { it.id == chosen }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(threads.firstOrNull { it.id == thread }?.title ?: "Ask your computer's AI", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f), maxLines = 1)
                if (on != null) {
                    TextButton(onClick = { past = !past; if (past) run { load() } }, modifier = Modifier.heightIn(min = MinTap)) { Text(if (past) "Back" else "Chats") }
                    TextButton(onClick = { thread = null; past = false }, modifier = Modifier.heightIn(min = MinTap)) { Text("New") }
                }
            }
            error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }) }
            if (mine == null) { if (error == null) Hint("Looking for your computers…"); return@Column }
            if (adding) { AddComputer(client, { }) { adding = false; run { load() } }; return@Column }
            if (on == null) {
                for (c in mine) { Text(c.name, style = MaterialTheme.typography.titleMedium); Hint(c.words) }
                if (mine.isEmpty()) Hint("Use the AI you already have on your own computer. It answers here with your subscription, and your sign-in stays on that computer.")
                Hint("You can also add and remove computers in Settings, AI and voice.")
                Button(onClick = { adding = true }, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Add a computer") }
                return@Column
            }
            if (past) {
                if (threads.isEmpty()) Hint("No chats on ${on.name} yet.")
                LazyColumn(Modifier.weight(1f)) {
                    items(threads, key = { it.id }) { t ->
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            TextButton(onClick = { thread = t.id; past = false }, modifier = Modifier.weight(1f).heightIn(min = MinTap)) {
                                Text(t.title + if (t.running) ", answering" else "", modifier = Modifier.fillMaxWidth(), maxLines = 2)
                            }
                            TextButton(enabled = !busy, modifier = Modifier.heightIn(min = MinTap), onClick = {
                                if (deleting != t.id) deleting = t.id else run {
                                    client.askOwnComputer(on.id, "delete", buildJsonObject { put("thread", t.id) })
                                    deleting = null
                                    if (thread == t.id) thread = null
                                    load()
                                }
                            }) { Text(if (deleting == t.id) "Delete it" else "Delete", color = MaterialTheme.colorScheme.error) }
                        }
                    }
                }
                return@Column
            }
            val activeTool = on.readyTools.firstOrNull { it.id == providerId } ?: on.ready
            val decided = events.filter { it.kind == "decided" }.associate { it.id to it.accepted }
            LazyColumn(Modifier.weight(1f), state = list, verticalArrangement = Arrangement.spacedBy(Space.m)) {
                if (thread == null) item {
                    Hint("${activeTool?.name ?: "Your AI"} on ${on.name} answers. It is sent this chart's candles and can read your account. It can suggest indicators, Pine scripts, drawings, or order plans; nothing happens until you accept.")
                }
                items(events, key = { it.seq }) { e ->
                    when (e.kind) {
                        "user" -> Surface(color = MaterialTheme.colorScheme.secondaryContainer, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth()) {
                            Text(e.text, modifier = Modifier.padding(Space.m))
                        }
                        "text" -> SelectionContainer { Text(e.text) }
                        "tool" -> computerToolWords(e.name)?.let { Hint(it) }
                        "error" -> Text(e.text, color = MaterialTheme.colorScheme.error)
                        "stopped" -> Hint("Stopped.")
                        "proposal" -> {
                            val s = Suggestions.read(e.name, e.args, studies, symbols)
                            OutlinedCard(Modifier.fillMaxWidth()) {
                                Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                                    Text(if (s == null) "It suggested something that cannot be done on this chart." else Suggestions.words(s) { v -> price(marketOf(s), v) })
                                    when (decided[e.id]) {
                                        true -> Hint("Accepted")
                                        false -> Hint("Declined")
                                        null -> Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                            fun decide(yes: Boolean) = run {
                                                // Claimed on the computer first, so two devices cannot both carry it out.
                                                client.askOwnComputer(on.id, "decide", buildJsonObject { put("thread", thread); put("proposal", e.id); put("accepted", yes) })
                                                if (yes && s != null) onSuggestion(s)
                                            }
                                            if (s != null) Button(enabled = !busy, onClick = { decide(true) }, shape = RoundedCornerShape(Radius.control), modifier = Modifier.heightIn(min = MinTap)) { Text(Suggestions.action(s)) }
                                            TextButton(enabled = !busy, onClick = { decide(false) }, modifier = Modifier.heightIn(min = MinTap)) { Text("Decline") }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if (live.isNotEmpty()) item { Text(live) } else if (running) item { Hint("Thinking…") }
            }
            OutlinedTextField(text, { text = it.take(4_000) }, modifier = Modifier.fillMaxWidth(), placeholder = { Text("Ask about this chart") }, maxLines = 5)
            // As in T3 Code: what answers is picked in the composer. A chat keeps the model it started with.
            ModelBar(
                computers = ready, on = on, tool = activeTool, model = model, effort = effort, locked = thread != null,
                onComputer = { id -> chosen = id; providerId = null; model = null; effort = null; run { threads = client.ownComputerThreads(id) } },
                onTool = { id -> providerId = id; model = null; effort = null },
                onModel = { model = it }, onEffort = { effort = it },
            )
            Row(Modifier.padding(bottom = Space.m), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                if (running) OutlinedButton(
                    onClick = { run { client.askOwnComputer(on.id, "stop", buildJsonObject { put("thread", thread) }) } },
                    shape = RoundedCornerShape(Radius.control), modifier = Modifier.weight(1f).heightIn(min = MinTap),
                ) { Text("Stop") } else Button(
                    enabled = !busy && text.isNotBlank(), shape = RoundedCornerShape(Radius.control), modifier = Modifier.weight(1f).heightIn(min = MinTap),
                    onClick = {
                        run {
                            val said = text.trim()
                            val t = thread ?: client.newOwnComputerThread(on.id, model, activeTool?.id, effort)
                            client.askOwnComputer(on.id, "send", buildJsonObject { put("thread", t); put("text", said); put("context", context()) })
                            text = ""
                            thread = t
                            threads = client.ownComputerThreads(on.id)
                        }
                    },
                ) { Text(if (busy) "Sending…" else "Send") }
            }
        }
    }
}

private fun marketOf(s: Suggestion): String = when (s) {
    is Suggestion.Study -> ""
    is Suggestion.Chart -> s.symbol
    is Suggestion.Level -> s.symbol
    is Suggestion.Shape -> s.symbol
    is Suggestion.Alert -> s.symbol
    is Suggestion.Order -> s.symbol
    is Suggestion.PineScript -> ""
}

/** The member's own computers: listed, added by the code they show, removed. */
@Composable
internal fun ComputersSection(client: HubClient, onInfo: (String) -> Unit, onAdd: () -> Unit) {
    val scope = rememberCoroutineScope()
    val brand = BuildConfig.BRAND_NAME
    var computers by remember { mutableStateOf<List<OwnComputer>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var asked by remember { mutableStateOf<Long?>(null) }
    var busy by remember { mutableStateOf(false) }
    suspend fun load() {
        try { computers = client.ownComputers(); error = null } catch (e: CancellationException) { throw e } catch (e: Exception) {
            error = "Your computers could not be loaded. ${HubWords.error(e, brand)}"
        }
    }
    LaunchedEffect(client) { load() }

    SectionTitle("Your computers' AI")
    Hint("Ask the AI installed on your own computer from any of your devices. It uses your subscription; your sign-in stays on that computer.")
    error?.let {
        Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
        TextButton(onClick = { scope.launch { load() } }, modifier = Modifier.heightIn(min = MinTap)) { Text("Try again") }
    }
    for (c in computers.orEmpty()) Column(Modifier.fillMaxWidth().padding(vertical = Space.xs)) {
        Text(c.name, style = MaterialTheme.typography.titleMedium)
        Hint(c.words)
        Row {
            if (asked == c.id) TextButton(onClick = { asked = null }, enabled = !busy, modifier = Modifier.heightIn(min = MinTap)) { Text("Keep it") }
            TextButton(enabled = !busy, modifier = Modifier.heightIn(min = MinTap), onClick = {
                if (asked != c.id) asked = c.id else {
                    busy = true
                    scope.launch {
                        try {
                            client.removeOwnComputer(c.id)
                            onInfo("${c.name} can no longer use your account.")
                            asked = null
                            load()
                        } catch (e: CancellationException) { throw e } catch (e: Exception) {
                            error = "The computer was not removed. ${HubWords.error(e, brand)}"
                        } finally { busy = false }
                    }
                }
            }) { Text(if (asked == c.id) "Remove it" else "Remove", color = MaterialTheme.colorScheme.error) }
        }
    }
    FilledTonalButton(onClick = onAdd, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Add a computer") }
}

/** The install commands, sent to wherever the member can open them on that computer. */
@Composable
private fun InstallHelp(hub: String) {
    val context = LocalContext.current
    var open by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    TextButton(onClick = { open = !open }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
        Text(if (open) "Hide the set-up steps" else "Set up the computer first")
    }
    if (!open) return
    Hint("On the computer that has Claude Code, run its command. It shows a code and waits. After that it starts by itself when you sign in to that computer.")
    for ((where, command) in computerInstallCommands(hub)) {
        Text(where, style = MaterialTheme.typography.titleSmall)
        SelectionContainer { Text(command, style = MaterialTheme.typography.bodySmall) }
        OutlinedButton(
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap), shape = RoundedCornerShape(Radius.control),
            onClick = {
                val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, command)
                failed = runCatching { context.startActivity(Intent.createChooser(send, "Send the command")) }.isFailure
            },
        ) { Text("Send the ${where.substringBefore(',')} command") }
    }
    if (failed) Hint("Nothing on this phone can send it. Select the command and copy it.")
    Hint("There is no Mac version yet.")
}

@Composable
internal fun ColumnScope.AddComputer(client: HubClient, onInfo: (String) -> Unit, onDone: () -> Unit) {
    val scope = rememberCoroutineScope()
    val brand = BuildConfig.BRAND_NAME
    var code by remember { mutableStateOf("") }
    var found by remember { mutableStateOf<String?>(null) }
    var password by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    fun run(block: suspend () -> Unit) {
        busy = true
        error = null
        scope.launch {
            try { block() } catch (e: CancellationException) { throw e } catch (e: Exception) { error = HubWords.error(e, brand) } finally { busy = false }
        }
    }

    Text("Add a computer", style = MaterialTheme.typography.titleLarge)
    val name = found
    if (name == null) {
        InstallHelp(client.base)
        Hint("Then enter the code the computer shows.")
        OutlinedTextField(code, { code = it.uppercase().take(12) }, label = { Text("Code") }, singleLine = true, modifier = Modifier.fillMaxWidth())
    } else {
        Text("Add $name?", style = MaterialTheme.typography.titleMedium)
        Hint("It will be able to read your account and journal. It cannot change settings, arm a device or trade. Only continue if this code is on a computer of yours.")
        PasswordField(password, "Current $brand password") { password = it }
    }
    error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
    Button(
        enabled = !busy && if (name == null) code.count(Char::isLetterOrDigit) == 8 else password.isNotEmpty(),
        shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
        onClick = {
            run {
                if (name == null) found = client.lookOwnComputer(code).name else {
                    client.pairOwnComputer(code, password)
                    password = ""
                    onInfo("$name was added.")
                    onDone()
                }
            }
        },
    ) { Text(if (name == null) "Continue" else "Add computer") }
    TextButton(onClick = onDone, enabled = !busy, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Cancel") }
}

/** One line of menus under the message box: computer, AI, model, effort. */
@Composable
private fun ModelBar(
    computers: List<OwnComputer>, on: OwnComputer, tool: com.golddesk.mobile.hub.OwnComputerTool?, model: String?, effort: String?, locked: Boolean,
    onComputer: (Long) -> Unit, onTool: (String) -> Unit, onModel: (String?) -> Unit, onEffort: (String) -> Unit,
) {
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(Space.xs), verticalAlignment = Alignment.CenterVertically) {
        if (computers.size > 1) Pick(on.name, !locked, computers.map { it.name to { onComputer(it.id) } })
        if (on.readyTools.size > 1 || tool != null) Pick(tool?.name?.ifBlank { tool.id } ?: "AI", !locked && on.readyTools.size > 1,
            on.readyTools.map { t -> t.name.ifBlank { t.id } to { onTool(t.id) } })
        Pick(model?.let(::modelName) ?: "Default model", !locked,
            listOf("Default model" to { onModel(null) }) + tool?.models.orEmpty().map { m -> modelName(m) to { onModel(m) } })
        if (tool?.efforts.orEmpty().isNotEmpty()) Pick((effort ?: "medium").replaceFirstChar(Char::uppercase), !locked,
            tool!!.efforts.map { ef -> ef.replaceFirstChar(Char::uppercase) to { onEffort(ef) } })
    }
}

@Composable
private fun Pick(label: String, enabled: Boolean, options: List<Pair<String, () -> Unit>>) {
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton(onClick = { open = true }, enabled = enabled && options.size > 1, modifier = Modifier.heightIn(min = MinTap)) {
            Text(if (enabled && options.size > 1) "$label ▾" else label, style = MaterialTheme.typography.labelLarge)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for ((words, pick) in options) DropdownMenuItem(text = { Text(words) }, onClick = { open = false; pick() })
        }
    }
}
