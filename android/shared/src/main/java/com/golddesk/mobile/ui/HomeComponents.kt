package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Money

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Event
import androidx.compose.material.icons.filled.Groups
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.NotificationsActive
import androidx.compose.material.icons.filled.NotificationsOff
import androidx.compose.material.icons.filled.Videocam
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

// Home cards use Hub data and explicit empty or disabled states.

/** A weekly live call (Phase 4: `live_session`). */
data class LiveSession(
    val id: String,
    val title: String,
    val host: String,
    val startsAtMs: Long,
    val durationMinutes: Int,
    /** Whether this member asked for the T-24h and T-15m reminders. */
    val alertsOn: Boolean = false,
    val joinUrl: String? = null,
)

/** A trader at the brand (Phase 4: the provider profile, `/v1/providers`). */
data class TraderProfile(
    val id: Long,
    val name: String,
    val specialisms: List<String>,
    val bio: String,
    val following: Boolean = false,
)

/** A hub meet-up or tour date (Phase 4: `event`). */
data class BrandEvent(
    val id: String,
    val title: String,
    val place: String,
    val startsAtMs: Long,
    val membersOnly: Boolean,
)

/**
 * One section on Home: an icon, a title in the display face, and whatever the
 * section has to say. Tappable when it leads somewhere, and then it ends in
 * the accent chevron -- the one colour that means "you can act on this".
 */
@Composable
fun SectionCard(
    title: String,
    icon: ImageVector,
    modifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(Radius.section)
    val tap = if (onClick != null) Modifier.clickable(onClickLabel = "Open $title", role = Role.Button, onClick = onClick) else Modifier
    Surface(
        modifier = modifier.clip(shape).then(tap),
        shape = shape,
        color = scheme.surface,
        border = BorderStroke(1.dp, scheme.outline),
    ) {
        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    Modifier.size(32.dp).clip(RoundedCornerShape(Radius.control)).background(Elevation.surfaceHigh),
                    contentAlignment = Alignment.Center,
                ) { Icon(icon, contentDescription = null, modifier = Modifier.size(18.dp), tint = scheme.onSurface) }
                Spacer(Modifier.width(Space.m))
                Text(title, style = DisplayType.section, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                if (onClick != null) Text("›", style = MaterialTheme.typography.headlineSmall, color = scheme.primary)
            }
            content()
        }
    }
}

/**
 * One figure with its label: "Equity / 10,240.00 GBP". The value is always
 * the sans with tabular digits. When the value is money that can be up or
 * down, pass [valueColor] from [moneyColour] and a value from [moneyWords], so
 * it carries the sign and arrow as well as the colour.
 */
@Composable
fun StatTile(
    label: String,
    value: String,
    modifier: Modifier = Modifier,
    valueColor: Color = Color.Unspecified,
    caption: String? = null,
    onClick: (() -> Unit)? = null,
) {
    val tap = if (onClick != null) Modifier.clip(RoundedCornerShape(Radius.control)).clickable(onClickLabel = label, role = Role.Button, onClick = onClick) else Modifier
    Column(modifier.then(tap).padding(vertical = Space.xs), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        Text(
            value,
            style = MaterialTheme.typography.titleLarge,
            color = if (valueColor == Color.Unspecified) MaterialTheme.colorScheme.onSurface else valueColor,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        caption?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2) }
    }
}

/** "▲ +£24.57" / "▼ −£2.13" / "£0.00", in the account's currency: the words [MoneyText] draws. */
fun moneyWords(value: Double, currency: String): String = Money.words(value, currency)

/** Up or down colour for money, neutral for zero. Always shown with [moneyWords]. */
@Composable
fun moneyColour(value: Double): Color = when {
    value > 0.004 -> ProfitGreen
    value < -0.004 -> LossRed
    else -> MaterialTheme.colorScheme.onSurface
}

/** "10,240.00": plain money without a sign, for balances. */
fun plainMoney(value: Double): String = String.format(Locale.UK, "%,.2f", value)

/**
 * The next live call, counting down on the hub's clock ([skew]), with its
 * reminder switch. With no session it shows [note] (loading, none booked, a
 * failure) when the section is on, or what will be here when it is not.
 */
@Composable
fun CountdownCard(
    session: LiveSession?,
    modifier: Modifier = Modifier,
    onAlerts: ((Boolean) -> Unit)? = null,
    onJoin: (() -> Unit)? = null,
    skew: ClockSkew = ClockSkew.NONE,
    note: String? = null,
    onOpen: (() -> Unit)? = null,
) {
    SectionCard("Live calls", Icons.Filled.Videocam, modifier, onClick = onOpen) {
        if (session == null) {
            if (note != null) Text(note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            else Hint("Live calls are not turned on for your brand yet.")
            return@SectionCard
        }
        var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
        LaunchedEffect(session.id) { while (true) { now = System.currentTimeMillis(); com.golddesk.mobile.engine.visibleDelay(1_000) } }
        val left = skew.msLeft(session.startsAtMs, now)
        val words = HomeWords.countdown(left, session.durationMinutes * 60_000L)
        Text(session.title, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Text("With ${session.host} · ${whenWords(session.startsAtMs)}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        // A countdown is a changing number: it ticks in place, never animates.
        Text(words, style = MaterialTheme.typography.headlineSmall)
        Row(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalAlignment = Alignment.CenterVertically) {
            if (onAlerts != null) FilterChip(
                selected = session.alertsOn,
                onClick = { onAlerts(!session.alertsOn) },
                label = { Text(if (session.alertsOn) "Alerts on" else "Alerts off") },
                leadingIcon = { Icon(if (session.alertsOn) Icons.Filled.NotificationsActive else Icons.Filled.NotificationsOff, null, Modifier.size(18.dp)) },
                modifier = Modifier.heightIn(min = MinTap),
            )
            if (onJoin != null && words == "Live now") Button(onClick = onJoin, modifier = Modifier.heightIn(min = MinTap)) { Text("Join the call") }
        }
    }
}

/** A trader: initials, name, what they trade, a line about them, and Follow. */
@Composable
fun ProfileCard(profile: TraderProfile, modifier: Modifier = Modifier, onOpen: (() -> Unit)? = null, onFollow: ((Boolean) -> Unit)? = null) {
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(Radius.card)
    val tap = if (onOpen != null) Modifier.clickable(onClickLabel = "Open ${profile.name}", role = Role.Button, onClick = onOpen) else Modifier
    Surface(modifier.clip(shape).then(tap), shape = shape, color = scheme.surface, border = BorderStroke(1.dp, scheme.outline)) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                Box(Modifier.size(44.dp).clip(CircleShape).background(Elevation.surfaceHigh), contentAlignment = Alignment.Center) {
                    Text(initials(profile.name), style = DisplayType.section)
                }
                Column(Modifier.weight(1f)) {
                    Text(profile.name, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    if (profile.specialisms.isNotEmpty()) Text(profile.specialisms.joinToString(" · "), style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant, maxLines = 1)
                }
            }
            if (profile.bio.isNotBlank()) Text(profile.bio, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 3, overflow = TextOverflow.Ellipsis)
            if (onFollow != null) OutlinedButton(onClick = { onFollow(!profile.following) }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
                Text(if (profile.following) "✓ Following" else "Follow")
            }
        }
    }
}

/**
 * The traders section: their cards when the hub has profiles; [note] while
 * the section is on but has none to show (loading, none yet, a failure);
 * otherwise what will be here.
 */
@Composable
fun TradersCard(
    profiles: List<TraderProfile>?,
    modifier: Modifier = Modifier,
    onOpen: (() -> Unit)? = null,
    note: String? = null,
    onOpenTrader: ((TraderProfile) -> Unit)? = null,
) {
    SectionCard("Traders", Icons.Filled.Groups, modifier, onClick = onOpen.takeIf { !profiles.isNullOrEmpty() || note != null }) {
        if (profiles.isNullOrEmpty()) {
            if (note != null) Text(note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            else Hint("Trader profiles are not turned on for your brand yet.")
            return@SectionCard
        }
        for (p in profiles.take(2)) ProfileCard(p, Modifier.fillMaxWidth(), onOpen = onOpenTrader?.let { { it(p) } })
    }
}

/** One event: a date block, what and where, and whether it is for members only. */
@Composable
fun EventCard(event: BrandEvent, modifier: Modifier = Modifier, onOpen: (() -> Unit)? = null) {
    val scheme = MaterialTheme.colorScheme
    val tap = if (onOpen != null) Modifier.clip(RoundedCornerShape(Radius.card)).clickable(onClickLabel = "View event", role = Role.Button, onClick = onOpen) else Modifier
    Row(modifier.then(tap).padding(vertical = Space.xs), horizontalArrangement = Arrangement.spacedBy(Space.m), verticalAlignment = Alignment.CenterVertically) {
        val date = Date(event.startsAtMs)
        Column(
            Modifier.width(52.dp).clip(RoundedCornerShape(Radius.panel)).background(Elevation.surfaceHigh).padding(vertical = Space.s),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(SimpleDateFormat("d", Locale.UK).format(date), style = MaterialTheme.typography.titleLarge)
            Text(SimpleDateFormat("MMM", Locale.UK).format(date), style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(event.title, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text("${event.place} · ${SimpleDateFormat("EEE HH:mm", Locale.UK).format(date)}", style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1)
            if (event.membersOnly) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                Icon(Icons.Filled.Lock, null, Modifier.size(12.dp), tint = scheme.onSurfaceVariant)
                Text("Members only", style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant)
            }
        }
        if (onOpen != null) Text("›", style = MaterialTheme.typography.headlineSmall, color = scheme.primary)
    }
}

/**
 * The events section: the next few when the hub has them; [note] while the
 * section is on but has none to show; otherwise what will be here.
 */
@Composable
fun EventsCard(
    events: List<BrandEvent>?,
    modifier: Modifier = Modifier,
    onOpenEvent: ((BrandEvent) -> Unit)? = null,
    note: String? = null,
    onOpen: (() -> Unit)? = null,
) {
    SectionCard("Hubs & events", Icons.Filled.Event, modifier, onClick = onOpen) {
        if (events.isNullOrEmpty()) {
            if (note != null) Text(note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            else Hint("Events are not turned on for your brand yet.")
            return@SectionCard
        }
        for (e in events.take(3)) EventCard(e, Modifier.fillMaxWidth(), onOpen = onOpenEvent?.let { { it(e) } })
    }
}

private fun initials(name: String): String =
    name.split(' ').filter { it.isNotBlank() }.take(2).joinToString("") { it.first().uppercase() }.ifEmpty { "?" }

private fun whenWords(ms: Long): String = SimpleDateFormat("EEE d MMM, HH:mm", Locale.UK).format(Date(ms))
