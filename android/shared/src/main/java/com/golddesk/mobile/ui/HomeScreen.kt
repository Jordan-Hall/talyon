package com.golddesk.mobile.ui

import android.graphics.BitmapFactory
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.automirrored.filled.ShowChart
import androidx.compose.material.icons.filled.EditNote
import androidx.compose.material.icons.filled.Newspaper
import androidx.compose.material.icons.filled.Notifications
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.clickable
import androidx.compose.material.icons.filled.Shield
import androidx.compose.ui.semantics.Role
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CorePending
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.CalendarView
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.Markets
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.engine.BatterySaver
import androidx.compose.material3.OutlinedButton
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import com.golddesk.mobile.hub.BrandMeetup
import com.golddesk.mobile.hub.Community
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubBrand
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.hub.JournalSummary
import com.golddesk.mobile.hub.LiveNext
import com.golddesk.mobile.hub.Trader
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import java.util.Locale
import com.golddesk.mobile.data.DefaultMarkets

/**
 * Home: the one place that brings the app together. A hero with the brand and
 * the account at a glance, then a card for every section -- each one saying
 * what is true there now, and one tap from it. Sections the hub has not built
 * yet say what they will hold; nothing on this screen is sample data.
 *
 * Trading stays on its own screens, dense and fast. Home only reads: it never
 * places, changes or closes anything.
 */
@Composable
fun HomeScreen(
    session: CoreSession?,
    hub: HubSession?,
    contentPadding: PaddingValues,
    onOpen: (Screen) -> Unit,
    /** The MT5 account's engine, which signals, strategies and the calendar come from whatever account is in use. */
    desk: CoreSession? = session,
    /** The paper account in use, by name; null on MT5. */
    paper: String? = null,
    /** This phone runs its own engine (not a remote desk's). */
    phoneHosted: Boolean = false,
    onError: (Throwable) -> Unit = {},
    /** Says what a save did: a change made from Home must never pass in silence. */
    onInfo: (String) -> Unit = {},
    /** The "Finish setting up" card, when the set-up guide has been opened. */
    setupCard: (@Composable () -> Unit)? = null,
) {
    // The pager keeps this page alive behind the chart; poll only while it shows.
    val shown = LocalPageShown.current
    val context = LocalContext.current
    val state = session?.state
    val markets = rememberMarkets(session)

    var pending by remember(desk) { mutableStateOf<List<CorePending>?>(null) }
    val waiting = pending?.size
    LaunchedEffect(desk, shown) {
        val s = desk ?: return@LaunchedEffect
        if (!shown) return@LaunchedEffect
        while (true) {
            try { pending = s.client.signals().pending } catch (e: CancellationException) { throw e } catch (_: Exception) { }
            com.golddesk.mobile.engine.visibleDelay(30_000)
        }
    }

    var calendar by remember(session) { mutableStateOf<CalendarView?>(null) }
    var calendarError by remember(session) { mutableStateOf<String?>(null) }
    LaunchedEffect(session, shown) {
        val s = session ?: return@LaunchedEffect
        if (!shown) return@LaunchedEffect
        while (true) {
            try {
                calendar = s.client.calendar(); calendarError = null
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // Said on the card, not in a banner: Home is glanced at, and the
                // calendar screen itself reports the failure in full.
                calendarError = "The calendar did not load. Trying again in a few minutes."
            }
            com.golddesk.mobile.engine.visibleDelay(5 * 60_000L)
        }
    }

    var brand by remember(hub) { mutableStateOf<HubBrand?>(null) }
    var logo by remember(hub) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(hub) {
        val h = hub ?: return@LaunchedEffect
        try {
            val b = h.brand()
            brand = b
            logo = h.logo(b)?.let { bytes -> BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap() }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            // The build's own name and accent stand in.
        }
    }

    // The member sections the brand has switched on, and what each has to say.
    val signedIn = hub?.auth?.state?.collectAsState()?.value is HubAuthState.SignedIn
    val api = remember(hub) { hub?.let { Community(it.client) } }
    var sections by remember(hub, signedIn) { mutableStateOf(Sections.OFF) }
    LaunchedEffect(hub, signedIn, shown) {
        val h = hub ?: return@LaunchedEffect
        if (!signedIn || !shown) return@LaunchedEffect
        // A failed read leaves them as they were: off until the hub says on.
        try { sections = Sections.of(h.client.meWithBrand()) } catch (e: CancellationException) { throw e } catch (_: Exception) { }
    }
    val community = rememberHomeCommunity(api, sections, shown)
    val scope = rememberCoroutineScope()
    var propGuardSheetOpen by remember { mutableStateOf(false) }
    // Several accounts at once: every engine on this phone. Empty with the setting off, and then nothing is added to Home.
    val accountsRunning by com.golddesk.mobile.engine.EngineService.accountsRunning.collectAsState()
    val accountsNow = com.golddesk.mobile.engine.SeveralAccounts.withScreen(accountsRunning, accountsRunning.firstOrNull { it.onScreen }?.key, desk?.state?.engine?.armed, desk?.state?.login ?: 0L)

    LazyColumn(
        Modifier.fillMaxSize().padding(contentPadding),
        contentPadding = PaddingValues(horizontal = Space.l, vertical = Space.m),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        session?.let { s -> items(state?.unfinished.orEmpty(), key = { "unfinished-${it.id}" }) { UnfinishedCard(s, it, onInfo, onError) } }
        item {
            Hero(
                brandName = paper?.let { "$it, pretend money" } ?: brand?.name ?: BuildConfig.BRAND_NAME,
                accent = hubAccent(brand?.accent, Palette.dark) ?: MaterialTheme.colorScheme.primary,
                logo = logo,
                session = session,
                state = state,
                waiting = waiting,
                onOpen = onOpen,
                paper = paper != null,
            )
        }
        // Every armed account is on Home, each with its own Disarm, and one Disarm all.
        if (accountsNow.isNotEmpty()) item {
            SeveralAccountsCard(
                accountsNow,
                onDisarm = { r -> com.golddesk.mobile.engine.EngineService.disarmAccount(r.key); onInfo("Disarmed ${r.name}. It does not trade on its own.") },
                onDisarmAll = { onInfo(com.golddesk.mobile.engine.SeveralAccounts.disarmAllWords(accountsNow)); com.golddesk.mobile.engine.EngineService.disarmAll() },
            )
        }
        // What my other devices trade, with a Disarm that reaches them.
        if (hub != null && signedIn) item { ArmedElsewhereCard(hub, shown, onInfo, onError) }
        // UX #3: One unified loss-limit card on Home (no duplicate meters side-by-side).
        // When Account Guardian (prop limits) is enabled, it shows the daily + max drawdown meters;
        // otherwise RiskGuardCard shows the account's daily loss limit and links straight to Settings > Protections.
        if (paper == null && (session != null || state?.today != null)) {
            item {
                var propGuardOn by remember(session) { mutableStateOf(false) }
                LaunchedEffect(session) {
                    propGuardOn = session?.let { runCatching { it.client.propGuard().rules.enabled }.getOrDefault(false) } ?: false
                }
                if (session != null && propGuardOn) {
                    PropGuardHudCard(session = session, onOpenSettings = { propGuardSheetOpen = true })
                } else if (state?.today != null) {
                    RiskGuardCard(state) { onOpen(Screen.Settings) }
                }
            }
        }
        // Signals expire, so they come before the trades that are already open.
        item { WaitingCard(desk != null, pending, { markets.label(it) }) { onOpen(Screen.Signals) } }
        item { OpenTradesCard(session, state, { markets.label(it) }) { onOpen(Screen.Positions) } }
        // The next high-impact release, one line; amber inside 30 minutes.
        item { NewsCard(hasEngine = desk != null, view = calendar, error = calendarError) { onOpen(Screen.Calendar) } }
        // The next live call, counting down, while the brand holds them.
        if (sections.liveCalls && api != null) item {
            val next = community.next
            CountdownCard(
                session = next?.session?.let { c ->
                    LiveSession(c.id.toString(), c.title, c.educator?.name.orEmpty().ifBlank { BuildConfig.BRAND_NAME }, c.startsMs, c.durationMin, alertsOn = community.alertsOn, joinUrl = c.joinUrl.takeIf { c.entitled })
                },
                modifier = Modifier.fillMaxWidth(),
                skew = community.skew,
                note = when {
                    community.nextError != null -> community.nextError
                    next == null -> "Loading the next live call…"
                    else -> "No live call on the schedule yet. The next one counts down here as soon as it is booked."
                },
                onAlerts = { on ->
                    scope.launch {
                        try { community.alertsOn = api.setAlerts(on).on } catch (e: CancellationException) { throw e } catch (e: Exception) { community.nextError = hubError(e) }
                    }
                },
                onJoin = next?.session?.takeIf { it.entitled }?.joinUrl?.let { url -> { openLink(context, url); Unit } },
                onOpen = { onOpen(Screen.LiveCalls(next?.session?.id)) },
            )
        }
        if (setupCard != null) item { setupCard() }
        // Health: what could stop the phone from watching.
        item { BackgroundReliabilityBanner(desk != null) }
        // Then the rest of the app, each a card to its own screen.
        // Live market candlestick mini-chart right on Home, identical on every brand.
        if (session != null) {
            item {
                val activeSym = remember(markets.symbols) {
                    val saved = Prefs(context).chartSymbol
                    when {
                        saved.isNotBlank() && (markets.symbols.isEmpty() || markets.allows(saved)) -> saved
                        markets.symbols.isNotEmpty() -> markets.symbols.first()
                        else -> DefaultMarkets.FIRST
                    }
                }
                HomeMiniChartCard(
                    session = session,
                    symbol = activeSym,
                    label = markets.label(activeSym),
                    shown = shown,
                    onOpenChart = {
                        ChartRequest.symbol = activeSym
                        onOpen(Screen.Chart)
                    },
                )
            }
        }
        // Markets you trade, TradingView-style: price, today's change and the last two days.
        item { WatchlistCard(session, (if (markets.symbols.isNotEmpty()) markets.symbols else session?.quotes?.keys?.sorted().orEmpty()).take(5),
            label = { markets.label(it) }) { onOpen(Screen.Chart) } }
        if (sections.journal) item { HubJournalCard(community.journal, community.journalError, community.noNote, Modifier.fillMaxWidth(), onOpen = { onOpen(Screen.History) }, onLog = { onOpen(Screen.Journal("log")) }) }
        // The phone's own strategies, one tap from Home; off until turned on.
        if (phoneHosted && desk != null) item { LocalStrategiesHomeCard(desk, onError) { onOpen(Screen.Strategies) } }
        item { SectionTitle("Learn and connect") }
        if (!sections.liveCalls || api == null) item { CountdownCard(session = null, modifier = Modifier.fillMaxWidth()) }
        item {
            if (sections.traders) TradersCard(
                profiles = community.traders?.map { it.asCard() },
                modifier = Modifier.fillMaxWidth(),
                onOpen = { onOpen(Screen.Traders()) },
                note = community.tradersError ?: if (community.traders == null) "Loading the traders…" else "No trader profiles yet. They show here once the traders set them up.",
                onOpenTrader = { p -> onOpen(Screen.Traders(p.id)) },
            ) else TradersCard(profiles = null, modifier = Modifier.fillMaxWidth())
        }
        item {
            if (sections.events) EventsCard(
                events = community.event?.let { listOf(it.asCard()) },
                modifier = Modifier.fillMaxWidth(),
                onOpenEvent = { e -> e.id.toLongOrNull()?.let { onOpen(Screen.Events(it)) } },
                note = community.eventError ?: if (!community.eventLoaded) "Loading the next event…" else "No events coming up. Meet-ups and tour dates show here as soon as they are announced.",
                onOpen = { onOpen(Screen.Events()) },
            ) else EventsCard(events = null, modifier = Modifier.fillMaxWidth())
        }
        item { Spacer(Modifier.height(Space.l)) }
    }
    if (propGuardSheetOpen && session != null) {
        PropGuardSettingsSheet(
            session = session,
            onDismiss = { propGuardSheetOpen = false },
            onInfo = onInfo,
            onError = onError,
        )
    }
}

/**
 * The brand and the account. The only gradient in the app, and it runs
 * between two ink tones: the brand's accent appears only on its mark, so a
 * gold brand does not turn Home into a gold screen.
 */
@Composable
private fun Hero(
    brandName: String,
    accent: Color,
    logo: ImageBitmap?,
    session: CoreSession?,
    state: CoreState?,
    waiting: Int?,
    onOpen: (Screen) -> Unit,
    paper: Boolean = false,
) {
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(Radius.hero)
    Box(
        Modifier.fillMaxWidth().clip(shape)
            .background(Brush.verticalGradient(listOf(Elevation.heroFrom, Elevation.heroTo)))
            .border(BorderStroke(1.dp, scheme.outline), shape),
    ) {
        Column(Modifier.padding(horizontal = Space.l, vertical = Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (logo != null) {
                    Image(logo, contentDescription = "$brandName logo", modifier = Modifier.size(36.dp).clip(RoundedCornerShape(Radius.control)))
                } else {
                    Box(Modifier.size(36.dp).clip(RoundedCornerShape(Radius.control)).background(accent), contentAlignment = Alignment.Center) {
                        Text(brandName.take(1).uppercase(), style = DisplayType.section, color = readableOn(accent))
                    }
                }
                Spacer(Modifier.width(Space.m))
                Text(brandName, style = MaterialTheme.typography.titleSmall, color = scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            }
            Spacer(Modifier.height(Space.s))
            if (state != null) {
                // Where you stand, as a sentence, before any number.
                Text(HomeWords.statusLine(session != null, session?.connected == true, state.engine?.armed == true, state.positions.size, state.orders.size, waiting, paper),
                    style = MaterialTheme.typography.bodyLarge, color = scheme.onSurface, modifier = Modifier.testTag("today-status"))
                Snapshot(state, onOpen)
            } else if (session != null) {
                Hint("Loading your account…")
            } else {
                Text(
                    "Connect an MT5 account and your equity, open trades and today's result show here.",
                    style = MaterialTheme.typography.bodyLarge, color = scheme.onSurfaceVariant,
                )
                Button(onClick = { onOpen(Screen.Setup) }, modifier = Modifier.heightIn(min = MinTap)) { Text("Connect an MT5 account") }
            }
        }
    }
}

/**
 * Equity is the one big number with today's change beside it and today's
 * the line over time under it: up to a year back, or since the account's
 * first deal. A Since <day> / Today switch shows the day's own line instead.
 */
@Composable
private fun Snapshot(state: CoreState, onOpen: (Screen) -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val currency = state.currency
    val today = HomeWords.todayChange(state)
    val open = HomeWords.openProfit(state)
    // The long line first once there is one (up to a year, or since the
    // account's first deal), so Home shows something meaningful; today is one tap away.
    val since = HomeWords.sinceChange(state)
    var showSince by remember { mutableStateOf(true) }
    val longView = showSince && since != null
    Text("Equity" + if (currency.isBlank()) "" else ", $currency", style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Bottom) {
        Text(plainMoney(state.equity), style = MaterialTheme.typography.displaySmall, color = scheme.onSurface, maxLines = 1, modifier = Modifier.weight(1f))
        val corner = if (longView) since!!.first else today
        Text(
            when {
                longView -> moneyWords(since!!.first, "") + " since " + EquityLine.dayLabel(since.second)
                today != null -> moneyWords(today, "") + " today"
                else -> "Today in Trades"
            },
            style = MaterialTheme.typography.titleSmall, maxLines = 1,
            color = corner?.let { moneyColour(it) } ?: scheme.onSurfaceVariant,
            modifier = Modifier.clip(RoundedCornerShape(Radius.control))
                .clickable(onClickLabel = "Open closed trades", role = Role.Button) { onOpen(Screen.History) }.padding(start = Space.s, bottom = 6.dp, top = 6.dp),
        )
    }
    state.today?.let { t ->
        if (since != null) {
            Segments(listOf(true to "Since " + EquityLine.dayLabel(since.second), false to "Today"), showSince) { showSince = it }
        }
        EquityOverTime(t, if (longView) since!!.first else today, todayOnly = !longView)
    }
    Text(
        listOf(if (state.positions.isEmpty()) null else "Open trades " + moneyWords(open, ""), accountLine(state)).filterNotNull().joinToString(" · "),
        style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
    )
}

/** How much of today's loss limit is used, as a meter, and what happens when it fills. */
@Composable
private fun RiskGuardCard(state: CoreState, onClick: () -> Unit) {
    val t = state.today ?: return
    val scheme = MaterialTheme.colorScheme
    SectionCard("Risk guard", Icons.Filled.Shield, Modifier.fillMaxWidth(), onClick = onClick) {
        if (t.lossLimitPct <= 0) {
            Hint("Off. Set a daily loss limit in Settings, under Protections, and trading stops for the day when it is reached.")
        } else {
            val g = LossGuard.guard(HomeWords.limitChange(state), state.equity, t.lossLimitPct)
            val f = g?.usedPct ?: 0f
            if (g != null) Text(if (t.moneyMoved) HomeWords.lossPercentLine(g, t.lossLimitPct) else HomeWords.lossLimitLine(g.used, g.limit, state.currency), style = MaterialTheme.typography.titleSmall, modifier = Modifier.testTag("today-loss-limit"))
            Box(Modifier.fillMaxWidth().height(8.dp).clip(RoundedCornerShape(8.dp)).background(scheme.surfaceVariant)) {
                Box(Modifier.fillMaxWidth(f).fillMaxHeight().clip(RoundedCornerShape(8.dp)).background(if (f >= 1f) LossRed else if (f >= 0.7f) WarnAmber else ProfitGreen))
            }
            Hint(HomeWords.guardRule(g, t.lossLimitAll, t.lossLimitPct, state.currency, t.moneyMoved))
        }
        HomeWords.lossesLine(t.losses, t.lossStreak)?.let { Hint(it) }
    }
}

/** Signals waiting for a yes or no: the first two, and the way to place them. */
@Composable
private fun WaitingCard(hasEngine: Boolean, pending: List<CorePending>?, label: (String) -> String, onClick: () -> Unit) {
    SectionCard("Waiting for you", Icons.Filled.Notifications, Modifier.fillMaxWidth(), onClick = onClick) {
        when {
            !hasEngine -> Hint("Calls from your channels, and what the desk did with each one.")
            pending == null -> Hint("Checking for signals waiting for you…")
            pending.isEmpty() -> Hint("Nothing waiting. New calls from your channels land here.")
            else -> {
                val now = System.currentTimeMillis()
                for (p in pending.take(2)) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    DirectionTag(p.plan.side == "buy", p.plan.side)
                    Text(HomeWords.waitingLine(p, label(p.plan.symbol)), style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                    Text(listOf(p.channel.ifBlank { null }, HomeWords.ago(p.atMs, now)).filterNotNull().joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                }
                if (pending.size > 2) Hint("and ${pending.size - 2} more")
                Button(onClick = onClick, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Review and place") }
            }
        }
    }
}

/** Open trades, one compact row each: side, market, lots and money, then where the stop and target stand. */
@Composable
private fun OpenTradesCard(session: CoreSession?, state: CoreState?, label: (String) -> String, onClick: () -> Unit) {
    SectionCard("Open trades", Icons.AutoMirrored.Filled.List, Modifier.fillMaxWidth(), onClick = onClick) {
        when {
            state == null -> Hint("Open positions and pending orders show here once an account is connected.")
            state.positions.isEmpty() && state.orders.isEmpty() -> Hint("Nothing open. A trade shows here the moment the broker fills it.")
            else -> {
                for (p in state.positions.take(3)) {
                    val quote = session?.quotes?.get(p.symbol) ?: state.quotes[p.symbol]
                    val current = quote?.let { if (p.isBuy) it.bid else it.ask } ?: 0.0
                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                            DirectionTag(p.isBuy, p.side)
                            Text(label(p.symbol) + String.format(Locale.UK, " %.2f", p.volume), style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                            MoneyText(p.net, "", big = false)
                        }
                        Text(HomeWords.tradeLine(p, state.specs[p.symbol], current), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                val more = state.positions.size - 3
                val rest = listOfNotNull(
                    if (more > 0) "$more more open" else null,
                    if (state.orders.isNotEmpty()) "${state.orders.size} pending" else null,
                )
                if (rest.isNotEmpty()) Hint(rest.joinToString(" · "))
            }
        }
    }
}

private fun accountLine(state: CoreState): String {
    val mode = when (state.accountMode) {
        "demo" -> "Demo account"
        "real" -> "Real money"
        "contest" -> "Contest account"
        "sim" -> "Simulator"
        else -> "Account"
    }
    return listOf(mode, state.login.takeIf { it > 0 }?.let { "#$it" }, state.server.ifBlank { null }).filterNotNull().joinToString(" · ")
}


/** What Home shows from the member sections that are on; read while Home is on screen. */
private class HomeCommunity {
    var journal by mutableStateOf<JournalSummary?>(null)
    var journalError by mutableStateOf<String?>(null)
    /** This week's closed trades with no note yet; null until read. */
    var noNote by mutableStateOf<Int?>(null)
    var next by mutableStateOf<LiveNext?>(null)
    var nextError by mutableStateOf<String?>(null)
    var alertsOn by mutableStateOf(false)
    var skew by mutableStateOf(ClockSkew.NONE)
    var event by mutableStateOf<BrandMeetup?>(null)
    var eventLoaded by mutableStateOf(false)
    var eventError by mutableStateOf<String?>(null)
    var traders by mutableStateOf<List<Trader>?>(null)
    var tradersError by mutableStateOf<String?>(null)
}

@Composable
private fun rememberHomeCommunity(api: Community?, sections: Sections, shown: Boolean): HomeCommunity {
    val c = remember(api) { HomeCommunity() }
    suspend fun <T> read(set: (T) -> Unit, fail: (String?) -> Unit, block: suspend () -> T) {
        try { set(block()); fail(null) } catch (e: CancellationException) { throw e } catch (e: Exception) { fail(hubError(e)) }
    }
    LaunchedEffect(api, sections.journal, shown) {
        val a = api ?: return@LaunchedEffect
        if (!sections.journal || !shown) return@LaunchedEffect
        while (true) {
            read({ c.journal = it }, { c.journalError = it }) { a.summary(null, localTzMinutes()) }
            // Quiet on failure: the count is a nudge, not something to report.
            c.noNote = try { ClosedTradeLedger.entriesWithoutNote(a.journal(limit = 100).entries, weekStartMs()) } catch (e: CancellationException) { throw e } catch (_: Exception) { null }
            com.golddesk.mobile.engine.visibleDelay(5 * 60_000L)
        }
    }
    LaunchedEffect(api, sections.liveCalls, shown) {
        val a = api ?: return@LaunchedEffect
        if (!sections.liveCalls || !shown) return@LaunchedEffect
        while (true) {
            read({ n: LiveNext -> c.next = n; c.alertsOn = n.alerts; c.skew = ClockSkew.of(n.nowMs, System.currentTimeMillis()) }, { c.nextError = it }) { a.nextCall() }
            com.golddesk.mobile.engine.visibleDelay(5 * 60_000L)
        }
    }
    LaunchedEffect(api, sections.events, shown) {
        val a = api ?: return@LaunchedEffect
        if (!sections.events || !shown) return@LaunchedEffect
        read({ n: com.golddesk.mobile.hub.NextMeetup -> c.event = n.event; c.eventLoaded = true }, { c.eventError = it }) { a.nextEvent() }
    }
    LaunchedEffect(api, sections.traders, shown) {
        val a = api ?: return@LaunchedEffect
        if (!sections.traders || !shown) return@LaunchedEffect
        read({ c.traders = it }, { c.tradersError = it }) { a.traders() }
    }
    return c
}

/** Midnight starting this week (Monday) on the phone's clock, in ms. */
private fun weekStartMs(): Long = java.util.Calendar.getInstance().apply {
    set(java.util.Calendar.HOUR_OF_DAY, 0); set(java.util.Calendar.MINUTE, 0); set(java.util.Calendar.SECOND, 0); set(java.util.Calendar.MILLISECOND, 0)
    add(java.util.Calendar.DAY_OF_YEAR, -((get(java.util.Calendar.DAY_OF_WEEK) + 5) % 7))
}.timeInMillis

/** Closed trades and their journal, from the hub: net and win rate, the trades still without a note, and Log a trade. Opens History. */
@Composable
private fun HubJournalCard(summary: JournalSummary?, error: String?, noNote: Int?, modifier: Modifier, onOpen: () -> Unit, onLog: () -> Unit) {
    SectionCard("Trades", Icons.Filled.EditNote, modifier, onClick = onOpen) {
        when {
            summary != null -> {
                Text(CommunityWords.net(summary), style = MaterialTheme.typography.titleLarge, color = moneyColour(summary.net), maxLines = 1)
                Hint("Win rate ${CommunityWords.winRate(summary.winRate)} · ${summary.trades} closed")
                if (noNote != null && noNote > 0) Text(
                    if (noNote == 1) "1 of this week's closed trades has no note" else "$noNote of this week's closed trades have no note",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary,
                )
            }
            error != null -> Hint(error)
            else -> Hint("Loading your journal…")
        }
        OutlinedButton(onClick = onLog, modifier = Modifier.fillMaxWidth().heightIn(min = MinTap)) { Text("Log a trade") }
    }
}


/**
 * The next high-impact release as one line, "US CPI in 12 min", counted
 * down between calendar reads and amber inside 30 minutes. A tap opens the
 * calendar for the rest of the week.
 */
@Composable
private fun NewsCard(hasEngine: Boolean, view: CalendarView?, error: String?, onClick: () -> Unit) {
    SectionCard("Next news", Icons.Filled.Newspaper, Modifier.fillMaxWidth(), onClick = onClick) {
        when {
            !hasEngine -> { Hint("Connect an MT5 account to see the next big release."); return@SectionCard }
            error != null && view == null -> { Hint(error); return@SectionCard }
            view == null -> { Hint("Loading the calendar…"); return@SectionCard }
        }
        var now by remember { mutableStateOf(System.currentTimeMillis()) }
        LaunchedEffect(Unit) { while (true) { com.golddesk.mobile.engine.visibleDelay(30_000); now = System.currentTimeMillis() } }
        val next = HomeWords.nextNews(view!!.events, now)
        if (next == null) Hint("No high-impact releases left on the calendar this week.")
        else Text(next.text, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis,
            color = if (next.soon) WarnAmber else MaterialTheme.colorScheme.onSurface, modifier = Modifier.testTag("today-next-news"))
    }
}

/**
 * Proactive background reliability check: surfaces when Android battery
 * optimization (Doze) or Battery Saver could delay live signals or drop the
 * MT5 connection while the screen is off.
 */
@Composable
private fun BackgroundReliabilityBanner(hasEngine: Boolean) {
    if (!hasEngine) return
    val context = LocalContext.current
    var tick by remember { mutableIntStateOf(0) }
    val owner = LocalLifecycleOwner.current
    DisposableEffect(owner) {
        val obs = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_RESUME) tick++ }
        owner.lifecycle.addObserver(obs)
        onDispose { owner.lifecycle.removeObserver(obs) }
    }
    val unrestricted = remember(tick) { ignoresBatteryLimits(context) }
    val saverOn = remember(tick) { BatterySaver.isOn(context) }
    if (unrestricted && !saverOn) return
    Surface(
        shape = RoundedCornerShape(Radius.card),
        color = WarnAmber.copy(alpha = 0.12f),
        border = BorderStroke(1.dp, WarnAmber.copy(alpha = 0.45f)),
        modifier = Modifier.fillMaxWidth().testTag("battery-health-banner"),
    ) {
        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Text(
                if (!unrestricted) "Keep signals & stops awake" else "Battery saver is on",
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onSurface,
            )
            Text(
                if (!unrestricted) "Android Doze can delay signals or pause your MT5 connection when the screen locks. Allow unrestricted background running for instant execution."
                else "Battery saver restricts background network access and can delay live signals. Turn it off while trading.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (!unrestricted) {
                OutlinedButton(
                    onClick = { askToStayAwake(context) },
                    shape = RoundedCornerShape(Radius.control),
                    modifier = Modifier.fillMaxWidth().heightIn(min = MinTap),
                ) { Text("Allow unrestricted battery") }
            }
        }
    }
}

/**
 * Live candlestick preview right on Home for the active chart symbol, with
 * quick timeframe switcher (M5 / M15 / H1) and 1-tap open into the full Chart.
 */
@Composable
private fun HomeMiniChartCard(
    session: CoreSession,
    symbol: String,
    label: String,
    shown: Boolean,
    onOpenChart: () -> Unit,
) {
    var tf by remember { mutableStateOf("M15") }
    var bars by remember(session, symbol, tf) { mutableStateOf<List<CoreBar>>(emptyList()) }
    LaunchedEffect(session, symbol, tf, shown) {
        if (!shown) return@LaunchedEffect
        while (true) {
            try {
                bars = session.client.bars(symbol, tf, 48)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) { }
            com.golddesk.mobile.engine.visibleDelay(30_000)
        }
    }
    val q = session.quotes[symbol]
    val digits = session.state?.specs?.get(symbol)?.digits ?: 2
    val up = ProfitGreen
    val down = LossRed
    val grid = MaterialTheme.colorScheme.outline.copy(alpha = 0.35f)
    val scheme = MaterialTheme.colorScheme
    SectionCard(marketName(label), Icons.AutoMirrored.Filled.ShowChart, Modifier.fillMaxWidth().testTag("home-mini-chart"), onClick = onOpenChart) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Column(Modifier.weight(1f)) {
                Text(
                    q?.let { String.format(Locale.UK, "%,.${digits.coerceIn(0, 8)}f", it.bid) }
                        ?: bars.lastOrNull()?.let { String.format(Locale.UK, "%,.${digits.coerceIn(0, 8)}f", it.close) }
                        ?: "—",
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                )
                val change = if (bars.size >= 2 && bars.first().open > 0) {
                    val last = q?.bid?.takeIf { it > 0 } ?: bars.last().close
                    (last - bars.first().open) / bars.first().open * 100.0
                } else null
                Text(
                    "$symbol · $tf" + (change?.let { " · ${WatchWords.changeText(it)}" } ?: ""),
                    style = MaterialTheme.typography.bodySmall,
                    color = change?.let { moneyColour(it) } ?: scheme.onSurfaceVariant,
                    maxLines = 1,
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                for (choice in listOf("M5", "M15", "H1")) {
                    FilterChip(
                        selected = tf == choice,
                        onClick = { tf = choice },
                        label = { Text(choice, style = MaterialTheme.typography.labelSmall) },
                    )
                }
            }
        }
        if (bars.size >= 2) {
            Canvas(Modifier.fillMaxWidth().height(110.dp).clip(RoundedCornerShape(Radius.control)).background(scheme.surfaceVariant.copy(alpha = 0.28f))) {
                val padX = 6.dp.toPx()
                val padY = 8.dp.toPx()
                val w = (size.width - padX * 2).coerceAtLeast(1f)
                val h = (size.height - padY * 2).coerceAtLeast(1f)
                val lo = bars.minOf { it.low }
                val hi = bars.maxOf { it.high }
                val span = (hi - lo).takeIf { it > 0.0 } ?: 1.0
                fun yOf(p: Double): Float = padY + ((hi - p) / span).toFloat() * h
                // Subtle horizontal reference grid
                for (step in 1..3) {
                    val gy = padY + h * step / 4f
                    drawLine(grid, Offset(padX, gy), Offset(size.width - padX, gy), strokeWidth = 1f)
                }
                val slot = w / bars.size.toFloat()
                val bodyW = (slot * 0.62f).coerceIn(2f, 14f)
                bars.forEachIndexed { idx, b ->
                    val cx = padX + slot * (idx + 0.5f)
                    val col = if (b.close >= b.open) up else down
                    drawLine(col, Offset(cx, yOf(b.high)), Offset(cx, yOf(b.low)), strokeWidth = 1.5f)
                    val top = yOf(maxOf(b.open, b.close))
                    val bot = yOf(minOf(b.open, b.close))
                    drawRect(
                        color = col,
                        topLeft = Offset(cx - bodyW / 2f, top),
                        size = Size(bodyW, (bot - top).coerceAtLeast(1.5f)),
                    )
                }
                val live = q?.bid?.takeIf { it > 0 } ?: bars.last().close
                val ly = yOf(live).coerceIn(padY, size.height - padY)
                drawLine(scheme.primary.copy(alpha = 0.7f), Offset(padX, ly), Offset(size.width - padX, ly), strokeWidth = 1.2f)
            }
        } else {
            Hint("Loading live $tf candles for $symbol…")
        }
    }
}
