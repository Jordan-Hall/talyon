package com.golddesk.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.AdminPanelSettings
import androidx.compose.material.icons.filled.Bolt
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Code
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.School
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Shield
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.reflect.KClass

/**
 * The page inside a screen that the menu or the search asked for. The screen
 * takes it once when it is on show ([OnPageStart]); leaving for another screen
 * drops it, so it can never open by surprise later.
 */
internal object PageStart {
    data class Want(val screen: KClass<out Screen>, val part: String)

    var want by mutableStateOf<Want?>(null)
        private set

    fun ask(screen: Screen, part: String) { want = if (part.isEmpty()) null else Want(screen::class, part) }

    fun leave(now: Screen) { if (want?.screen != now::class) want = null }

    /** The part asked of [screen], taken: it answers once. */
    fun take(screen: KClass<out Screen>): String? = want?.takeIf { it.screen == screen }?.part?.also { want = null }
}

/** Opens the part the menu asked this screen for, once [ready]. */
@Composable
internal fun OnPageStart(screen: KClass<out Screen>, ready: Boolean = true, open: (String) -> Unit) {
    val want = PageStart.want
    LaunchedEffect(want, ready) { if (ready) PageStart.take(screen)?.let(open) }
}

/** A row at the top of the menu that is not in a group: words, and a quieter second line. */
internal data class MenuTop(val title: String, val line: String = "", val tag: String = title, val icon: ImageVector, val onClick: () -> Unit)

/** The picture beside each group. */
private fun iconOf(g: MenuGroup) = when (g) {
    MenuGroup.RULES -> Icons.Filled.Shield
    MenuGroup.STRATEGIES -> Icons.Filled.Bolt
    MenuGroup.SCRIPTS -> Icons.Filled.Code
    MenuGroup.LEARN -> Icons.Filled.School
    MenuGroup.SETTINGS -> Icons.Filled.Settings
    MenuGroup.ADMIN -> Icons.Filled.AdminPanelSettings
}

/**
 * The one menu, across the whole of a phone: search, the account, whatever is
 * not on the bottom bar, then one row for each group. A group opens as a page
 * of its own, and Settings goes straight to Settings, so the menu itself fits
 * on one screen.
 */
@Composable
internal fun AppMenuDrawer(
    brand: String,
    who: MenuFor,
    /** Whether the menu is open: each opening starts afresh. */
    open: Boolean,
    top: List<MenuTop>,
    markets: List<Pair<String, String>>,
    onOpen: (AppPage) -> Unit,
    onMarket: (String) -> Unit,
    onSetting: (Setting) -> Unit,
    onClose: () -> Unit,
) = ModalDrawerSheet(
    if (LocalConfiguration.current.screenWidthDp < 600) Modifier.fillMaxWidth() else Modifier.width(420.dp),
    drawerShape = RectangleShape, drawerContainerColor = MaterialTheme.colorScheme.background,
) {
    val focus = LocalFocusManager.current
    var typed by remember(open) { mutableStateOf("") }
    var inside by remember(open) { mutableStateOf<MenuGroup?>(null) }
    LaunchedEffect(open) { if (!open) focus.clearFocus() }
    BackHandler(enabled = open && (inside != null || typed.isNotEmpty())) { if (typed.isNotEmpty()) typed = "" else inside = null }
    fun pick(p: AppPage) { focus.clearFocus(); onOpen(p) }
    val groups = remember(who) { AppMenu.groups(who) }
    val at = groups.firstOrNull { it.first == inside }
    Column(Modifier.padding(horizontal = 16.dp).padding(top = 8.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            if (at != null) IconButton(onClick = { inside = null; typed = "" }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back to the menu") }
            Text(at?.first?.title ?: brand, style = MaterialTheme.typography.headlineSmall, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            IconButton(onClick = onClose) { Icon(Icons.Filled.Close, "Close menu") }
        }
        OutlinedTextField(
            typed, { typed = it }, singleLine = true, placeholder = { Text("Search markets, pages and settings") },
            leadingIcon = { Icon(Icons.Filled.Search, null) },
            trailingIcon = if (typed.isEmpty()) null else ({ IconButton(onClick = { typed = "" }) { Icon(Icons.Filled.Close, "Clear the search") } }),
            modifier = Modifier.fillMaxWidth().padding(vertical = Space.s).testTag("menu-search"),
        )
        // Each page of the menu starts at its top.
        val scroll = remember(open, inside, typed.isBlank()) { ScrollState(0) }
        Column(Modifier.weight(1f).verticalScroll(scroll).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (typed.isNotBlank()) {
                val found = remember(typed, who, markets) { AppSearch.find(typed, who, markets) }
                if (found.isEmpty()) Hint("Nothing called that. Try a market, or a word such as alerts, risk or widgets.", Modifier.padding(12.dp))
                else ListGroup(found.size) { i ->
                    when (val f = found[i]) {
                        is Found.Market -> ListRow(null, f.label, if (f.label.equals(f.symbol, true)) "Open its chart" else "${f.symbol}: open its chart") { focus.clearFocus(); onMarket(f.symbol) }
                        is Found.OneSetting -> ListRow(null, f.setting.label, "Setting, in ${f.setting.page.title}", tag = "menu-setting-${f.setting.label}") { focus.clearFocus(); onSetting(f.setting) }
                        is Found.Page -> ListRow(null, f.page.title, f.page.line, tag = "menu-row-${f.page.title}") { pick(f.page) }
                    }
                }
            } else if (at != null) {
                ListGroup(at.second.size) { i -> val p = at.second[i]; ListRow(null, p.title, p.line, tag = "menu-row-${p.title}") { pick(p) } }
            } else {
                ListGroup(top.size) { i -> val t = top[i]; ListRow(t.icon, t.title, t.line, tag = t.tag) { focus.clearFocus(); t.onClick() } }
                ListGroup(groups.size) { i ->
                    val (group, _) = groups[i]
                    ListRow(iconOf(group), group.title, group.line, tag = "menu-${group.name}") {
                        if (group == MenuGroup.SETTINGS) pick(SettingsIndex.pageOf(SettingsPage.HOME)) else { focus.clearFocus(); inside = group }
                    }
                }
            }
        }
    }
}

/** "More on this page": what the page itself can do, then the less-used screens it keeps. */
@Composable
internal fun MoreOnThisPage(actions: List<MenuAction>, pages: List<AppPage>, onOpen: (AppPage) -> Unit) {
    if (actions.isEmpty() && pages.isEmpty()) return
    var open by remember { mutableStateOf(false) }
    IconButton(onClick = { open = true }) { Icon(Icons.Filled.MoreVert, "More on this page") }
    DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
        for (a in actions) DropdownMenuItem(
            text = { Text(a.label) },
            leadingIcon = a.checked?.let { c -> { Checkbox(checked = c, onCheckedChange = null) } },
            onClick = { a.onClick(); if (a.checked == null) open = false },
        )
        if (actions.isNotEmpty() && pages.isNotEmpty()) HorizontalDivider(color = MaterialTheme.colorScheme.outline.copy(alpha = 0.5f))
        for (p in pages) DropdownMenuItem(text = { Text(p.title) }, onClick = { open = false; onOpen(p) })
    }
}
