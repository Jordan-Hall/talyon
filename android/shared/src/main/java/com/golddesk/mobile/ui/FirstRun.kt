package com.golddesk.mobile.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.FirstRunState
import com.golddesk.mobile.data.FirstRunStep
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.SetupFacts
import com.golddesk.mobile.data.SetupSteps
import com.golddesk.mobile.data.SetupTarget
import com.golddesk.mobile.data.TradeWay
import com.golddesk.mobile.engine.BatterySaver
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubRuntime
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** The words of the set-up guide, in one place. */
internal object FirstRunWords {
    const val RULE_TIMING = "A rule starts at once. For its first 24 hours you can change or remove it at once; after that, any change takes 24 hours."
    const val WHY_KEEP_RUNNING = "Android puts apps to sleep, which drops the link to your broker."
    const val SAVER_NOTE = "Battery saver can still cut the link. Turn it off while you trade."
    const val ASSISTANT = "A helper that answers your questions about the app and your trades. It is a download of about 230 MB. It stays on this phone and never goes to a server."
}

/** Whether Android has been told not to put this app to sleep. */
internal fun ignoresBatteryLimits(context: Context): Boolean =
    context.getSystemService(PowerManager::class.java)?.isIgnoringBatteryOptimizations(context.packageName) == true

/** Opens Android's own allow dialog (the same request the engine start uses). */
internal fun askToStayAwake(context: Context) {
    runCatching { context.startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${context.packageName}"))) }
}

/**
 * The set-up guide: welcome, the brand account (sign in or create one, on
 * brands with a hub), connect MT5, keep it running, how you trade, your
 * rules, the assistant. Every step has Skip. [secondAccount] shortens it to
 * connect and rules. [onConnected] lets the app start the new account's engine.
 */
@Composable
internal fun FirstRunScreen(
    prefs: Prefs,
    session: CoreSession?,
    contentPadding: PaddingValues,
    secondAccount: Boolean,
    startAt: FirstRunStep?,
    onConnected: () -> Unit,
    onError: (Throwable) -> Unit,
    /** Leaves the guide for a new paper account. */
    onPaper: () -> Unit = {},
    /** True when the guide ran to its end with an account connected: the next thing is to arm it. */
    onFinished: (toArm: Boolean) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val brand = BuildConfig.BRAND_NAME
    val hub = remember { HubRuntime.session(context) }
    val hubAuth = hub?.auth?.state?.collectAsState()?.value
    val hubSignedIn = hubAuth is HubAuthState.SignedIn
    // The brand account comes first, before MT5, on brands that have one.
    val hasBrand = hub != null
    var state by remember { mutableStateOf(prefs.firstRun) }
    var step by rememberSaveable { mutableStateOf(startAt ?: if (secondAccount) FirstRunStep.CONNECT else FirstRunStep.WELCOME) }
    var startCreatingAccount by rememberSaveable { mutableStateOf(true) }
    var connectedNow by rememberSaveable { mutableStateOf(false) }
    var connectedName by rememberSaveable { mutableStateOf("") }
    var ways by remember { mutableStateOf(state.ways) }
    var rulesOpen by remember { mutableStateOf(false) }
    var rulesAdded by remember { mutableIntStateOf(0) }
    var busy by remember { mutableStateOf(false) }
    val connected = connectedNow || (!secondAccount && prefs.accounts.isNotEmpty())

    // Remembered from the first screen, so a guide left half way opens again.
    DisposableEffect(Unit) { if (prefs.firstRunStored == null) prefs.firstRun = state; onDispose { } }

    fun save(s: FirstRunState) { state = s; prefs.firstRun = s }
    fun advance(from: FirstRunStep, s: FirstRunState) {
        save(s)
        val next = s.next(from, connected, secondAccount, hasBrand)
        if (next == null) onFinished(connected) else step = next
    }
    fun skip() = advance(step, state.skip(step))
    fun done() = advance(step, state.complete(step))

    val shown = state.steps(secondAccount, hasBrand).filter { it != FirstRunStep.KEEP_RUNNING || connected }
    val stepIdx = shown.indexOf(step).coerceAtLeast(0)
    fun goBack() {
        if (stepIdx > 0) step = shown[stepIdx - 1] else onFinished(false)
    }
    BackHandler { goBack() }

    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).padding(contentPadding)) {
        // Clean header: Back button (after step 1) + progress indicator + single Skip action
        Column(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.xs)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                if (stepIdx > 0) {
                    IconButton(onClick = ::goBack, modifier = Modifier.size(40.dp)) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                    }
                } else {
                    Spacer(Modifier.size(8.dp))
                }
                Text(
                    "Step ${stepIdx + 1} of ${shown.size}",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.weight(1f),
                )
                if (step != FirstRunStep.WELCOME) {
                    TextButton(onClick = ::skip, modifier = Modifier.testTag("first-run-skip")) { Text("Skip") }
                } else {
                    TextButton(onClick = { save(state.dismiss()); onFinished(false) }, modifier = Modifier.testTag("first-run-open-chart")) { Text("Skip setup") }
                }
            }
            Row(Modifier.fillMaxWidth().padding(horizontal = Space.xs, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                val scheme = MaterialTheme.colorScheme
                for (i in shown.indices) {
                    Box(
                        Modifier.weight(1f).height(4.dp).clip(RoundedCornerShape(2.dp))
                            .background(if (i <= stepIdx) scheme.primary else scheme.outline.copy(alpha = 0.35f)),
                    )
                }
            }
        }
        Column(
            Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = Space.xl, vertical = Space.s),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            when (step) {
                FirstRunStep.WELCOME -> {
                    Gap(8)
                    BrandPicture()
                    Text(brand, style = MaterialTheme.typography.displaySmall, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
                    Text(
                        if (hasBrand) "Charts, signals and your MT5 account in one place." else "Your MT5 account, charts and risk rules in one place.",
                        style = MaterialTheme.typography.headlineSmall,
                    )
                    Text(
                        "Takes about 2 minutes to set up. Nothing trades until you arm your account.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Gap(4)
                    Surface(
                        shape = RoundedCornerShape(Radius.card),
                        color = MaterialTheme.colorScheme.surfaceContainerLow,
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.m)) {
                            var n = 1
                            if (hasBrand) FirstRunRoadmapRow("${n++}", "Sign in to $brand", "For signals, and your journal on every device.")
                            FirstRunRoadmapRow("${n++}", "Connect your MT5 broker", "Trades go straight to your broker. The stops and targets you set are kept there.")
                            FirstRunRoadmapRow("$n", "Set your own rules", "Optional daily loss limits, session windows and alerts.")
                        }
                    }
                }
                FirstRunStep.ACCOUNT -> if (hubAuth is HubAuthState.SignedIn) {
                    Surface(
                        shape = RoundedCornerShape(Radius.card),
                        color = ProfitGreen.copy(alpha = 0.10f),
                        border = BorderStroke(1.dp, ProfitGreen.copy(alpha = 0.40f)),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                            Text("✓ Signed in to $brand", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, color = ProfitGreen)
                            Text(hubAuth.email, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.testTag("first-run-signed-in"))
                            Text("Next, link the MT5 account you trade with.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                } else if (hub != null) {
                    Text("Your $brand account", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                    Text("Needed for live signal channels and full MT5 execution.", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    HubAuthForm(hub, brand = null, startCreating = startCreatingAccount) { done() }
                }
                FirstRunStep.CONNECT -> {
                    Text(if (secondAccount) "Add another MT5 account" else "Connect your MT5 account", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                    if (connected && (connectedNow || !secondAccount)) {
                        val engine = session?.state?.engine
                        val brokerUp = session?.connected == true && engine?.transportUp == true
                        val brokerErr = engine?.brokerError ?: session?.brokerMessage
                        val borderCol = when {
                            brokerUp -> ProfitGreen
                            !brokerErr.isNullOrBlank() -> LossRed
                            else -> WarnAmber
                        }
                        Surface(
                            shape = RoundedCornerShape(Radius.card),
                            color = borderCol.copy(alpha = 0.10f),
                            border = BorderStroke(1.dp, borderCol.copy(alpha = 0.40f)),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                                Text(
                                    when {
                                        brokerUp -> "✓ MT5 connected"
                                        !brokerErr.isNullOrBlank() -> "✕ Broker login failed"
                                        else -> "● Connecting to MT5 broker…"
                                    },
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = FontWeight.SemiBold,
                                    color = borderCol,
                                )
                                Text(
                                    if (connectedName.isNotBlank()) connectedName else prefs.activeAccount?.name ?: "Your MT5 account",
                                    style = MaterialTheme.typography.bodyLarge,
                                )
                                Text(
                                    when {
                                        brokerUp -> "Starts disarmed — nothing places or modifies a trade until you switch Auto on."
                                        !brokerErr.isNullOrBlank() -> "$brokerErr. Check your MT5 account number, server and password."
                                        else -> "Verifying your MT5 login with the broker. This usually takes a few seconds."
                                    },
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                                if (!brokerUp) {
                                    TextButton(onClick = { connectedNow = false }) {
                                        Text("Re-enter MT5 login")
                                    }
                                }
                            }
                        }
                    } else {
                        ConnectMt5Form(
                            prefs,
                            session,
                            onConnected = { a ->
                                connectedNow = true; connectedName = a.name
                                save(state.complete(FirstRunStep.CONNECT))
                                onConnected()
                            },
                            onSignIn = if (hasBrand) ({ step = FirstRunStep.ACCOUNT }) else null,
                        )
                    }
                }
                FirstRunStep.KEEP_RUNNING -> {
                    Text("Keep broker link alive", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                    Text(FirstRunWords.WHY_KEEP_RUNNING, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    var tick by remember { mutableIntStateOf(0) }
                    val owner = LocalLifecycleOwner.current
                    DisposableEffect(owner) {
                        val obs = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_RESUME) tick++ }
                        owner.lifecycle.addObserver(obs)
                        onDispose { owner.lifecycle.removeObserver(obs) }
                    }
                    val allowed = remember(tick) { ignoresBatteryLimits(context) }
                    val saverOn = remember(tick) { BatterySaver.isOn(context) }
                    Surface(
                        shape = RoundedCornerShape(Radius.card),
                        color = if (allowed) ProfitGreen.copy(alpha = 0.10f) else MaterialTheme.colorScheme.surfaceContainerLow,
                        border = BorderStroke(1.dp, if (allowed) ProfitGreen.copy(alpha = 0.45f) else MaterialTheme.colorScheme.outlineVariant),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                            if (allowed) {
                                Text("✓ Background running allowed", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, color = ProfitGreen, modifier = Modifier.testTag("first-run-allowed"))
                                Text("Android won't pause your broker connection or stop management when your screen locks.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            } else {
                                Text("Important for live trading", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                                Text("Prevents Android from sleeping the app while you have open trades or signal channels running.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                ActionButton("Allow background running", Modifier.fillMaxWidth(), tag = "first-run-allow") { askToStayAwake(context) }
                            }
                        }
                    }
                    if (saverOn) {
                        Surface(
                            shape = RoundedCornerShape(Radius.panel),
                            color = WarnAmber.copy(alpha = 0.12f),
                            border = BorderStroke(1.dp, WarnAmber.copy(alpha = 0.45f)),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Text("Battery saver is currently on — turn it off while trading so Android doesn't pause the engine.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurface, modifier = Modifier.padding(Space.m))
                        }
                    }
                }
                FirstRunStep.HOW_YOU_TRADE -> {
                    Text("How do you plan to trade?", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                    Text("Pick one or more — this tailors your Today screen.", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    for (w in TradeWay.entries) {
                        val on = w in ways
                        Surface(
                            Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.card)).clickable { ways = if (on) ways - w else ways + w }.heightIn(min = 64.dp).testTag("way-${w.key}"),
                            shape = RoundedCornerShape(Radius.card),
                            color = if (on) MaterialTheme.colorScheme.primary.copy(alpha = 0.10f) else MaterialTheme.colorScheme.surface,
                            border = BorderStroke(if (on) 1.5.dp else 1.dp, if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant),
                        ) {
                            Row(Modifier.padding(horizontal = Space.m, vertical = Space.m), verticalAlignment = Alignment.CenterVertically) {
                                Checkbox(checked = on, onCheckedChange = null)
                                Column(Modifier.padding(start = Space.s), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Text(w.title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                                    Text(w.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                        }
                    }
                }
                FirstRunStep.RULES -> {
                    Text("Set your safety rules", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                    Text("Write trading rules in plain English — the engine checks every trade against them automatically.", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Surface(
                        shape = RoundedCornerShape(Radius.card),
                        color = MaterialTheme.colorScheme.surfaceContainerLow,
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                            Text("Examples", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                            Text("• Stop trading for the day after 2% loss", style = MaterialTheme.typography.bodySmall)
                            Text("• Max 2 open trades at the same time", style = MaterialTheme.typography.bodySmall)
                            Text("• Only trade London & New York sessions", style = MaterialTheme.typography.bodySmall)
                        }
                    }
                    var recommendedApplied by rememberSaveable { mutableStateOf(false) }
                    if (session != null && !recommendedApplied) {
                        Surface(
                            color = MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.25f),
                            border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.45f)),
                            shape = RoundedCornerShape(Radius.card),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                                Text("Recommended safety (optional)", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                                Text(
                                    "Daily loss stop at 2% of equity, plus auto-cull to pause losing channels (after −5R or poor results). Off unless you turn it on.",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                                OutlinedButton(
                                    onClick = {
                                        busy = true
                                        scope.launch {
                                            try {
                                                val parsed = session.client.readRulebook("Stop trading for the day after 2% loss")
                                                for (r in parsed.rules) session.client.addRule(r.rule)
                                                val raw = session.client.rawSettingsJson()
                                                val curCull = (raw["auto_cull"] as? kotlinx.serialization.json.JsonObject).orEmpty()
                                                val nextCull = kotlinx.serialization.json.JsonObject(
                                                    curCull + ("enabled" to kotlinx.serialization.json.JsonPrimitive(true)),
                                                )
                                                session.client.putRawSettingsJson(
                                                    kotlinx.serialization.json.JsonObject(raw + ("auto_cull" to nextCull)),
                                                )
                                                recommendedApplied = true
                                                rulesAdded += parsed.rules.size.coerceAtLeast(1)
                                                save(state.withRules())
                                            } catch (e: CancellationException) {
                                                throw e
                                            } catch (e: Exception) {
                                                onError(e)
                                            } finally {
                                                busy = false
                                            }
                                        }
                                    },
                                    enabled = !busy,
                                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("first-run-recommended-safety"),
                                ) { Text("Turn on recommended safety") }
                            }
                        }
                    }
                    if (rulesAdded > 0) {
                        Text(
                            if (rulesAdded == 1) "✓ 1 rule active now." else "✓ $rulesAdded rules active now.",
                            style = MaterialTheme.typography.titleMedium,
                            color = ProfitGreen,
                        )
                    }
                    if (session == null) Hint("Connect an MT5 account first, then add rules anytime under Trade management.")
                    else ActionButton(if (rulesAdded > 0) "Add another rule" else "Add a rule", Modifier.fillMaxWidth(), enabled = !busy, tag = "first-run-rules") { rulesOpen = true }
                    Hint(FirstRunWords.RULE_TIMING)
                }
                FirstRunStep.ASSISTANT -> {
                    Text("Assistant on this phone", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                    Text(FirstRunWords.ASSISTANT, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Hint("Coming later. There is nothing to download now.")
                }
            }
        }
        Column(Modifier.fillMaxWidth().padding(horizontal = Space.xl, vertical = Space.m), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            when (step) {
                FirstRunStep.WELCOME -> {
                    if (hasBrand && !hubSignedIn) {
                        FirstRunDock("Create a $brand account", tag = "first-run-next") { startCreatingAccount = true; done() }
                        OutlinedButton(
                            onClick = { startCreatingAccount = false; done() },
                            shape = RoundedCornerShape(Radius.control),
                            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                        ) { Text("Sign in") }
                        PaperStart { save(state.dismiss()); onPaper() }
                    } else {
                        FirstRunDock("Get started", tag = "first-run-next") { done() }
                        PaperStart { save(state.dismiss()); onPaper() }
                    }
                }
                FirstRunStep.ACCOUNT -> if (hubSignedIn) {
                    FirstRunDock("Continue to MT5", tag = "first-run-next") { done() }
                } else {
                    TextButton(onClick = ::skip, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("first-run-account-skip")) { Text("Skip for now, just connect MT5") }
                }
                FirstRunStep.CONNECT -> if (connected && (connectedNow || !secondAccount)) {
                    FirstRunDock("Continue", tag = "first-run-next") { done() }
                } else {
                    TextButton(onClick = ::skip, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text(if (secondAccount) "Not now" else "Explore app first") }
                }
                FirstRunStep.KEEP_RUNNING -> FirstRunDock("Continue", tag = "first-run-next") { done() }
                FirstRunStep.HOW_YOU_TRADE -> {
                    FirstRunDock(if (ways.isNotEmpty()) "Continue" else "Skip for now", tag = "first-run-next") {
                        if (ways.isNotEmpty()) advance(step, state.withWays(ways).complete(step)) else skip()
                    }
                }
                FirstRunStep.RULES -> {
                    if (rulesAdded > 0) FirstRunDock("Finish setup", tag = "first-run-next") { done() }
                    else OutlinedButton(onClick = ::skip, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).testTag("first-run-next")) { Text("Finish without rules") }
                }
                FirstRunStep.ASSISTANT -> {
                    FirstRunDock("Finish", tag = "first-run-assistant") { skip() }
                }
            }
        }
    }

    if (rulesOpen && session != null) RulebookSheet(
        busy = busy,
        onRead = { text -> session.client.readRulebook(text) },
        assistant = null,
        onClarify = { sentence, answers -> session.client.clarifyRule(sentence, answers) },
        onSaveRule = { id, rule -> if (id == null) session.client.addRule(rule) else session.client.changeRule(id, rule); rulesAdded += 1 },
        onDismiss = { rulesOpen = false },
        onAdd = { rules ->
            busy = true
            scope.launch {
                var added = 0
                try {
                    for (r in rules) { session.client.addRule(r); added++ }
                } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(e) }
                if (added > 0) { rulesAdded += added; save(state.withRules()) }
                rulesOpen = false; busy = false
            }
        },
    )
}

@Composable
private fun FirstRunRoadmapRow(number: String, title: String, detail: String) {
    Row(horizontalArrangement = Arrangement.spacedBy(Space.m), verticalAlignment = Alignment.Top) {
        Box(
            Modifier.size(26.dp).clip(CircleShape).background(MaterialTheme.colorScheme.primary.copy(alpha = 0.16f)),
            contentAlignment = Alignment.Center,
        ) {
            Text(number, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun FirstRunDock(label: String, enabled: Boolean = true, tag: String, onClick: () -> Unit) {
    Button(onClick = onClick, enabled = enabled, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).testTag(tag)) {
        Text(label, style = MaterialTheme.typography.titleSmall)
    }
}

/**
 * "You are set up" on Today: the first run's last screen. Four numbered steps
 * (account, rules, something to follow, arm), each done from what the engine
 * says now, so the card reads the same as every other device. Tapping a step
 * still to do opens it. Gone once everything is done or it is closed. Shown
 * only where the guide has been opened, so an existing install never gets it.
 */
@Composable
internal fun FinishSettingUpCard(prefs: Prefs, session: CoreSession?, onOpen: (SetupTarget) -> Unit) {
    val context = LocalContext.current
    var state by remember { mutableStateOf(prefs.firstRun) }
    var tick by remember { mutableIntStateOf(0) }
    val owner = LocalLifecycleOwner.current
    DisposableEffect(owner) {
        val obs = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_RESUME) { tick++; state = prefs.firstRun } }
        owner.lifecycle.addObserver(obs)
        onDispose { owner.lifecycle.removeObserver(obs) }
    }
    if (prefs.firstRunStored == null) return
    val connected = prefs.accounts.isNotEmpty()
    val allowed = remember(tick) { ignoresBatteryLimits(context) }
    var facts by remember { mutableStateOf<SetupFacts?>(null) }
    LaunchedEffect(session, tick, connected) {
        val base = SetupFacts(connected = connected, rules = null, channelsOn = 0, strategiesOn = 0, armed = false,
            needsKeepRunning = connected && prefs.engineMode == "phone" && !allowed)
        facts = if (session == null) base else {
            val settings = runCatching { session.client.settings() }.getOrNull()
            base.copy(
                rules = runCatching { session.client.rulebook().rules.size }.getOrNull(),
                channelsOn = settings?.signalChannels?.count { it.mode != "off" } ?: 0,
                strategiesOn = settings?.strategies?.count { it.enabled } ?: 0,
                armed = runCatching { session.client.state().engine.armed }.getOrDefault(false),
            )
        }
    }
    val f = facts ?: return
    val lines = SetupSteps.lines(f, state)
    if (!SetupSteps.shows(lines, state)) return
    WorkspaceCard {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(if (lines.count { it.done } == 0) "Get set up" else "You are set up", style = MaterialTheme.typography.titleMedium, modifier = Modifier.testTag("finish-setting-up"))
                Text("${lines.count { it.done }} of ${lines.size} done", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            TextButton(onClick = { state = state.dismiss(); prefs.firstRun = state }, modifier = Modifier.testTag("finish-dismiss")) { Text("Dismiss") }
        }
        val current = lines.indexOfFirst { !it.done }
        lines.forEachIndexed { i, line ->
            val scheme = MaterialTheme.colorScheme
            Row(
                Modifier.fillMaxWidth().clickable(enabled = !line.done) { onOpen(line.target) }.heightIn(min = MinTap).testTag("finish-${line.target.name.lowercase()}"),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                val ring = when { line.done -> scheme.primary; i == current -> scheme.primary; else -> scheme.outline }
                Box(
                    Modifier.padding(end = Space.m).size(26.dp).clip(androidx.compose.foundation.shape.CircleShape)
                        .background(if (line.done) scheme.primary else androidx.compose.ui.graphics.Color.Transparent)
                        .border(1.5.dp, ring, androidx.compose.foundation.shape.CircleShape),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(if (line.done) "✓" else "${i + 1}", style = MaterialTheme.typography.labelMedium,
                        color = when { line.done -> scheme.onPrimary; i == current -> scheme.primary; else -> scheme.onSurfaceVariant })
                }
                Column(Modifier.weight(1f)) {
                    Text(line.title, style = if (i == current) MaterialTheme.typography.titleSmall else MaterialTheme.typography.bodyMedium,
                        color = if (line.done) scheme.onSurfaceVariant else scheme.onSurface)
                    if (!line.done) line.detail?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant) }
                }
                if (!line.done) Text("›", style = MaterialTheme.typography.headlineSmall, color = scheme.primary)
            }
        }
    }
}

/**
 * The brand's big picture, from its own resources (`brand_picture_dark` and
 * `brand_picture_light`). A brand without one shows its name alone.
 */
@Composable
private fun BrandPicture() {
    val context = LocalContext.current
    val name = if (Palette.dark) "brand_picture_dark" else "brand_picture_light"
    val id = remember(name) { brandPicture(context, name) }
    if (id != 0) Image(painterResource(id), contentDescription = null, modifier = Modifier.size(112.dp))
}

@android.annotation.SuppressLint("DiscouragedApi")
private fun brandPicture(context: Context, name: String): Int = context.resources.getIdentifier(name, "drawable", context.packageName)
