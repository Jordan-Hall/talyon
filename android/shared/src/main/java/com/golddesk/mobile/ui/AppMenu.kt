package com.golddesk.mobile.ui

import com.golddesk.mobile.hub.AdminSection

/** The one menu's groups, in the order they are listed. */
enum class MenuGroup(val title: String, /** What is in it, in a few words. */ val line: String) {
    RULES("Rules and non-negotiables", "Your limits, breakeven and trailing"),
    STRATEGIES("Strategies", "Yours, ready-made, and build your own"),
    SCRIPTS("Scripts and marketplace", "Pine Studio, your scripts and others'"),
    LEARN("Learn and community", "Training, calculator and live calls"),
    SETTINGS("Settings", "Accounts, sign-in, alerts and appearance"),
    ADMIN("Admin", "Members, channels and branding"),
}

/** What a menu row opens when it is not a page of its own. */
enum class MenuAct { ACCOUNTS, ADD_MT5, ADD_PAPER, TABS, UPDATE }

/** Who is looking and what this build has: decides which rows are listed at all. */
data class MenuFor(
    /** An account's engine is on screen, connected or not. */
    val engine: Boolean = false,
    /** The build has a brand hub to sign in to. */
    val hub: Boolean = false,
    val signedIn: Boolean = false,
    val sections: Sections = Sections.OFF,
    /** The admin sections this member's role opens; a super admin's list has every one. */
    val admin: List<AdminSection> = emptyList(),
    /** The older desk service is set up on an owner's build. */
    val desk: Boolean = false,
    /** A paper account is in use: it has rules of its own, with or without an engine. */
    val paper: Boolean = false,
)

/**
 * One place in the app: its name, what it is for, and where it opens. [part] is
 * the page inside the screen ("Telegram" inside Signals); empty is its front.
 */
data class AppPage(
    val title: String,
    val line: String,
    /** The menu group it is listed in; null for the places on the bottom bar and what hangs off them. */
    val group: MenuGroup? = null,
    val screen: Screen? = null,
    val part: String = "",
    val act: MenuAct? = null,
    /** The page whose "More on this page" menu lists it. */
    val moreOn: Screen? = null,
    /** Other words people look for it by. */
    val words: String = "",
    val shown: (MenuFor) -> Boolean = { true },
)

/**
 * Every place in the app, once. The menu, each page's "More on this page" and
 * the search all read this list, so a page cannot be in one and lost from the
 * others. Pure, so a test holds that no screen is left out.
 */
object AppMenu {
    /** The most tabs the bottom bar takes; more would not fit a phone in words. */
    const val MAX_TABS = 5

    private val journal: (MenuFor) -> Boolean = { it.signedIn && it.sections.journal }
    private fun staff(section: AdminSection): (MenuFor) -> Boolean = { section in it.admin }

    val PAGES: List<AppPage> = buildList {
        // ---- the bottom bar's places ----
        add(AppPage("Home", "Your account today", screen = Screen.Home, words = "today overview equity balance"))
        add(AppPage("Signals", "What is waiting for you", screen = Screen.Signals, words = "inbox"))
        add(AppPage("Chart", "Candles, studies and orders", screen = Screen.Chart, words = "candles graph"))
        add(AppPage("Trades", "Open trades and waiting orders", screen = Screen.Positions, words = "positions pending orders close breakeven partial"))
        add(AppPage("History", "Closed trades and your journal", screen = Screen.History, words = "closed trades results journal performance"))

        // ---- Home ----
        add(AppPage("Calendar & news", "Releases coming up", screen = Screen.Calendar, moreOn = Screen.Home, words = "economic nfp cpi fomc events"))
        add(AppPage("Finish setting up", "The set-up guide", screen = Screen.FirstRun(), moreOn = Screen.Home, words = "guide start first run onboarding help"))
        add(AppPage("Desk status", "The older desk service", screen = Screen.Dashboard, moreOn = Screen.Home, words = "dashboard python", shown = { it.desk }))

        // ---- Signals ----
        add(AppPage("Past signals", "What came in and what was done", screen = Screen.Signals, part = "History", words = "signal history filtered missed", shown = { it.engine }))
        add(AppPage("Channels", "Which channels trade, and each one's rules", screen = Screen.Signals, part = "Channels", moreOn = Screen.Signals,
            words = "channel trading rules settings auto ask me pending links brand recommended setup copy risk", shown = { it.engine }))
        add(AppPage("Telegram", "Connect your own Telegram", screen = Screen.Signals, part = "Telegram", moreOn = Screen.Signals, words = "connection qr", shown = { it.engine }))
        add(AppPage("Backtested traders", "Telegram traders with tested results", screen = Screen.Signals, part = "Traders", moreOn = Screen.Signals, words = "telegram traders tested", shown = { it.engine }))
        add(AppPage("Signal performance", "Results by channel", screen = Screen.Signals, part = "Performance", moreOn = Screen.Signals, words = "results win rate channel", shown = { it.engine }))

        // ---- Chart ----
        add(AppPage("Markets", "Prices, heatmap and your watchlist", screen = Screen.Markets, moreOn = Screen.Chart, words = "quotes watchlist symbols heatmap scanner"))
        add(AppPage("Price alerts", "Tell me when a price is reached", screen = Screen.Alerts, moreOn = Screen.Chart, words = "alarm notify level", shown = { it.engine || it.signedIn }))
        add(AppPage("AI Trading Desk", "Ask the AI about a market", screen = Screen.AiDesk, moreOn = Screen.Chart, words = "ask ai scan assistant model"))
        fun chart(title: String, line: String, part: String, words: String = "") =
            add(AppPage(title, line, screen = Screen.Chart, part = part, words = words, shown = { it.engine }))
        chart("Chart layout", "What shows, one to four charts, and where Buy and Sell sit", "layout", "several charts split show hide bar volume switches")
        chart("Studies", "Averages, RSI, order blocks and your scripts", "studies", "indicators ema vwap rsi macd opening range oltg zones")
        chart("Drawing tools", "Lines, zones and Fibonacci", "draw", "trend line fibonacci ruler rectangle")
        chart("Chart settings", "Candles, scales and comparison", "view", "style candles compare scale")
        chart("Pending order", "Place a limit or stop order", "trade", "limit stop order bracket")
        chart("Saved views", "Open a chart you saved", "views", "saved charts cloud")
        chart("Shared charts", "Lines shared with your community", "shared", "share chart community")
        chart("Order flow", "Footprint, depth and delta", "orderflow", "footprint delta depth dom bookmap")
        chart("Price ladder", "Buy and sell from a ladder of prices", "ladder", "dom scalp ladder")
        chart("Market data", "Sales, news and price check for this market", "data", "market hours spec sentiment")
        chart("What the chart is showing", "The chart read back in words", "read", "market read structure bias")
        chart("One-tap size, stop and target", "What a tap on Buy or Sell sends", "onetap", "quick trade 1-click lots risk")

        // ---- Trades ----
        add(AppPage("Trade copier", "Not copying yet: set up the rules", screen = Screen.Positions, part = "copier", words = "copy trades accounts", shown = { it.engine }))
        add(AppPage("Orders waiting for an answer", "What the broker has not confirmed", screen = Screen.Engine, moreOn = Screen.Positions, words = "uncertain unconfirmed commands reconcile"))

        // ---- History ----
        add(AppPage("Log a trade", "Write up a trade by hand", screen = Screen.Journal("log"), words = "journal note manual", shown = journal))
        add(AppPage("Starting balances", "What each account started with", screen = Screen.Journal("balances"), words = "journal balance", shown = journal))
        add(AppPage("Share your journal", "Let a mentor read it", screen = Screen.Journal("sharing"), words = "mentor", shown = journal))

        // ---- Rules and non-negotiables ----
        add(AppPage("Rules and trade management", "Your non-negotiables, breakeven, trailing and layering", MenuGroup.RULES, Screen.Rules, moreOn = Screen.Positions,
            words = "non-negotiables rulebook rules breakeven trailing stop layering take profit daily target reversal low account override"))
        add(AppPage("Account Guardian", "Daily and total loss limits for this account", MenuGroup.RULES, Screen.Positions, part = "guardian",
            words = "prop guard drawdown daily loss limit challenge ftmo fundednext the5ers", shown = { it.engine }))
        add(AppPage("Protections", "Risk cap, daily loss stop and hedging", MenuGroup.RULES, Screen.Settings, part = "TRADING", words = "risk cap max loss hedging limits"))

        // ---- Strategies ----
        fun lab(title: String, line: String, part: String, words: String = "", more: Boolean = true) =
            add(AppPage(title, line, MenuGroup.STRATEGIES, Screen.Strategies, part, moreOn = Screen.Strategies.takeIf { more }, words = words))
        lab("My strategies", "Yours, with each one's page and results", "Active", "strategy lab active bots automatic", more = false)
        lab("Ready-made strategies", "Tested packs for each market", "Packs", "auto packs library", more = false)
        lab("AI finder", "Search for a strategy that holds up", "AI", "discover optimise", more = false)
        lab("Build a strategy", "Step by step, in your own words, or from Pine", "Build", "builder custom rule wizard entry exit write describe plain english own words paste pine script tradingview convert")
        lab("Every ready-made strategy", "The whole library", "Library", "packs library")
        lab("Watched markets", "The markets strategies can trade", "Markets", "symbols streamed")
        lab("Portfolio replay", "Compare strategies on a research file", "Replay", "backtest test results")

        // ---- Scripts and marketplace ----
        add(AppPage("Pine Studio", "Write, test and tune a script", MenuGroup.SCRIPTS, Screen.PineStudio(), moreOn = Screen.Strategies, words = "pine script backtest tune editor indicator"))
        add(AppPage("My scripts", "On the chart, or put back on it", MenuGroup.SCRIPTS, Screen.Chart, part = "studies", words = "pine scripts indicators saved", shown = { it.engine }))
        add(AppPage("Marketplace", "Scripts shared by others", MenuGroup.SCRIPTS, Screen.Marketplace, moreOn = Screen.Strategies, words = "script marketplace community indicators"))

        // ---- Learn and community ----
        add(AppPage("Training", "Lessons, quizzes and practice", MenuGroup.LEARN, Screen.Training, part = "curriculum", words = "course learn lessons tracks academy"))
        add(AppPage("Risk calculator", "Work out a size before you trade", MenuGroup.LEARN, Screen.Training, part = "tools", words = "position size lot calculator"))
        add(AppPage("Coach", "What your training says to work on", MenuGroup.LEARN, Screen.Training, part = "coach", words = "training coach discipline"))
        add(AppPage("Live calls", "Join, and see what is coming", MenuGroup.LEARN, Screen.LiveCalls(), words = "webinar zoom stream", shown = { it.sections.liveCalls }))
        add(AppPage("Hubs & events", "Meet-ups near you", MenuGroup.LEARN, Screen.Events(), words = "meetup tour booking community", shown = { it.sections.events }))
        add(AppPage("Traders", "Meet the traders", MenuGroup.LEARN, Screen.Traders(), words = "profiles mentors educators", shown = { it.sections.traders }))

        // ---- Settings ----
        fun set(title: String, line: String, part: String, words: String = "") = add(AppPage(title, line, MenuGroup.SETTINGS, Screen.Settings, part, words = words))
        add(AppPage("Accounts", "Add MT5 or paper, switch, arm or disarm", MenuGroup.SETTINGS, act = MenuAct.ACCOUNTS, words = "switch account arm disarm demo real paper broker"))
        add(AppPage("Connect an MT5 account", "Find your broker and sign in", MenuGroup.SETTINGS, act = MenuAct.ADD_MT5, words = "broker server login password metatrader add account"))
        add(AppPage("New paper account", "Pretend money at live prices", MenuGroup.SETTINGS, act = MenuAct.ADD_PAPER, words = "demo practice prop challenge simulated"))
        add(AppPage("Paper practice", "Trade a paper account", MenuGroup.SETTINGS, Screen.Paper, moreOn = Screen.Chart, words = "demo practice paper trading simulator"))
        add(AppPage("Connection and arming", "Is it connected, arm or disarm, saved logins", MenuGroup.SETTINGS, Screen.Engine, moreOn = Screen.Home, words = "engine health connection check nickname remove account log in again start stop phone"))
        add(AppPage("Profile", "Who you are signed in as", MenuGroup.SETTINGS, Screen.HubAccount, words = "brand account sign in sign out email name people who share charts", shown = { it.hub }))
        add(AppPage("Sign-in and security", "Password, passkeys and devices", MenuGroup.SETTINGS, Screen.HubSecurity, words = "password two factor passkey sessions access tokens ai assistants", shown = { it.signedIn }))
        set("All settings", "Every settings page in one list", "HOME", "preferences options")
        set("Account settings", "App lock and several accounts at once", "ACCOUNT", "app lock fingerprint pin keep running")
        set("Trading settings", "1-click, sizes and protections", "TRADING", "one click quick trade biometric")
        set("Chart defaults", "The bar, sharing and order flow data", "CHART", "chart sharing buy sell bar")
        set("Order flow data", "Your own CME data, or the exchanges", "ORDER_FLOW", "cme databento rithmic")
        set("Notifications", "What reaches you, and how", "NOTIFICATIONS", "sound alerts popup banner push bubble")
        set("Appearance", "Light or dark, colours and text", "APPEARANCE", "theme dark light colour blind size")
        set("Widgets", "What the home-screen widgets do", "WIDGETS", "home screen widget")
        set("AI and voice", "Which AI, your computers and spoken replies", "ASSISTANT", "assistant computer")
        set("Offline voice", "Speech without the internet", "VOICE", "dictation listening")
        add(AppPage("Bottom tabs", "Which places sit on the bar, and their order", MenuGroup.SETTINGS, act = MenuAct.TABS, words = "customise tabs navigation"))
        set("Updates", "This version, and newer ones", "UPDATES", "upgrade version install")
        set("About", "Licences and terms", "ABOUT", "version terms licence privacy")
        add(AppPage("Diagnostics", "What happened, for support", MenuGroup.SETTINGS, Screen.Logs, moreOn = Screen.Home, words = "logs report problem shake support"))

        // ---- Admin, by role ----
        fun admin(title: String, line: String, s: AdminSection, words: String = "") =
            add(AppPage(title, line, MenuGroup.ADMIN, Screen.HubAdmin, s.name, words = "admin $words", shown = staff(s)))
        add(AppPage("Brand admin", "Everything your role can open", MenuGroup.ADMIN, Screen.HubAdmin, words = "admin crm staff", shown = { it.admin.isNotEmpty() }))
        admin("Members", "Add, edit and remove members", AdminSection.Members, "clients customers")
        admin("Users", "Who can sign in, and their role", AdminSection.Users, "roles staff")
        admin("Members' MT5 accounts", "The accounts members have added", AdminSection.Accounts)
        admin("Channel access", "Which channels are offered, and to whom", AdminSection.Channels, "grant")
        admin("Broker profiles", "Connection details for each server", AdminSection.Profiles)
        admin("Branding", "Name, colour, logo and switches", AdminSection.Branding, "white label")
        admin("Telegram bot", "Your bot and its groups", AdminSection.TelegramBot)
        admin("Audit log", "Who changed what", AdminSection.Audit)
        add(AppPage("Monitoring", "Which services are running, and how fast", MenuGroup.ADMIN, Screen.HubMonitor, words = "admin service health speed", shown = staff(AdminSection.Health)))
        admin("All brands", "Every brand on the platform", AdminSection.PlatformBrands, "tenants super admin")
        admin("All channels", "Every signal channel the platform reads", AdminSection.PlatformChannels, "super admin")
    }

    /** The menu as [who] sees it: each group with its pages, and no group left empty. */
    fun groups(who: MenuFor): List<Pair<MenuGroup, List<AppPage>>> =
        MenuGroup.entries.map { g -> g to PAGES.filter { it.group == g && it.shown(who) } }.filter { it.second.isNotEmpty() }

    /** The less-used screens [page] keeps in its "More on this page" menu. */
    fun moreOn(page: Screen, who: MenuFor): List<AppPage> = PAGES.filter { it.moreOn == page && it.shown(who) }

    /** [keys] with [key] put on the bar or taken off it: never none, never more than [MAX_TABS]. */
    fun toggleTab(keys: List<String>, key: String): List<String> = when {
        key in keys -> if (keys.size <= 1) keys else keys - key
        keys.size >= MAX_TABS -> keys
        else -> keys + key
    }
}

/** One line in the search's answer: a market to open on the chart, or a place in the app. */
internal sealed interface Found {
    data class Market(val symbol: String, val label: String) : Found
    data class Page(val page: AppPage) : Found
    /** One setting: opens its page with that setting in view. */
    data class OneSetting(val setting: Setting) : Found
}

internal object AppSearch {
    /** The most markets one answer lists. Pages and settings are never cut off: this is the way to them. */
    const val MOST = 20

    /**
     * What [typed] finds. Every word typed has to match. A name that starts with
     * the words comes first, then a name that holds them, then a page known by
     * them; markets come before pages when both match as well.
     */
    fun find(typed: String, who: MenuFor, markets: List<Pair<String, String>>): List<Found> {
        val words = split(typed)
        if (words.isEmpty()) return emptyList()
        val scored = ArrayList<Pair<Int, Found>>()
        for ((symbol, label) in markets) score(words, "$label $symbol", MARKET_WORDS[marketName(symbol)].orEmpty())?.let { scored += it to Found.Market(symbol, label) }
        for (p in AppMenu.PAGES) if (p.shown(who) && !SettingsIndex.isSetting(p)) score(words, p)?.let { scored += it to Found.Page(p) }
        for (s in SettingsIndex.ALL) if (s.shown(who)) score(words, s)?.let { scored += it to Found.OneSetting(s) }
        val sorted = scored.sortedBy { it.first }.map { it.second }
        val shownMarkets = sorted.filterIsInstance<Found.Market>().take(MOST).toSet()
        return sorted.filter { it !is Found.Market || it in shownMarkets }
    }

    /** The same settings, and only them and the pages they are on. */
    fun settings(typed: String, who: MenuFor): List<Found> {
        val words = split(typed)
        if (words.isEmpty()) return emptyList()
        val each = SettingsIndex.ALL.filter { it.shown(who) }.mapNotNull { s -> score(words, s)?.let { it to Found.OneSetting(s) } }
        val pages = AppMenu.PAGES.filter { SettingsIndex.isSettingsPage(it) && it.shown(who) }.mapNotNull { p -> score(words, p)?.let { it to Found.Page(p) } }
        return (each + pages).sortedBy { it.first }.map { it.second }
    }
    private fun score(words: List<String>, s: Setting) = score(words, s.label, s.words + " " + s.page.title)
    private fun score(words: List<String>, p: AppPage) = score(words, p.title, p.line + " " + p.words + " " + p.group?.title.orEmpty())

    private val MARKET_WORDS = mapOf("Gold" to "gold xauusd xau", "Bitcoin" to "bitcoin btc btcusd crypto", "Dollar index" to "dollar index dxy")

    private fun split(s: String) = s.lowercase(java.util.Locale.ROOT).split(Regex("[^\\p{L}\\p{N}]+")).filter { it.isNotEmpty() }

    /** 0 the name starts with it, 1 the name has every word, 2 known by them, null not at all. */
    private fun score(words: List<String>, name: String, about: String): Int? {
        val inName = split(name)
        val everywhere = inName + split(about)
        fun List<String>.has(w: String) = any { it.startsWith(w) }
        return when {
            inName.firstOrNull()?.startsWith(words.first()) == true && words.all { inName.has(it) } -> 0
            words.all { inName.has(it) } -> 1
            words.all { everywhere.has(it) } -> 2
            else -> null
        }
    }
}
