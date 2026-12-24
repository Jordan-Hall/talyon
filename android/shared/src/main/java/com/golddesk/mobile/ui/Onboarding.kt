package com.golddesk.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.TradingAccount
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubRuntime

internal enum class Step(val label: String) { WELCOME(""), ACCOUNT("Your account"), MT5("MT5"), READY("Ready") }

internal fun previousOnboardingStep(step: Step, hasHub: Boolean): Step = when (step) {
    Step.MT5 -> if (hasHub) Step.ACCOUNT else Step.WELCOME
    Step.READY -> Step.MT5
    else -> Step.WELCOME
}

/**
 * First run, as three real steps: the brand account (for signals, and what
 * connecting to MT5 needs), the MT5 account the phone trades, and a last
 * screen that says plainly that nothing trades until the account is armed.
 * The brand account can be skipped; the MT5 account cannot, because without
 * it there is nothing to show.
 */
@Composable
fun OnboardingScreen(prefs: Prefs, session: CoreSession?, contentPadding: PaddingValues, onPaper: () -> Unit = {}, onFinished: () -> Unit) {
    val context = LocalContext.current
    val hub = remember { HubRuntime.session(context) }
    val auth = hub?.auth?.state?.collectAsState()?.value
    val signedIn = auth is HubAuthState.SignedIn
    var step by rememberSaveable { mutableStateOf(if (signedIn) Step.MT5 else Step.WELCOME) }
    var creating by rememberSaveable { mutableStateOf(true) }
    var connected by remember { mutableStateOf<TradingAccount?>(null) }
    var skipped by rememberSaveable { mutableStateOf(false) }
    val brand = BuildConfig.BRAND_NAME

    BackHandler(enabled = step == Step.ACCOUNT || step == Step.MT5) {
        step = previousOnboardingStep(step, hub != null)
    }

    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).padding(contentPadding)) {
        if (step != Step.WELCOME) {
            Row(
                Modifier.fillMaxWidth().padding(start = Space.s, end = Space.xl, top = Space.xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (step == Step.ACCOUNT || step == Step.MT5) {
                    IconButton(onClick = { step = previousOnboardingStep(step, hub != null) }, modifier = Modifier.size(40.dp)) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                    }
                }
                StepRail(step, skipped, Modifier.weight(1f).padding(start = if (step == Step.READY) Space.l else Space.xs, top = Space.s, bottom = Space.s))
            }
        }
        // Welcome: the brand at the top, clean feature card, buttons under thumb.
        val welcome = step == Step.WELCOME
        Column(
            Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = Space.xl),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            when (step) {
                Step.WELCOME -> {
                    Gap(20)
                    Text(brand, style = MaterialTheme.typography.displaySmall, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
                    Text(
                        if (hub != null) "$brand signals, traded directly on your MT5 account." else "Your MT5 account, charts and trades in one place.",
                        style = MaterialTheme.typography.headlineSmall,
                    )
                    Gap(4)
                    Surface(
                        shape = RoundedCornerShape(Radius.card),
                        color = MaterialTheme.colorScheme.surfaceContainerLow,
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.m)) {
                            if (hub != null) ReadyFact("▲", "Signals as they are called", "Each $brand call on your phone within a second, with its entry, stop and targets.")
                            ReadyFact("◆", "Stops and targets at your broker", "The ones you set are kept in MT5 itself, so they hold even with the phone off.")
                            ReadyFact("◯", "Nothing trades until you say", "It starts disarmed. Automatic trading runs only once you arm your account.")
                        }
                    }
                }
                Step.ACCOUNT -> {
                    Gap(4)
                    if (auth is HubAuthState.SignedIn) {
                        Surface(
                            shape = RoundedCornerShape(Radius.card),
                            color = ProfitGreen.copy(alpha = 0.10f),
                            border = BorderStroke(1.dp, ProfitGreen.copy(alpha = 0.40f)),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                                Text("✓ Signed in to $brand", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, color = ProfitGreen)
                                Text(auth.email, style = MaterialTheme.typography.bodyLarge)
                                Text("Continue below to connect your MT5 broker account.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    } else HubAuthForm(hub!!, brand = null, startCreating = creating) { skipped = false; step = Step.MT5 }
                }
                Step.MT5 -> {
                    Gap(4)
                    Text("Connect your MT5 account", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                    ConnectMt5Form(
                        prefs,
                        session,
                        onConnected = { connected = it; step = Step.READY },
                        onSignIn = if (hub != null) ({ step = Step.ACCOUNT }) else null,
                    )
                }
                Step.READY -> {
                    Spacer(Modifier.height(16.dp))
                    Text("✓ You're all set", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold, color = ProfitGreen)
                    connected?.let { a ->
                        Text(
                            if (a.mtLogin > 0) "${a.mtLogin} on ${a.mtServer}" else a.name,
                            style = MaterialTheme.typography.titleMedium,
                        )
                    }
                    Gap(4)
                    Surface(
                        shape = RoundedCornerShape(Radius.card),
                        color = MaterialTheme.colorScheme.surfaceContainerLow,
                        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.m)) {
                            ReadyFact("◯", "Account starts disarmed", "Charts, trades and signals all work. Nothing is placed or changed on its own.")
                            ReadyFact("●", "Arm when you're ready", "Toggle Auto from the Account page in the menu at any time.")
                            if (hub != null && !signedIn) ReadyFact("◇", "Signals need a $brand account", "Sign in anytime from $brand account in the menu.")
                        }
                    }
                }
            }
        }
        // The next step sits under the thumb. The MT5 step carries its own
        // Connect button at the end of the form, so it has no dock.
        if (step == Step.WELCOME || step == Step.READY || step == Step.ACCOUNT) Column(
            Modifier.fillMaxWidth().padding(horizontal = Space.xl, vertical = Space.l),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            when (step) {
                Step.WELCOME -> if (signedIn) {
                    PrimaryDock("Continue to MT5") { skipped = false; step = Step.MT5 }
                    TextButton(onClick = { step = Step.ACCOUNT }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("View signed-in account") }
                } else if (hub != null) {
                    PrimaryDock("Create a $brand account") { creating = true; step = Step.ACCOUNT }
                    OutlinedButton(onClick = { creating = false; step = Step.ACCOUNT }, shape = RoundedCornerShape(Radius.control),
                        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Sign in") }
                    TextButton(onClick = { skipped = true; step = Step.MT5 }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Just connect MT5") }
                    PaperStart(onPaper)
                } else {
                    PrimaryDock("Connect your MT5 account") { step = Step.MT5 }
                    PaperStart(onPaper)
                }
                Step.ACCOUNT -> if (signedIn) PrimaryDock("Continue to MT5") { skipped = false; step = Step.MT5 }
                    else TextButton(onClick = { skipped = true; step = Step.MT5 }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Skip for now") }
                Step.READY -> PrimaryDock("Open the chart", onFinished)
                Step.MT5 -> Unit
            }
        }
    }
}

/** The way in for someone with no broker yet. */
@Composable
internal fun PaperStart(onPaper: () -> Unit) {
    TextButton(onClick = onPaper, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap).testTag("start-paper")) { Text("Practise with pretend money") }
}

@Composable
private fun PrimaryDock(label: String, onClick: () -> Unit) {
    Button(onClick = onClick, shape = RoundedCornerShape(Radius.control), modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp)) {
        Text(label, style = MaterialTheme.typography.titleSmall)
    }
}

/** Where you are in the three steps: done ones carry a tick, so it never rests on colour. */
@Composable
private fun StepRail(current: Step, skippedAccount: Boolean, modifier: Modifier = Modifier) {
    val steps = listOf(Step.ACCOUNT, Step.MT5, Step.READY)
    val scheme = MaterialTheme.colorScheme
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        for (s in steps) {
            val skipped = s == Step.ACCOUNT && skippedAccount
            val done = s.ordinal < current.ordinal && !skipped
            val here = s == current
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                Box(
                    Modifier.fillMaxWidth().height(4.dp).clip(RoundedCornerShape(2.dp))
                        .background(if (done || here) scheme.primary else scheme.outline.copy(alpha = 0.5f)),
                )
                Text(
                    (if (done) "✓ " else "") + s.label + (if (skipped && s.ordinal < current.ordinal) ", skipped" else ""),
                    style = MaterialTheme.typography.labelMedium,
                    color = if (here) scheme.onSurface else scheme.onSurfaceVariant,
                    fontWeight = if (here) FontWeight.SemiBold else FontWeight.Normal,
                )
            }
        }
    }
}

@Composable
private fun ReadyFact(mark: String, title: String, detail: String) {
    Row(horizontalArrangement = Arrangement.spacedBy(Space.m), verticalAlignment = Alignment.Top, modifier = Modifier.padding(vertical = Space.xs)) {
        Box(Modifier.width(24.dp), contentAlignment = Alignment.Center) {
            Text(mark, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.primary)
        }
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Text(detail, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
