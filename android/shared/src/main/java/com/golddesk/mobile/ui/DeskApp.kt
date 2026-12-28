package com.golddesk.mobile.ui

import androidx.compose.material.icons.filled.Bolt
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import com.golddesk.mobile.data.BrandSymbols
import com.golddesk.mobile.BuildConfig

import android.Manifest
import android.content.pm.PackageManager
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.clickable
import androidx.compose.foundation.pager.rememberPagerState
import com.golddesk.mobile.data.DEFAULT_BOTTOM_TABS
import androidx.compose.material.icons.filled.AutoAwesome
import androidx.compose.material.icons.outlined.AutoAwesome as OutlinedAutoAwesome
import androidx.compose.material.icons.filled.BugReport
import androidx.compose.material.icons.filled.Close
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.Surface
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.foundation.layout.Row
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.IconButton
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.NavigationDrawerItem
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.rememberDrawerState
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.automirrored.filled.ShowChart
import androidx.compose.material.icons.filled.AccountBalance
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Memory
import androidx.compose.material.icons.filled.Notifications
import androidx.compose.material.icons.filled.DateRange
import androidx.compose.material.icons.filled.EditNote
import androidx.compose.material.icons.filled.Event
import androidx.compose.material.icons.filled.Groups
import androidx.compose.material.icons.filled.Person
import androidx.compose.material.icons.filled.SwapHoriz
import androidx.compose.material.icons.filled.SystemUpdate
import androidx.compose.material.icons.filled.AdminPanelSettings
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.filled.Videocam
import kotlinx.coroutines.flow.first
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.Button
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.TextButton
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarDefaults
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import com.golddesk.mobile.data.BridgeApi
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.DeskApi
import com.golddesk.mobile.data.DeskError
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.AppRelease
import com.golddesk.mobile.data.Updater
import com.golddesk.mobile.data.Reporter
import com.golddesk.mobile.data.Status
import com.golddesk.mobile.engine.EngineAlerts
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubRuntime
import com.golddesk.mobile.hub.HubWords
import com.golddesk.mobile.engine.EngineService
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.doubleOrNull
import kotlinx.coroutines.delay
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

private const val POLL_INTERVAL_MS = 3_000L

/** Must fit in 16 bits: FragmentActivity refuses anything larger. */
private const val NOTIFICATION_PERMISSION_REQUEST = 4_101

/** Pages with buttons that send, change or close an order. Nothing may float over them. */
internal fun hasOrderButtons(screen: Screen): Boolean = screen is Screen.Trade || screen == Screen.Positions || screen == Screen.Signals || screen == Screen.Paper

sealed interface Screen {
    data object Setup : Screen
    data object Onboarding : Screen
    /** The set-up guide; [second] is the short one for another account, [start] a step to open first. */
    data class FirstRun(val second: Boolean = false, val start: com.golddesk.mobile.data.FirstRunStep? = null) : Screen
    data object Dashboard : Screen
    /** Everything at a glance, and the way into every section. */
    data object Home : Screen
    data object Alerts : Screen
    data class Trade(val symbol: String) : Screen
    data object Chart : Screen
    data object Positions : Screen
    data object History : Screen
    data object Rules : Screen
    data object Strategies : Screen
    data object Logs : Screen
    data object Engine : Screen
    data object Settings : Screen
    data object Signals : Screen
    data object Calendar : Screen
    /** The brand's hub: sign-in, MT5 accounts, signals, pushes. */
    data object HubAccount : Screen
    data object HubAdmin : Screen
    data object HubMonitor : Screen
    data object HubSecurity : Screen
    // The brand's member sections, each shown only while its switch is on.
    /** The trade journal; [start] "log" opens Log a trade. */
    data class Journal(val start: String = "") : Screen
    /** Live calls; [open] is a call to show first (a tapped reminder). */
    data class LiveCalls(val open: Long? = null) : Screen
    /** Hubs and events; [open] is an event to show first. */
    data class Events(val open: Long? = null) : Screen
    /** Meet the traders; [open] is a trader to show first. */
    data class Traders(val open: Long? = null) : Screen
    /** Mobile Pine Script v4/v5/v6 Studio & dual-mode backtester. */
    data class PineStudio(
        val source: String = "",
        val prompt: String = "",
        val editingId: String? = null,
        val inputsJson: String = "{}",
    ) : Screen
    /** Pine Script & Strategy Marketplace. */
    data object Marketplace : Screen
    /** Live Quotes & Broker Symbol Watchlist. */
    data object Markets : Screen
    /** Unified Risk-First Training Platform (Step 0, 9 Tracks, Audio, Quizzes, Risk Calc, Coach). */
    data object Training : Screen
    /** AI Trading, Scalping, Ask-AI & Discipline Desk (per-market 7-TF models + structure exits). */
    data object AiDesk : Screen
    /** Hub-Backed Multi-Account Paper Practice Desk (PropGuard simulation, decoupled from MT5 demo expiry). */
    data object Paper : Screen
}

/** Room kept under a page for the floating assistant button: the small button (40) and Scaffold's gap above the tabs (16). */

private data class Tab(val screen: Screen, val label: String, val icon: androidx.compose.ui.graphics.vector.ImageVector)

/**
 * Every screen that may sit on the bottom bar, by its stored key. The keys are
 * what `Prefs.bottomTabs` persists, so they must stay stable: renaming one
 * silently drops that tab off an existing install's bar.
 */
private val TAB_CHOICES: Map<String, Tab> = linkedMapOf(
    "home" to Tab(Screen.Home, "Home", Icons.Filled.Home),
    "quotes" to Tab(Screen.Markets, "Markets", Icons.AutoMirrored.Filled.List),
    "signals" to Tab(Screen.Signals, "Signals", Icons.Filled.Notifications),
    "chart" to Tab(Screen.Chart, "Chart", Icons.AutoMirrored.Filled.ShowChart),
    "trades" to Tab(Screen.Positions, "Trades", Icons.AutoMirrored.Filled.List),
    "history" to Tab(Screen.History, "History", Icons.Filled.History),
    "strategies" to Tab(Screen.Strategies, "Strategies", Icons.Filled.Bolt),
)

/**
 * Whether this pager page is the one on screen. The pager keeps pages it is
 * not showing alive, and something a page draws over itself (the chart's
 * "move this line" bar) must not follow you onto another tab.
 */
val LocalPageShown = compositionLocalOf { true }

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun DeskApp(activity: FragmentActivity) {
    val context = LocalContext.current
    val prefs = remember { Prefs(context) }
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }

    // Nothing opens until the risk disclaimer is accepted (again when its version moves).
    var disclaimerOk by remember { mutableStateOf(RiskDisclaimer.accepted(prefs.disclaimerAccepted)) }
    if (!disclaimerOk) {
        RiskDisclaimerGate(BuildConfig.BRAND_NAME) {
            prefs.disclaimerAccepted = RiskDisclaimer.VERSION
            disclaimerOk = true
        }
        return
    }

    // First run shows Get started once; after that the app opens on Home (or
    // on the chart, for anyone who took Home off the bar), already pointed at
    // the desk this build was made for.
    val opening: Screen = remember { if ("home" in prefs.bottomTabs) Screen.Home else Screen.Chart }
    var screen: Screen by remember {
        mutableStateOf(
            // Someone already practising on a paper account is past the welcome.
            if (PaperInUse.read(context) != com.golddesk.mobile.data.AccountInUse.MT5) opening
            else if (prefs.firstRunOpensOnLaunch) Screen.FirstRun()
            else if (prefs.onboarded && prefs.isCoreConfigured) opening
            else if (prefs.firstRun.dismissed) opening
            else if (prefs.isConfigured && !prefs.isCoreConfigured) Screen.Dashboard
            else Screen.Onboarding
        )
    }
    var status by remember { mutableStateOf<Status?>(null) }
    var connectionError by remember { mutableStateOf<String?>(null) }
    var apiVersion by remember { mutableIntStateOf(0) }
    // A waiting build belongs in the main menu, not buried in Engine: it is
    // the one setting-ish thing you act on rather than configure.
    val updater = remember { Updater(context) }
    var appRelease by remember { mutableStateOf<AppRelease?>(updater.cachedOffer()) }
    var appUpdating by remember { mutableStateOf(false) }
    var dismissedUpdateStamp by remember { mutableStateOf(0L) }
    val installAbortedCount by com.golddesk.mobile.data.UpdateInstallEvents.aborted.collectAsState()

    // Every error the user is shown is also sent to the engine, so problems on
    // the phone are visible from the desk without asking for the phone.
    val reporter = remember { Reporter(context.applicationContext) }
    val haptic = rememberHaptic()
    LaunchedEffect(Unit) { Haptics.enabled = prefs.haptics }
    fun show(message: String) { scope.launch { snackbar.showSnackbar(message) } }
    // A message is an outcome: felt as done, or (from report) as refused.
    fun notify(message: String) { haptic(Haptic.Confirm); show(message) }
    LaunchedEffect(installAbortedCount) {
        if (installAbortedCount > 0L) {
            dismissedUpdateStamp = 0L
            if (appRelease == null) appRelease = updater.cachedOffer()
            notify("Update not installed yet. Tap Update to confirm.")
        }
    }

    fun report(throwable: Throwable) {
        // Leaving a screen cancels whatever it had in flight. That is the app
        // working, not a fault, and the coroutine machinery's own wording
        // ("The coroutine scope left the composition") means nothing to anyone
        // holding a live trade. Swallow it.
        if (throwable is CancellationException) return
        // The phone's embedded engine briefly restarts on a fresh loopback port
        // during updates or reconnects; recover quietly instead of logging raw
        // "Failed to connect to /127.0.0.1:<port>" as a red error.
        if (Reporter.isTransientLoopbackFailure(throwable)) return
        val message = when (throwable) {
            is DeskError -> throwable.detail
            is CoreError -> if (throwable.error == "close_incomplete") throwable.detail else "${throwable.error}: ${throwable.detail}"
            else -> throwable.message ?: throwable::class.simpleName ?: "request failed"
        }
        haptic(Haptic.Reject)
        show(message)
        reporter.error(message, throwable)
    }

    val api: DeskApi? = remember(apiVersion) { if (prefs.isConfigured) DeskApi(prefs.baseUrl, prefs.token) else null }
    val bridge: BridgeApi? = remember(apiVersion) { if (prefs.isBridgeConfigured) BridgeApi(prefs.bridgeUrl, prefs.bridgeToken) else null }
    var livePrices by remember { mutableStateOf<Map<String, Pair<Double, Double>>>(emptyMap()) }

    // The engine: on this phone (loopback port from the service) or remote.
    val phoneEngine by EngineService.phoneEngine.collectAsState()
    val coreSession: CoreSession? = remember(apiVersion, phoneEngine.running, phoneEngine.port, phoneEngine.key, prefs.engineMode) {
        // With several accounts running, only the chosen account's own engine is ever put on
        // screen: after a switch there is no session until the service points at that engine.
        val engineOnScreen = phoneEngine.running && com.golddesk.mobile.engine.SeveralAccounts.screenMatches(phoneEngine.key, prefs.connection)
        com.golddesk.mobile.data.sessionEndpoint(prefs.engineMode, prefs.coreUrl, prefs.coreToken, engineOnScreen, phoneEngine.url, phoneEngine.token)
            ?.let { CoreSession(CoreClient(it.url, it.token, prefs.connection, byHandFor = com.golddesk.mobile.data.AccountInUse.MT5), scope, ::notify) }
    }
    DisposableEffect(coreSession) {
        coreSession?.start()
        reporter.attach(coreSession?.client)
        onDispose { coreSession?.stop() }
    }
    // The account in use: MT5, or one paper account with a session of its own. An order goes to the session it was
    // drawn on and to no other; AccountInUse checks it again as it leaves.
    var inUse by remember { mutableStateOf(PaperInUse.read(context).also { com.golddesk.mobile.data.AccountInUse.switchTo(it) }) }
    val onPaper = inUse != com.golddesk.mobile.data.AccountInUse.MT5
    DisposableEffect(coreSession) {
        PaperDesks.mt5 = coreSession
        PaperDesks.mt5Account = { prefs.activeAccount?.storageKey ?: if (coreSession != null) "desk" else null }
        onDispose { PaperDesks.mt5 = null }
    }
    // Home-screen widgets in real time while the app runs: every state change and quote tick goes
    // through the widgets' throttle (a widget is drawn only when what it shows changed, at most
    // every 2.5 s). The 15-minute refresh stays scheduled as the fallback.
    LaunchedEffect(coreSession) {
        val session = coreSession ?: return@LaunchedEffect
        try {
            androidx.compose.runtime.snapshotFlow { Triple(session.state, session.connected, session.quotes.values.toList()) }
                .collect { (state, connected, ticks) ->
                    if (state != null) kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Default) {
                        runCatching { com.golddesk.mobile.widget.WidgetLive.push(context, state, connected, ticks) }
                    }
                }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            android.util.Log.w("DeskApp", "WidgetLive push loop failed: ${e.message}")
        } finally {
            // The app closed or changed session: the widgets stop looking live and say when they were updated.
            runCatching { com.golddesk.mobile.widget.WidgetLive.stopped(context) }
        }
    }
    LaunchedEffect(coreSession?.state) {
        val session = coreSession ?: return@LaunchedEffect
        if (session.connected) runCatching { com.golddesk.mobile.widget.WidgetData.refreshExtras(context, session.client) }
    }
    LaunchedEffect(prefs.isCoreConfigured) { if (prefs.isCoreConfigured) runCatching { com.golddesk.mobile.widget.WidgetRefreshWorker.schedule(context) } }
    // On-device model files: keep the daily background check scheduled, and check once on the first start of a new version.
    LaunchedEffect(Unit) { runCatching { com.golddesk.mobile.models.ModelSync.onAppStart(context) } }
    // The brand's hub, when an address is set. Null leaves the app exactly as it was.
    val hubChanges by HubRuntime.changes.collectAsState()
    val hub = remember(hubChanges) { HubRuntime.session(context) }
    val hubAuthState = hub?.auth?.state?.collectAsState()?.value
    val hubSignedIn = hubAuthState is HubAuthState.SignedIn
    LaunchedEffect(hubSignedIn) {
        if (hubSignedIn) reporter.flushToHub()
    }
    LaunchedEffect(hubAuthState) {
        if (hubAuthState is HubAuthState.Ended) {
            notify("${BuildConfig.BRAND_NAME} session ended — open Account to sign back in")
        }
    }
    WatchBrandMarkets(coreSession, phoneHosted = prefs.engineMode == "phone", onRestart = { EngineService.start(context, reconnect = true) }, onError = ::report)
    // Starting a service does not request notification permission. Release alerts
    // ask only when explicitly enabled in their settings.
    fun ensureNotificationDelivery() {
        // On Android 13+, request POST_NOTIFICATIONS once so waiting-signal
        // and trade alerts actually appear in the OS notification shade.
        if (android.os.Build.VERSION.SDK_INT >= 33 &&
            !androidx.core.app.NotificationManagerCompat.from(context).areNotificationsEnabled() &&
            !prefs.signalNotificationPermissionAsked) {
            prefs.signalNotificationPermissionAsked = true
            (activity as? com.golddesk.mobile.MainActivity)?.requestNotificationPermission {}
        }
        val pm = context.getSystemService(PowerManager::class.java)
        if (!pm.isIgnoringBatteryOptimizations(context.packageName)) {
            runCatching { context.startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${context.packageName}"))) }
        }
    }

    LaunchedEffect(prefs.engineMode, prefs.notifyTrades, prefs.newsReleaseAlertsEnabled, prefs.coreUrl, hubSignedIn, apiVersion, screen is Screen.Onboarding, screen is Screen.FirstRun) {
        // Not during first run: Android's permission prompts would land on
        // the welcome screen before anyone knows what the app is for.
        // The guide connects an account and needs its engine, so it does not wait.
        if (screen is Screen.Onboarding) return@LaunchedEffect
        // Host the engine on the phone, or — when it runs elsewhere — keep a
        // background watch on it so fills and closes still reach the phone.
        // Signed in to the brand's hub, the same service keeps its stream open.
        val wantService = (prefs.engineMode == "phone" && prefs.isCoreConfigured) ||
            ((prefs.notifyTrades || prefs.newsReleaseAlertsEnabled) && prefs.coreUrl.isNotBlank()) || hubSignedIn
        if (wantService && (!phoneEngine.running || hubSignedIn)) {
            // A background watch is useless if the OS blocks its notifications
            // or kills it; ask for what it needs the first time we want it.
            // The guide asks about staying awake itself, in its own words.
            if (screen !is Screen.FirstRun) ensureNotificationDelivery()
            EngineService.start(context)
        }
    }
    // A signal must reach you while the app is open, not only through the
    // background service (which Android can kill, and which the phone-hosted
    // engine does not run). The live session already sees the event; here it
    // becomes the real notification with its Place / No thanks buttons. Posting
    // the same signal id twice just updates the one notification, so this and
    // the service never double up.
    val alerts = remember(context) { EngineAlerts(context.applicationContext).also { it.ensureChannels() } }
    // Whether the app is actually in front decides how a signal shows: open, it
    // is a popup or a quiet banner as you have set; not open, the phone
    // notification with its buttons.
    val lifecycleOwner = LocalLifecycleOwner.current
    var appForeground by remember { mutableStateOf(true) }
    DisposableEffect(lifecycleOwner) {
        val obs = LifecycleEventObserver { _, e ->
            when (e) {
                Lifecycle.Event.ON_RESUME -> { appForeground = true; com.golddesk.mobile.hub.HubRuntime.active()?.wakeStream(false) }
                Lifecycle.Event.ON_PAUSE -> appForeground = false
                else -> {}
            }
        }
        lifecycleOwner.lifecycle.addObserver(obs)
        onDispose { lifecycleOwner.lifecycle.removeObserver(obs) }
    }
    // The member sections the brand has switched on (journal, live calls,
    // hubs and events, traders): read when signed in and each time the app
    // comes to the front, so an owner's change shows without a restart.
    var hubMe by remember(hub, hubSignedIn) { mutableStateOf<com.golddesk.mobile.hub.HubMe?>(null) }
    // The staff tools this member may open, so an owner reaches Brand admin
    // (clients, users, channels) straight from the menu.
    var hubAdmin by remember(hub, hubSignedIn) { mutableStateOf<List<com.golddesk.mobile.hub.AdminSection>>(emptyList()) }
    LaunchedEffect(hub, hubSignedIn, appForeground, hubChanges, HubRuntime.passwordChangeDue.collectAsState().value) {
        val h = hub ?: return@LaunchedEffect
        if (!hubSignedIn || !appForeground) return@LaunchedEffect
        runCatching { h.client.meWithBrand() }.onSuccess { hubMe = it; HubRuntime.passwordChangeDue.value = it.user.mustChangePassword }
        if (HubRuntime.passwordChangeDue.value) { hubAdmin = emptyList(); return@LaunchedEffect }
        runCatching { h.client.capabilities() }.onSuccess { hubAdmin = com.golddesk.mobile.hub.AdminSection.visible(it.capabilities) }
    }
    val sections = Sections.of(hubMe)
    // History holds the closed trades and the member's journal on them, in one screen. The journal is there
    // while signed in and offered; a Journal link opens History at the page it named ("log", "balances", "sharing").
    var historyStart by remember { mutableStateOf("") }
    val historyApi = remember(hub) { hub?.let { com.golddesk.mobile.hub.Community(it.client) } }
    val historyJournal = remember(hub, historyApi, hubSignedIn, sections.journal, sections.traders) {
        if (hub != null && historyApi != null && hubSignedIn && sections.journal) HistoryJournal(hub, historyApi, sections.traders) else null
    }
    val historySignIn: (() -> Unit)? = if (hub != null && !hubSignedIn) ({ screen = Screen.HubAccount }) else null
    val passwordChangeDue by HubRuntime.passwordChangeDue.collectAsState()
    // A tapped live-call reminder opens that call.
    LaunchedEffect(Unit) {
        AppLinks.liveCall.collect { id -> if (id != null) { screen = Screen.LiveCalls(id); AppLinks.liveCall.value = null } }
    }
    LaunchedEffect(Unit) {
        AppLinks.event.collect { id -> if (id != null) { screen = Screen.Events(id); AppLinks.event.value = null } }
    }
    // A tapped signal result opens Signals (which reads AppLinks.signal itself).
    LaunchedEffect(Unit) {
        AppLinks.signal.collect { id -> if (id != null) screen = Screen.Signals }
    }
    LaunchedEffect(Unit) {
        AppLinks.screen.collect { name ->
            when (name) { "today" -> screen = Screen.Home; "engine" -> screen = Screen.Engine; "settings" -> screen = Screen.Settings; "trades" -> screen = Screen.Positions; "rules" -> screen = Screen.Rules; "chart" -> screen = Screen.Chart; "strategies" -> screen = Screen.Strategies }
            if (name != null) AppLinks.screen.value = null
        }
    }
    // A tapped price alert opens the chart at its market.
    LaunchedEffect(coreSession) {
        AppLinks.chartSymbol.collect { symbol ->
            if (symbol != null) {
                // This account's spelling of the alert's market (XAUUSDm for XAUUSD).
                val names = coreSession?.state?.specs?.keys.orEmpty()
                prefs.chartSymbol = names.firstOrNull { com.golddesk.mobile.data.PriceAlertWords.sameMarket(it, symbol) } ?: symbol
                screen = Screen.Chart; AppLinks.chartSymbol.value = null
            }
        }
    }
    // A notification's Close or Breakeven button: the app's one confirmation for that trade. Nothing was sent from the notification.
    val noticeAction by AppLinks.tradeAction.collectAsState()
    noticeAction?.let { req ->
        val noticeSession = coreSession
        val noticeState = noticeSession?.state
        if (noticeSession != null && noticeState != null) {
            val position = noticeState.positions.firstOrNull { it.ticket == req.ticket }
            // Several accounts at once: raised for another account, so never matched against this one's trades.
            if (!com.golddesk.mobile.engine.SeveralAccounts.mayAct(req.engineKey, phoneEngine.key)) AlertDialog(
                onDismissRequest = { AppLinks.tradeAction.value = null },
                title = { Text("Another account") },
                text = { Text(com.golddesk.mobile.engine.SeveralAccounts.OTHER_ACCOUNT) },
                confirmButton = { TextButton({ AppLinks.tradeAction.value = null }) { Text("OK") } },
            ) else if (position == null) AlertDialog(
                onDismissRequest = { AppLinks.tradeAction.value = null },
                title = { Text("Already closed") },
                text = { Text(com.golddesk.mobile.engine.TradeActionIntent.closedWords(req)) },
                confirmButton = { TextButton({ AppLinks.tradeAction.value = null }) { Text("OK") } },
            ) else TradeActionSheet(noticeSession, com.golddesk.mobile.data.MobileAccount.from(noticeState), com.golddesk.mobile.data.ManagedTrade.from(position), req.action,
                onDismiss = { AppLinks.tradeAction.value = null }, onInfo = ::notify,
                confirmLabel = com.golddesk.mobile.engine.TradeActionIntent.confirmLabel(req.action))
        }
    }
    // Closed trades into the hub journal once the app starts, in the
    // background: the broker's history is slow and nothing waits for it.
    LaunchedEffect(coreSession, hubSignedIn, sections.journal) {
        val s = coreSession ?: return@LaunchedEffect
        if (!hubSignedIn || !sections.journal) return@LaunchedEffect
        val login = androidx.compose.runtime.snapshotFlow { s.state?.login ?: 0L }.first { it > 0 }
        com.golddesk.mobile.hub.JournalSyncer.onStart(context, s.client, login)
    }
    // In front, a hub signal is a banner like a desk one; behind, the service posts it.
    LaunchedEffect(hub, appForeground) { hub?.foreground = appForeground; com.golddesk.mobile.engine.AppVisibility.foreground = appForeground }
    LaunchedEffect(hub) {
        hub?.arrivals?.collect { s -> haptic(Haptic.Signal); show("${com.golddesk.mobile.engine.TradeWords.shortChannel(s.channel).ifBlank { "New signal" }}: ${HubWords.signal(s).first}") }
    }
    var signalPopup by remember { mutableStateOf<SignalOffer?>(null) }
    LaunchedEffect(coreSession) {
        val s = coreSession ?: return@LaunchedEffect
        // Reconcile any already-pending signals on connect so nothing queued
        // before the stream attached is ever left without an OS notification.
        launch { runCatching { alerts.syncPending(s.client) } }
        s.signals.collect { ev ->
            fun f(k: String) = ev.data[k]?.jsonPrimitive?.content.orEmpty()
            when (ev.type) {
                "signal_queued" -> {
                    val offer = SignalOffer(f("id"), f("channel"), f("summary"), ev.data["risk_cash"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                        title = f("title"), opposite = (ev.data["opposite"] as? kotlinx.serialization.json.JsonArray)?.size ?: 0,
                        currency = s.state?.currency.orEmpty())
                    // Always post an actionable OS notification (deduped by
                    // signal ID across service, app, and pending-sync) so
                    // pending trades never sit in the app without one.
                    alerts.signalWaitingIfNew(offer.id, offer.channel, offer.summary, offer.risk, headline = offer.title, opposite = offer.opposite)
                    if (appForeground) {
                        // Open app: also obey the in-app style (popup or discreet banner).
                        haptic(Haptic.Signal)
                        if (prefs.signalAlertStyle == "popup") signalPopup = offer
                        else {
                            val ch = com.golddesk.mobile.engine.TradeWords.shortChannel(offer.channel).ifBlank { offer.channel.trim() }
                            val head = offer.title.ifBlank { "New signal" }
                            val prefix = if (ch.isNotBlank()) "$ch · $head" else head
                            show("$prefix: ${offer.summary}")
                        }
                    }
                }
                "signal_withdrawn", "signal_placed", "signal_sent" -> {
                    val id = f("id")
                    alerts.cancelSignal(id)
                    if (signalPopup?.id == id) signalPopup = null
                }
            }
        }
    }
    signalPopup?.let { offer ->
        SignalOfferDialog(
            offer = offer, account = if (onPaper) prefs.activeAccount?.name ?: "your MT5 account" else null,
            onDismiss = { signalPopup = null },
            onApprove = {
                val s = coreSession
                signalPopup = null
                alerts.cancelSignal(offer.id)
                // In the engine's words ("Gold buy placed", or "... sent,
                // awaiting broker"); never its raw error text.
                if (s != null) scope.launch {
                    runCatching { s.client.approveSignal(offer.id) }
                        .onSuccess { notify(com.golddesk.mobile.engine.TradeWords.approved(it).first) }
                        .onFailure { e -> if (e !is CancellationException) com.golddesk.mobile.engine.TradeWords.approveFailed(e).let { (t, b) -> notify("$t. $b") } }
                }
            },
            onReject = {
                val s = coreSession
                signalPopup = null
                alerts.cancelSignal(offer.id)
                if (s != null) scope.launch { runCatching { s.client.rejectSignal(offer.id) }.onFailure { notify("Reject failed: ${it.message}") } }
            },
        )
    }

    fun startPhoneEngine() {
        ensureNotificationDelivery()
        EngineService.start(context)
    }

    // Ask the engine whether it is serving a newer build, so the main menu
    // can offer it. Re-checked when the connection changes, whenever the app
    // comes back to the front, and every 15 minutes while it is open: a build
    // published while the phone stayed connected was never offered (26 Sep).
    LaunchedEffect(coreSession, apiVersion, appForeground) {
        while (appForeground) {
            appRelease = com.golddesk.mobile.data.updateSource(context, coreSession?.client)
                ?.let { s -> runCatching { updater.check(s) }.getOrElse { updater.cachedOffer() } }
                ?: updater.cachedOffer()
            // A newer build is fetched in the background on Wi-Fi, so the install is instant when chosen.
            if (prefs.autoUpdateCheck) {
                runCatching {
                    com.golddesk.mobile.data.UpdateWorker.schedule(context)
                    if (appRelease != null) com.golddesk.mobile.data.UpdateWorker.enqueue(context)
                }
            }
            delay(15 * 60_000L)
        }
    }
    LaunchedEffect(api, screen is Screen.Onboarding || screen is Screen.FirstRun) {
        val client = api ?: return@LaunchedEffect
        if (screen is Screen.Onboarding || screen is Screen.FirstRun) return@LaunchedEffect
        while (true) {
            runCatching { client.status() }
                .onSuccess { status = it; connectionError = null }
                .onFailure { throwable -> connectionError = when (throwable) { is DeskError -> throwable.detail; else -> throwable.message ?: "cannot reach desk" } }
            com.golddesk.mobile.engine.visibleDelay(POLL_INTERVAL_MS)
        }
    }

    LaunchedEffect(bridge) {
        val client = bridge ?: return@LaunchedEffect
        while (true) {
            runCatching {
                client.stream().collect { event ->
                    when (event.type) {
                        "quote" -> {
                            val symbol = event.symbol; val bid = event.bid; val ask = event.ask
                            if (symbol != null && bid != null && ask != null) livePrices = livePrices + (symbol to (bid to ask))
                        }
                        "alert" -> snackbar.showSnackbar("${event.symbol} ${event.condition} ${event.level} — now ${event.price}")
                    }
                }
            }
            delay(POLL_INTERVAL_MS)
        }
    }

    fun confirmed(title: String, subtitle: String, action: () -> Unit) {
        val manager = BiometricManager.from(activity)
        val allowed = BiometricManager.Authenticators.BIOMETRIC_WEAK or BiometricManager.Authenticators.DEVICE_CREDENTIAL
        if (manager.canAuthenticate(allowed) != BiometricManager.BIOMETRIC_SUCCESS) { action(); return }
        val prompt = BiometricPrompt(activity, ContextCompat.getMainExecutor(activity), object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) { action() }
        })
        prompt.authenticate(BiometricPrompt.PromptInfo.Builder().setTitle(title).setSubtitle(subtitle).setAllowedAuthenticators(allowed).build())
    }

    // Three things you do all day live on the bottom bar; everything else is
    // one swipe away in the drawer, and each screen puts its own actions in
    // the top bar (the chart's menus are its own, so it draws no top bar here).
    // Which three (or four) live on the bar is the owner's choice; everything
    // not chosen is still one swipe away in the drawer. Built from the pref so
    // every index below -- the pager, `go`, the back handler -- reads the same
    // list. Getting that wrong is what once left History unreachable.
    var tabKeys by remember { mutableStateOf(prefs.bottomTabs) }
    var showTabChooser by remember { mutableStateOf(false) }
    // The one Accounts sheet, and the page of it that is open; null is closed.
    var accountsAt by remember { mutableStateOf<AccountsPage?>(null) }
    var paperName by remember { mutableStateOf("Paper") }
    val paperSession: CoreSession? = remember(inUse, hub, hubSignedIn) {
        if (!onPaper) null else PaperDesks.of(context, hub, hubSignedIn, inUse, PaperInUse.name(context))?.let { CoreSession(CoreClient("http://paper.invalid", desk = it), scope, ::notify) }
    }
    DisposableEffect(paperSession) { paperSession?.start(); onDispose { paperSession?.stop() } }
    // What the chart, Trades, History, Markets and the ticket work on. A paper account that can't be reached is never swapped for MT5.
    val trading: CoreSession? = if (onPaper) paperSession else coreSession
    /** False, and nothing changed, while an order is still on its way. */
    fun useAccount(key: String, name: String = ""): Boolean {
        val before = inUse
        if (!PaperInUse.use(context, key, name)) { notify(PaperInUse.WAIT); return false }
        inUse = key
        val mt5 = prefs.activeAccount?.name ?: "Your MT5 account"
        if (key != before) notify(if (key == com.golddesk.mobile.data.AccountInUse.MT5) "You are using $mt5 now."
            else "You are using $name now, a paper account." + if (coreSession?.state?.engine?.armed == true) " $mt5 stays armed: signals and strategies still trade it." else "")
        return true
    }
    val tabs = remember(tabKeys) {
        tabKeys.mapNotNull { TAB_CHOICES[it] }.ifEmpty { DEFAULT_BOTTOM_TABS.mapNotNull { k -> TAB_CHOICES[k] } }
    }
    val drawerState = rememberDrawerState(DrawerValue.Closed)
    val pager = rememberPagerState(initialPage = tabs.indexOfFirst { it.screen == screen }.coerceAtLeast(0)) { tabs.size }
    // Removing a tab can leave the pager on a page that no longer exists, and
    // it can leave `screen` on something the bar no longer shows. Put both back
    // inside the list rather than waiting for a crash or a blank page.
    LaunchedEffect(tabs) {
        if (tabs.isEmpty()) return@LaunchedEffect
        val wanted = tabs.indexOfFirst { it.screen == screen }
        when {
            wanted >= 0 -> if (pager.currentPage != wanted) pager.scrollToPage(wanted)
            pager.currentPage >= tabs.size -> { pager.scrollToPage(tabs.lastIndex); screen = tabs.last().screen }
        }
    }
    fun openDrawer() { scope.launch { drawerState.open() } }
    fun closeDrawer() { scope.launch { drawerState.close() } }
    fun go(s: Screen) {
        if (s is Screen.Journal) { historyStart = s.start; go(Screen.History); return }
        if (s is Screen.Setup) { go(Screen.Engine); return }
        screen = s
        tabs.indexOfFirst { it.screen == s }.takeIf { it >= 0 }?.let { scope.launch { pager.scrollToPage(it) } }
        closeDrawer()
    }
    // The assistant (T8): one floating button on every main screen while the engine can read requests (the chart keeps
    // its own toolbar button). It reads through the engine reader only; the screens it does not run itself are opened here.
    val assistantSupported = rememberAssistantSupported(coreSession)
    var assistantOpen by remember { mutableStateOf(false) }
    // Words the phone's own assistant handed over: the sheet reads and runs them like typed words, and asks before any order.
    var assistantAsk by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(coreSession) {
        val session = coreSession ?: return@LaunchedEffect
        com.golddesk.mobile.hub.HubRuntime.session(context)?.let { hub ->
            hub.refreshPinned()
            hub.syncPinnedRulesTo(session.client)
        }
        AppLinks.assistant.collect { words ->
            if (words != null) { assistantAsk = words; screen = Screen.Home; assistantOpen = true; AppLinks.assistant.value = null }
        }
    }
    val assistantNav = AssistantNav(
        positions = { go(Screen.Positions) }, history = { go(Screen.History) },
        // No market said: the one on the chart.
        alert = { AssistantBus.alert = if (it.symbol == null) it.copy(symbol = prefs.chartSymbol) else it; go(Screen.Alerts) },
        rule = { AssistantBus.rule = it; go(Screen.Rules) },
        strategy = { AssistantBus.strategy = it; go(Screen.Strategies) },
        pine = { screen = Screen.PineStudio(prompt = it) },
    )
    // From any page the chart's own actions are handed to the chart, which runs them once it is on screen. An order is
    // never sent by words alone: it goes to the one-tap bar in the sheet, or opens the ticket on the chart.
    val pageAssistant = AssistantHost(
        assistantNav,
        onChart = { a, w -> AssistantBus.chart = AssistantChartJob.Act(a, w); go(Screen.Chart); null },
        onTicket = { sym, pf -> AssistantBus.chart = AssistantChartJob.Ticket(sym, pf); go(Screen.Chart) },
    )
    // swiping the pager is what changed the page, so the selected tab follows it
    LaunchedEffect(pager.currentPage, tabs) {
        val target = tabs.getOrNull(pager.currentPage) ?: return@LaunchedEffect
        if (screen in tabs.map { it.screen }) screen = target.screen
    }
    fun installUpdate() {
        val r = appRelease ?: return
        val source = com.golddesk.mobile.data.updateSource(context, coreSession?.client)
        if (source != null && !appUpdating) {
            appUpdating = true
            scope.launch {
                updater.downloadAndInstall(source, r)
                    .onSuccess { notify("Installing. The app closes and reopens on the new build; Android may ask you to confirm.") }
                    .onFailure { e -> report(e) }
                appUpdating = false
            }
        }
    }
    // The one menu, "More on this page" and the search all open pages here.
    fun openPage(p: AppPage) {
        closeDrawer()
        when (p.act) {
            MenuAct.ACCOUNTS -> accountsAt = AccountsPage.All
            MenuAct.ADD_MT5 -> accountsAt = AccountsPage.Mt5
            MenuAct.ADD_PAPER -> accountsAt = AccountsPage.Form(PaperForm())
            MenuAct.TABS -> showTabChooser = true
            MenuAct.UPDATE -> installUpdate()
            null -> p.screen?.let { PageStart.ask(it, p.part); go(it) }
        }
    }
    // One setting: its page, with the setting brought into view and outlined there.
    fun openSetting(s: Setting) { SettingAsked.ask(s); openPage(s.page) }
    LaunchedEffect(SettingAsked.want) { SettingAsked.want?.let { delay(SettingAsked.GIVE_UP_MS); SettingAsked.done(it) } }
    fun openMarket(symbol: String) { ChartRequest.symbol = symbol; go(Screen.Chart) }
    // A page inside a screen, asked for from the menu, is dropped once you are somewhere else.
    LaunchedEffect(screen) { PageStart.leave(screen) }
    val menuFor = MenuFor(
        engine = coreSession != null, hub = hub != null, signedIn = hubSignedIn, sections = sections,
        // Nothing of the brand's opens until a one-time password has been replaced.
        admin = if (hubSignedIn && !passwordChangeDue) hubAdmin else emptyList(),
        desk = !BuildConfig.BRAND_CUSTOMER_APP && api != null,
        paper = onPaper,
    )
    val openFound by androidx.compose.runtime.rememberUpdatedState<(Found) -> Unit> { f ->
        when (f) { is Found.OneSetting -> openSetting(f.setting); is Found.Page -> { SettingAsked.ask(null); openPage(f.page) }; is Found.Market -> openMarket(f.symbol) }
    }
    val settingsDoor = remember(menuFor) { SettingsDoor(menuFor) { openFound(it) } }
    val menuMarkets = rememberMarkets(trading)
    val searchMarkets = remember(menuMarkets, trading?.state?.specs?.keys) {
        (menuMarkets.symbols + trading?.state?.specs?.keys.orEmpty()).distinct().filter { menuMarkets.allows(it) }.map { it to marketName(menuMarkets.label(it)) }
    }
    // A page opened from Settings goes back to Settings, as the phone's own settings do.
    var before by remember { mutableStateOf(screen) }
    var fromSettings by remember { mutableStateOf(false) }
    LaunchedEffect(screen) {
        fromSettings = screen != Screen.Settings && screen !in tabs.map { it.screen } && before == Screen.Settings
        before = screen
    }
    BackHandler(enabled = drawerState.isOpen) { closeDrawer() }
    BackHandler(enabled = !drawerState.isOpen && screen !in tabs.map { it.screen } && screen !is Screen.Onboarding && screen !is Screen.FirstRun) {
        screen = if (fromSettings) Screen.Settings else tabs.getOrNull(pager.currentPage)?.screen ?: tabs.firstOrNull()?.screen ?: opening
    }
    val engineState = coreSession?.state?.engine
    val chipBrokerError = if (engineState?.transportUp == true) null else (engineState?.brokerError ?: coreSession?.brokerMessage)
    val accountChip = AccountWords.chip(prefs.activeAccount?.name, coreSession != null, coreSession?.connected == true, engineState?.armed == true,
        paper = if (screen == Screen.Paper) paperName else if (onPaper) paperSession?.let { it.state; it.paper?.name } ?: PaperInUse.name(context) else null,
        brokerError = chipBrokerError)
    val menuActions = remember { mutableStateOf<List<MenuAction>>(emptyList()) }
    var askSwitch by remember { mutableStateOf<com.golddesk.mobile.data.TradingAccount?>(null) }

    // A switch is never silent (owner, 29 Nov): every quick picker asks first, naming the
    // account being left and saying when it is armed.
    // Several accounts at once (off by default): every engine on this phone, for the switch
    // words, the account picker and what is said afterwards. Empty with the setting off.
    val accountsRunning by EngineService.accountsRunning.collectAsState()
    askSwitch?.let { to ->
        val severalOn = prefs.runSeveralAccounts && prefs.engineMode == "phone"
        val enginesNow = com.golddesk.mobile.engine.SeveralAccounts.withScreen(accountsRunning, prefs.activeAccount?.storageKey, engineState?.armed, coreSession?.state?.login ?: 0L)
        // A fourth engine is refused before anything changes, with the reason.
        val refusal = if (severalOn) com.golddesk.mobile.engine.SeveralAccounts.switchRefusal(prefs.accounts, to, prefs.keepRunningIds) else null
        val words = if (severalOn) com.golddesk.mobile.engine.SeveralAccounts.switchWords(prefs.activeAccount, to, enginesNow, prefs.keepRunningIds).let { SwitchWords(it.warning, it.action, it.loud) }
            else switchWords(inUse = false, leavingName = prefs.activeAccount?.name, toName = to.name, armed = engineState?.armed == true)
        AlertDialog(
            onDismissRequest = { askSwitch = null },
            title = { Text("Switch to ${to.name}?") },
            text = { Text(refusal ?: words?.warning.orEmpty()) },
            confirmButton = {
                if (refusal == null) androidx.compose.material3.TextButton(
                    onClick = {
                        askSwitch = null
                        if (!useAccount(com.golddesk.mobile.data.AccountInUse.MT5)) return@TextButton
                        val keptBefore = prefs.keepRunningIds
                        scope.launch {
                            runCatching { switchToAccount(context, prefs, coreSession, to) }
                                .onSuccess {
                                    apiVersion++
                                    status = null
                                    notify(if (severalOn && to.onPhone) com.golddesk.mobile.engine.SeveralAccounts.switchedWords(to, enginesNow, prefs.accounts, keptBefore)
                                        else "Switched to ${to.name}. It is disarmed until you arm it.")
                                }
                                .onFailure(::report)
                        }
                    },
                    modifier = Modifier.heightIn(min = MinTap).testTag("switch-confirm"),
                ) { Text(words?.action ?: "Switch") }
            },
            dismissButton = {
                androidx.compose.material3.TextButton(onClick = { askSwitch = null }, modifier = Modifier.heightIn(min = MinTap)) { Text("Stay on ${prefs.activeAccount?.name ?: "this account"}") }
            },
        )
    }

    accountsAt?.let { at ->
        AccountsSheet(
            prefs = prefs, session = coreSession, hub = hub, hubSignedIn = hubSignedIn, start = at,
            running = com.golddesk.mobile.engine.SeveralAccounts.withScreen(accountsRunning, prefs.activeAccount?.storageKey, engineState?.armed, coreSession?.state?.login ?: 0L),
            inUse = inUse, scope = scope,
            confirmIdentity = { title, run -> confirmed(title, "Confirm it is you before live trading starts", run) },
            // The switch question comes after, on its own: never switched and armed in one press.
            onSwitch = { a -> accountsAt = null; if (a.id != prefs.activeAccountId) askSwitch = a else if (useAccount(com.golddesk.mobile.data.AccountInUse.MT5) && screen == Screen.Paper) go(opening) },
            onConnected = { a ->
                accountsAt = null; HubRuntime.pendingFromHub.value = null
                useAccount(com.golddesk.mobile.data.AccountInUse.MT5)
                apiVersion++; status = null
                notify("${a.name} is connected. It is disarmed until you arm it.")
            },
            onPaper = { a, onPhone, chart ->
                useAccount(PaperInUse.keyOf(a, onPhone), a.name).also { ok -> if (ok) { accountsAt = null; paperName = a.name; if (chart) go(Screen.Chart) } }
            },
            onPaperGone = { useAccount(com.golddesk.mobile.data.AccountInUse.MT5) },
            onManage = { accountsAt = null; go(Screen.Engine) },
            onSignIn = if (hub != null) ({ accountsAt = null; go(Screen.HubAccount) }) else null,
            onError = ::report, onInfo = ::notify, onDismiss = { accountsAt = null },
        )
    }

    SizeAsk.Host()
    UnfinishedHost(coreSession, ::notify, ::report)
    if (showTabChooser) {
        // Tick what lives on the bar. The bar is how you navigate, so it is
        // never allowed to end up empty: the last one cannot be unticked.
        AlertDialog(
            onDismissRequest = { showTabChooser = false },
            title = { Text("Bottom tabs") },
            text = {
                Column {
                    Text(
                        "Tick what sits on the bar, up to five, and use the arrows to put it in order. To add another, untick one first: it stays in the menu.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    // The bar's own order first, then what is off it.
                    val onBar = tabKeys.filter { it in TAB_CHOICES }
                    for (key in onBar + TAB_CHOICES.keys.filter { it !in onBar }) {
                        val tab = TAB_CHOICES.getValue(key)
                        val at = onBar.indexOf(key)
                        val on = at >= 0
                        val last = on && onBar.size <= 1
                        val full = !on && onBar.size >= AppMenu.MAX_TABS
                        fun move(to: Int) {
                            tabKeys = onBar.toMutableList().apply { add(to, removeAt(at)) }
                            prefs.bottomTabs = tabKeys
                        }
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Row(
                                Modifier.weight(1f).clickable(enabled = !last && !full) {
                                    tabKeys = AppMenu.toggleTab(onBar, key)
                                    prefs.bottomTabs = tabKeys
                                }.padding(vertical = 6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Checkbox(checked = on, enabled = !last && !full, onCheckedChange = null)
                                Icon(tab.icon, null, Modifier.padding(horizontal = 10.dp))
                                Text(tab.label)
                            }
                            if (on) {
                                IconButton(onClick = { move(at - 1) }, enabled = at > 0) { Icon(Icons.Filled.KeyboardArrowUp, "Move ${tab.label} earlier") }
                                IconButton(onClick = { move(at + 1) }, enabled = at < onBar.lastIndex) { Icon(Icons.Filled.KeyboardArrowDown, "Move ${tab.label} later") }
                            }
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { showTabChooser = false }) { Text("Done") } },
        )
    }

    androidx.compose.runtime.CompositionLocalProvider(LocalSettingsDoor provides settingsDoor) {
    Box(Modifier.fillMaxSize()) {
    ModalNavigationDrawer(
        drawerState = drawerState,
        // Only while open: an edge-swipe must not steal the chart's pan, but a
        // swipe (and the scrim tap, which Material ties to the same flag) has to
        // be able to close it.
        gesturesEnabled = drawerState.isOpen,
        drawerContent = {
            AppMenuDrawer(
                brand = BuildConfig.BRAND_NAME, who = menuFor, open = drawerState.isOpen,
                top = buildList {
                    // Which account you are looking at, and whether it may act: tap for every account.
                    add(MenuTop("Accounts", accountChip.name + ", " + accountChip.state.lowercase(), "menu-accounts", Icons.Filled.SwapHoriz) { closeDrawer(); accountsAt = AccountsPage.All })
                    appRelease?.let { r ->
                        add(MenuTop(if (appUpdating) "Updating…" else "Update available" + (if (r.versionName.isNotBlank()) " · ${r.versionName}" else ""), "Installs in a minute; your trades stay at the broker", "menu-update", Icons.Filled.SystemUpdate, ::installUpdate))
                    }
                    // The brand account: who you are signed in as, or the way to sign in.
                    if (hub != null) add(MenuTop(
                        when {
                            !hubSignedIn -> "Sign in to ${BuildConfig.BRAND_NAME}"
                            passwordChangeDue -> "Choose your own password"
                            else -> "${BuildConfig.BRAND_NAME} account"
                        },
                        hubMe?.user?.takeIf { hubSignedIn }?.let { me -> me.roleName.ifBlank { me.role }.replaceFirstChar { it.uppercase() } }.orEmpty(), "menu-brand-account", Icons.Filled.Person,
                    ) { go(Screen.HubAccount) })
                    // What the bar does not hold. A place taken off it is here instead; Strategies has its own group.
                    for ((key, t) in TAB_CHOICES) if (key != "strategies" && tabs.none { it.screen == t.screen }) add(MenuTop(t.label, "", "menu-tab-$key", t.icon) { go(t.screen) })
                },
                markets = searchMarkets, onOpen = ::openPage, onMarket = ::openMarket, onSetting = ::openSetting, onClose = ::closeDrawer,
            )
        },
    ) {
    // The desk's health, on every screen: the one place that says the engine
    // is disarmed, the broker link is down or a held market's price has gone
    // stale, without having to open Engine to find out.
    // Someone who only trades on paper has nothing at a broker to watch.
    val paperAlone = onPaper && coreSession == null
    var healthNow by remember { mutableStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) { while (true) { healthNow = System.currentTimeMillis(); com.golddesk.mobile.engine.visibleDelay(5_000) } }
    val healthMarkets = rememberMarkets(coreSession)
    // The chart turned sideways is the chart alone: no tab bar, and the desk
    // strip only while something needs the owner.
    val landscape = androidx.compose.ui.platform.LocalConfiguration.current.orientation == android.content.res.Configuration.ORIENTATION_LANDSCAPE
    val chartFullScreen = landscape && screen is Screen.Chart && trading != null
    var deskActionBusy by remember { mutableStateOf<IssueAction?>(null) }
    var closedNotices by androidx.compose.runtime.saveable.rememberSaveable { mutableStateOf(arrayListOf<String>()) }
    val issues = (if (screen is Screen.Onboarding || screen is Screen.FirstRun || paperAlone) emptyList() else deskIssues(
        hasEngine = coreSession != null, connected = coreSession?.connected == true,
        state = coreSession?.state, quotes = coreSession?.quotes.orEmpty(), nowMs = healthNow,
        label = { marketName(healthMarkets.label(it)) },
    )).filter { it.closeKey == null || it.closeKey !in closedNotices }
    // Out of the way of everything open over a page: sheets and dialogs take the window's focus.
    val windowFocused = LocalWindowInfo.current.isWindowFocused
    val keyboardOpen = WindowInsets.isImeVisible
    val drawerShown = drawerState.currentValue == DrawerValue.Open || drawerState.targetValue == DrawerValue.Open
    val assistantButton = AssistantPages.buttonShown(
        screen, supported = assistantSupported, hasEngine = coreSession != null, assistantOpen = assistantOpen,
        drawerOpen = drawerShown, windowFocused = windowFocused, keyboardOpen = keyboardOpen,
    )
    // The assistant sits in the title bar beside the menu, as the chart's toolbar has it: a floating button
    // reserved an empty band above the tab bar on every page and sat oddly beside pages' own bottom buttons.
    var localAiOpen by remember { mutableStateOf(false) }
    fun padFor(@Suppress("UNUSED_PARAMETER") target: Screen, p: PaddingValues): PaddingValues = p
    Scaffold(
        snackbarHost = { SnackbarHost(snackbar) },
        topBar = {
            if (screen !is Screen.Onboarding && screen !is Screen.FirstRun) Column {
            if (screen !is Screen.Chart) {
                TopAppBar(
                    title = { Text(when (screen) { Screen.Home -> "Home"; Screen.Positions -> "Trades"; Screen.History -> "History"; Screen.Rules -> "Rules"; Screen.Strategies -> "Strategies"; Screen.Logs -> "Diagnostics"; Screen.Engine -> "Accounts"; Screen.Setup -> "MT5 accounts"; Screen.Settings -> "Settings"; Screen.Signals -> "Signals"; Screen.Calendar -> "Calendar & news"; Screen.Training -> "Training platform"; Screen.AiDesk -> "AI trading desk"; Screen.Paper -> "Paper practice desk"; Screen.Dashboard -> "Desk status"; Screen.Alerts -> "Price alerts"; Screen.Markets -> "Markets"; is Screen.Trade -> "Order ticket"; Screen.HubAccount -> "${BuildConfig.BRAND_NAME} account"; Screen.HubAdmin -> "Brand admin"; Screen.HubMonitor -> "Monitoring"; Screen.HubSecurity -> "Sign-in and security"; is Screen.Journal -> "Journal"; is Screen.LiveCalls -> "Live calls"; is Screen.Events -> "Hubs & events"; is Screen.Traders -> "Traders"; is Screen.PineStudio -> "Pine Studio"; Screen.Marketplace -> "Marketplace"; else -> "" }, style = DisplayType.section) },
                    navigationIcon = { IconButton(onClick = ::openDrawer) { Icon(Icons.Filled.Menu, "Menu") } },
                    actions = {
                        AccountChip(accountChip, { accountsAt = AccountsPage.All })
                        if (assistantButton) IconButton(onClick = { assistantOpen = true }, modifier = Modifier.testTag("assistant-open")) {
                            Icon(Icons.Outlined.OutlinedAutoAwesome, "Assistant", tint = MaterialTheme.colorScheme.primary)
                        }
                        MoreOnThisPage(menuActions.value + if (hasOrderButtons(screen)) listOf(MenuAction("Ask AI") { localAiOpen = true }) else emptyList(), AppMenu.moreOn(screen, menuFor), ::openPage)
                    },
                    colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
                )
            }
            DeskStatusStrip(
                issues = if (chartFullScreen) issues.filter { it.tone != Tone.OK } else issues,
                // The two that arming or switching puts right open Accounts; the rest are explained on the connection page.
                onClick = { if (issues.firstOrNull()?.opensAccounts == true) accountsAt = AccountsPage.All else go(Screen.Engine) },
                busy = deskActionBusy,
                onClose = { key -> closedNotices = ArrayList(closedNotices.takeLast(20) + key) },
                onAction = { action ->
                    val session = coreSession ?: return@DeskStatusStrip
                    when (action) {
                        IssueAction.CHECK_AGAIN -> if (deskActionBusy == null) {
                            deskActionBusy = action
                            scope.launch {
                                runCatching { session.client.reconcile() }
                                    .onSuccess { show(checkAgainWords(it)); runCatching { session.refresh() } }
                                    .onFailure(::report)
                                deskActionBusy = null
                            }
                        }
                    }
                },
                // The chart draws no top bar, so the strip clears the status bar itself.
                modifier = if (screen is Screen.Chart) Modifier.statusBarsPadding() else Modifier,
            )
            // Pages about the MT5 account say so while a paper one is in use.
            if (onPaper && (coreSession != null || prefs.activeAccount != null) && !(screen is Screen.Home && coreSession == null)) aboutMt5(screen, prefs.activeAccount?.name ?: "Your account", PaperInUse.name(context))?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp).testTag("about-mt5"))
            }
            // Below the published minimum: the offer stays on every screen until the update is in. It is a strip, not a dialog,
            // so nothing (closing a trade included) is ever behind it.
            val pendingRelease = appRelease
            if (updater.required(pendingRelease)) {
                UpdateRequiredStrip(updating = appUpdating, onUpdate = ::installUpdate)
            } else if (pendingRelease != null && dismissedUpdateStamp != pendingRelease.versionCode) {
                UpdateAvailableStrip(
                    versionName = pendingRelease.versionName,
                    updating = appUpdating,
                    onUpdate = ::installUpdate,
                    onDismiss = { dismissedUpdateStamp = pendingRelease.versionCode },
                )
            }
            }
        },
        bottomBar = {
            if (screen !is Screen.Onboarding && screen !is Screen.FirstRun && !chartFullScreen) {
                // No fixed height: Material sizes this against the system
                // navigation inset, and pinning it clipped the labels.
                // Edge-to-edge: the bar has to clear the system navigation
                // itself, or its labels sit under the gesture pill.
                NavigationBar(
                    containerColor = MaterialTheme.colorScheme.background,
                    windowInsets = NavigationBarDefaults.windowInsets,
                ) {
                    for ((i, t) in tabs.withIndex()) NavigationBarItem(
                        selected = screen == t.screen,
                        onClick = { screen = t.screen; scope.launch { pager.animateScrollToPage(i) } },
                        icon = { Icon(t.icon, t.label) }, label = { Text(t.label) },
                    )
                }
            }
        },
        floatingActionButton = {
            // Never over a button that sends or closes an order: those pages have Ask AI in their ⋮ menu.
            if (screen !is Screen.Onboarding && screen !is Screen.FirstRun && screen !is Screen.AiDesk && screen !is Screen.Chart && !hasOrderButtons(screen) && !chartFullScreen) {
                ExtendedFloatingActionButton(
                    onClick = { localAiOpen = true },
                    // The button's own words are not read out: without a name here a screen reader says only "button".
                    icon = { Icon(Icons.Filled.AutoAwesome, contentDescription = "Ask AI") },
                    text = { Text("Ask AI") },
                    containerColor = MaterialTheme.colorScheme.primary,
                    contentColor = MaterialTheme.colorScheme.onPrimary,
                    modifier = Modifier.testTag("floating-ai-button"),
                )
            }
        },
        // enableEdgeToEdge() means the window no longer resizes for the
        // keyboard, so a form the keyboard covers cannot be scrolled to --
        // the fields beneath it are simply unreachable. Consuming the IME
        // inset here shrinks every screen's content area, once, rather than
        // each screen having to remember.
        modifier = Modifier.fillMaxSize().imePadding(),
    ) { scaffoldPadding ->
        // each screen publishes its top-bar actions; cleared on navigation
        LaunchedEffect(screen) { menuActions.value = emptyList() }
        Box(Modifier.fillMaxSize()) {
            if (localAiOpen) {
                val activeSym = trading?.state?.positions?.firstOrNull()?.symbol
                    ?: prefs.chartSymbol.ifBlank { "XAUUSD" }
                // Off the chart there are no candles to hand, and with none every question had the same answer.
                val aiBars by androidx.compose.runtime.produceState(emptyList<com.golddesk.mobile.engine.EdgeAiEngine.BarInput>(), activeSym, trading) {
                    value = runCatching { trading?.client?.bars(activeSym, "M15", 240) }.getOrNull().orEmpty()
                        .map { com.golddesk.mobile.engine.EdgeAiEngine.BarInput(it.time, it.open, it.high, it.low, it.close, it.volume.toDouble()) }
                }
                ChartLocalAiSheet(
                    symbol = activeSym,
                    timeframe = "M15",
                    bars = aiBars,
                    digits = trading?.state?.specs?.get(activeSym)?.digits ?: 2,
                    equity = trading?.state?.equity,
                    freeMargin = trading?.state?.marginFree,
                    priceAgeMs = { trading?.state?.quotes?.get(activeSym)?.timeMs?.takeIf { it > 0 }?.let { (System.currentTimeMillis() - it).coerceAtLeast(0L) } },
                    account = { trading?.state },
                    ranges = { trading?.client?.priceRange(activeSym) },
                    sizeCard = trading?.let { t -> { SizeCard(t, activeSym, savedRiskPct = prefs.quickTrade(activeSym).let { q -> q.riskPct.takeIf { q.mode == "percent" } }) } },
                    onOpenFullDesk = {
                        localAiOpen = false
                        go(Screen.AiDesk)
                    },
                    onDismiss = { localAiOpen = false },
                )
            }
            if (assistantOpen && trading != null) androidx.compose.runtime.key(trading) { AssistantSheet(trading, prefs, pageAssistant, initialText = assistantAsk,
                page = AssistantPages.of(screen), onDismiss = { assistantOpen = false; assistantAsk = null }) }
            // Which screens are paged is decided by `tabs`, never by a list
            // written out here. The two drifted apart once and History became
            // unreachable: it was a tab, but the pager branch did not name it,
            // so selecting it changed nothing.
            val current = screen
            val padding = padFor(current, scaffoldPadding)
            val pagedHere = tabs.any { it.screen == current }
            // One definition of what each tab screen looks like, used whether
            // it is reached by swiping the pager or from the drawer, so the
            // two can never disagree about whether a screen exists.
            // Another account: every page starts again, so nothing typed or drawn for the last one is left on it.
            CompositionLocalProvider(LocalOnPaper provides onPaper) { androidx.compose.runtime.key(inUse) {
            val tabContent: @Composable (Screen) -> Unit = { target ->
                @Suppress("NAME_SHADOWING") val padding = padFor(target, scaffoldPadding)
                when (target) {
                    // Home reads only; it works with no account at all (a
                    // customer build before pairing, or hub-only), so it never
                    // waits on an engine the way the trading tabs do.
                    is Screen.Home -> HomeScreen(session = trading, desk = coreSession, paper = if (onPaper) PaperInUse.name(context) else null, hub = hub, contentPadding = padding, onOpen = { go(it) }, phoneHosted = prefs.engineMode == "phone", onError = ::report, onInfo = ::notify,
                        setupCard = { FinishSettingUpCard(prefs, coreSession) { target ->
                            go(when (target) {
                                com.golddesk.mobile.data.SetupTarget.CONNECT -> Screen.FirstRun(start = com.golddesk.mobile.data.FirstRunStep.CONNECT)
                                com.golddesk.mobile.data.SetupTarget.RULES -> Screen.FirstRun(start = com.golddesk.mobile.data.FirstRunStep.RULES)
                                com.golddesk.mobile.data.SetupTarget.KEEP_RUNNING -> Screen.FirstRun(start = com.golddesk.mobile.data.FirstRunStep.KEEP_RUNNING)
                                com.golddesk.mobile.data.SetupTarget.CHANNELS -> Screen.Signals
                                com.golddesk.mobile.data.SetupTarget.STRATEGIES -> Screen.Strategies
                                com.golddesk.mobile.data.SetupTarget.ARM -> Screen.Engine
                            })
                        } })
                    is Screen.Chart -> {
                        val s = trading
                        // The paper account in use can't be reached: say so. Its chart is never swapped for the MT5 one.
                        if (s == null && onPaper) ChartNoAccount(padding, title = "Sign in to use ${PaperInUse.name(context)}, or choose another account.", action = "Accounts") { accountsAt = AccountsPage.All }
                        // No account at all: ask for one. An account whose engine is
                        // starting, paused or failed: say that, never "connect an account".
                        else if (s == null && prefs.activeAccount == null) ChartNoAccount(padding) { go(Screen.Setup) }
                        else if (s == null) ChartNoAccount(padding, title = phoneEngine.error?.let { "Not connected to your account: $it" }
                            ?: "Connecting to your account…", action = "Check the connection") { go(Screen.Engine) }
                        else ChartScreen(session = s, prefs = prefs, contentPadding = padding, onError = ::report, onInfo = ::notify,
                            fullScreen = chartFullScreen, onConnect = { go(Screen.Engine) }, onMenu = ::openDrawer, assistantNav = assistantNav,
                            onOpenPineStudio = { sc ->
                                screen = if (sc == null) Screen.PineStudio()
                                else Screen.PineStudio(source = sc.source, editingId = sc.id, inputsJson = sc.inputsJson)
                            }, onOpenMarketplace = { go(Screen.Marketplace) },
                            morePages = AppMenu.moreOn(Screen.Chart, menuFor).map { p -> MenuAction(p.title) { openPage(p) } },
                            account = accountChip, onAccounts = { accountsAt = AccountsPage.All })
                    }
                    is Screen.Positions -> trading?.let { PositionsScreen(it, padding, ::report, ::notify, setMenu = { menuActions.value = it }, onOpenEngine = { go(Screen.Engine) }, onOpenHistory = { go(Screen.History) }) } ?: if (onPaper) PaperAway(padding) { accountsAt = AccountsPage.All } else NeedsEngine(padding) { screen = Screen.Engine }
                    is Screen.Markets -> trading?.let { MarketsScreen(session = it, prefs = prefs, contentPadding = padding, onOpenChart = { sym -> prefs.chartSymbol = sym; go(Screen.Chart) }, onOpenTrade = { sym -> screen = Screen.Trade(sym) }, onError = ::report, onInfo = ::notify) } ?: if (onPaper) PaperAway(padding) { accountsAt = AccountsPage.All } else NeedsEngine(padding) { screen = Screen.Engine }
                    is Screen.History -> if (onPaper && trading == null) PaperAway(padding) { accountsAt = AccountsPage.All } else if (trading != null || historyJournal != null) HistoryScreen(trading, padding, ::report, setMenu = { menuActions.value = it }, journal = historyJournal.takeIf { !onPaper },
                        start = historyStart, onStarted = { historyStart = "" }, onSignIn = historySignIn, onInfo = ::notify) else NeedsEngine(padding) { screen = Screen.Engine }
                    is Screen.Strategies -> coreSession?.let { StrategiesScreen(it, padding, ::report, ::notify, onOpenChart = { go(Screen.Chart) }) } ?: NeedsEngine(padding, STRATEGIES_NEED) { screen = Screen.Engine }
                    else -> coreSession?.let {
                        SignalsScreen(
                            it,
                            padding,
                            ::report,
                            ::notify,
                            hub = hub.takeIf { hubSignedIn },
                            hubAuthState = hubAuthState,
                            onOpenHubSignIn = { screen = Screen.HubAccount },
                            onOpenEngine = { go(Screen.Engine) },
                        )
                    } ?: if (hub != null && hubSignedIn) HubOnlySignalsScreen(hub, padding) { screen = Screen.Engine } else NeedsEngine(padding) { screen = Screen.Engine }
                }
            }
            when {
                current is Screen.HubAccount -> HubAccountScreen(padding, onOpenAdmin = { screen = Screen.HubAdmin }, onUseOnPhone = { screen = Screen.Setup }, onInfo = ::notify, onOpenSecurity = { screen = Screen.HubSecurity })
                current is Screen.HubSecurity -> HubSecurityScreen(padding, onInfo = ::notify)
                // The member sections: only offered while on, and the hub answers 404 when not.
                // The journal lives in History now: an old link or a direct jump lands there.
                current is Screen.Journal -> LaunchedEffect(current) { go(current) }
                current is Screen.LiveCalls -> if (hubMe != null && !sections.liveCalls) NotOffered(padding, "Live calls") else
                    WithHub(hub, padding, "Live calls", onSignIn = { screen = Screen.HubAccount }) { _, a -> LiveCallsScreen(a, padding, current.open, onInfo = ::notify) }
                current is Screen.Events -> if (hubMe != null && !sections.events) NotOffered(padding, "Hubs & events") else
                    WithHub(hub, padding, "Hubs & events", onSignIn = { screen = Screen.HubAccount }) { _, a -> EventsScreen(a, padding, current.open, onInfo = ::notify) }
                current is Screen.Traders -> if (hubMe != null && !sections.traders) NotOffered(padding, "Traders") else
                    WithHub(hub, padding, "Traders", onSignIn = { screen = Screen.HubAccount }) { _, a -> TradersScreen(a, padding, current.open, isProvider = hubMe?.user?.provider == true, onInfo = ::notify) }
                current is Screen.HubAdmin -> HubAdminScreen(padding, onBack = { screen = Screen.HubAccount }, onInfo = ::notify)
                current is Screen.HubMonitor -> HubAdminScreen(padding, onBack = { screen = opening }, onInfo = ::notify, initialSection = com.golddesk.mobile.hub.AdminSection.Health)
                current is Screen.FirstRun -> FirstRunScreen(prefs, coreSession, padding, secondAccount = current.second, startAt = current.start,
                    onConnected = { apiVersion++; status = null }, onError = ::report, onFinished = { toArm ->
                        apiVersion++; status = null
                        if (toArm && coreSession?.state?.engine?.armed != true) {
                            notify("Nothing trades until you arm this account. Arm is on this screen when you are ready.")
                            screen = Screen.Engine
                        } else go(opening)
                    }, onPaper = { go(opening); accountsAt = AccountsPage.Form(PaperForm()) })
                current is Screen.Onboarding -> OnboardingScreen(prefs, coreSession, padding, onPaper = { go(opening); accountsAt = AccountsPage.Form(PaperForm()) }) {
                    apiVersion++; status = null
                    screen = if (prefs.isCoreConfigured) opening else Screen.Dashboard
                }
                current is Screen.Setup -> SetupScreen(prefs = prefs, session = coreSession, contentPadding = padding, onHubAccount = { screen = Screen.HubAccount }, onSaved = {
                    apiVersion++; status = null
                })
                // Chart, Trades and Signals share a pager. The chart
                // consumes its own horizontal drags, so panning never turns the page.
                pagedHere -> HorizontalPager(state = pager, modifier = Modifier.fillMaxSize()) { page ->
                    val tab = tabs.getOrNull(page) ?: tabs.firstOrNull()
                    if (tab != null) {
                        CompositionLocalProvider(LocalPageShown provides (pager.currentPage == page)) {
                            tabContent(tab.screen)
                        }
                    }
                }
                // The same screens, reached from the drawer instead of the bar.
                // A screen you take off the bottom bar is no longer paged, and
                // without these it matched no branch at all and drew nothing:
                // taking Signals off the bar turned it into a black screen.
                current is Screen.Home || current is Screen.Chart || current is Screen.Positions || current is Screen.Signals || current is Screen.Markets ->
                    tabContent(current)
                current is Screen.Rules && paperSession != null -> PaperRulesPage(paperSession, coreSession, PaperInUse.name(context), prefs.activeAccount?.name ?: "MT5", padding, ::report, ::notify) { screen = Screen.Engine }
                current is Screen.Rules -> coreSession?.let { RulesScreen(it, padding, ::report, ::notify) } ?: NeedsEngine(padding) { screen = Screen.Engine }
                current is Screen.Strategies -> coreSession?.let { StrategiesScreen(it, padding, ::report, ::notify) } ?: NeedsEngine(padding, STRATEGIES_NEED) { screen = Screen.Engine }
                current is Screen.Logs -> coreSession?.let { LogScreen(it, padding, ::report) } ?: NeedsEngine(padding) { screen = Screen.Engine }
                current is Screen.History -> if (onPaper && trading == null) PaperAway(padding) { accountsAt = AccountsPage.All } else if (trading != null || historyJournal != null) HistoryScreen(trading, padding, ::report, setMenu = { menuActions.value = it }, journal = historyJournal.takeIf { !onPaper },
                        start = historyStart, onStarted = { historyStart = "" }, onSignIn = historySignIn, onInfo = ::notify) else NeedsEngine(padding) { screen = Screen.Engine }
                current is Screen.Engine -> EngineScreen(session = coreSession, prefs = prefs, phoneEngineRunning = phoneEngine.running, contentPadding = padding, onEngineConfigChanged = { apiVersion++ }, onStartPhoneEngine = ::startPhoneEngine, onStopPhoneEngine = { EngineService.stop(context) }, onError = ::report, onInfo = ::notify, confirmIdentity = { title, run -> confirmed(title, "Confirm it is you before live trading starts", run) }, onSignIn = if (hub != null) ({ screen = Screen.HubAccount }) else null)
                current is Screen.Settings -> SettingsScreen(
                    session = coreSession, prefs = prefs, contentPadding = padding, onEngineConfigChanged = { apiVersion++ }, onError = ::report, onInfo = ::notify,
                    links = SettingsLinks(
                        brandAccount = { screen = Screen.HubAccount }, security = { screen = Screen.HubSecurity }, mt5Accounts = { screen = Screen.Setup },
                        strategies = { go(Screen.Strategies) }, tradeManagement = { go(Screen.Rules) }, customiseTabs = { showTabChooser = true },
                        setupGuide = { screen = Screen.FirstRun() }, anotherAccount = { screen = Screen.FirstRun(second = true) },
                        installUpdate = ::installUpdate,
                        checkUpdate = {
                            val found = com.golddesk.mobile.data.updateSource(context, coreSession?.client)?.let { s -> runCatching { updater.check(s) }.getOrNull() }
                            appRelease = found
                            if (found != null) dismissedUpdateStamp = 0L
                            found
                        },
                    ),
                    update = appRelease, updating = appUpdating, tabs = tabKeys,
                )
                current is Screen.Dashboard -> DashboardScreen(
                    status = status, connectionError = connectionError, contentPadding = padding,
                    onTrade = { screen = Screen.Trade(it) }, onSettings = { screen = Screen.Setup },
                    onAlerts = if (coreSession != null) ({ screen = Screen.Alerts }) else null,
                    livePrices = livePrices,
                    onAction = { label, block -> val client = api ?: return@DashboardScreen; scope.launch { runCatching { block(client) }.onSuccess { snackbar.showSnackbar("$label sent") }.onFailure(::report) } },
                    onGuardedAction = { label, block -> val client = api ?: return@DashboardScreen; confirmed(label, "Confirm to continue") { scope.launch { runCatching { block(client) }.onSuccess { snackbar.showSnackbar("$label sent") }.onFailure(::report) } } },
                )
                current is Screen.Calendar -> coreSession?.let { CalendarScreen(it, padding, ::report) } ?: NeedsEngine(padding) { screen = Screen.Engine }
                current is Screen.Training -> TrainingScreen(
                    hub = hub,
                    hubSignedIn = hubSignedIn,
                    contentPadding = padding,
                    onSignIn = { screen = Screen.HubAccount },
                    onInfo = ::notify,
                    session = coreSession,
                )
                current is Screen.AiDesk -> AiDeskScreen(
                    hub = hub,
                    hubSignedIn = hubSignedIn,
                    contentPadding = padding,
                    onSignIn = { screen = Screen.HubAccount },
                    onInfo = ::notify,
                )
                current is Screen.Paper -> PaperTradingScreen(
                    hub = hub,
                    hubSignedIn = hubSignedIn,
                    contentPadding = padding,
                    onSignIn = { screen = Screen.HubAccount },
                    onInfo = ::notify,
                    onAccounts = { id -> accountsAt = if (id == null) AccountsPage.Form(PaperForm()) else AccountsPage.Paper(id) },
                    onAccount = { paperName = it },
                    // The page names its own account, whichever is in use, and these orders can reach nothing else.
                    deskOf = { a, onPhone -> PaperDesks.of(context, hub, hubSignedIn, PaperInUse.keyOf(a, onPhone), a.name)?.let { CoreClient("http://paper.invalid", desk = it, byHandFor = null) } },
                    onChart = { a, onPhone -> if (useAccount(PaperInUse.keyOf(a, onPhone), a.name)) go(Screen.Chart) },
                )
                current is Screen.PineStudio -> PineStudioScreen(
                    session = coreSession,
                    contentPadding = padding,
                    initialSource = current.source,
                    initialPrompt = current.prompt.takeIf { it.isNotBlank() },
                    editingScriptId = current.editingId,
                    initialInputsJson = current.inputsJson,
                    onBack = { go(opening) },
                    onApplyToChart = { go(Screen.Chart) },
                    onError = ::report,
                    onInfo = ::notify,
                )
                current is Screen.Marketplace -> MarketplaceScreen(
                    contentPadding = padding,
                    onBack = { go(opening) },
                    onOpenInStudio = { src -> screen = Screen.PineStudio(src) },
                    onError = ::report,
                    onInfo = ::notify,
                )
                current is Screen.Alerts -> AlertsScreen(core = coreSession?.client, hub = hub?.client?.takeIf { hubSignedIn }, symbols = coreSession?.state?.specs?.keys?.toList().orEmpty(), livePrices = coreSession?.quotes?.mapValues { (_, tick) -> tick.bid to tick.ask }.orEmpty(), contentPadding = padding, onDone = { screen = tabs.getOrNull(pager.currentPage)?.screen ?: opening }, onError = ::report)
                current is Screen.Trade -> if (onPaper && trading == null) PaperAway(padding) { accountsAt = AccountsPage.All } else trading?.let {
                    androidx.compose.runtime.key(it) { OrderTicketScreen(session = it, symbol = current.symbol, defaultRiskPct = prefs.riskPct, sizing = prefs.quickTrade(current.symbol), contentPadding = padding, onDone = { go(opening) }, onError = ::report, onInfo = ::notify) }
                } ?: TradeScreen(api = api, symbol = current.symbol, state = status?.symbols?.get(current.symbol), livePrice = livePrices[current.symbol], defaultRiskPct = prefs.riskPct, contentPadding = padding, onRiskPctChanged = { prefs.riskPct = it }, onDone = { screen = Screen.Dashboard }, onError = ::report)
            }
            } }
        }
    }
    ShakeIssueHost(
        activity = activity,
        prefs = prefs,
        screenName = screen::class.java.simpleName.ifBlank { "App" },
        session = coreSession,
        hub = hub,
        reporter = reporter,
        onInfo = ::notify,
    )
    FullPageHost()
    AppLockHost(
        activity = activity,
        prefs = prefs,
    )
    }
    }
    }
}

/** One entry in a screen's top-bar overflow menu. */
data class MenuAction(val label: String, val checked: Boolean? = null, val onClick: () -> Unit)

/** What a page about the MT5 account says while a paper account is in use; null for every other page. */
internal fun aboutMt5(screen: Screen, mt5: String, paper: String): String? = when (screen) {
    Screen.Home -> "You are using $paper, a paper account. $mt5 (MT5) is still connected."
    Screen.Signals, Screen.Strategies -> "These trade $mt5 (MT5), never your paper account $paper."
    Screen.Rules -> "The rules of $mt5 (MT5) hold on your paper account $paper too. $paper can also have its own."
    Screen.Engine -> "This is about $mt5 (MT5). You are trading on $paper, a paper account."
    else -> null
}

/** The paper account in use is kept with a brand account nobody is signed in to. */
@Composable
private fun PaperAway(padding: PaddingValues, onGo: () -> Unit) {
    Column(Modifier.fillMaxSize().padding(padding).padding(20.dp)) {
        Text("This paper account can't be reached", style = MaterialTheme.typography.headlineSmall)
        Hint("Sign in to use it, or choose another account. Nothing is sent anywhere else meanwhile.")
        Gap(12)
        Button(onClick = onGo) { Text("Accounts") }
    }
}

private const val STRATEGIES_NEED = "Strategies are built and tested on your broker's own prices, so they need an MT5 account. A demo account is enough."

/** Empty state for the tabs that need a running engine. */
@Composable
internal fun NeedsEngine(padding: PaddingValues, why: String = "This page fills in once an MT5 account is connected.", onGo: () -> Unit) {
    Column(Modifier.fillMaxSize().padding(padding).padding(20.dp)) {
        Text("No MT5 account connected", style = MaterialTheme.typography.headlineSmall)
        Hint(why)
        Gap(12)
        Button(onClick = onGo) { Text("Connect an account") }
    }
}

/** A waiting signal, as the in-app popup shows it. */
/** [opposite]: open trades on the other side that placing it closes first (hedging off). */
data class SignalOffer(val id: String, val channel: String, val summary: String, val risk: Double, val title: String = "", val opposite: Int = 0, val currency: String = "")

/**
 * The popup form of a waiting signal, for people who want to be asked then and
 * there rather than find it on the Signals tab. Shown only while the app is
 * open and only when the alert style is "popup"; otherwise a signal arrives as
 * a quiet banner or, with the app shut, the phone notification.
 */
@Composable
private fun SignalOfferDialog(offer: SignalOffer, account: String?, onDismiss: () -> Unit, onApprove: () -> Unit, onReject: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(offer.title.ifBlank { offer.channel }) },
        text = {
            Column {
                if (offer.channel.isNotBlank() && offer.title.isNotBlank()) {
                    Text("Channel: ${offer.channel}", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                    Gap(6)
                }
                Text(offer.summary, style = MaterialTheme.typography.bodyLarge)
                // A signal is never copied to a paper account, so while one is in use the account it goes to is named.
                account?.let { Gap(6); Text("This goes to $it (MT5), not to your paper account.", style = MaterialTheme.typography.bodyMedium) }
                if (offer.risk > 0) {
                    Gap(6)
                    Text("At risk if the stop is hit: ${String.format(java.util.Locale.UK, "%.2f", offer.risk)} ${offer.currency}".trim(), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        },
        // Against an open trade (hedging off), placing it closes that trade
        // first: the buttons say so rather than leave it to the small print.
        confirmButton = { Button(onClick = onApprove) { Text(if (offer.opposite > 0) "Close opposite and place" else "Place trade") } },
        dismissButton = { TextButton(onClick = onReject) { Text("Decline") } },
    )
}
