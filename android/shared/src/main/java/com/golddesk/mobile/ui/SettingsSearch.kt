package com.golddesk.mobile.ui

import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** The setting a search asked for, until its page has shown it. */
internal object SettingAsked {
    var want by mutableStateOf<Setting?>(null)
        private set
    private var by: Any? = null

    fun ask(s: Setting?) { want = s; by = null }
    /** True for the first place on the page that is it: two with one name are not both outlined. */
    fun claim(s: Setting, who: Any): Boolean { if (want != s || by != null && by !== who) return false; by = who; return true }
    /** That place has gone from the screen, as when its sheet closes to open again: the next one may have it. */
    fun release(who: Any) { if (by === who) by = null }
    /** Its place on the page has been found. */
    val found: Boolean get() = by != null
    fun done(s: Setting) { if (want == s) ask(null) }

    const val GIVE_UP_MS = 10_000L
}

/** What the search needs of the app: who is looking, and how to open what was found. Null where there is no app around it. */
internal class SettingsDoor(val who: MenuFor, val open: (Found) -> Unit)
internal val LocalSettingsDoor = staticCompositionLocalOf<SettingsDoor?> { null }

/** The page being drawn, as the list of pages knows it, so a setting is only looked for on its own page. */
internal val LocalSettingsPage = staticCompositionLocalOf<AppPage?> { null }

/** The setting searched for, when it is on the page being drawn. */
@Composable
internal fun wantedSetting(): Setting? { val page = LocalSettingsPage.current ?: return null; return SettingAsked.want?.takeIf { it.page == page } }

/** Brings this into view and outlines it for a couple of seconds when it is the setting that was searched for. */
@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
internal fun Modifier.settingSpot(title: String): Modifier {
    val want = wantedSetting()?.takeIf { SettingsIndex.isIt(it.label, title) }
    val bring = remember { BringIntoViewRequester() }
    var outlined by remember { mutableStateOf(false) }
    LaunchedEffect(want) {
        outlined = false
        if (want == null || !SettingAsked.claim(want, bring)) return@LaunchedEffect
        try {
            // A part that is opening around it, or a page still filling in, settles first.
            delay(400)
            outlined = true
            bring.bringIntoView()
            delay(2_600)
            outlined = false
            SettingAsked.done(want)
        } finally { SettingAsked.release(bring) }
    }
    val m = bringIntoViewRequester(bring)
    return if (outlined) m.border(3.dp, MaterialTheme.colorScheme.primary, RoundedCornerShape(Radius.control)) else m
}

/** Opens the closed part called [name] when the setting searched for is inside it. */
@Composable
internal fun OpenForSetting(name: String, open: Boolean, onOpen: () -> Unit) {
    val want = wantedSetting()?.takeIf { name in it.within }
    LaunchedEffect(want) { if (want != null && !open) onOpen() }
}

/** What is typed in one search field, and what it finds for this member. */
internal class SettingsSearching(private val door: SettingsDoor, private val onLeave: () -> Unit) {
    var typed by mutableStateOf("")
    val found: List<Found> by derivedStateOf { SettingsIndex.find(typed, door.who) }
    val any: Boolean get() = found.isNotEmpty()
    fun pick(f: Found) { typed = ""; onLeave(); door.open(f) }
}

/** A search for the page [on]; null where the app gives no way to open what it finds. */
@Composable
internal fun rememberSettingsSearching(on: AppPage?, onLeave: () -> Unit = {}): SettingsSearching? {
    val door = LocalSettingsDoor.current
    val leave by rememberUpdatedState(onLeave)
    return remember(door, on) { door?.let { SettingsSearching(it) { leave() } } }
}

/**
 * "Search settings" over a settings page. While it has results the page is out
 * of sight but kept, so nothing half changed on it is lost.
 */
@Composable
internal fun SettingsSearch(
    page: AppPage,
    spacing: Dp = 0.dp,
    /** False while the page is in the middle of something else, such as signing in. */
    field: Boolean = true,
    /** Runs before a result opens: a sheet puts itself away here. */
    onLeave: () -> Unit = {},
    content: @Composable ColumnScope.() -> Unit,
) {
    val search = rememberSettingsSearching(page, onLeave).takeIf { field }
    Column(Modifier.fillMaxWidth()) {
        search?.let { SettingsSearchField(it); SettingsSearchResults(it) }
        CompositionLocalProvider(LocalSettingsPage provides page) {
            Column(
                Modifier.fillMaxWidth().layout { m, c ->
                    val p = m.measure(c)
                    if (search?.any == true) layout(0, 0) {} else layout(p.width, p.height) { p.place(0, 0) }
                },
                verticalArrangement = Arrangement.spacedBy(spacing), content = content,
            )
        }
    }
}

/** The field, and what it says when nothing is found. */
@Composable
internal fun SettingsSearchField(search: SettingsSearching, modifier: Modifier = Modifier) {
    val focus = LocalFocusManager.current
    val typed = search.typed
    Column(modifier.fillMaxWidth()) {
        OutlinedTextField(
            typed, { search.typed = it }, singleLine = true, placeholder = { Text("Search settings") }, leadingIcon = { Icon(Icons.Filled.Search, null) },
            trailingIcon = if (typed.isEmpty()) null else ({ IconButton(onClick = { search.typed = "" }) { Icon(Icons.Filled.Close, "Clear the search") } }),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { focus.clearFocus(); search.found.firstOrNull()?.let(search::pick) }),
            modifier = Modifier.fillMaxWidth().padding(vertical = Space.s).testTag("settings-search"),
        )
        if (typed.isNotBlank() && !search.any) Hint(SettingsIndex.nothing(typed), Modifier.padding(vertical = Space.s).semantics { liveRegion = LiveRegionMode.Polite })
    }
}

@Composable
internal fun SettingsSearchResults(search: SettingsSearching) {
    val focus = LocalFocusManager.current
    for (f in search.found) when (f) {
        is Found.OneSetting -> FoundRow(f.setting.label, f.setting.page.title) { focus.clearFocus(); search.pick(f) }
        is Found.Page -> FoundRow(f.page.title, f.page.line) { focus.clearFocus(); search.pick(f) }
        is Found.Market -> Unit
    }
}

@Composable
private fun FoundRow(title: String, line: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.control)).clickable(onClick = onClick).heightIn(min = MinTap).padding(vertical = Space.s).testTag("setting-found-$title"),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleSmall)
            Text(line, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Text("›", style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.primary)
    }
}
