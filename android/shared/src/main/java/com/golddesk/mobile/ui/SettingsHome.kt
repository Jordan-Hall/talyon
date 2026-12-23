package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ShowChart
import androidx.compose.material.icons.filled.AutoAwesome
import androidx.compose.material.icons.filled.BugReport
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.Notifications
import androidx.compose.material.icons.filled.Palette
import androidx.compose.material.icons.filled.Person
import androidx.compose.material.icons.filled.PhoneAndroid
import androidx.compose.material.icons.filled.PowerSettingsNew
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Shield
import androidx.compose.material.icons.filled.SwapHoriz
import androidx.compose.material.icons.filled.TouchApp
import androidx.compose.material.icons.filled.ViewColumn
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/**
 * How the front of Settings is grouped, by the names in the one list of pages.
 * A test holds that every settings page is here once, or inside another ([INSIDE]).
 */
internal object SettingsHome {
    val GROUPS: List<Pair<String, List<String>>> = listOf(
        "Trading accounts" to listOf("Accounts", "Connection and arming"),
        "You" to listOf("Profile", "Sign-in and security", "Account settings"),
        "Trading" to listOf("Trading settings", "Rules and trade management", "Account Guardian", "Chart defaults"),
        "This phone" to listOf("Notifications", "Appearance", "Bottom tabs", "AI and voice"),
        "Help" to listOf("Diagnostics", "About"),
    )

    /** Pages opened from another settings page; the search finds them as well. */
    val INSIDE: Map<String, String> = mapOf(
        "Connect an MT5 account" to "Accounts", "New paper account" to "Accounts", "Paper practice" to "Accounts",
        "Order flow data" to "Chart defaults", "Widgets" to "Appearance", "Offline voice" to "AI and voice", "Updates" to "About",
    )

    /** What [who] can open, group by group; a group with nothing in it is left out. */
    fun groups(who: MenuFor): List<Pair<String, List<AppPage>>> =
        GROUPS.map { (title, names) -> title to names.map(SettingsIndex::page).filter { it.shown(who) } }.filter { it.second.isNotEmpty() }

    fun icon(title: String): ImageVector = when (title) {
        "Accounts" -> Icons.Filled.SwapHoriz
        "Connection and arming" -> Icons.Filled.PowerSettingsNew
        "Profile" -> Icons.Filled.Person
        "Sign-in and security" -> Icons.Filled.Lock
        "Account settings" -> Icons.Filled.PhoneAndroid
        "Trading settings" -> Icons.Filled.TouchApp
        "Rules and trade management", "Account Guardian" -> Icons.Filled.Shield
        "Chart defaults" -> Icons.AutoMirrored.Filled.ShowChart
        "Notifications" -> Icons.Filled.Notifications
        "Appearance" -> Icons.Filled.Palette
        "Bottom tabs" -> Icons.Filled.ViewColumn
        "AI and voice" -> Icons.Filled.AutoAwesome
        "Diagnostics" -> Icons.Filled.BugReport
        "About" -> Icons.Filled.Info
        else -> Icons.Filled.Settings
    }
}

/** The front of Settings: named groups of rows, each with its picture and what it is set to now. */
@Composable
internal fun SettingsHomeList(who: MenuFor, /** What a page is set to now; null shows what it is for. */ now: (AppPage) -> String?, onOpen: (AppPage) -> Unit) {
    for ((title, pages) in SettingsHome.groups(who)) {
        SectionTitle(title)
        ListGroup(pages.size) { i ->
            val p = pages[i]
            ListRow(SettingsHome.icon(p.title), p.title, now(p) ?: p.line, tag = "settings-${p.title}") { onOpen(p) }
        }
    }
}

/** Rows that belong together, on one panel with a line between each. */
@Composable
internal fun ListGroup(count: Int, row: @Composable (Int) -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(Radius.panel), color = scheme.surface, border = BorderStroke(1.dp, scheme.outline)) {
        Column {
            for (i in 0 until count) {
                if (i > 0) HorizontalDivider(Modifier.padding(start = 54.dp), color = scheme.outline.copy(alpha = 0.5f))
                row(i)
            }
        }
    }
}

@Composable
internal fun ListRow(icon: ImageVector?, title: String, line: String, tag: String = title, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).heightIn(min = 60.dp).padding(horizontal = 16.dp, vertical = 8.dp).testTag(tag),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        icon?.let { Icon(it, null, Modifier.padding(end = 14.dp), tint = scheme.primary) }
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleSmall, color = scheme.onSurface, maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (line.isNotBlank()) Text(line, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        Text("›", style = MaterialTheme.typography.titleLarge, color = scheme.onSurfaceVariant, modifier = Modifier.padding(start = 8.dp))
    }
}
