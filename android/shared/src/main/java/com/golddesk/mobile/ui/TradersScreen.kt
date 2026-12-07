@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package com.golddesk.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.hub.Community
import com.golddesk.mobile.hub.LearningItem
import com.golddesk.mobile.hub.Trader
import com.golddesk.mobile.hub.TraderEdit
import kotlinx.coroutines.launch

/** The Home card's shape for a trader. */
internal fun Trader.asCard(): TraderProfile =
    TraderProfile(id = id, name = name, specialisms = specialities, bio = headline.ifBlank { bio }, following = following)

/**
 * "Meet the traders": each trader's card, their profile and suggested
 * learning path, and Follow. A trader (provider) also edits their own
 * profile here. [open] is a trader to show first.
 */
@Composable
fun TradersScreen(api: Community, padding: PaddingValues, open: Long?, isProvider: Boolean, onInfo: (String) -> Unit) {
    var showing by rememberSaveable(open) { mutableStateOf(open) }
    var editing by rememberSaveable { mutableStateOf(false) }
    BackHandler(enabled = showing != null || editing) { if (editing) editing = false else showing = null }
    val id = showing
    when {
        editing -> MyTraderProfile(api, padding, onInfo) { editing = false }
        id != null -> TraderDetail(api, id, padding, onInfo)
        else -> TraderList(api, padding, isProvider, onInfo, onEdit = { editing = true }) { showing = it }
    }
}

/** Follow or unfollow; the hub's answer decides what the button then says. */
private suspend fun setFollow(api: Community, id: Long, follow: Boolean, onError: (String) -> Unit): Boolean =
    attempt(onError) { if (follow) api.follow(id) else api.unfollow(id) }

@Composable
private fun TraderList(api: Community, padding: PaddingValues, isProvider: Boolean, onInfo: (String) -> Unit, onEdit: () -> Unit, onOpen: (Long) -> Unit) {
    val scope = rememberCoroutineScope()
    val (loaded, error, reload) = rememberLoad(Unit) { api.traders() }
    var traders by remember(loaded) { mutableStateOf(loaded) }
    var followError by remember { mutableStateOf<String?>(null) }
    CommunityPage(padding) {
        item { PageHead("Traders", "Who they are, what they trade and the path they suggest. Follow one to see the charts they share.") }
        if (isProvider) item {
            OutlinedButton(onClick = onEdit, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Edit my trader profile") }
        }
        item { (followError ?: error)?.let { FailedLine(it, if (error != null) reload else null) } }
        val list = traders
        when {
            list == null && error == null -> item { LoadingLine("the traders") }
            list != null && list.isEmpty() -> item { Hint("No trader profiles yet. They show here once the brand's traders set them up.") }
            list != null -> items(list, key = { it.id }) { t ->
                ProfileCard(t.asCard(), Modifier.fillMaxWidth(), onOpen = { onOpen(t.id) }, onFollow = { follow ->
                    scope.launch {
                        if (setFollow(api, t.id, follow) { followError = it }) {
                            followError = null
                            traders = traders?.map { if (it.id == t.id) it.copy(following = follow, followers = (it.followers + if (follow) 1 else -1).coerceAtLeast(0)) else it }
                            onInfo(if (follow) "Following ${t.name}" else "No longer following ${t.name}")
                        }
                    }
                })
            }
        }
    }
}

private fun kindWord(kind: String): String = when (kind) {
    "course" -> "Course"
    "lesson" -> "Lesson"
    "link" -> "Link"
    else -> "Note"
}

@Composable
private fun TraderDetail(api: Community, id: Long, padding: PaddingValues, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val (loaded, error, reload) = rememberLoad(id) { api.trader(id) }
    var trader by remember(loaded) { mutableStateOf(loaded) }
    var followError by remember { mutableStateOf<String?>(null) }
    CommunityPage(padding) {
        item {
            Loaded(trader, error, "this profile", reload) { t ->
                Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                        Avatar(api, t.name, t.avatarUrl, 72.dp)
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                            Text(t.name, style = MaterialTheme.typography.headlineMedium)
                            if (t.headline.isNotBlank()) Hint(t.headline)
                            if (t.specialities.isNotEmpty()) Text(t.specialities.joinToString(" · "), style = MaterialTheme.typography.labelLarge)
                            Text("${t.followers} ${if (t.followers == 1) "follower" else "followers"}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    followError?.let { FailedLine(it) }
                    OutlinedButton(
                        onClick = {
                            val follow = !t.following
                            scope.launch {
                                if (setFollow(api, t.id, follow) { followError = it }) {
                                    followError = null
                                    trader = t.copy(following = follow, followers = (t.followers + if (follow) 1 else -1).coerceAtLeast(0))
                                    onInfo(if (follow) "Following ${t.name}" else "No longer following ${t.name}")
                                }
                            }
                        },
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                    ) { Text(if (t.following) "✓ Following" else "Follow") }
                    if (t.bio.isNotBlank()) {
                        SectionTitle("About")
                        Text(t.bio, style = MaterialTheme.typography.bodyLarge)
                    }
                    if (t.learningNotes.isNotBlank()) {
                        SectionTitle("Learning notes")
                        Text(t.learningNotes, style = MaterialTheme.typography.bodyMedium)
                    }
                    SectionTitle("Learning path")
                    if (t.path.isEmpty()) Hint("${t.name} has not suggested a path yet.")
                    t.path.forEachIndexed { i, p ->
                        Panel(onClick = p.url.takeIf { it.isNotBlank() }?.let { url -> { openLink(context, url); Unit } }, label = p.title) {
                            Row(horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                                // The step's number: the order is the path.
                                Text("${i + 1}", style = MaterialTheme.typography.titleMedium, modifier = Modifier.width(24.dp))
                                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Text(kindWord(p.kind), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    Text(p.title, style = MaterialTheme.typography.titleMedium)
                                    if (p.note.isNotBlank()) Hint(p.note)
                                    if (p.url.isNotBlank()) Text("Open ›", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/** A provider's own profile: what members see on their card and page, and the path, in order. */
@Composable
private fun MyTraderProfile(api: Community, padding: PaddingValues, onInfo: (String) -> Unit, onDone: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val (profile, loadError, reload) = rememberLoad(Unit) { api.myProfile() }
    var headline by remember(profile) { mutableStateOf(profile?.headline.orEmpty()) }
    var bio by remember(profile) { mutableStateOf(profile?.bio.orEmpty()) }
    var specialities by remember(profile) { mutableStateOf(profile?.specialities.orEmpty().joinToString(", ")) }
    var notes by remember(profile) { mutableStateOf(profile?.learningNotes.orEmpty()) }
    val path = remember(profile) { mutableStateListOf<LearningItem>().apply { addAll(profile?.path.orEmpty()) } }
    var error by remember { mutableStateOf<String?>(null) }
    // The picture keeps its address when it changes, so a change fetches it again.
    var picture by remember { mutableLongStateOf(0L) }
    var busy by remember { mutableStateOf(false) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            if (attempt({ error = it }) { val (bytes, type) = readImage(context, uri, 512 * 1024); api.setAvatar(bytes, type) }) { picture++; onInfo("Picture saved"); reload() }
        }
    }
    CommunityPage(padding) {
        item { PageHead("My trader profile", "What members see on your card and your page.") }
        item {
            Loaded(profile, loadError, "your profile", reload) { p ->
                Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                    if (!p.listed) Hint("Members do not see this profile yet: it shows once staff mark you as a trader and your account is active.")
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                        Avatar(api, p.name, p.avatarUrl, 56.dp, version = p.updatedMs + picture)
                        OutlinedButton(onClick = { picker.launch(arrayOf("image/png", "image/jpeg", "image/webp")) }, modifier = Modifier.heightIn(min = MinTap)) {
                            Text(if (p.avatarUrl == null) "Add a picture" else "Change picture")
                        }
                        if (p.avatarUrl != null) TextButton(onClick = {
                            scope.launch { if (attempt({ error = it }) { api.removeAvatar() }) { picture++; onInfo("Picture removed"); reload() } }
                        }, modifier = Modifier.heightIn(min = MinTap)) { Text("Remove") }
                    }
                    Hint("PNG, JPEG or WebP, 512 KB or less.")
                    OutlinedTextField(headline, { headline = it.take(120) }, label = { Text("Headline") }, supportingText = { Text("One line, like \"Gold scalper\"") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(specialities, { specialities = it }, label = { Text("What you trade") }, supportingText = { Text("Separate with commas: XAU, EMA. Up to 8.") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(bio, { bio = it.take(4000) }, label = { Text("About you") }, minLines = 4, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(notes, { notes = it.take(8000) }, label = { Text("Learning notes") }, minLines = 3, modifier = Modifier.fillMaxWidth())
                    SectionTitle("Learning path")
                    Hint("Up to 30 steps, in the order members should take them. A link step needs its address.")
                    path.forEachIndexed { i, item -> PathItemEditor(i, item, path.size, onChange = { path[i] = it }, onMove = { to -> path.add(to, path.removeAt(i)) }, onRemove = { path.removeAt(i) }) }
                    if (path.size < 30) OutlinedButton(onClick = { path.add(LearningItem(kind = "lesson")) }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Add a step") }
                    error?.let { FailedLine(it) }
                    Button(
                        enabled = !busy,
                        onClick = {
                            busy = true
                            scope.launch {
                                val ok = attempt({ error = it }) {
                                    api.saveProfile(TraderEdit(headline, bio, CommunityWords.words(specialities, 8), notes, path.toList()))
                                }
                                busy = false
                                if (ok) { error = null; onInfo("Profile saved"); onDone() }
                            }
                        },
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                    ) { Text(if (busy) "Saving…" else "Save profile") }
                }
            }
        }
    }
}

@Composable
private fun PathItemEditor(index: Int, item: LearningItem, count: Int, onChange: (LearningItem) -> Unit, onMove: (Int) -> Unit, onRemove: () -> Unit) {
    Panel {
        Text("Step ${index + 1}", style = MaterialTheme.typography.titleSmall)
        Segmented(listOf("lesson" to "Lesson", "course" to "Course", "link" to "Link", "note" to "Note"), item.kind, { onChange(item.copy(kind = it)) })
        OutlinedTextField(item.title, { onChange(item.copy(title = it)) }, label = { Text("Title") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        if (item.kind == "link" || item.url.isNotBlank()) {
            OutlinedTextField(item.url, { onChange(item.copy(url = it.trim())) }, label = { Text("Address (https://…)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        }
        OutlinedTextField(item.note, { onChange(item.copy(note = it)) }, label = { Text("Note (optional)") }, modifier = Modifier.fillMaxWidth())
        Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            TextButton(onClick = { onMove(index - 1) }, enabled = index > 0, modifier = Modifier.heightIn(min = MinTap)) { Text("↑ Move up") }
            TextButton(onClick = { onMove(index + 1) }, enabled = index < count - 1, modifier = Modifier.heightIn(min = MinTap)) { Text("↓ Move down") }
            TextButton(onClick = onRemove, modifier = Modifier.heightIn(min = MinTap)) { Text("Remove") }
        }
    }
}
