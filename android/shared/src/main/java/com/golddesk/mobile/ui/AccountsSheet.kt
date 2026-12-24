package com.golddesk.mobile.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.Accounts
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Money
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.TradingAccount
import com.golddesk.mobile.engine.SeveralAccounts
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.hub.HubSession
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** What the account chip and the Accounts sheet say. Pure, so the words are tested. */
object AccountWords {
    /** The chip: the account's name, and under it how it stands. Shape and word, never colour alone. */
    data class Chip(val name: String, val state: String, val spoken: String) {
        /** One line where there is no room for two: "● live usd", or why it cannot trade. */
        val short: String get() = if (state.startsWith("◆")) state else state.take(2) + name
    }

    fun chip(
        name: String?,
        hasEngine: Boolean,
        connected: Boolean,
        armed: Boolean,
        paper: String? = null,
        brokerError: String? = null,
    ): Chip = when {
        // Orders go to the paper account, so that is the one named.
        paper != null -> Chip(paper, "▢ Paper", "Account: $paper, paper, pretend money. All accounts")
        name.isNullOrBlank() && !hasEngine -> Chip("No account", "○ Add one", "No account yet. Add one")
        else -> {
            val who = name?.ifBlank { null } ?: "Desk"
            val problem = brokerError?.trim()?.takeIf { it.isNotEmpty() }
            val state = when {
                !connected -> "◆ Not connected"
                armed -> "● Armed"
                problem != null && problem.contains("login refused", ignoreCase = true) -> "◆ Login failed"
                problem != null -> "◆ Broker down"
                else -> "○ Disarmed"
            }
            Chip(who, state, "Account: $who, ${state.drop(2).lowercase()}. Switch, arm or add an account")
        }
    }

    /** "Real money", "Demo": what the broker says once it has answered ([mode], for the account in use), its server's name until then. */
    fun kind(account: TradingAccount, mode: String? = null, answered: Boolean = false): String =
        if (answered) (if (mode in listOf("demo", "contest", "sim")) "Demo" else "Real money")
        else if (looksReal(account.mtServer)) "Real money" else "Demo"

    const val PAPER = "Paper"
    fun armed(on: Boolean): Pair<String, String> =
        if (on) "● Armed" to "The desk may act on its own." else "○ Disarmed" to "Nothing trades on its own."

    internal fun resetAsk(a: PaperAccountUi) = "It goes back to ${PaperWords.money(a.startingBalance, a.currency)}. Its open trades are cleared."
    const val REMOVE_ASK = "The paper account and its trades are removed. Your other accounts are not touched."
}

/** The pages inside the Accounts sheet. */
internal sealed interface AccountsPage {
    data object All : AccountsPage
    data object Add : AccountsPage
    data object Mt5 : AccountsPage
    data class Form(val form: PaperForm, val before: PaperAccountUi? = null) : AccountsPage
    data class Paper(val id: Long) : AccountsPage
    data class AskReset(val id: Long) : AccountsPage
    data class AskRemove(val id: Long) : AccountsPage
}

/** The account on every page's header: its name, and armed or disarmed in words. Opens the Accounts sheet. */
@Composable
internal fun AccountChip(chip: AccountWords.Chip, onClick: () -> Unit, modifier: Modifier = Modifier, narrow: Boolean = false) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        shape = RoundedCornerShape(Radius.control), color = scheme.surfaceVariant.copy(alpha = 0.6f), border = BorderStroke(1.dp, scheme.outline),
        modifier = modifier.clip(RoundedCornerShape(Radius.control)).clickable(onClick = onClick).testTag("account-chip")
            .clearAndSetSemantics { contentDescription = chip.spoken; role = Role.Button; onClick("Open accounts") { onClick(); true } },
    ) {
        Column(Modifier.widthIn(max = if (narrow) 104.dp else 132.dp).padding(horizontal = 10.dp, vertical = 4.dp)) {
            Text(chip.name, style = MaterialTheme.typography.labelLarge, color = scheme.onSurface, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(chip.state, style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant, maxLines = 1, softWrap = false)
        }
    }
}

/**
 * Every account in one place, MT5 and paper together: which is in use, what
 * kind each is, switching, arming, and adding either kind. Switching only asks
 * here; the app's own switch question and its checks do the rest, so nothing is
 * ever switched and armed in one press.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AccountsSheet(
    prefs: Prefs,
    session: CoreSession?,
    hub: HubSession?,
    hubSignedIn: Boolean,
    start: AccountsPage,
    /** Every engine on this phone while several accounts run at once; empty otherwise. */
    running: List<SeveralAccounts.Running>,
    /** The account in use (PaperInUse): "mt5" or one paper account. */
    inUse: String,
    /** Outlives the sheet: arming or saving is not cut off by closing it. */
    scope: CoroutineScope,
    confirmIdentity: (String, () -> Unit) -> Unit,
    onSwitch: (TradingAccount) -> Unit,
    onConnected: (TradingAccount) -> Unit,
    /** Makes a paper account the one in use; false when an order is still out and nothing changed. Then opens the chart when asked. */
    onPaper: (PaperAccountUi, onPhone: Boolean, chart: Boolean) -> Boolean,
    /** The paper account in use was removed. */
    onPaperGone: () -> Unit,
    /** The Accounts page: connection, nicknames, log in again, remove. */
    onManage: () -> Unit,
    onSignIn: (() -> Unit)?,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val paper = remember(hub, hubSignedIn) { PaperAccounts(context, hub, hubSignedIn) }
    var page by remember(start) { mutableStateOf(start) }
    var papers by remember(paper) { mutableStateOf<List<PaperAccountUi>?>(null) }
    var quotes by remember(paper) { mutableStateOf<List<PaperSymbolUi>>(emptyList()) }
    var paperError by remember(paper) { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    fun use(a: PaperAccountUi, chart: Boolean = false) { if (onPaper(a, paper.onPhone, chart)) { paper.selected = a.id; PaperChanges.count++ } }
    LaunchedEffect(paper) {
        try { val (a, q) = paper.load(); papers = a; quotes = q }
        catch (e: CancellationException) { throw e }
        catch (e: Exception) { paperError = "Paper accounts did not load. ${hubError(e)}" }
    }
    // One change to a paper account at a time, and what went wrong said beside it.
    fun change(done: String, next: AccountsPage, work: suspend () -> List<PaperAccountUi>) {
        if (busy) return
        busy = true; paperError = null
        scope.launch {
            try { papers = work(); PaperChanges.count++; onInfo(done); page = next }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { paperError = hubError(e) }
            busy = false
        }
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl).imePadding(),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            val list = papers.orEmpty()
            when (val p = page) {
                AccountsPage.All -> AllAccounts(prefs, session, running, list, PaperInUse.idOf(inUse, paper.onPhone), inUse != com.golddesk.mobile.data.AccountInUse.MT5, paperError, scope, confirmIdentity,
                    onSwitch = onSwitch, onPaper = { use(it) }, onOpenPaper = { page = AccountsPage.Paper(it.id) },
                    onAdd = { page = AccountsPage.Add }, onManage = onManage, onError = onError, onInfo = onInfo)
                AccountsPage.Add -> {
                    SheetTitle("Add an account")
                    SettingsLink("MT5 account", "Your broker's demo or real account. Sign in with its number and server.", { page = AccountsPage.Mt5 }, Modifier.testTag("add-mt5"))
                    SettingsLink("New paper account", "Pretend money at live prices. Nothing reaches a broker.", {
                        if (list.size >= PaperForm.MOST) paperError = PaperForm.FULL else { paperError = null; page = AccountsPage.Form(PaperForm()) }
                    }, Modifier.testTag("add-paper"))
                    paperError?.let { Text("▲ $it", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
                    BackTo("All accounts") { page = AccountsPage.All }
                }
                AccountsPage.Mt5 -> {
                    SheetTitle("Connect an MT5 account")
                    val fromHub by HubRuntime.pendingFromHub.collectAsState()
                    ConnectMt5Form(prefs, session, onConnected = onConnected, onCancel = { HubRuntime.pendingFromHub.value = null; page = AccountsPage.Add }, preset = fromHub, onSignIn = onSignIn)
                }
                is AccountsPage.Form -> PaperFormPage(p.form, p.before, busy, paperError, paper.onPhone,
                    onBack = { paperError = null; page = p.before?.let { AccountsPage.Paper(it.id) } ?: AccountsPage.Add }) { form ->
                    val before = p.before
                    val words = when { before == null -> "Paper account ready. You're using it now."; form.restarts(before) -> "Saved. The account starts again."; else -> "Saved." }
                    change(words, before?.let { AccountsPage.Paper(it.id) } ?: AccountsPage.All) {
                        val (all, id) = paper.save(form, before, quotes)
                        if (before == null) all.firstOrNull { it.id == id }?.let { use(it) }
                        all
                    }
                }
                is AccountsPage.Paper -> {
                    val a = list.firstOrNull { it.id == p.id }
                    if (a == null) { Hint(paperError ?: "Loading…"); BackTo("All accounts") { page = AccountsPage.All } }
                    else PaperPage(a, canRemove = list.size > 1, error = paperError,
                        inUse = PaperInUse.idOf(inUse, paper.onPhone) == a.id, onUse = { use(a) }, onChart = { use(a, chart = true) }, onEdit = { page = AccountsPage.Form(PaperForm.of(a), a) },
                        onReset = { page = AccountsPage.AskReset(a.id) }, onRemove = { page = AccountsPage.AskRemove(a.id) }, onBack = { paperError = null; page = AccountsPage.All })
                }
                is AccountsPage.AskReset -> list.firstOrNull { it.id == p.id }?.let { a ->
                    Ask("Reset ${a.name}?", AccountWords.resetAsk(a), "Reset", busy, paperError, onKeep = { page = AccountsPage.Paper(a.id) }) {
                        change("Paper account reset.", AccountsPage.Paper(a.id)) { paper.reset(a.id, quotes) }
                    }
                }
                is AccountsPage.AskRemove -> list.firstOrNull { it.id == p.id }?.let { a ->
                    Ask("Remove ${a.name}?", AccountWords.REMOVE_ASK, "Remove", busy, paperError, onKeep = { page = AccountsPage.Paper(a.id) }) {
                        change("Paper account removed.", AccountsPage.All) {
                            if (com.golddesk.mobile.data.WritesInFlight.count > 0) error(PaperInUse.WAIT)
                            paper.remove(a.id, quotes).also { if (PaperInUse.idOf(inUse, paper.onPhone) == a.id) onPaperGone() }
                        }
                    }
                }
            }
        }
    }
}

/** Counts every change to the paper accounts, so the Paper desk behind the sheet reads them again at once. */
internal object PaperChanges { var count by mutableStateOf(0) }

@Composable
private fun SheetTitle(text: String) = Text(text, style = MaterialTheme.typography.headlineSmall)

@Composable
private fun BackTo(words: String, onClick: () -> Unit) = OutlinedButton(onClick = onClick, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(words) }

@Composable
private fun ColumnScope.AllAccounts(
    prefs: Prefs, session: CoreSession?, running: List<SeveralAccounts.Running>, papers: List<PaperAccountUi>, paperInUse: Long?, paperShown: Boolean,
    paperError: String?, scope: CoroutineScope, confirmIdentity: (String, () -> Unit) -> Unit,
    onSwitch: (TradingAccount) -> Unit, onPaper: (PaperAccountUi) -> Unit, onOpenPaper: (PaperAccountUi) -> Unit, onAdd: () -> Unit, onManage: () -> Unit,
    onError: (Throwable) -> Unit, onInfo: (String) -> Unit,
) {
    SheetTitle("Accounts")
    val accounts = prefs.accounts
    val state = session?.state
    if (accounts.isEmpty() && papers.isEmpty()) Hint(paperError ?: "No account yet. Add one to start.")
    Column {
        for (a in accounts) {
            val current = a.id == prefs.activeAccountId
            // The figures belong to the account only when the engine is really on it.
            val live = state?.takeIf { current && it.login > 0 && !ArmWords.wrongAccount(a.mtLogin, it.login) }
            AccountRow(
                name = a.name, inUse = current && !paperShown, kind = AccountWords.kind(a, live?.accountMode, live != null),
                line = listOfNotNull(Accounts.detail(a).takeIf { it != a.name }, live?.let { Money.format(it.equity, it.currency) }, SeveralAccounts.pickerWords(running, a)).joinToString(" · "),
                tag = "account-pick-${a.id}",
            ) { onSwitch(a) }
        }
        for (a in papers) AccountRow(
            name = a.name, inUse = paperShown && a.id == paperInUse, kind = AccountWords.PAPER, line = "Pretend money · ${PaperWords.money(a.equity, a.currency)}",
            tag = "paper-pick-${a.id}", onManage = { onOpenPaper(a) },
        ) { onPaper(a) }
    }
    if (paperError != null && accounts.isNotEmpty()) Hint(paperError)
    OutlinedButton(onClick = onAdd, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("add-an-account")) { Text("+ Add an account") }
    if (accounts.isNotEmpty() || session != null) {
        val (title, line) = AccountWords.armed(state?.engine?.armed == true)
        Column {
            // Arming is about the MT5 account alone, so it is named: a paper account never needs it.
            Text(title + (prefs.activeAccount?.name?.takeIf { it.isNotBlank() }?.let { " · $it" }.orEmpty()), style = MaterialTheme.typography.titleMedium)
            Hint(when {
                state?.engine?.findOnly == true -> "This desk reads the channels and never trades."
                session?.connected != true -> "The account is not answering, so it cannot be armed or disarmed from here yet."
                else -> line
            })
        }
        ArmControl(session, prefs, scope, confirmIdentity, onError, onInfo)
        val active = prefs.activeAccount
        if (active != null && state != null) PropLimitsCard(active, state, onInfo)
        SettingsLink("Connection and saved accounts", "Log in again, nicknames, remove an account, health", onManage, Modifier.testTag("accounts-manage"))
    }
}

/** One account: ✓ when in use, what kind it is in words, and Manage for a paper one. */
@Composable
private fun AccountRow(name: String, inUse: Boolean, kind: String, line: String, tag: String, onManage: (() -> Unit)? = null, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).clip(RoundedCornerShape(Radius.control)).clickable(onClick = onClick).heightIn(min = 56.dp).padding(vertical = Space.s).testTag(tag),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Column(Modifier.weight(1f)) {
                Text((if (inUse) "✓ " else "") + name, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (line.isNotBlank()) Text(line, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
            }
            Surface(shape = RoundedCornerShape(Radius.pill), color = scheme.surfaceVariant, border = BorderStroke(1.dp, if (kind == "Real money") scheme.onSurface else scheme.outline)) {
                Text(kind, style = MaterialTheme.typography.labelMedium, color = scheme.onSurface, maxLines = 1, softWrap = false, modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp))
            }
        }
        onManage?.let { TextButton(onClick = it, modifier = Modifier.heightIn(min = MinTap)) { Text("Manage") } }
    }
    HorizontalDivider(color = scheme.outline.copy(alpha = 0.4f))
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PaperFormPage(start: PaperForm, before: PaperAccountUi?, busy: Boolean, error: String?, onPhone: Boolean, onBack: () -> Unit, onSave: (PaperForm) -> Unit) {
    var f by remember(start) { mutableStateOf(start) }
    SheetTitle(before?.let { "Edit ${it.name}" } ?: "New paper account")
    if (before == null) FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        for (p in PaperForm.PRESETS) { val on = f.preset(p) == f; FilterChip(on, { f = f.preset(p) }, { Text((if (on) "✓ " else "") + p.label) }) }
    }
    OutlinedTextField(f.name, { f = f.copy(name = it) }, label = { Text("Name") }, singleLine = true, modifier = Modifier.fillMaxWidth().testTag("paper-name"))
    Decimal(f.balance, "Starting balance", Modifier.fillMaxWidth()) { f = f.copy(balance = it) }
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalAlignment = Alignment.CenterVertically) {
        for (c in PaperForm.CURRENCIES) FilterChip(f.currency == c, { f = f.copy(currency = c) }, { Text((if (f.currency == c) "✓ " else "") + c) })
    }
    Decimal(f.leverage, "Leverage, 1 to", Modifier.fillMaxWidth()) { f = f.copy(leverage = it) }
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        for (l in PaperForm.LEVERAGES) { val on = f.leverage.trim() == l.toString(); FilterChip(on, { f = f.copy(leverage = l.toString()) }, { Text((if (on) "✓ " else "") + "1:$l") }) }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        Decimal(f.daily, "Daily loss limit %", Modifier.weight(1f), "None") { f = f.copy(daily = it) }
        Decimal(f.total, "Total loss limit %", Modifier.weight(1f), "None") { f = f.copy(total = it) }
    }
    Decimal(f.target, "Profit target %", Modifier.fillMaxWidth(), "None") { f = f.copy(target = it) }
    val problem = f.problem()
    Hint(when {
        before == null -> if (onPhone) "Kept on this phone. Stops, targets and waiting orders are checked only while the app is open on this account; signed in, they run all day." else "Stops and targets run all day, with the app shut."
        problem == null && f.restarts(before) -> "▲ A new balance or currency starts this account again: its open trades are cleared."
        else -> "Saving a new balance starts this account again."
    })
    (error ?: problem)?.let { Text("▲ $it", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        OutlinedButton(onClick = onBack, enabled = !busy, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Back") }
        Button(onClick = { onSave(f) }, enabled = !busy && problem == null, modifier = Modifier.weight(1.4f).heightIn(min = MinTap).testTag("paper-save")) {
            Text(if (busy) "Saving…" else if (before == null) "Create and use it" else "Save")
        }
    }
}

@Composable
private fun Decimal(value: String, label: String, modifier: Modifier, placeholder: String = "", onChange: (String) -> Unit) = OutlinedTextField(
    value, onChange, label = { Text(label) }, placeholder = if (placeholder.isEmpty()) null else ({ Text(placeholder) }), singleLine = true,
    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = modifier,
)

@Composable
private fun PaperPage(a: PaperAccountUi, canRemove: Boolean, error: String?, inUse: Boolean, onUse: () -> Unit, onChart: () -> Unit, onEdit: () -> Unit, onReset: () -> Unit, onRemove: () -> Unit, onBack: () -> Unit) {
    SheetTitle(a.name)
    Text(PaperWords.status(a), style = MaterialTheme.typography.titleMedium)
    Column {
        KeyValue("Equity", PaperWords.money(a.equity, a.currency))
        KeyValue("Return", PaperWords.change(a.profitPct), if (a.profitPct > 0) ProfitGreen else if (a.profitPct < 0) LossRed else MaterialTheme.colorScheme.onSurface)
        KeyValue("Lost today", PaperWords.used(a.dailyDdPct, a.dailyDdLimitPct))
        // Counted from the highest equity so far, as the limit is.
        KeyValue("Below its highest", PaperWords.used(a.maxDdPct, a.maxDdLimitPct))
        KeyValue("Profit target", PaperWords.target(a))
        KeyValue("Margin used", PaperWords.money(a.marginUsed, a.currency))
        KeyValue("Margin free", PaperWords.money(a.freeMargin, a.currency))
        KeyValue("Leverage", "1:${a.leverage}")
    }
    error?.let { Text("▲ $it", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
    Button(onClick = onChart, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("paper-chart")) { Text("Trade on the chart") }
    if (inUse) Text("✓ You are using this account", style = MaterialTheme.typography.bodyMedium)
    else OutlinedButton(onClick = onUse, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("paper-use")) { Text("Use this account") }
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        OutlinedButton(onClick = onEdit, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Edit") }
        OutlinedButton(onClick = onReset, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Reset…") }
        if (canRemove) OutlinedButton(onClick = onRemove, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Remove…", color = MaterialTheme.colorScheme.error, maxLines = 1) }
    }
    BackTo("All accounts", onBack)
}

@Composable
private fun Ask(title: String, body: String, yes: String, busy: Boolean, error: String?, onKeep: () -> Unit, onYes: () -> Unit) {
    SheetTitle(title)
    Text(body, style = MaterialTheme.typography.bodyLarge)
    error?.let { Text("▲ $it", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        OutlinedButton(onClick = onKeep, enabled = !busy, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text("Keep it") }
        Button(onClick = onYes, enabled = !busy, modifier = Modifier.weight(1f).heightIn(min = MinTap)) { Text(if (busy) "Working…" else yes) }
    }
}
