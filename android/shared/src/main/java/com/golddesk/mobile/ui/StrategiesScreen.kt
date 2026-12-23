package com.golddesk.mobile.ui

import com.golddesk.mobile.data.RunMode

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.CoreSettings
import com.golddesk.mobile.data.StrategyBuilder
import com.golddesk.mobile.data.StrategyStats
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import com.golddesk.mobile.data.DefaultMarkets

/** Where the Strategy lab is: the list, one strategy, the builder, or one of its two tools. */
internal sealed interface LabPage {
    data object List : LabPage
    data class Detail(val id: String) : LabPage
    /** The builder from [draft]; [editing] when it changes a saved strategy rather than making one. */
    data class Build(val draft: StrategyBuilder.Draft, val editing: Boolean, val fromRead: Boolean = false, val fromLibrary: Boolean = false) : LabPage
    /** A strategy started from English words, or from pasted Pine. */
    data class Read(val pine: Boolean, val seed: String = "") : LabPage
    data object Markets : LabPage
    data object Replay : LabPage
    /** The ready-made strategies, and one of them. */
    data object Library : LabPage
    data class LibraryItem(val id: String) : LabPage
    /** Full Pine Script v4/v5/v6 Studio, dual-mode backtester & optimizer. */
    data class PineStudio(val source: String = "") : LabPage
    /** Pine Script & Strategy Marketplace with verified backtest badges. */
    data object Marketplace : LabPage
}

/**
 * The Strategy lab: one list of every strategy this account can run (the
 * Talyon ones and your own, each once), a page per strategy, and a step-by-
 * step builder for a new one. Each change is written straight to the engine
 * from its live settings, so nothing waits on a screen-wide Save, and turning
 * one on always goes through a sheet that says it trades real money.
 */
@Composable
fun StrategiesScreen(
    session: CoreSession,
    contentPadding: PaddingValues,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
    onOpenChart: (() -> Unit)? = null,
) {
    // Explanations sit behind "Why?" links on every page of the lab.
    androidx.compose.runtime.CompositionLocalProvider(LocalWhyLinks provides true) {
        StrategiesPages(session, contentPadding, onError, onInfo, onOpenChart)
    }
}

@Composable
private fun StrategiesPages(
    session: CoreSession,
    contentPadding: PaddingValues,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
    onOpenChart: (() -> Unit)? = null,
) {
    val scope = rememberCoroutineScope()
    var settings by remember(session) { mutableStateOf<CoreSettings?>(null) }
    var stats by remember(session) { mutableStateOf<Map<String, StrategyStats>>(emptyMap()) }
    var busy by remember(session) { mutableStateOf(false) }
    var page by remember(session) { mutableStateOf<LabPage>(LabPage.List) }
    val typed = remember(session) { androidx.compose.runtime.mutableStateMapOf<Boolean, String>() }
    // A strategy tapped on the strategy watch widget opens at its detail.
    LaunchedEffect(session) {
        AppLinks.strategy.collect { id -> if (id != null) { page = LabPage.Detail(id); AppLinks.strategy.value = null } }
    }
    val spokenStrategy = AssistantBus.strategy
    LaunchedEffect(spokenStrategy) {
        if (!spokenStrategy.isNullOrBlank()) {
            page = LabPage.Read(pine = false, seed = spokenStrategy)
            AssistantBus.strategy = null
        }
    }
    var asking by remember(session) { mutableStateOf<StrategyLabWords.Row?>(null) }
    var menuFor by remember(session) { mutableStateOf<StrategyLabWords.Row?>(null) }
    var deletingRow by remember(session) { mutableStateOf<StrategyLabWords.Row?>(null) }
    var statsTick by remember(session) { mutableStateOf(0) }
    val labContext = androidx.compose.ui.platform.LocalContext.current
    val prefs = remember(labContext) { com.golddesk.mobile.data.Prefs(labContext) }
    // Built-in strategies the owner removed from the list; "Removed strategies" offers them again.
    var hidden by remember { mutableStateOf(prefs.hiddenPresets) }
    var library by remember(session) { mutableStateOf<List<com.golddesk.mobile.data.LibraryStrategy>?>(null) }
    var packs by remember(session) { mutableStateOf<List<com.golddesk.mobile.data.MarketPack>>(emptyList()) }
    var packsLoading by remember(session) { mutableStateOf(true) }
    var hubTab by remember(session) { mutableStateOf("Packs") } // "Active" | "Packs" | "AI"
    var tuningStrategy by remember(session) { mutableStateOf<com.golddesk.mobile.data.Strategy?>(null) }
    var pickingLibrary by remember(session) { mutableStateOf<com.golddesk.mobile.data.LibraryStrategy?>(null) }
    val markets = rememberMarkets(session)
    val label: (String) -> String = remember(markets) { { marketName(markets.label(it)) } }
    val currency = session.state?.currency.orEmpty()
    val armed = session.state?.engine?.armed == true

    // The phone's engine may still be starting (or have no account yet): keep asking, and say why meanwhile.
    var waitingWhy by remember(session) { mutableStateOf<String?>(null) }
    LaunchedEffect(session) {
        while (settings == null) {
            try { settings = session.client.settings(); waitingWhy = null }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { waitingWhy = StrategyLabWords.engineWaiting(e) }
            if (settings == null) delay(3_000)
        }
    }
    // The ready-made strategies are compiled into the engine: no network, so they load as soon as it answers.
    // An older engine without them answers 404: none, and no more asking.
    LaunchedEffect(session) {
        while (library == null) {
            library = try { session.client.strategyLibrary().strategies }
            catch (e: CancellationException) { throw e }
            catch (e: com.golddesk.mobile.data.CoreError) { emptyList() }
            catch (_: Exception) { null }
            if (library == null) delay(3_000)
        }
    }
    LaunchedEffect(session) {
        packsLoading = true
        while (packs.isEmpty()) {
            val loaded = try { session.client.strategyPacks().packs }
            catch (e: CancellationException) { throw e }
            catch (e: com.golddesk.mobile.data.CoreError) { packsLoading = false; break }
            catch (_: Exception) { null }
            if (loaded != null) {
                packs = loaded
                packsLoading = false
                break
            }
            delay(3_000)
        }
    }
    // Start on Active once the user has saved strategies; otherwise lead with Auto Packs.
    LaunchedEffect(settings != null) {
        if (settings?.strategies?.isNotEmpty() == true) hubTab = "Active"
    }
    // Reading a strategy from words or Pine: an older engine answers 404, and the two entry points stay hidden.
    var canRead by remember(session) { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(session) {
        while (canRead == null) {
            canRead = try { session.client.readStrategy(" "); true }
            catch (e: CancellationException) { throw e }
            catch (e: com.golddesk.mobile.data.CoreError) { if (e.code == 404) false else true }
            catch (_: Exception) { null }
            if (canRead == null) delay(3_000)
        }
    }
    // Results follow the account, so they refresh with it rather than on a timer.
    LaunchedEffect(session, session.state?.balance, session.state?.positions?.size, statsTick) {
        try { stats = session.client.strategyStats().associateBy { it.id } } catch (e: CancellationException) { throw e } catch (_: Exception) { }
    }

    /** Write [change] onto the engine's live settings; [done] says what happened. */
    fun write(done: String?, change: (CoreSettings) -> CoreSettings, after: (CoreSettings) -> Unit = {}) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                val saved = session.client.putSettingsPreservingChannels(change(session.client.settings()))
                settings = saved
                statsTick++
                done?.let(onInfo)
                after(saved)
            } catch (e: CancellationException) { throw e } catch (e: Exception) { onError(BacktestDepthWords.plainRefusal(e)) } finally { busy = false }
        }
    }
    fun setMode(row: StrategyLabWords.Row, mode: RunMode) =
        write(when (mode) { RunMode.AUTO -> "${row.name} is on Auto: it places trades itself"; RunMode.ALERT -> "${row.name} is on Alert: it tells you, you place it"; RunMode.OFF -> "${row.name} is off" },
            { StrategyBuilder.withMode(it, row.id, mode, session.state?.specs?.keys.orEmpty()) })

    /**
     * Save a ready-made strategy as its own, always on Alert: it tells you, you
     * place it. A ready-made strategy never starts on Auto; Auto is chosen
     * later on its own page, through the real-money sheet.
     */
    fun useLibrary(st: com.golddesk.mobile.data.Strategy) =
        write("${st.name} is on Alert: it tells you, you place it", { LibraryWords.startOnAlert(it, st) }) { page = LabPage.Detail(st.id) }
    val broker = session.state?.specs?.keys.orEmpty()
    /** Open the market & timeframe picker sheet instead of silently forcing one pair (like GER30). */
    fun tryLibrary(item: com.golddesk.mobile.data.LibraryStrategy) {
        pickingLibrary = item
    }
    pickingLibrary?.let { item ->
        LibraryMarketPickerSheet(
            item = item,
            brokerSymbols = broker,
            busy = busy,
            onAdd = { chosenSymbols, tf ->
                pickingLibrary = null
                val base = LibraryWords.trial(item, chosenSymbols.first(), tf = tf)
                val multi = base.copy(
                    symbols = chosenSymbols,
                    name = if (chosenSymbols.size == 1) "${item.name} (${chosenSymbols.first()})".take(60) else item.name.take(60),
                    autoPauseLosses = 4,
                    autoPauseDrawdownR = 3.0,
                )
                useLibrary(multi)
            },
            onDismiss = { pickingLibrary = null },
        )
    }
    tuningStrategy?.let { toTune ->
        val existingRows = settings?.let { StrategyLabWords.rows(it.strategies, stats, hidden) }.orEmpty()
        QuickStrategyTunerSheet(
            strategy = toTune,
            brokerSymbols = broker,
            busy = busy,
            onSave = { updated ->
                tuningStrategy = null
                val ensured = updated.copy(id = updated.id.ifBlank { StrategyBuilder.newId() })
                write("${ensured.name} saved", { StrategyBuilder.upsert(it, ensured) }) {
                    if (page is LabPage.List) hubTab = "Active"
                }
            },
            onAdvancedEdit = StrategyBuilder.fromStrategy(toTune)?.let { draft ->
                {
                    tuningStrategy = null
                    page = LabPage.Build(draft, editing = existingRows.any { it.id == toTune.id })
                }
            },
            onDismiss = { tuningStrategy = null },
        )
    }
    // The ready-made strategies are in the engine itself: they can be read before the account's settings arrive.
    when (val p = page) {
        LabPage.Library -> { LibraryList(library.orEmpty(), contentPadding, onBack = { page = LabPage.List }, onTry = { tryLibrary(it) }) { page = LabPage.LibraryItem(it) }; return }
        is LabPage.LibraryItem -> {
            val item = library?.firstOrNull { it.id == p.id } ?: run { page = LabPage.Library; return }
            LibraryDetail(item, markets, broker, busy, contentPadding,
                onBack = { page = LabPage.Library }, onUse = { st -> useLibrary(st) },
                onEdit = { d -> page = LabPage.Build(d, editing = false, fromLibrary = true) })
            return
        }
        else -> {}
    }

    val s = settings ?: run {
        Column(Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(top = 8.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(StrategyLabWords.WAITING, style = MaterialTheme.typography.bodyLarge)
            waitingWhy?.let { Hint(it) }
            library?.takeIf { it.isNotEmpty() }?.let { lib ->
                SectionTitle("Ready-made strategies")
                for (item in LibraryWords.ordered(lib).take(3)) LibraryCard(item, onTry = { tryLibrary(item) }) { page = LabPage.LibraryItem(item.id) }
                SettingsLink("All ${lib.size} ready-made strategies", "Tested on gold, bitcoin and the indices", onClick = { page = LabPage.Library })
            }
        }
        return
    }
    OnPageStart(Screen.Strategies::class) { part ->
        page = when (part) {
            "Build" -> {
                val market = markets.offer(s.symbols).firstOrNull() ?: s.symbols.firstOrNull() ?: DefaultMarkets.FIRST
                LabPage.Build(StrategyBuilder.draft("breakout", market, "H1", label(market)), editing = false)
            }
            "Library" -> LabPage.Library
            "Markets" -> LabPage.Markets
            "Replay" -> LabPage.Replay
            else -> { hubTab = part; LabPage.List }
        }
    }
    val rows = StrategyLabWords.rows(s.strategies, stats, hidden)
    /** Delete one of your own, or remove a built-in one from the list (it stops; "Removed strategies" adds it back). */
    fun removeRow(row: StrategyLabWords.Row, after: (CoreSettings) -> Unit = {}) =
        write(if (row.preset != null) "${row.name} removed. Add it back under Removed strategies" else "${row.name} deleted",
            { StrategyBuilder.remove(it, row.id) }) {
            row.preset?.let { p -> hidden = hidden + p.id; prefs.hiddenPresets = hidden }
            after(it)
        }

    asking?.let { row ->
        TurnOnSheet(StrategyLabWords.turnOn(row, armed), onConfirm = { asking = null; setMode(row, RunMode.AUTO) }, onDismiss = { asking = null })
    }
    // Only Auto places real trades by itself, so only Auto asks, once.
    val ask: (StrategyLabWords.Row, RunMode) -> Unit = { row, mode -> if (mode == RunMode.AUTO) asking = row else setMode(row, mode) }

    menuFor?.let { m ->
        val row = rows.firstOrNull { it.id == m.id }
        if (row == null) menuFor = null else StrategyActionsSheet(
            row = row, busy = busy,
            onOpen = { menuFor = null; page = LabPage.Detail(row.id) },
            // Edit and copy only where the builder can read it back, as on the strategy's own page.
            onEdit = row.strategy?.let { StrategyBuilder.fromStrategy(it) }?.let { d -> { menuFor = null; page = LabPage.Build(d, editing = true) } },
            onDuplicate = row.strategy?.takeIf { StrategyBuilder.fromStrategy(it) != null }?.let { st -> {
                menuFor = null
                val copy = StrategyBuilder.duplicate(st)
                write("${copy.name} saved, off", { StrategyBuilder.upsert(it, copy) })
            } },
            onTurnOff = if (row.on) ({ menuFor = null; setMode(row, RunMode.OFF) }) else null,
            onDelete = { menuFor = null; removeRow(row) },
            onDismiss = { menuFor = null },
        )
    }
    deletingRow?.let { target ->
        DestructiveConfirmSheet(
            title = StrategyLabWords.removeWords(target).title,
            body = StrategyLabWords.removeWords(target).body,
            confirm = StrategyLabWords.removeWords(target).confirm,
            onConfirm = {
                deletingRow = null
                removeRow(target)
            },
            onDismiss = { deletingRow = null },
        )
    }
    // One "Build a strategy", three ways in. Each keeps what was typed while another is looked at.
    val ways: @Composable (BuildWay) -> Unit = { now ->
        if (canRead == true) BuildWays(now) { way ->
            page = when (way) {
                BuildWay.STEPS -> {
                    val market = markets.offer(s.symbols).firstOrNull() ?: s.symbols.firstOrNull() ?: DefaultMarkets.FIRST
                    LabPage.Build(StrategyBuilder.draft("breakout", market, "H1", label(market)), editing = false)
                }
                BuildWay.WORDS -> LabPage.Read(pine = false)
                BuildWay.PINE -> LabPage.Read(pine = true)
            }
        }
    }
    BackHandler(enabled = page != LabPage.List) { page = LabPage.List }
    when (val p = page) {
        is LabPage.Detail -> {
            val row = rows.firstOrNull { it.id == p.id } ?: run { page = LabPage.List; return }
            StrategyDetail(
                session = session, row = row, armed = armed, currency = currency, label = label, busy = busy, contentPadding = contentPadding,
                onError = onError, onMode = { mode -> ask(row, mode) }, write = { done, change -> write(done, change) },
                onEdit = { d -> page = LabPage.Build(d, editing = true) },
                onDuplicate = { st ->
                    val copy = StrategyBuilder.duplicate(st)
                    write("${copy.name} saved, off", { StrategyBuilder.upsert(it, copy) }) { page = LabPage.Detail(copy.id) }
                },
                onDelete = { _ -> removeRow(row) { page = LabPage.List } },
                onBack = { page = LabPage.List },
                accountForAll = s.strategiesUseAccountManagement,
                all = s.strategies,
                onRefresh = { scope.launch { runCatching { session.client.settings() }.onSuccess { settings = it } }; statsTick++ },
                accountMoves = { syms -> com.golddesk.mobile.data.StrategyPlan.accountMovesStops(s, syms) },
                onQuickTune = { targetSt -> tuningStrategy = targetSt },
            )
        }
        is LabPage.Build -> StrategyBuilderFlow(
            session = session, start = p.draft, editing = p.editing, markets = markets, watched = s.symbols, label = label,
            armed = armed, contentPadding = contentPadding, onError = onError, fromRead = p.fromRead, fromLibrary = p.fromLibrary,
            accountForAll = s.strategiesUseAccountManagement,
            accountMoves = { syms -> com.golddesk.mobile.data.StrategyPlan.accountMovesStops(s, syms) },
            ways = { if (!p.editing && !p.fromRead && !p.fromLibrary) ways(BuildWay.STEPS) },
            onDone = { id, message -> message?.let(onInfo); scope.launch { runCatching { session.client.settings() }.onSuccess { settings = it } }; statsTick++; page = if (id != null) LabPage.Detail(id) else LabPage.List },
        )
        is LabPage.Read -> androidx.compose.runtime.key(p.pine) { StrategyReadScreen(
            session = session, pine = p.pine, defaultMarket = markets.offer(s.symbols).firstOrNull() ?: s.symbols.firstOrNull() ?: DefaultMarkets.FIRST,
            label = label, contentPadding = contentPadding, initialText = p.seed, onError = onError, onBack = { page = LabPage.List },
            typed = typed[p.pine].orEmpty(), onTyped = { typed[p.pine] = it }, ways = { ways(if (p.pine) BuildWay.PINE else BuildWay.WORDS) },
            onOpen = { d -> page = LabPage.Build(d, editing = false, fromRead = true) },
        ) }
        LabPage.Markets -> MarketsPage(s, markets, busy, contentPadding, onBack = { page = LabPage.List }) { sym -> write("$sym added to the watched markets", { it.copy(symbols = (it.symbols + sym).distinct()) }) }
        LabPage.Library, is LabPage.LibraryItem -> {}
        is LabPage.PineStudio -> PineStudioScreen(
            session = session,
            contentPadding = contentPadding,
            initialSource = p.source,
            initialSymbol = markets.offer(s.symbols).firstOrNull() ?: s.symbols.firstOrNull() ?: DefaultMarkets.FIRST,
            onBack = { page = LabPage.List },
            onApplyToChart = { ov ->
                onInfo("Added \"${ov.title}\" to Chart")
                if (onOpenChart != null) onOpenChart() else page = LabPage.List
            },
            onError = onError,
            onInfo = onInfo,
        )
        LabPage.Marketplace -> MarketplaceScreen(
            contentPadding = contentPadding,
            onBack = { page = LabPage.List },
            onOpenInStudio = { src -> page = LabPage.PineStudio(src) },
            onError = onError,
            onInfo = onInfo,
        )
        LabPage.Replay -> Column(Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 24.dp)) {
            TextButton(onClick = { page = LabPage.List }) { Text("‹ Strategy lab") }
            PortfolioResearchPanel(session, onError)
        }
        LabPage.List -> {
            Column(Modifier.fillMaxSize().padding(contentPadding)) {
                // Clean 3-tab Strategy Hub strip: Active · Auto Packs · AI Finder
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    val tabs = listOf(
                        "Active" to (if (rows.isNotEmpty()) "Active (${rows.size})" else "Active"),
                        "Packs" to "Auto Packs",
                        "AI" to "AI Finder",
                    )
                    for ((key, title) in tabs) {
                        FilterChip(
                            selected = hubTab == key,
                            onClick = { hubTab = key },
                            label = { Text(title, maxLines = 1) },
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
                Column(
                    Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(top = 4.dp, bottom = 20.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    if (!armed) {
                        Text(
                            "▲ Account is disarmed — Alert strategies still notify you, while Auto waits until armed.",
                            style = MaterialTheme.typography.bodySmall,
                            color = WarnAmber,
                        )
                    }

                    when (hubTab) {
                        "Active" -> {
                            if (rows.isEmpty()) {
                                WorkspaceCard {
                                    Text("No strategies added yet", style = MaterialTheme.typography.titleMedium)
                                    Hint("Skip the manual setup — load an auto-ranked Backtest Pack or let the AI Finder backtest setups on your live broker history in 1 tap.")
                                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        androidx.compose.material3.Button(
                                            onClick = { hubTab = "Packs" },
                                            modifier = Modifier.weight(1f),
                                        ) { Text("Browse Auto Packs") }
                                        androidx.compose.material3.OutlinedButton(
                                            onClick = { hubTab = "AI" },
                                            modifier = Modifier.weight(1f),
                                        ) { Text("Open AI Finder") }
                                    }
                                }
                            } else {
                                SectionTitle("Your strategies")
                                for ((row, copy) in BacktestDepthWords.groupedRows(rows)) Box(Modifier.fillMaxWidth().padding(start = if (copy) 24.dp else 0.dp)) {
                                    val editableDraft = row.strategy?.let { StrategyBuilder.fromStrategy(it) }
                                    val swipeActions = buildList {
                                        if (editableDraft != null) {
                                            add(SwipeRevealAction.edit { page = LabPage.Build(editableDraft, editing = true) })
                                        } else if (row.strategy != null) {
                                            add(SwipeRevealAction.tune { tuningStrategy = row.strategy })
                                        }
                                        if (editableDraft != null && row.strategy != null) {
                                            add(SwipeRevealAction.copy {
                                                val dup = StrategyBuilder.duplicate(row.strategy)
                                                write("${dup.name} saved, off", { StrategyBuilder.upsert(it, dup) })
                                            })
                                        } else if (row.on) {
                                            add(SwipeRevealAction.turnOff { setMode(row, RunMode.OFF) })
                                        }
                                        add(SwipeRevealAction.delete { deletingRow = row })
                                    }
                                    SwipeRevealRow(actions = swipeActions, enabled = !busy) {
                                        StrategyRowCard(
                                            row = row,
                                            armed = armed,
                                            currency = currency,
                                            label = label,
                                            busy = busy,
                                            onMode = { mode -> ask(row, mode) },
                                            onOpen = { page = LabPage.Detail(row.id) },
                                            onMenu = { menuFor = row },
                                        )
                                    }
                                }
                            }
                            val removed = StrategyLabWords.removedPresets(hidden)
                            if (removed.isNotEmpty()) {
                                SectionTitle("Removed strategies")
                                for (p in removed) WorkspaceCard {
                                    Text(p.title, style = MaterialTheme.typography.titleMedium)
                                    Hint("${label(p.market)} · H1. Comes back switched off.")
                                    androidx.compose.material3.OutlinedButton(
                                        onClick = { hidden = hidden - p.id; prefs.hiddenPresets = hidden; onInfo("${p.title} added back, off") },
                                    ) { Text("Add back") }
                                }
                            }
                            SectionTitle("Tools & Studios")
                            SettingsLink("Pine Script Studio", "Backtest with real ticks, tune inputs with overfit guard, and edit Pine v4–v6", onClick = { page = LabPage.PineStudio() })
                            SettingsLink("Script Marketplace", "Open & protected scripts with verified out-of-sample & non-repainting checks", onClick = { page = LabPage.Marketplace })
                            SettingsLink("Watched markets", s.symbols.joinToString(" · ") { label(it) }.ifEmpty { "None yet" }, onClick = { page = LabPage.Markets })
                            SettingsLink("Portfolio replay", "Compare strategies on a research file, with bid/ask costs", onClick = { page = LabPage.Replay })
                        }

                        "Packs" -> MarketPacksTab(
                            packs = packs,
                            loading = packsLoading,
                            brokerSymbols = broker,
                            busy = busy,
                            onAddStrategy = { st ->
                                write("${st.name} added on Alert", { StrategyBuilder.upsert(it, st) }) {
                                    hubTab = "Active"
                                }
                            },
                            onAddPack = { pack, list ->
                                write("${pack.label} Backtest Pack (${list.size}) loaded on Alert", { cfg ->
                                    list.fold(cfg) { acc, st -> StrategyBuilder.upsert(acc, st) }
                                }) {
                                    hubTab = "Active"
                                }
                            },
                            onQuickTune = { st -> tuningStrategy = st },
                            onBrowseFullLibrary = { page = LabPage.Library },
                        )

                        "AI" -> AiDiscoveryTab(
                            session = session,
                            availableMarkets = markets.offer(s.symbols).ifEmpty { s.symbols },
                            brokerSymbols = broker,
                            busy = busy,
                            onAddStrategy = { st ->
                                write("${st.name} added on Alert", { StrategyBuilder.upsert(it, st) }) {
                                    hubTab = "Active"
                                }
                            },
                            onQuickTune = { st -> tuningStrategy = st },
                            onError = onError,
                        )
                    }
                }
                if (hubTab == "Active") {
                    Column(Modifier.padding(horizontal = 16.dp, vertical = 10.dp)) {
                        BottomPrimary("+ " + StrategyReadWords.TITLE, tag = "new-strategy") {
                            val market = markets.offer(s.symbols).firstOrNull() ?: s.symbols.firstOrNull() ?: DefaultMarkets.FIRST
                            page = LabPage.Build(StrategyBuilder.draft("breakout", market, "H1", label(market)), editing = false)
                        }
                    }
                }
            }
        }
    }
}

/** The ways to build a strategy. */
internal enum class BuildWay(val label: String) { STEPS("Step by step"), WORDS("In words"), PINE("From Pine") }

@Composable
private fun BuildWays(now: BuildWay, onPick: (BuildWay) -> Unit) =
    Segments(BuildWay.entries.map { it.name to it.label }, now.name) { if (it != now.name) onPick(BuildWay.valueOf(it)) }

/** The markets the engine watches, and adding one: a strategy can only trade what is watched once it is on. */
@Composable
private fun MarketsPage(s: CoreSettings, markets: com.golddesk.mobile.data.Markets, busy: Boolean, contentPadding: PaddingValues, onBack: () -> Unit, onAdd: (String) -> Unit) {
    var typed by remember { mutableStateOf("") }
    Column(Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        TextButton(onClick = onBack) { Text("‹ Strategy lab") }
        Text("Watched markets", style = MaterialTheme.typography.headlineMedium)
        WhyLink("The engine streams prices only for these. Turning a strategy on adds its market here.", "Watched markets")
        Text(s.symbols.joinToString(" · ") { markets.label(it) }.ifEmpty { "None yet" }, style = MaterialTheme.typography.bodyLarge)
        if (markets.restricted) {
            Hint("This app's markets are fixed: ${markets.symbols.joinToString(" · ") { markets.label(it) }}.")
            return@Column
        }
        SectionTitle("Add a market")
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (c in listOf("EURUSD", "GBPUSD", "USDJPY", "XAGUSD", "ETHUSD", "US500", "NAS100", "GER40", "USOIL")) {
                if (c !in s.symbols) FilterChip(selected = typed == c, onClick = { typed = c }, label = { Text(c) })
            }
        }
        OutlinedTextField(typed, { typed = it.trim() }, label = { Text("Broker symbol, with any suffix") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        val ok = typed.matches(Regex("[A-Za-z0-9._+#-]{1,64}")) && typed !in s.symbols
        BottomPrimary("Add $typed".trimEnd(), enabled = ok && !busy) { onAdd(typed); typed = "" }
    }
}
