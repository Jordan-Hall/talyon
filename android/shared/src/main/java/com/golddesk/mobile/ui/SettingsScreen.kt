package com.golddesk.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.AppRelease
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.LocalStrategies
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.Protections
import com.golddesk.mobile.data.SoundChoice
import com.golddesk.mobile.data.TradeSoundEvent
import com.golddesk.mobile.data.TradeSounds
import com.golddesk.mobile.engine.TradeSoundPlayer
import com.golddesk.mobile.data.Strategy
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubPush
import com.golddesk.mobile.hub.HubRuntime
import kotlinx.coroutines.launch
import com.golddesk.mobile.data.DefaultMarkets

/** Where Settings leads outside itself. */
internal class SettingsLinks(
    val brandAccount: () -> Unit = {},
    val security: () -> Unit = {},
    val mt5Accounts: () -> Unit = {},
    val strategies: () -> Unit = {},
    val tradeManagement: () -> Unit = {},
    val customiseTabs: () -> Unit = {},
    val installUpdate: () -> Unit = {},
    val checkUpdate: suspend () -> AppRelease? = { null },
    val setupGuide: () -> Unit = {},
    val anotherAccount: () -> Unit = {},
)

/**
 * Settings: one home that lists every settings page in named groups
 * ([SettingsHome]), each with its value now in one line, and a focused page
 * behind each. Longer groups inside a page are closed
 * sections ([Fold]) that say their value, as in the Strategy lab.
 *
 * Nothing here asks where the app connects: the hub is built in, and the
 * engine is found on its own. Arming stays on the Account screen.
 */
@Composable
internal fun SettingsScreen(
    session: CoreSession?,
    prefs: Prefs,
    contentPadding: PaddingValues,
    onEngineConfigChanged: () -> Unit,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
    links: SettingsLinks = SettingsLinks(),
    update: AppRelease? = null,
    updating: Boolean = false,
    tabs: List<String> = prefs.bottomTabs,
    startPage: SettingsPage = SettingsPage.HOME,
) {
    var page by remember { mutableStateOf(startPage) }
    OnPageStart(Screen.Settings::class) { part -> SettingsPage.entries.firstOrNull { it.name == part }?.let { page = it } }
    fun up(p: SettingsPage) = when (p) {
        SettingsPage.ORDER_FLOW -> SettingsPage.CHART
        SettingsPage.WIDGETS -> SettingsPage.APPEARANCE
        SettingsPage.VOICE -> SettingsPage.ASSISTANT
        SettingsPage.UPDATES -> SettingsPage.ABOUT
        else -> SettingsPage.HOME
    }
    BackHandler(enabled = page != SettingsPage.HOME) { page = up(page) }
    val context = LocalContext.current
    val hubChanges by HubRuntime.changes.collectAsState()
    val hub = remember(hubChanges) { HubRuntime.session(context) }
    val auth = hub?.auth?.state?.collectAsState()?.value
    val signedIn = auth as? HubAuthState.SignedIn

    // Read once for the home's summary lines; each page edits its own.
    var protections by remember(session) { mutableStateOf<Protections?>(null) }
    var strategies by remember(session) { mutableStateOf<List<Strategy>?>(null) }
    LaunchedEffect(session) {
        if (session == null) return@LaunchedEffect
        runCatching { session.client.protections() }.onSuccess { protections = it }
        runCatching { session.client.settings() }.onSuccess { strategies = it.strategies }
    }
    // Explanations sit behind "Why?" links on every settings page.
    androidx.compose.runtime.CompositionLocalProvider(LocalWhyLinks provides true) {
    Column(
        Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp).padding(top = 4.dp, bottom = 32.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (page != SettingsPage.HOME) {
            TextButton(onClick = { page = up(page) }, modifier = Modifier.testTag("settings-back")) { Text("‹ " + up(page).title.ifBlank { "Settings" }) }
            Text(page.title, style = MaterialTheme.typography.headlineMedium)
        }
        SettingsSearch(SettingsIndex.pageOf(page), spacing = 8.dp) {
        when (page) {
            SettingsPage.HOME -> {
                val aiCfg = remember(page) { com.golddesk.mobile.engine.AiSettingsStore.load(context) }
                val door = LocalSettingsDoor.current
                SettingsHomeList(
                    door?.who ?: MenuFor(engine = session != null, hub = hub != null, signedIn = signedIn != null),
                    now = { p ->
                        if (p.screen != Screen.Settings) null else when (SettingsPage.valueOf(p.part)) {
                            SettingsPage.ACCOUNT -> SettingsWords.account(signedIn?.let { it.name.ifBlank { it.email } }, prefs.accounts.size)
                            SettingsPage.TRADING -> SettingsWords.trading(prefs.oneClick, prefs.quickTrade("GLOBAL"), protections)
                            SettingsPage.CHART -> SettingsWords.chart(prefs.showOrderBar, prefs.orderBarPosition)
                            SettingsPage.NOTIFICATIONS -> SettingsWords.notifications(prefs.notifyTrades, prefs.newsReleaseAlertsEnabled, prefs.newsReleaseAlertsImportance)
                            SettingsPage.APPEARANCE -> SettingsWords.appearance(prefs.themeMode, prefs.colourBlind)
                            SettingsPage.ASSISTANT -> aiCfg.displayLabel()
                            SettingsPage.ABOUT -> SettingsWords.about(BuildConfig.BRAND_NAME, BuildConfig.APP_VERSION_NAME)
                            else -> null
                        }
                    },
                    onOpen = { p -> if (p.screen == Screen.Settings) page = SettingsPage.valueOf(p.part) else door?.open?.invoke(Found.Page(p)) },
                )
            }
            SettingsPage.ACCOUNT -> {
                AccountPage(session, prefs, signedIn, links, onInfo)
                SettingsLink("Set-up guide", "Connect your account, keep the app running, how you trade and your rules", links.setupGuide, Modifier.testTag("settings-setup-guide"))
                if (prefs.accounts.isNotEmpty()) SettingsLink("Set up another account", "Connect it and add its rules", links.anotherAccount, Modifier.testTag("settings-another-account"))
            }
            SettingsPage.TRADING -> TradingPage(session, prefs, protections, strategies, links, onInfo, onError, onProtections = { protections = it })
            SettingsPage.CHART -> {
                ChartPage(session, prefs, onInfo, onError)
                SettingsLink("Order flow data", "Gold: connect your own CME data. Bitcoin: from the exchanges, when your brand has it on", { page = SettingsPage.ORDER_FLOW }, Modifier.testTag("settings-orderflow"))
            }
            SettingsPage.ORDER_FLOW -> com.golddesk.mobile.orderflow.GoldDataSetup(onDone = { page = SettingsPage.CHART })
            SettingsPage.NOTIFICATIONS -> NotificationsPage(prefs, signedIn != null, links, onEngineConfigChanged, onInfo)
            SettingsPage.APPEARANCE -> {
                AppearancePage(prefs, tabs, links)
                SettingsLink("Widgets", SettingsWords.widgets(prefs.widgetTrading, prefs.widgetLots, prefs.widgetNearAlerts), { page = SettingsPage.WIDGETS }, Modifier.testTag("settings-widgets"))
            }
            SettingsPage.UPDATES -> UpdatesPage(prefs, update, updating, links, onEngineConfigChanged, onInfo)
            SettingsPage.ASSISTANT -> {
                AssistantPage(session, onInfo)
                // Your own computer's AI is a provider like any other: set up here, picked in the chat.
                if (signedIn != null && hub != null) {
                    var addingComputer by remember { mutableStateOf(false) }
                    if (addingComputer) AddComputer(hub.client, onInfo) { addingComputer = false }
                    else ComputersSection(hub.client, onInfo) { addingComputer = true }
                }
                SettingsLink("Offline voice", SettingsWords.voice(com.golddesk.mobile.voice.TinyVocaVoice.of(context).installed), { page = SettingsPage.VOICE }, Modifier.testTag("settings-voice"))
            }
            SettingsPage.VOICE -> { OfflineVoiceSection(onInfo, showTitle = false); OfflineListeningSection(onInfo) }
            SettingsPage.WIDGETS -> WidgetsPage(prefs, onInfo)
            SettingsPage.ABOUT -> AboutPage(session, prefs, update, updating, links, { page = SettingsPage.UPDATES }, onInfo, onEngineConfigChanged)
        }
        }
    }
    }
}

// ---- Account ---------------------------------------------------------------

@Composable
private fun ColumnScope.AccountPage(session: CoreSession?, prefs: Prefs, signedIn: HubAuthState.SignedIn?, links: SettingsLinks, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val brand = BuildConfig.BRAND_NAME
    val hub = remember { HubRuntime.session(context) }
    val syncState by com.golddesk.mobile.hub.AccountConfigSyncer.state.collectAsState()
    var cloudSyncOn by remember { mutableStateOf(com.golddesk.mobile.hub.AccountConfigSyncer.isEnabled(context)) }
    var syncingNow by remember { mutableStateOf(false) }
    if (signedIn != null && hub != null) {
        Text(signedIn.name.ifBlank { signedIn.email }, style = MaterialTheme.typography.titleMedium)
        if (signedIn.name.isNotBlank()) Hint(signedIn.email)
        Gap(4)
        SettingsLink("$brand account", "MT5 accounts with $brand, signals and pushes", links.brandAccount)
        SettingsLink("Sign-in and security", "Password, two-step sign-in and recovery codes", links.security)
        YourData(hub, brand, onInfo)
    } else {
        Hint("Sign in for $brand signals and to connect MT5 accounts.")
        Button(onClick = links.brandAccount, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Sign in") }
    }
    AppLockSettingsSection(prefs = prefs, onInfo = onInfo)
    val accounts = prefs.accounts
    val inUse = prefs.activeAccount
    SettingsLink(
        "MT5 accounts",
        when {
            accounts.isEmpty() -> "None yet. Connect an MT5 account"
            inUse != null && inUse.mtLogin > 0 -> "${accounts.size} on this phone · ${inUse.mtLogin} in use"
            else -> "${accounts.size} on this phone"
        },
        links.mt5Accounts,
    )
    SeveralAccountsSetting(prefs, session, onInfo)
    var reports by remember { mutableStateOf(prefs.deviceLogsEnabled) }
    Box(Modifier.testTag("settings-device-logs")) {
        ToggleRow(
            "Send app reports to $brand",
            "Order results, refused orders, broker link drops, daily target changes and an hourly balance check, so $brand support can see why a trade did or did not happen. Never your passwords. Kept 30 days.",
            reports,
        ) { reports = it; prefs.deviceLogsEnabled = it }
    }
    if (signedIn != null && hub != null) {
        Gap(4)
        Box(Modifier.testTag("settings-account-cloud-sync")) {
            ToggleRow(
                "Keep this account the same everywhere",
                "What you set here for this MT5 account (channels, strategies, risk and trade management) is the same on the website and your other devices, and what you set there comes here. Your broker password and API keys never leave this phone.",
                cloudSyncOn,
            ) { on ->
                cloudSyncOn = on
                com.golddesk.mobile.hub.AccountConfigSyncer.setEnabled(context, on)
            }
        }
        val syncSummary = when {
            syncState.error != null -> syncState.error!!
            syncState.accountId != null && syncState.version > 0 ->
                "Account ${syncState.login} · version ${syncState.version} · ${syncState.lastDirection}" +
                    if (syncState.note.isNotBlank()) " · ${syncState.note}" else ""
            else -> "Waiting for next sync pass on your connected MT5 account."
        }
        Hint(syncSummary)
        if (cloudSyncOn && session != null) {
            OutlinedButton(
                enabled = !syncingNow,
                onClick = {
                    syncingNow = true
                    scope.launch {
                        val res = runCatching { com.golddesk.mobile.hub.AccountConfigSyncer.syncNow(context, session.client) }
                        syncingNow = false
                        res.onSuccess { st ->
                            onInfo(st.error ?: st.lastDirection.ifBlank { "Account settings synced" })
                        }.onFailure { err ->
                            onInfo("Sync failed: ${err.message ?: "could not reach hub"}")
                        }
                    }
                },
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
            ) { Text(if (syncingNow) "Syncing…" else "Sync account settings now") }
        }
    }
    if (signedIn != null && hub != null) {
        var shareStats by remember(signedIn.email) { mutableStateOf(true) }
        var statsBusy by remember { mutableStateOf(false) }
        LaunchedEffect(signedIn.email) {
            runCatching { hub.client.getStatsConsent() }.onSuccess { shareStats = it }
        }
        Gap(8)
        SwitchLine(
            "Share anonymised platform stats",
            "Includes closed trade symbol, lot size, currency, and net P/L in 100% anonymised totals (zero name, email, or account number). Turn off anytime per our Terms.",
            shareStats,
        ) { next ->
            if (!statsBusy) {
                statsBusy = true
                shareStats = next
                scope.launch {
                    runCatching { hub.client.setStatsConsent(next) }
                        .onSuccess {
                            shareStats = it
                            onInfo(if (it) "Anonymised platform stats enabled" else "Opted out of anonymised platform stats")
                        }
                        .onFailure {
                            shareStats = !next
                            onInfo(it.message ?: "Could not update anonymised stats setting")
                        }
                    statsBusy = false
                }
            }
        }
        Gap(8)
        OutlinedButton(onClick = { scope.launch { hub.signOut(); onInfo("Signed out of $brand") } }, modifier = Modifier.fillMaxWidth().settingSpot("Sign out").heightIn(min = MinTap)) {
            Text("Sign out of $brand")
        }
        Hint("Your MT5 accounts stay on this phone.")
    }
}

// ---- Trading ---------------------------------------------------------------

@Composable
private fun ColumnScope.TradingPage(
    session: CoreSession?,
    prefs: Prefs,
    protections: Protections?,
    strategies: List<Strategy>?,
    links: SettingsLinks,
    onInfo: (String) -> Unit,
    onError: (Throwable) -> Unit,
    onProtections: (Protections) -> Unit,
) {
    var open by remember { mutableStateOf<String?>(null) }
    fun toggle(key: String) { open = if (open == key) null else key }
    var oneClick by remember { mutableStateOf(prefs.oneClick) }
    var askOneClick by remember { mutableStateOf(false) }
    var protection by remember { mutableStateOf(prefs.quickTradeProtection) }
    var sizeLine by remember { mutableStateOf(SettingsWords.size(prefs.quickTrade("GLOBAL"))) }
    Hint("How trades go out, and what protects the account.")
    SwitchLine("1-click trading", "Buy and Sell on the chart send at once, with no confirmation.", oneClick) {
        if (it) askOneClick = true else { prefs.oneClick = false; oneClick = false }
    }
    if (askOneClick) OneClickDialog(session?.let(::accountWords).orEmpty(), null, onYes = { prefs.oneClick = true; oneClick = true; askOneClick = false }, onNo = { askOneClick = false })
    SwitchLine("Add a stop and target to quick trades", "Uses the distances in Order size. Off: quick trades go with neither.", protection) {
        prefs.quickTradeProtection = it; protection = it
    }
    Gap(4)
    Fold("Order size", sizeLine, open == "size", { toggle("size") }) {
        var sizingSymbol by remember { mutableStateOf("GLOBAL") }
        val markets = rememberMarkets(session)
        // "GLOBAL" is the stored key of the sizing every market shares; the reader sees "Every market".
        fun sizingLabel(symbol: String) = if (symbol == "GLOBAL") "Every market" else markets.label(symbol)
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            val sized = if (markets.restricted) markets.symbols else (DefaultMarkets.LIST + session?.state?.specs.orEmpty().keys).distinct()
            for (symbol in listOf("GLOBAL") + sized) {
                FilterChip(selected = sizingSymbol == symbol, onClick = { sizingSymbol = symbol }, label = { Text(sizingLabel(symbol)) }, modifier = Modifier.heightIn(min = MinTap))
            }
        }
        QuickTradeSettings(prefs, sizingSymbol, label = sizingLabel(sizingSymbol), switches = false) {
            sizeLine = SettingsWords.size(prefs.quickTrade("GLOBAL")) }
    }
    Fold("Protections", protections?.let(::protectionsSummary) ?: if (session == null) "Connect an MT5 account first" else "Loading…", open == "protections", { toggle("protections") }) {
        when {
            session == null -> Hint("Connect an MT5 account to change its protections.")
            protections == null -> Hint("Loading the protections…")
            else -> ProtectionsEditor(protections, save = { session.client.saveProtections(it) }, onSaved = onProtections, onInfo = onInfo, onError = onError, currency = session.state?.currency.orEmpty())
        }
    }
    if (session != null) Fold("Small-account execution", "For an account below the broker's smallest lot", open == "small", { toggle("small") }) {
        LowAccountOverrideCard(session)
    }
    if (session != null) Fold("Backtest tick recording", "Save live ticks for tick-by-tick backtests (off by default)", open == "ticks", { toggle("ticks") }) {
        val tickScope = rememberCoroutineScope()
        var recordTicks by remember(session) { mutableStateOf(false) }
        var tickStore by remember(session) { mutableStateOf("") }
        var loadedTicks by remember(session) { mutableStateOf(false) }
        LaunchedEffect(session) {
            runCatching { session.client.settings() }.onSuccess { s ->
                recordTicks = s.recordTicks
                tickStore = s.tickStore
                loadedTicks = true
            }
        }
        if (!loadedTicks) {
            Hint("Loading tick recording settings…")
        } else {
            ToggleRow(
                "Record live ticks",
                "Writes complete broker days to the tick store for real-tick backtests. Off by default.",
                recordTicks,
            ) { on ->
                recordTicks = on
                tickScope.launch {
                    runCatching {
                        val raw = session.client.rawSettingsJson()
                        session.client.putRawSettingsJson(
                            kotlinx.serialization.json.JsonObject(raw + ("record_ticks" to kotlinx.serialization.json.JsonPrimitive(on))),
                        )
                        onInfo(if (on) "Tick recording turned on." else "Tick recording turned off.")
                    }.onFailure(onError)
                }
            }
            androidx.compose.material3.OutlinedTextField(
                value = tickStore,
                onValueChange = { tickStore = it },
                label = { Text("Tick store folder") },
                placeholder = { Text("Leave blank to use default") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedButton(
                onClick = {
                    tickScope.launch {
                        runCatching {
                            val raw = session.client.rawSettingsJson()
                            session.client.putRawSettingsJson(
                                kotlinx.serialization.json.JsonObject(raw + ("tick_store" to kotlinx.serialization.json.JsonPrimitive(tickStore.trim()))),
                            )
                            onInfo("Tick store folder saved.")
                        }.onFailure(onError)
                    }
                },
                modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
            ) { Text("Save tick store folder") }
        }
    }
    Gap(4)
    SettingsLink("Strategy lab", strategies?.let { strategiesLine(it, prefs.hiddenPresets) } ?: "Turn strategies on or off, or make your own", links.strategies)
    SettingsLink("Trade management", "Breakeven, trailing and layering", links.tradeManagement)
}

/** "2 of 5 on": the Talyon strategies and your own, together. */
internal fun strategiesLine(list: List<Strategy>, hidden: Set<String> = emptySet()): String {
    val presets = LocalStrategies.Preset.values().filter { it.id !in hidden }
    val own = list.filter { it.entry.kind != LocalStrategies.KIND }
    val on = presets.count { LocalStrategies.isOn(it, list) } + own.count { it.enabled }
    return "$on of ${presets.size + own.size} on"
}

// ---- Chart -----------------------------------------------------------------

@Composable
private fun ColumnScope.ChartPage(session: CoreSession?, prefs: Prefs, onInfo: (String) -> Unit, onError: (Throwable) -> Unit, ) {
    val scope = rememberCoroutineScope()
    var shown by remember { mutableStateOf(prefs.showOrderBar) }
    var position by remember { mutableStateOf(prefs.orderBarPosition) }
    var news by remember { mutableStateOf(prefs.newsOnChart) }
    Hint("How the chart looks when it opens.")
    SwitchLine("One-click trade bar", "Sell and Buy with the size between them.", shown) {
        prefs.showOrderBar = it; shown = it
    }
    if (shown) Segments(listOf("top" to "Top", "bottom" to "Bottom", "chart" to "On the chart"), position) {
        prefs.orderBarPosition = it; position = it
    }
    SwitchLine("News on the chart", "A dashed line at each high-impact release.", news) {
        prefs.newsOnChart = it; news = it
    }
    Hint("Studies, drawings and the candle count are in the chart's ⋮ › Chart settings.")
    if (session != null) {
        var open by remember { mutableStateOf(false) }
        Fold("Chart markup", "Learns from the lines you keep or delete", open, { open = !open }) {
            WhyLink("Retrain after a couple of weeks of kept and deleted lines.", "Chart markup")
            OutlinedButton(onClick = {
                scope.launch {
                    runCatching { session.client.trainRanker() }
                        .onSuccess { onInfo("Ranker retrained on ${it.samples} labels") }
                        .onFailure(onError)
                }
            }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Retrain ranker") }
        }
    }
}

// ---- Notifications ---------------------------------------------------------

@Composable
private fun ColumnScope.NotificationsPage(
    prefs: Prefs,
    signedIn: Boolean,
    links: SettingsLinks,
    onEngineConfigChanged: () -> Unit,
    onInfo: (String) -> Unit,
) {
    val context = LocalContext.current
    val activity = context as? com.golddesk.mobile.MainActivity
    var notifyTrades by remember { mutableStateOf(prefs.notifyTrades) }
    var signalPopup by remember { mutableStateOf(prefs.signalAlertStyle == "popup") }
    var newsEnabled by remember { mutableStateOf(prefs.newsReleaseAlertsEnabled && androidx.core.app.NotificationManagerCompat.from(context).areNotificationsEnabled()) }
    var newsImportance by remember { mutableStateOf(prefs.newsReleaseAlertsImportance) }
    var haptics by remember { mutableStateOf(prefs.haptics) }
    var shakeToReport by remember { mutableStateOf(prefs.shakeToReport) }
    var deskBubble by remember { mutableStateOf(prefs.deskBubble) }
    val newsGeneration = remember { java.util.concurrent.atomic.AtomicInteger(0) }
    DisposableEffect(Unit) { onDispose { newsGeneration.incrementAndGet() } }

    Hint("What reaches your phone, and how.")
    SwitchLine("Fills and closes", "When a position opens or closes, even with the app shut.", notifyTrades) {
        if (!it) { prefs.notifyTrades = false; notifyTrades = false; onEngineConfigChanged() }
        else if (activity == null) onInfo("Open the app to allow notifications.")
        else activity.requestNotificationPermission { granted ->
            prefs.notifyTrades = granted; notifyTrades = granted
            if (granted) onEngineConfigChanged() else onInfo("Allow notifications in Android settings to get fills and closes.")
        }
    }
    SwitchLine("Signals pop up", "While the app is open, a new signal asks at once.", signalPopup) {
        prefs.signalAlertStyle = if (it) "popup" else "discreet"; signalPopup = it
    }
    SwitchLine("News release alerts", "The actual figure against the forecast as it lands.", newsEnabled) { wanted ->
        val generation = newsGeneration.incrementAndGet()
        if (!wanted) { prefs.newsReleaseAlertsEnabled = false; newsEnabled = false; onEngineConfigChanged() }
        else if (activity == null) onInfo("Open the app to allow notifications.")
        else activity.requestNotificationPermission { granted ->
            if (newsGeneration.get() == generation) {
                newsEnabled = granted; prefs.newsReleaseAlertsEnabled = granted
                if (granted) onEngineConfigChanged() else onInfo("Allow notifications in Android settings, then turn release alerts on here.")
            }
        }
    }
    if (newsEnabled) Segments(listOf("high", "medium_high", "all").map { it to SettingsWords.newsImportance(it) }, newsImportance) {
        prefs.newsReleaseAlertsImportance = it; newsImportance = it
    }
    TradeSoundsFold(prefs)
    SwitchLine("Vibrate on actions", "A short buzz when a change goes through.", haptics) {
        prefs.haptics = it; haptics = it; Haptics.enabled = it
    }
    SwitchLine("Shake phone to report an issue", "Shake firmly back and forth while the app is open to report an issue with a screenshot.", shakeToReport) {
        prefs.shakeToReport = it; shakeToReport = it
    }
    SwitchLine("Floating bubble", "Equity and open profit over other apps (Android 11 and up).", deskBubble) {
        prefs.deskBubble = it; deskBubble = it
        if (!it) com.golddesk.mobile.engine.DeskBubble.hide(context)
        onEngineConfigChanged()
    }
    Gap(4)
    // Wake-up pushes are set up on the brand account page; this only says how they stand.
    SettingsLink("Wake-up pushes", SettingsWords.pushes(signedIn, HubPush.status(context)), links.brandAccount)
    WhyLink("They need a push app such as ntfy, from Google Play or F-Droid.", "Wake-up pushes")
}

// ---- Appearance ------------------------------------------------------------

@Composable
private fun ColumnScope.AppearancePage(prefs: Prefs, tabs: List<String>, links: SettingsLinks) {
    var themeMode by remember { mutableStateOf(prefs.themeMode) }
    var colourBlind by remember { mutableStateOf(prefs.colourBlind) }
    Hint("Theme, the colours for up and down, and the bar.")
    Text("Theme", style = MaterialTheme.typography.titleSmall, modifier = Modifier.settingSpot("Theme").padding(top = 4.dp))
    Segments(listOf("system", "light", "dark").map { it to if (it == "system") "Phone" else SettingsWords.theme(it) }, themeMode) {
        themeMode = it; prefs.themeMode = it; Palette.themeMode = it
    }
    SwitchLine("Colour-blind palette", "Blue and orange instead of green and red.", colourBlind) {
        prefs.colourBlind = it; colourBlind = it; Palette.colourBlind = it
    }
    Gap(4)
    SettingsLink("Bottom tabs", SettingsWords.tabs(tabs), links.customiseTabs)
}

// ---- Widgets -----------------------------------------------------------------

/** The home-screen widgets: add each one, customise look/privacy, and trading help guide. */
@Composable
private fun ColumnScope.WidgetsPage(prefs: Prefs, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    var trading by remember { mutableStateOf(prefs.widgetTrading) }
    var lots by remember { mutableStateOf(prefs.widgetLots) }
    var nearAlerts by remember { mutableStateOf(prefs.widgetNearAlerts) }
    var hideBalances by remember { mutableStateOf(prefs.widgetHideBalances) }
    var showSession by remember { mutableStateOf(prefs.widgetShowSession) }
    var compact by remember { mutableStateOf(prefs.widgetCompact) }
    var style by remember { mutableStateOf(prefs.widgetStyle) }
    var accent by remember { mutableStateOf(prefs.widgetAccent) }
    var guideOpen by remember { mutableStateOf(false) }
    var confirmTrading by remember { mutableStateOf(false) }
    val manager = remember { android.appwidget.AppWidgetManager.getInstance(context) }
    val canPin = remember { runCatching { manager.isRequestPinAppWidgetSupported }.getOrDefault(false) }
    val sessionNow = remember { com.golddesk.mobile.widget.TradingCoachModel.sessionAt(System.currentTimeMillis()) }

    Hint("Put your account, trades, live sessions, risk guard and markets on the home screen. Widgets update live while the engine runs and mark Stale when numbers are old.")
    KeyValue("Current session", "${sessionNow.name} (${sessionNow.ukClock}) · ${sessionNow.nextEvent}")

    Gap(6)
    Text("Appearance & Privacy", style = MaterialTheme.typography.titleSmall)
    Text("Card style", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.settingSpot("Card style").padding(top = 4.dp))
    Segments(com.golddesk.mobile.widget.WidgetTheme.STYLES, style) {
        style = it; prefs.widgetStyle = it
        com.golddesk.mobile.widget.WidgetData.refreshWidgets(context)
    }
    Text("Accent colour", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.settingSpot("Accent colour").padding(top = 6.dp))
    Segments(com.golddesk.mobile.widget.WidgetTheme.ACCENTS, accent) {
        accent = it; prefs.widgetAccent = it
        com.golddesk.mobile.widget.WidgetData.refreshWidgets(context)
    }
    SwitchLine(
        "Hide balances (Privacy mode)",
        "Masks exact equity and monetary P/L with •••• on home-screen widgets while keeping status, %, and risk guard visible.",
        hideBalances,
    ) { on ->
        hideBalances = on; prefs.widgetHideBalances = on
        com.golddesk.mobile.widget.WidgetData.refreshWidgets(context)
    }
    SwitchLine(
        "Show active session & countdown",
        "Adds a compact UK session clock (Asia, London, LDN/NY Overlap, NY, Rollover) to tall Account, Guard, and Chart widgets.",
        showSession,
    ) { on ->
        showSession = on; prefs.widgetShowSession = on
        com.golddesk.mobile.widget.WidgetData.refreshWidgets(context)
    }
    SwitchLine(
        "Compact rows",
        "Fits more rows into Open trades, Markets, and Watchlist widgets.",
        compact,
    ) { on ->
        compact = on; prefs.widgetCompact = on
        com.golddesk.mobile.widget.WidgetData.refreshWidgets(context)
    }

    Gap(8)
    Text("Add to home screen", style = MaterialTheme.typography.titleSmall, modifier = Modifier.settingSpot("Add to home screen").padding(top = 4.dp))
    if (!canPin) Hint("Your launcher cannot add widgets from here. Touch and hold the home screen, choose Widgets, then find ${BuildConfig.BRAND_NAME}.")
    WidgetChoices.forEach { (name, desc, receiver) ->
        val placedCount = remember(receiver) {
            runCatching { manager.getAppWidgetIds(android.content.ComponentName(context, receiver)).size }.getOrDefault(0)
        }
        val suffix = if (placedCount > 0) " ($placedCount placed)" else ""
        OutlinedButton(
            onClick = {
                val ok = canPin && runCatching { manager.requestPinAppWidget(android.content.ComponentName(context, receiver), null, null) }.getOrDefault(false)
                onInfo(if (ok) "Your launcher will ask where to put the $name widget." else "Touch and hold the home screen, choose Widgets, then find ${BuildConfig.BRAND_NAME}.")
            },
            enabled = canPin,
            modifier = Modifier.fillMaxWidth().testTag("widget-add-" + name.lowercase().replace(' ', '-')),
        ) { Text("Add $name$suffix") }
        Hint(desc)
    }
    Gap(8)
    Text("Chart widget", style = MaterialTheme.typography.titleSmall)
    SwitchLine(
        "Trade from the chart widget",
        "Shows Buy and Sell on the chart widget. A first tap only asks \"Tap again to buy\"; the order goes only on a second tap within 3 seconds. Stop and target come from your Trading settings.",
        trading,
    ) { on ->
        if (on) confirmTrading = true else {
            trading = false; prefs.widgetTrading = false
            com.golddesk.mobile.widget.WidgetData.refreshWidgets(context)
        }
    }
    if (trading) {
        Text("Size sent from the widget", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(top = 4.dp))
        Segments(listOf(0.01, 0.02, 0.05, 0.10).map { it to com.golddesk.mobile.widget.TapAgain.lots(it) }, lots) {
            lots = it; prefs.widgetLots = it
            com.golddesk.mobile.widget.WidgetData.refreshWidgets(context)
        }
        Hint("Illustrative Gold sizing check: ${com.golddesk.mobile.widget.TradingCoachModel.goldLotRiskExample(lots, 50)}.")
    }
    Gap(8)
    Text("Strategy watch widget", style = MaterialTheme.typography.titleSmall)
    SwitchLine(
        "Tell me when a strategy is near",
        "A notice when a watched strategy comes near its setup, while the strategy watch widget is on your home screen. It never places a trade.",
        nearAlerts,
    ) { on ->
        nearAlerts = on; prefs.widgetNearAlerts = on
    }
    Gap(8)
    Fold(
        "Widget setup & trading help guide",
        "Illustrative home-screen layouts and how each widget supports disciplined decisions.",
        guideOpen,
        { guideOpen = !guideOpen },
    ) {
        Hint("• Intraday Gold / Indices desk: place Risk Guard (top) + Sessions & Coach + Chart (M15) + Markets (Gold & Indices pack). Keeps daily loss budget and London/NY overlap visible before every entry.")
        Hint("• Swing / H4 top-down desk: place Sessions & Coach (Price action focus) + Strategy Watch + Markets (H4 levels check). Tap any strategy row to inspect zones before acting manually.")
        Hint("• Public / travel privacy: enable Hide balances above so equity and P/L mask to •••• while keeping Risk Guard %, session clock, and market prices readable.")
        Hint("• Reconfigure anytime: long-press Markets, Chart, or Sessions & Coach on your home screen and tap the settings icon to swap symbols, timeframe, or coaching focus.")
        Hint("Educational and testing tools only — not financial advice. Nothing beats manual trading judgment; widgets, alerts, and strategies can lag or contain bugs.")
    }
    if (confirmTrading) {
        AlertDialog(
            onDismissRequest = { confirmTrading = false },
            title = { Text("Trade from the home screen?") },
            text = {
                Text("Buy and Sell will show on the chart widget, so a trade can be sent without opening the app. Each order needs two taps on the same button within 3 seconds, and uses ${com.golddesk.mobile.widget.TapAgain.lots(lots)} lots with your usual stop and target.")
            },
            confirmButton = {
                Button(onClick = {
                    confirmTrading = false; trading = true; prefs.widgetTrading = true
                    com.golddesk.mobile.widget.WidgetData.refreshWidgets(context)
                }, modifier = Modifier.testTag("widget-trading-confirm")) { Text("Turn on") }
            },
            dismissButton = { TextButton(onClick = { confirmTrading = false }) { Text("Keep off") } },
        )
    }
}

private val WidgetChoices: List<Triple<String, String, Class<*>>> = listOf(
    Triple("Sessions & Coach", "Live UK session clock, risk discipline check & rotating educational trading tips.", com.golddesk.mobile.widget.TradingCoachWidgetReceiver::class.java),
    Triple("Account", "Equity, today's P/L, account status & optional session strip.", com.golddesk.mobile.widget.AccountWidgetReceiver::class.java),
    Triple("Risk guard", "Daily loss limit progress bar, losing-streak warning & trading status.", com.golddesk.mobile.widget.GuardWidgetReceiver::class.java),
    Triple("Open trades", "Live open positions with missing-stop warnings, or closed P/L today.", com.golddesk.mobile.widget.TradesWidgetReceiver::class.java),
    Triple("Markets", "1–6 markets you pick with sparklines and 1-tap starter packs.", com.golddesk.mobile.widget.MarketsWidgetReceiver::class.java),
    Triple("Chart", "Live candle chart with entry lines and optional 2-tap order bar.", com.golddesk.mobile.widget.ChartWidgetReceiver::class.java),
    Triple("Strategy watch", "Watched strategies ranked by setup proximity (read-only).", com.golddesk.mobile.widget.StrategyWatchWidgetReceiver::class.java),
    Triple("Watchlist", "Full watchlist table with today's % change.", com.golddesk.mobile.widget.WatchlistWidgetReceiver::class.java),
)

// ---- App updates -----------------------------------------------------------

internal fun formatBuildInfo(revision: String = BuildConfig.BUILD_REVISION, buildStampSec: Long = BuildConfig.BUILD_STAMP): String {
    val rev = revision.trim().take(8)
    val date = if (buildStampSec > 0L) {
        val fmt = java.text.SimpleDateFormat("d MMM yyyy, HH:mm 'UTC'", java.util.Locale.UK).apply {
            timeZone = java.util.TimeZone.getTimeZone("UTC")
        }
        fmt.format(java.util.Date(buildStampSec * 1000L))
    } else ""
    return listOf(rev, date).filter { it.isNotBlank() }.joinToString(" · ").ifBlank { "#$buildStampSec" }
}

@Composable
private fun ColumnScope.UpdatesPage(
    prefs: Prefs,
    update: AppRelease?,
    updating: Boolean,
    links: SettingsLinks,
    onEngineConfigChanged: () -> Unit,
    onInfo: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var autoUpdate by remember { mutableStateOf(prefs.autoUpdateCheck) }
    var checking by remember { mutableStateOf(false) }
    // Test builds: the switch shows only to holders of app.test_builds, asked
    // of the hub each time this page opens (the hub enforces it).
    val testBuilds = remember { com.golddesk.mobile.data.TestBuilds(context) }
    var testAllowed by remember { mutableStateOf(testBuilds.allowed) }
    var testOn by remember { mutableStateOf(testBuilds.switchedOn) }
    LaunchedEffect(Unit) { testAllowed = testBuilds.refresh(HubRuntime.session(context)) }
    KeyValue("Version", BuildConfig.APP_VERSION_NAME)
    KeyValue("Build", formatBuildInfo())
    KeyValue("Channel", if (testAllowed && testOn) "Test builds" else "Stable")
    if (update != null) {
        if (com.golddesk.mobile.data.Updater.required(update, BuildConfig.APP_VERSION_CODE)) Hint(UPDATE_REQUIRED_WORDS)
        val sizeMb = if (update.size > 0L) " · ${update.size / 1_000_000} MB" else ""
        Button(enabled = !updating, onClick = links.installUpdate, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
            Text(if (updating) "Updating…" else "Install ${update.versionName.ifBlank { "update" }}$sizeMb")
        }
        WhyLink("On Android 12 and later it usually installs without asking; older phones ask you to confirm.", "Installing")
    } else {
        Hint("This is the newest build.")
        OutlinedButton(
            enabled = !checking,
            onClick = {
                checking = true
                scope.launch {
                    val found = runCatching { links.checkUpdate() }.getOrNull()
                    checking = false
                    onInfo(if (found != null) "Update available: ${found.versionName}" else "You're on the latest build (${BuildConfig.APP_VERSION_NAME})")
                }
            },
            modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
        ) {
            Text(if (checking) "Checking…" else "Check for updates now")
        }
    }
    SwitchLine("Tell me about updates", "Newer builds download on Wi-Fi and install while nothing is trading, or a notification says one is ready.", autoUpdate) {
        prefs.autoUpdateCheck = it; autoUpdate = it
        if (!it) com.golddesk.mobile.data.UpdateWorker.cancel(context)
    }
    if (testAllowed) SwitchLine("Test builds", "Get unfinished builds before everyone else.", testOn) {
        testBuilds.switchedOn = it; testOn = it
        onEngineConfigChanged()
    }
}

// ---- About -----------------------------------------------------------------

@Composable
private fun ColumnScope.AboutPage(
    session: CoreSession?,
    prefs: Prefs,
    update: AppRelease?,
    updating: Boolean,
    links: SettingsLinks,
    onOpenUpdates: () -> Unit,
    onInfo: (String) -> Unit,
    onEngineConfigChanged: () -> Unit,
) {
    val context = LocalContext.current
    val testBuilds = remember { com.golddesk.mobile.data.TestBuilds(context) }
    val channelLabel = if (testBuilds.allowed && testBuilds.switchedOn) "Test builds" else "Stable"
    val buildSummary = remember { formatBuildInfo() }
    val tdlibBundled = remember {
        runCatching {
            java.io.File(context.applicationInfo.nativeLibraryDir, "libtdjson.so").exists()
        }.getOrDefault(false)
    }
    val engineModeLabel = if (prefs.engineMode == "phone") "On-device Rust core (gd-core)" else "Remote desk"
    val engineStatus = when {
        session?.connected == true -> {
            val login = session.state?.login ?: 0L
            if (login > 0L) "Connected · #$login" else "Connected"
        }
        prefs.isCoreConfigured -> "Standby"
        else -> "Not connected"
    }
    val hubHost = HubRuntime.hubUrl(context).substringAfter("://").trimEnd('/').ifBlank { "—" }
    val deviceName = "${android.os.Build.MANUFACTURER} ${android.os.Build.MODEL}".trim()
    val androidLabel = "Android ${android.os.Build.VERSION.RELEASE} (API ${android.os.Build.VERSION.SDK_INT})"

    SectionTitle("App & build")
    KeyValue("App", BuildConfig.BRAND_NAME)
    KeyValue("Version", BuildConfig.APP_VERSION_NAME)
    KeyValue("Build", buildSummary)
    KeyValue("Package", context.packageName)
    KeyValue("Channel", channelLabel)
    KeyValue("Updates", if (update != null) "Update ready (${update.versionName})" else "Up to date")
    if (update != null) {
        Button(enabled = !updating, onClick = links.installUpdate, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
            Text(if (updating) "Updating…" else "Install ${update.versionName.ifBlank { "update" }}")
        }
    } else {
        OutlinedButton(onClick = onOpenUpdates, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) {
            Text("Check for updates")
        }
    }

    Gap(8)
    SectionTitle("Engine & device")
    KeyValue("Trading engine", engineModeLabel)
    KeyValue("Status", engineStatus)
    KeyValue("Telegram client", if (tdlibBundled) "Native TDLib bundled" else "Cloud relay")
    KeyValue("Server", hubHost)
    KeyValue("Device", deviceName)
    KeyValue("OS", androidLabel)

    Gap(8)
    SectionTitle("Connection check")
    Text(
        "Can't connect your MT5 account, or no balance shows? Run this. It tests this phone's internet, ${BuildConfig.BRAND_NAME} and your broker, and sends the result to ${BuildConfig.BRAND_NAME} support when you are signed in. It never includes a password.",
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    ConnectionCheckCard(prefs, session)

    Gap(8)
    SectionTitle("Support & downloads")
    val supportText = remember(buildSummary, channelLabel, engineStatus, tdlibBundled, hubHost) {
        buildString {
            appendLine("App: ${BuildConfig.BRAND_NAME} ${BuildConfig.APP_VERSION_NAME}")
            appendLine("Build: $buildSummary (stamp ${BuildConfig.BUILD_STAMP})")
            appendLine("Package: ${context.packageName} · Channel: $channelLabel")
            appendLine("Engine: $engineModeLabel ($engineStatus)")
            appendLine("Telegram: ${if (tdlibBundled) "Native TDLib" else "Cloud relay"} · Hub: $hubHost")
            append("Device: $deviceName · $androidLabel")
        }
    }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedButton(
            onClick = {
                val cm = context.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as? android.content.ClipboardManager
                cm?.setPrimaryClip(android.content.ClipData.newPlainText("App info", supportText))
                onInfo("Copied support details")
            },
            modifier = Modifier.weight(1f).heightIn(min = MinTap),
        ) { Text("Copy info") }
        // Only a brand with a website of its own has somewhere to send people.
        if (BuildConfig.BRAND_WEBSITE.isNotEmpty()) OutlinedButton(
            onClick = {
                val url = BuildConfig.BRAND_WEBSITE + "/app"
                runCatching {
                    context.startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(url)))
                }
            },
            modifier = Modifier.weight(1f).heightIn(min = MinTap),
        ) { Text("Web & Desktop") }
    }

    Gap(8)
    SectionTitle("Licences & notice")
    Hint("Titles are set in Fraunces under the SIL Open Font License 1.1. Powered by the native Rust trading core and open-source libraries.")
    Gap(8)
    RiskDisclaimerText(BuildConfig.BRAND_NAME)

    if (BuildConfig.DEVELOPER_OPTIONS) {
        var open by remember { mutableStateOf(false) }
        Gap(8)
        Fold("Developer", "Debug build · $hubHost", open, { open = !open }) {
            DeveloperHubField { onInfo("Hub saved"); onEngineConfigChanged() }
            Hint("A desk by address: MT5 accounts › Connect an MT5 account › Connect a desk instead.")
        }
    }
}

// ---- protections -------------------------------------------------------------

/** One line of what the protections do now, in the RN app's words (protectionsSummary). */
internal fun protectionsSummary(p: Protections): String = listOfNotNull(
    if (p.accountRiskCapPct > 0) "risk cap ${plainNumber(p.accountRiskCapPct)}%" else "no risk cap",
    if (p.signalDailyLossPct > 0) "daily loss stop ${plainNumber(p.signalDailyLossPct)}%" else "no daily loss stop",
    if (p.dailyTargetEnabled) "daily target ${plainNumber(p.dailyTargetPct)}%" else null,
    if (p.closeInProfitEnabled) "closes all when in profit" else null,
    if (p.newsBlackoutEnabled) "pauses around big news" else null,
).joinToString(" · ").replaceFirstChar { it.uppercase() }

/** How many of the controls under More options differ from their defaults. */
internal fun hiddenProtectionsChanged(p: Protections): Int {
    val d = Protections()
    return listOf(
        p.allowHedging != d.allowHedging, p.forbidHedging != d.forbidHedging,
        p.signalsKeepAllLayers != d.signalsKeepAllLayers, p.signalsIgnoreRiskCap != d.signalsIgnoreRiskCap,
        p.qualityGateEnabled != d.qualityGateEnabled, p.autoCullEnabled != d.autoCullEnabled,
        p.driftMonitorEnabled != d.driftMonitorEnabled, p.maxQuoteAgeMs != d.maxQuoteAgeMs,
        p.currencyExposureCapPct != d.currencyExposureCapPct, p.accountMaxLeverage != d.accountMaxLeverage,
    ).count { it }
}

/**
 * Every protection the engine has, as switches and steppers on a draft,
 * saved together with one button. A cap or a loss limit of 0 is off; turning
 * one back on brings back the last value it had. The stale-price check has
 * no switch: it stays on, only its age can change.
 */
@Composable
internal fun ProtectionsEditor(
    initial: Protections,
    save: suspend (Protections) -> Protections,
    onSaved: (Protections) -> Unit,
    onInfo: (String) -> Unit,
    onError: (Throwable) -> Unit,
    currency: String = "",
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var now by remember { mutableStateOf(initial) }
    var d by remember { mutableStateOf(initial) }
    var saving by remember { mutableStateOf(false) }
    var lastCap by remember { mutableStateOf(initial.accountRiskCapPct.takeIf { it > 0 } ?: 5.0) }
    var lastTradeCash by remember { mutableStateOf(initial.maxTradeRiskCash.takeIf { it > 0 } ?: 5.0) }
    var lastTradePct by remember { mutableStateOf(initial.maxTradeRiskPct.takeIf { it > 0 } ?: 10.0) }
    var lastLoss by remember { mutableStateOf(initial.signalDailyLossPct.takeIf { it > 0 } ?: 5.0) }
    val editable = !saving
    fun edit(next: Protections) { d = next }

    // The five most people change; the rest under More options.
    SwitchLine("Risk cap", "Refuse new trades past this share of equity at risk.", d.accountRiskCapPct > 0, editable) { on ->
        if (!on && d.accountRiskCapPct > 0) lastCap = d.accountRiskCapPct
        edit(d.copy(accountRiskCapPct = if (on) lastCap else 0.0))
    }
    if (d.accountRiskCapPct > 0) StepperLine("Most at risk at once", d.accountRiskCapPct, step = 0.5, min = 0.5, max = 100.0, unit = "%", enabled = editable) {
        lastCap = it; edit(d.copy(accountRiskCapPct = it))
    }

    SwitchLine("Max risk per trade (%)", "Refuses any trade that would lose more than this share of the account at its stop, even at the smallest size. A trade you place without a stop is not covered.", d.maxTradeRiskPct > 0, editable) { on ->
        if (!on && d.maxTradeRiskPct > 0) lastTradePct = d.maxTradeRiskPct
        edit(d.copy(maxTradeRiskPct = if (on) lastTradePct else 0.0))
    }
    if (d.maxTradeRiskPct > 0) StepperLine("Most on one trade", d.maxTradeRiskPct, step = 0.5, min = 0.5, max = 100.0, unit = "%", enabled = editable) {
        lastTradePct = it; edit(d.copy(maxTradeRiskPct = it))
    }
    if (d.maxTradeRiskPct > 0) Hint(CAP_NOTE)

    SwitchLine("Max risk per trade (cash)", "Blocks wide-stop strategies, signals, or manual entries above this cash loss before they reach the broker.", d.maxTradeRiskCash > 0, editable) { on ->
        if (!on && d.maxTradeRiskCash > 0) lastTradeCash = d.maxTradeRiskCash
        edit(d.copy(maxTradeRiskCash = if (on) lastTradeCash else 0.0))
    }
    if (d.maxTradeRiskCash > 0) StepperLine("Ceiling per trade", d.maxTradeRiskCash, step = 1.0, min = 1.0, max = 10_000.0, unit = if (currency.isBlank()) "" else " $currency", enabled = editable) {
        lastTradeCash = it; edit(d.copy(maxTradeRiskCash = it))
    }
    if (d.maxTradeRiskCash > 0) Hint(CAP_NOTE)

    SwitchLine("Daily loss stop", "No new signal or strategy trades once the day is down this much.", d.signalDailyLossPct > 0, editable) { on ->
        if (!on && d.signalDailyLossPct > 0) lastLoss = d.signalDailyLossPct
        edit(d.copy(signalDailyLossPct = if (on) lastLoss else 0.0))
    }
    if (d.signalDailyLossPct > 0) StepperLine("Stop after a loss of", d.signalDailyLossPct, step = 0.5, min = 0.5, max = 100.0, unit = "%", enabled = editable) {
        lastLoss = it; edit(d.copy(signalDailyLossPct = it))
    }

    SwitchLine("Daily target", "Bank the day once it is up this much.", d.dailyTargetEnabled, editable) {
        edit(d.copy(dailyTargetEnabled = it))
    }
    if (d.dailyTargetEnabled) StepperLine("Target", d.dailyTargetPct, step = 0.5, min = 0.5, max = 100.0, unit = "%", enabled = editable) {
        edit(d.copy(dailyTargetPct = it))
    }

    SwitchLine("Close all when in profit", "Close every open trade once together they are up this much, after swap and commission. A target of 0 is not used; with both set, whichever comes first.", d.closeInProfitEnabled, editable) {
        edit(d.copy(closeInProfitEnabled = it))
    }
    if (d.closeInProfitEnabled) {
        StepperLine("Target ($)", d.closeInProfitCash, step = 5.0, min = 0.0, max = 1_000_000.0, enabled = editable) {
            edit(d.copy(closeInProfitCash = it))
        }
        StepperLine("Target (% of equity)", d.closeInProfitPct, step = 0.5, min = 0.0, max = 100.0, unit = "%", enabled = editable) {
            edit(d.copy(closeInProfitPct = it))
        }
    }

    SwitchLine("Pause around big news", "No new entries around a high-impact release. Also shows news lines on your chart automatically.", d.newsBlackoutEnabled, editable) {
        edit(d.copy(newsBlackoutEnabled = it))
        if (it) Prefs(context).newsOnChart = true
    }
    if (d.newsBlackoutEnabled) {
        StepperLine("Minutes before", d.newsMinutesBefore.toDouble(), step = 5.0, min = 0.0, max = 240.0, unit = " min", enabled = editable) {
            edit(d.copy(newsMinutesBefore = it.toInt()))
        }
        StepperLine("Minutes after", d.newsMinutesAfter.toDouble(), step = 5.0, min = 0.0, max = 240.0, unit = " min", enabled = editable) {
            edit(d.copy(newsMinutesAfter = it.toInt()))
        }
    }

    MoreOptions(changed = hiddenProtectionsChanged(d)) {
        SwitchLine("One direction per symbol", "Refuse a buy while a sell is open on the same market, and the other way round. Turn off to allow hedging.", !d.allowHedging, editable) {
            edit(d.copy(allowHedging = !it))
        }
        SwitchLine("Never hold a buy and a sell", "For accounts that forbid hedging.", d.forbidHedging, editable) {
            edit(d.copy(forbidHedging = it))
        }
        SwitchLine("Trim signal layers to the risk budget", "Drop later layers that would go over budget.", !d.signalsKeepAllLayers, editable) {
            edit(d.copy(signalsKeepAllLayers = !it))
        }
        SwitchLine("Signals may pass the cap at the smallest lot", "Place a minimum-lot signal even over the cap.", d.signalsIgnoreRiskCap, editable) {
            edit(d.copy(signalsIgnoreRiskCap = it))
        }
        SwitchLine("Quality gate", "A strategy without out-of-sample proof does not trade.", d.qualityGateEnabled, editable) {
            edit(d.copy(qualityGateEnabled = it))
        }
        SwitchLine("Take losing channels off Auto", "A channel with a bad record asks you first.", d.autoCullEnabled, editable) {
            edit(d.copy(autoCullEnabled = it))
        }
        SwitchLine("Pause strategies that drift", "Live results well below the backtest switch it to Alert.", d.driftMonitorEnabled, editable) {
            edit(d.copy(driftMonitorEnabled = it))
        }
        StepperLine("Risk on one currency", d.currencyExposureCapPct, step = 0.5, min = 0.0, max = 100.0, unit = "%",
            sentence = "0 is off. Refuse trades past this share of equity on one currency.", enabled = editable) {
            edit(d.copy(currencyExposureCapPct = it))
        }
        StepperLine("Largest total position", d.accountMaxLeverage, step = 1.0, min = 0.0, max = 500.0, unit = "x",
            sentence = "0 is off. Times equity, across every open trade.", enabled = editable) {
            edit(d.copy(accountMaxLeverage = it))
        }
        StepperLine(
            "Refuse prices older than", d.maxQuoteAgeMs / 1000.0, step = 5.0,
            min = Protections.MIN_QUOTE_AGE_MS / 1000.0, max = Protections.MAX_QUOTE_AGE_MS / 1000.0,
            sentence = "Always on: it stops trades on a wrong price.",
            unit = " s", enabled = editable,
        ) { edit(d.copy(maxQuoteAgeMs = (it * 1000).toLong())) }
    }

    Hint("✓ Always on: every stop and target sits at the broker, and a real-money account asks before it is armed.")
    Button(
        enabled = d != now && !saving,
        onClick = {
            saving = true
            scope.launch {
                runCatching { save(d) }
                    .onSuccess { back -> now = back; d = back; onSaved(back); onInfo("Protections saved") }
                    .onFailure(onError)
                saving = false
            }
        },
        modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
    ) { Text(when { saving -> "Saving…"; d != now -> "Save protections"; else -> "Saved" }) }
    if (d != now && !saving) TextButton(onClick = { d = now }, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Undo changes") }
}

// ---- trade sounds ------------------------------------------------------------

/**
 * Trade sounds: one switch, then each event's sound (its default, Other or
 * None) with a ▶ to hear it. Changing one remakes its notification channel,
 * so the sound also plays with the app closed.
 */
@Composable
internal fun TradeSoundsFold(prefs: Prefs) {
    val context = LocalContext.current
    var open by remember { mutableStateOf(false) }
    var enabled by remember { mutableStateOf(prefs.tradeSoundsEnabled) }
    var choices by remember { mutableStateOf(TradeSoundEvent.entries.associateWith { prefs.tradeSound(it) }) }
    Fold("Trade sounds", TradeSounds.summary(enabled, choices), open, { open = !open }) {
        SwitchLine("Play trade sounds", "When the broker confirms an entry, a target, a stop or a change.", enabled) {
            prefs.tradeSoundsEnabled = it; enabled = it
            TradeSoundPlayer.syncChannels(context)
        }
        if (enabled) for (event in TradeSoundEvent.entries) {
            val choice = choices.getValue(event)
            Row(Modifier.fillMaxWidth().padding(top = 6.dp), verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                Text(event.title, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                TextButton(
                    enabled = choice != SoundChoice.NONE,
                    onClick = { TradeSoundPlayer.preview(context, event, choice) },
                    modifier = Modifier.heightIn(min = MinTap).testTag("preview-${event.key}"),
                ) { Text("▶ Play") }
            }
            Segments(SoundChoice.entries.map { it to if (it == SoundChoice.DEFAULT) event.defaultName else it.label }, choice) { next ->
                prefs.setTradeSound(event, next)
                choices = choices + (event to next)
                TradeSoundPlayer.syncChannels(context)
                TradeSoundPlayer.preview(context, event, next)
            }
        }
        WhyLink("Silent mode and Do Not Disturb keep them quiet.", "Trade sounds")
    }
}

/** Said wherever a most-per-trade is set: it is measured at the stop, before costs and jumps. */
internal const val CAP_NOTE = "This limits the planned loss at your stop. Costs and price jumps can take it further."
