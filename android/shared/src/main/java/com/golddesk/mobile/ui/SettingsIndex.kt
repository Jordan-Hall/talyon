package com.golddesk.mobile.ui

import com.golddesk.mobile.chart.ChartShown

/**
 * One setting a person can look for. [label] is its own wording on the screen:
 * opening it finds it there by that text ([settingSpot]).
 */
internal data class Setting(
    val label: String,
    /** The page it is on, from the one list of pages. */
    val page: AppPage,
    /** Other words people look for it by. */
    val words: String = "",
    /** The closed parts it sits inside, by name, opened on the way. */
    val within: List<String> = emptyList(),
    private val only: (MenuFor) -> Boolean = { true },
) {
    fun shown(who: MenuFor): Boolean = page.shown(who) && only(who)
}

/**
 * Every setting that can be searched for, once. The search on the settings
 * screens and the app's main search both read this list.
 */
internal object SettingsIndex {
    private val engine: (MenuFor) -> Boolean = { it.engine }
    private val member: (MenuFor) -> Boolean = { it.signedIn }

    private class On(val page: AppPage, val out: MutableList<Setting>) {
        fun has(label: String, words: String = "", within: List<String> = emptyList(), only: (MenuFor) -> Boolean = { true }) { out += Setting(label, page, words, within, only) }
    }
    private fun MutableList<Setting>.on(page: String, list: On.() -> Unit) { On(AppMenu.PAGES.single { it.title == page }, this).list() }

    val ALL: List<Setting> = buildList {
        on("Connection and arming") {
            has("Connection", "engine broker link online offline health check")
        }
        on("Profile") {
            has("Contact details", "whatsapp telegram username phone number mobile handle", only = member)
            has("Your data", "delete my account remove close gdpr download copy privacy", only = member)
            has("Wake-up pushes", "push notification ntfy closed app", only = member)
            has("Sign out", "log out leave", only = member)
        }
        on("Sign-in and security") {
            has("Change password", "new password reset")
            has("Two-step sign-in", "2fa mfa two factor authenticator code recovery codes email security")
            has("Authenticator app", "2fa mfa totp google 1password code")
            has("Codes by email", "2fa mfa email code")
            has("AI assistants", "access token api mcp connect claude")
            has("Your computers' AI", "local assistant computer own")
        }
        on("Account settings") {
            has("App lock", "pin fingerprint biometric face unlock password privacy")
            has("MT5 accounts", "broker login demo real switch add connect")
            has("Run several accounts at once", "multiple accounts keep running together")
            has("Send app reports", "logs diagnostics support privacy")
            has("Keep this account the same everywhere", "sync cloud website devices settings", only = member)
            has("Share anonymised platform stats", "privacy statistics usage data", only = member)
            has("Set-up guide", "start help onboarding first run")
        }
        on("Trading settings") {
            has("1-click trading", "one click one tap quick trade confirm ask")
            has("Add a stop and target to quick trades", "stop loss take profit sl tp automatic protection")
            has("Order size", "lots risk percent quick trade sizing distance pips default")
            has("Protections", "risk cap daily loss stop max loss hedging limits safety account")
            val inside = listOf("Protections"); val more = inside + "More options"
            has("Risk cap", "max open risk limit equity", inside, engine)
            has("Max risk per trade (cash)", "money limit loss amount", inside, engine)
            has("Daily loss stop", "daily drawdown limit max loss", inside, engine)
            has("Daily target", "goal profit bank stop for today", inside, engine)
            has("Close all when in profit", "target cash basket take profit", inside, engine)
            has("Pause around big news", "blackout nfp cpi fomc release calendar", inside, engine)
            has("One direction per symbol", "hedging hedge opposite", more, engine)
            has("Never hold a buy and a sell", "hedging hedge forbid fifo", more, engine)
            has("Trim signal layers to the risk budget", "layers signals", more, engine)
            has("Signals may pass the cap at the smallest lot", "minimum lot risk cap signal", more, engine)
            has("Quality gate", "out of sample proof strategy backtest", more, engine)
            has("Take losing channels off Auto", "channel signals bad record", more, engine)
            has("Pause strategies that drift", "backtest live results", more, engine)
            has("Risk on one currency", "exposure correlation", more, engine)
            has("Largest total position", "leverage exposure", more, engine)
            has("Refuse prices older than", "stale quote feed lag", more, engine)
            has("Small-account execution", "minimum lot low account override", only = engine)
            has("Backtest tick recording", "record live ticks store history", only = engine)
        }
        on("Chart defaults") {
            has("One-click trade bar", "buy sell bar show hide top bottom")
            has("News on the chart", "release lines calendar")
            has("Chart markup", "ranker learn lines retrain", only = engine)
        }
        on("Notifications") {
            has("Fills and closes", "trade opened closed alert push")
            has("Signals pop up", "signal popup banner alert")
            has("News release alerts", "calendar actual forecast")
            has("Trade sounds", "sound noise ringtone mute silent")
            has("Vibrate on actions", "haptics buzz vibration")
            has("Shake phone to report an issue", "bug problem support screenshot")
            has("Floating bubble", "overlay equity over other apps")
        }
        on("Appearance") {
            has("Theme", "dark light night mode system phone")
            has("Colour-blind palette", "colour blind color colors green red blue orange accessibility")
        }
        on("Widgets") {
            has("Card style", "look glass solid")
            has("Accent colour", "color look")
            has("Hide balances", "privacy mask money")
            has("Show active session & countdown", "london new york asia clock")
            has("Compact rows", "small dense")
            has("Add to home screen", "place pin")
            has("Trade from the chart widget", "buy sell home screen order")
            has("Tell me when a strategy is near", "strategy watch alert notice")
        }
        on("AI and voice") {
            has("AI Provider", "api key openai claude gemini openrouter deepseek ollama model")
            has("On-Device Open-Weight Models", "offline ai llama gguf download local")
            has("Your computers' AI", "local assistant computer own", only = member)
        }
        on("Offline voice") {
            has("Offline voice input", "microphone mic speech dictation talk")
            has("Offline listening", "speech recognition download model")
        }
        on("Updates") {
            has("Tell me about updates", "check for updates automatic new version upgrade install")
        }
        on("About") {
            has("Connection check", "cannot connect test broker internet problem")
            has("Support & downloads", "help website desktop copy info")
            has("Licences & notice", "terms licence legal open source")
        }
        on("Rules and trade management") {
            has("Non-negotiables", "rulebook my rules limit max trades", only = { it.engine || it.paper })
            has("Auto breakeven", "break even be stop entry lock", only = engine)
            has("Trailing stop", "trail distance step", only = engine)
            has("Layering", "adds scale in pyramid pullback spacing grid", only = engine)
            has("Use for all strategies", "account trade management exits", only = engine)
            has("Smart reversal protection", "candle reversal guard", only = engine)
            has("Daily target", "goal stop for today bank lock", only = engine)
            has("Automatic markup", "swing trend lines support resistance levels atr", listOf("Automatic markup"), engine)
            has("Account limits", "risk cap daily loss stop currency exposure leverage", only = engine)
        }
        on("Account Guardian") {
            has("Hard-block violating orders", "prop firm ftmo fundednext the5ers block refuse")
            has("My own limits", "custom money cash daily loss drawdown trailing lock best day consistency topstep futures reset")
        }
        on("Chart settings") {
            has("Candles shown", "zoom count number bars")
            has("Keep screen awake on chart", "dim sleep display on")
        }
        on("Studies") {
            has("Compare with", "second market overlay correlation")
        }
        on("Channels") {
            has("Trading rules", "channel targets entries layers breakeven trailing lots risk stop")
        }
        on("Chart layout") {
            has("Buy and Sell bar", "trade bar top bottom hide")
            has("1-click trading", "one click one tap confirm")
            has("Charts", "split several two four grid stacked")
            for ((key, title) in ChartShown.WORDS) if (key !in ChartShown.NEEDS_RANGE) has(title, SHOWN_WORDS[key].orEmpty())
            has("Volume", "bars histogram")
        }
    }

    /** The settings pages themselves, which the search finds as well. The rest of Settings is found by its group. */
    private val OTHER_PAGES = setOf("Rules and trade management", "Account Guardian", "Channels", "Telegram", "Chart settings", "Chart layout")

    /** A page in the list that is really one setting on another page, as Protections is: the setting answers for it. */
    fun isSetting(p: AppPage): Boolean = ALL.any { it.label == p.title && it.page.screen == p.screen && it.page.part == p.part }

    fun isSettingsPage(p: AppPage): Boolean = p.group == MenuGroup.SETTINGS || p.title in OTHER_PAGES

    /** The settings, and the settings pages, that [who] can open and [typed] finds: names that start with it first. */
    fun find(typed: String, who: MenuFor): List<Found> = AppSearch.settings(typed, who)

    /** The page of Settings called [page], as the menu lists it. */
    fun pageOf(page: SettingsPage): AppPage = AppMenu.PAGES.first { it.group == MenuGroup.SETTINGS && it.screen == Screen.Settings && it.part == page.name }
    fun page(title: String): AppPage = AppMenu.PAGES.single { it.title == title }

    fun nothing(typed: String): String = "No setting found for “${typed.trim()}”. Try a word such as password, theme or breakeven."

    /** Whether the words on the screen are [label]: some carry more after it, as in "Sign out of …". */
    fun isIt(label: String, onScreen: String): Boolean {
        fun plain(s: String) = s.replace('’', '\'').trim().lowercase(java.util.Locale.ROOT)
        val a = plain(label); val b = plain(onScreen)
        return b == a || b.startsWith(a) && !b[a.length].isLetterOrDigit()
    }
}

/** Other words for the chart's own switches ([ChartShown.WORDS]). */
private val SHOWN_WORDS = mapOf(
    ChartShown.SWITCHES to "switches toolbar account name armed", ChartShown.TOOLS to "toolbar lines", ChartShown.TRADES to "positions entry stop lines", ChartShown.ALERTS to "price alert lines",
    ChartShown.DRAWINGS to "trend lines hide", ChartShown.QUOTES to "price spread", ChartShown.GRID to "lines background", ChartShown.COUNTDOWN to "countdown timer clock", ChartShown.CROSSHAIR to "cursor pointer",
    "warn_stuck" to "stop loss warning halted", "warn_shuts" to "stop loss warning weekend close gap", "warn_tiny" to "stop loss warning tight spread",
)
