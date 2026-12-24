package com.golddesk.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.GenericShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.CoreTick

/** What the strip's button does, when an issue has one. [busyLabel] shows while it runs. */
enum class IssueAction(val label: String, val busyLabel: String) {
    /** Ask the engine to settle commands in doubt against the broker now. */
    CHECK_AGAIN("Check again", "Checking…"),
}

/**
 * One thing the owner should know about the desk right now. With a [closeKey]
 * it can be closed, and stays closed until the key changes (a new price, a new
 * market close); without one it goes only when it is put right.
 */
data class DeskIssue(val tone: Tone, val title: String, val detail: String, val action: IssueAction? = null, val closeKey: String? = null,
    /** Tapping it opens Accounts, where it is put right (arm, or another account). */
    val opensAccounts: Boolean = false)

/**
 * Everything wrong with the desk, worst first. Pure, so every rule here is
 * tested: this is the list that decides whether the strip at the top of every
 * screen is quiet grey, yellow or red.
 *
 * [label] turns a broker symbol into the word the owner uses ("Gold").
 */
fun deskIssues(
    hasEngine: Boolean,
    connected: Boolean,
    state: CoreState?,
    quotes: Map<String, CoreTick>,
    nowMs: Long,
    label: (String) -> String = { it },
): List<DeskIssue> {
    if (!hasEngine) return listOf(DeskIssue(Tone.ALARM, "No account connected", "Nothing is watching your trades. Tap to connect your MT5 account."))
    if (state == null) return listOf(DeskIssue(Tone.ALARM, "Connecting to your account", "No data from MT5 yet. Tap for the connection and its last error."))
    val out = ArrayList<DeskIssue>()
    val engine = state.engine
    if (!connected) out += DeskIssue(Tone.ALARM, "Account not answering", "These are the last values it sent. Trade changes wait until it reconnects.")
    if (!engine.transportUp) {
        val reason = engine.brokerError?.let(ArmWords::cleanBrokerError)?.takeIf { it.isNotEmpty() }
        val title = if (reason != null && reason.contains("login refused", ignoreCase = true)) "Broker login refused" else "Broker link down"
        val detail = if (reason != null) "${reason.trimEnd('.')}. Tap to check the account or log in again."
            else "Orders cannot reach MT5. It keeps retrying; stops already at the broker still hold."
        out += DeskIssue(Tone.ALARM, title, detail, opensAccounts = true)
    }
    // The desk went back to the connection it was on; that is never silent.
    engine.transportNotice?.takeIf { it.isNotBlank() }?.let { out += DeskIssue(Tone.CAUTION, "Connection change undone", it) }
    if (engine.uncertain.isNotEmpty()) {
        val n = engine.uncertain.size
        out += DeskIssue(Tone.CAUTION, "$n command${if (n == 1) "" else "s"} not confirmed", "The broker has not said whether ${if (n == 1) "it" else "they"} went through. Check the trade before sending it again.", IssueAction.CHECK_AGAIN)
    }
    // Ahead of a trade without a stop: a stop is the trader's own choice, so that one is common and must not cover this.
    if (!engine.armed && (state.positions.isNotEmpty() || state.orders.isNotEmpty()))
        out += DeskIssue(Tone.CAUTION, "Disarmed with trades open", "Breakeven, trailing and take-profit steps are paused. Stops at the broker still hold. Tap to arm.", opensAccounts = true)
    for (p in state.positions.filter { it.sl <= 0.0 }) {
        out += DeskIssue(Tone.CAUTION, "No stop on ${label(p.symbol)} #${p.ticket}", "Nothing at the broker limits this loss. Open Trades and set a stop.")
    }
    // Prices only matter where there is money on them.
    val exposed = (state.positions.map { it.symbol } + state.orders.map { it.symbol }).distinct()
    val closed = ArrayList<Pair<String, java.time.Instant>>()
    for (sym in exposed) {
        val q = quotes[sym] ?: state.quotes[sym]
        val ageMs = if (q == null || q.timeMs <= 0) null else nowMs - q.timeMs
        // Two minutes after the open for the first price to arrive.
        val reopens = MarketHours.reopensAt(sym, nowMs) ?: MarketHours.reopensAt(sym, nowMs - QUOTE_STALE_MS)
        if ((ageMs == null || ageMs > QUOTE_STALE_MS) && reopens != null) closed += label(sym) to reopens
        else if (ageMs == null) out += DeskIssue(Tone.CAUTION, "No ${label(sym)} price", "You hold ${label(sym)} but no quote has arrived. Stops at the broker still hold.", closeKey = "none:$sym")
        else if (ageMs > QUOTE_STALE_MS) out += DeskIssue(Tone.CAUTION, "${label(sym)} price ${age(ageMs)} old", "No new price has arrived. Breakeven and trailing wait for one; stops at the broker still hold.", closeKey = "old:$sym:${q?.timeMs}")
    }
    if (closed.isNotEmpty()) {
        val names = closed.map { it.first }.distinct()
        val opens = closed.minOf { it.second }
        out += DeskIssue(
            Tone.OK, "${names.joinToString(", ")} closed until ${MarketHours.clock(opens, nowMs)}",
            "Your broker stops still hold.", closeKey = "closed:$names:$opens",
        )
    }
    if (!engine.armed && state.positions.isEmpty() && state.orders.isEmpty())
        out += DeskIssue(Tone.OK, "Disarmed · nothing trades on its own", "Tap to arm.", opensAccounts = true)
    return out.sortedByDescending { it.tone.ordinal }
}

/**
 * What [IssueAction.CHECK_AGAIN] found, from the engine's
 * `{core_resolved, journal_resolved}`: settled, or still waiting and why.
 */
fun checkAgainWords(result: kotlinx.serialization.json.JsonObject): String {
    fun count(key: String) = (result[key] as? kotlinx.serialization.json.JsonPrimitive)?.content?.toIntOrNull() ?: 0
    return if (count("core_resolved") + count("journal_resolved") > 0) "Settled. Check your trades."
    else "Still waiting on the broker. The desk asks again every minute; an order that never arrived is settled within about 10 minutes."
}

/**
 * The word the owner uses for a market: the desk shows three, and "Gold" reads
 * faster than "XAUUSD" in a sentence. Anything else keeps its symbol.
 */
fun marketName(symbol: String): String {
    val s = symbol.uppercase(java.util.Locale.ROOT)
    return when {
        s.startsWith("XAU") || s.startsWith("GOLD") -> "Gold"
        s.startsWith("BTC") -> "Bitcoin"
        s.startsWith("DXY") || s.startsWith("USDX") -> "Dollar index"
        else -> symbol
    }
}

private fun age(ms: Long): String {
    val s = ms / 1000
    return when {
        s < 90 -> "${s}s"
        s < 90 * 60 -> "${s / 60} min"
        s < 48 * 3600 -> "${s / 3600} h"
        else -> "${s / 86_400} days"
    }
}

/** A price on a held symbol older than this is worth saying out loud. */
internal const val QUOTE_STALE_MS = 120_000L

/**
 * The strip across the top of every screen: the desk's worst problem in one
 * line, or a quiet all-clear. Tapping it opens the engine.
 */
@Composable
fun DeskStatusStrip(
    issues: List<DeskIssue>,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    onAction: (IssueAction) -> Unit = {},
    busy: IssueAction? = null,
    onClose: (String) -> Unit = {},
) {
    // All well: no strip, only the space `modifier` asks for (the status bar
    // on the chart). It is there only when something needs the owner.
    val top = issues.firstOrNull() ?: run { Box(modifier); return }
    val tone = top.tone
    val (fg, bg) = tone.colors()
    val quiet = tone == Tone.OK
    Row(
        modifier.fillMaxWidth().background(bg).clickable(onClick = onClick)
            .heightIn(min = if (quiet) 34.dp else MinTap)
            .padding(horizontal = Space.l, vertical = if (quiet) 4.dp else Space.s)
            .semantics { contentDescription = "${top.title}. ${top.detail}" },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        ToneMark(tone, fg, if (quiet) 8.dp else 18.dp)
        Column(Modifier.weight(1f)) {
            Text(
                top.title,
                style = if (quiet) MaterialTheme.typography.labelMedium else MaterialTheme.typography.titleSmall,
                color = fg, maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            if (!quiet) Text(top.detail, style = MaterialTheme.typography.bodySmall, color = fg.copy(alpha = 0.9f), maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        if (quiet && top.detail.contains("arm", ignoreCase = true)) {
            Text(
                "Arm ›",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.primary,
                fontWeight = FontWeight.SemiBold,
            )
        }
        top.action?.let { action ->
            val running = busy == action
            TextButton(onClick = { onAction(action) }, enabled = !running, modifier = Modifier.heightIn(min = MinTap)) {
                Text(if (running) action.busyLabel else action.label, color = fg, fontWeight = FontWeight.SemiBold)
            }
        }
        val more = issues.count { it.tone != Tone.OK } - (if (quiet) 0 else 1)
        if (more > 0) Text("+$more more", style = MaterialTheme.typography.labelMedium, color = fg, fontWeight = FontWeight.SemiBold)
        top.closeKey?.let { key ->
            IconButton(onClick = { onClose(key) }, modifier = Modifier.size(MinTap)) {
                Icon(Icons.Filled.Close, "Close this notice", tint = fg, modifier = Modifier.size(20.dp))
            }
        }
    }
}

/** What the strip says when this build is below the published minimum. */
const val UPDATE_REQUIRED_WORDS = "This version is no longer supported. Update to keep trading."

/**
 * Under the desk strip on every screen while this build is below the
 * release's minimum. It has no close: it goes only once the update is in.
 * It never covers a page, so closing a trade is never in its way.
 */
@Composable
fun UpdateRequiredStrip(updating: Boolean, onUpdate: () -> Unit, modifier: Modifier = Modifier) {
    val (fg, bg) = Tone.CAUTION.colors()
    Row(
        modifier.fillMaxWidth().background(bg).clickable(enabled = !updating, onClick = onUpdate)
            .heightIn(min = MinTap)
            .padding(horizontal = Space.l, vertical = Space.s)
            .semantics { contentDescription = UPDATE_REQUIRED_WORDS },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        ToneMark(Tone.CAUTION, fg, 18.dp)
        Text(UPDATE_REQUIRED_WORDS, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall, color = fg, maxLines = 2, overflow = TextOverflow.Ellipsis)
        TextButton(onClick = onUpdate, enabled = !updating, modifier = Modifier.heightIn(min = MinTap)) {
            Text(if (updating) "Updating…" else "Update", color = fg, fontWeight = FontWeight.SemiBold)
        }
    }
}

/**
 * Dismissible top strip when an optional update is available, so newer builds
 * are visible without opening the drawer. Never blocks trading actions.
 */
@Composable
fun UpdateAvailableStrip(
    versionName: String,
    updating: Boolean,
    onUpdate: () -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val label = if (versionName.isNotBlank()) "Update available · $versionName" else "Newer build available"
    val bg = MaterialTheme.colorScheme.surfaceVariant
    val fg = MaterialTheme.colorScheme.onSurface
    val accent = MaterialTheme.colorScheme.primary
    Row(
        modifier.fillMaxWidth().background(bg).clickable(enabled = !updating, onClick = onUpdate)
            .heightIn(min = MinTap)
            .padding(start = Space.l, end = Space.s, top = Space.xs, bottom = Space.xs)
            .semantics { contentDescription = label },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        ToneMark(Tone.OK, accent, 10.dp)
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall, color = fg, maxLines = 1, overflow = TextOverflow.Ellipsis)
        TextButton(onClick = onUpdate, enabled = !updating, modifier = Modifier.heightIn(min = MinTap)) {
            Text(if (updating) "Updating…" else "Install", color = accent, fontWeight = FontWeight.SemiBold)
        }
        if (!updating) {
            TextButton(onClick = onDismiss, modifier = Modifier.heightIn(min = MinTap)) {
                Text("Later", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

/** A dot for fine, a triangle for caution, a diamond for alarm. */
@Composable
fun ToneMark(tone: Tone, color: Color, size: Dp = 12.dp) {
    val shape: Shape = when (tone) {
        Tone.OK -> CircleShape
        Tone.CAUTION -> Triangle
        Tone.ALARM -> Octagon
    }
    Box(Modifier.size(size).clip(shape).background(color))
}

private val Triangle = GenericShape { s, _ ->
    moveTo(s.width / 2f, 0f); lineTo(s.width, s.height); lineTo(0f, s.height); close()
}

// A diamond: at 14 dp an octagon reads as a dot, and the alarm must not look
// like the all-clear.
private val Octagon = GenericShape { s, _ ->
    moveTo(s.width / 2f, 0f); lineTo(s.width, s.height / 2f); lineTo(s.width / 2f, s.height); lineTo(0f, s.height / 2f); close()
}
