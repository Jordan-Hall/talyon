package com.golddesk.mobile.data

import android.content.Context
import android.content.SharedPreferences
import com.golddesk.mobile.BuildConfig

/**
 * The bottom bar as it ships: Home (everything at a glance, and the way into
 * every section), the chart, the trades that are open, and signals. History
 * is one tap from Home and in the drawer; anyone can put it back on the bar.
 */
val DEFAULT_BOTTOM_TABS = listOf("home", "signals", "chart", "trades", "history")

/** The bar every install had before Home: what an unchanged existing install keeps, behind Home. */
private val PRE_HOME_BOTTOM_TABS = listOf("chart", "trades", "history")

/** Keystore-encrypted account credentials, pairing tokens and app preferences. */
class Prefs(context: Context) {

    private val prefs: SharedPreferences = SecurePrefsStore.open(context, "gold-desk-secure")

    var baseUrl: String
        get() = prefs.getString(KEY_URL, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_URL, value.trim()).apply()

    var token: String
        get() = prefs.getString(KEY_TOKEN, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_TOKEN, value.trim()).apply()

    /** Default risk per manual trade, as a percentage of equity. */
    var riskPct: Double
        get() = prefs.getString(KEY_RISK, "0.5")?.toDoubleOrNull() ?: 0.5
        set(value) = prefs.edit().putString(KEY_RISK, value.toString()).apply()

    /**
     * Optional MT5 bridge endpoint (the machine running the terminal). When set,
     * the app streams live prices from it instead of waiting on the desk poll,
     * and can manage price alerts. Unset simply means neither feature appears.
     */
    var bridgeUrl: String
        get() = prefs.getString(KEY_BRIDGE, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_BRIDGE, value.trim()).apply()

    /** Optional bearer token for the bridge (set BRIDGE_TOKEN on the bridge too). */
    var bridgeToken: String
        get() = prefs.getString(KEY_BRIDGE_TOKEN, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_BRIDGE_TOKEN, value.trim()).apply()

    /**
     * Where the trade-management engine (gd-core) runs: "phone" hosts it inside
     * this app's foreground service; "remote" talks to a daemon on the desk/VPS.
     */
    var engineMode: String
        get() = prefs.getString(KEY_ENGINE_MODE, null)?.takeIf { it.isNotBlank() }
            ?: defaultEngineMode(null, prefs.getString(KEY_CORE_URL, "").orEmpty(), accounts)
        set(value) = prefs.edit().putString(KEY_ENGINE_MODE, value.trim()).apply()

    /**
     * The accounts you have set up, and which one is live.
     *
     * An account is an engine (see [Accounts]), so switching account switches
     * every screen at once. A fresh install has none: it starts at
     * "Connect an MT5 account", never at a desk baked into the build.
     */
    var accounts: List<TradingAccount>
        get() = Accounts.parse(prefs.getString(KEY_ACCOUNTS, "").orEmpty())
        set(value) = prefs.edit().putString(KEY_ACCOUNTS, Accounts.serialise(value)).apply()

    var activeAccountId: String
        get() = prefs.getString(KEY_ACTIVE_ACCOUNT, "").orEmpty().ifBlank { accounts.firstOrNull()?.id.orEmpty() }
        set(value) = prefs.edit().putString(KEY_ACTIVE_ACCOUNT, value).apply()

    val activeAccount: TradingAccount?
        get() = accounts.firstOrNull { it.id == activeAccountId } ?: accounts.firstOrNull()

    /**
     * gd-core URL for the active account. Blank on a fresh install: prices
     * and bars come from the engine on this phone, not from a desk.
     */
    var coreUrl: String
        get() = prefs.getString(KEY_CORE_URL, "").orEmpty()
            .ifBlank { activeAccount?.engineUrl.orEmpty() }
        set(value) = prefs.edit().putString(KEY_CORE_URL, value.trim()).apply()

    var coreToken: String
        get() = prefs.getString(KEY_CORE_TOKEN, "").orEmpty()
            .ifBlank { activeAccount?.engineToken.orEmpty() }
        set(value) = prefs.edit().putString(KEY_CORE_TOKEN, value.trim()).apply()

    /**
     * Run several accounts at once (Settings, Account). Off by default: one
     * account is connected, and switching disarms the one you leave. On, each
     * account with Keep running stays connected beside the one on screen,
     * armed or not on its own (engine/SeveralAccounts.kt).
     */
    /** The risk disclaimer version accepted on this device (0: never). */
    var disclaimerAccepted: Int
        get() = prefs.getInt("risk_disclaimer_accepted", 0)
        set(value) = prefs.edit().putInt("risk_disclaimer_accepted", value).apply()

    var runSeveralAccounts: Boolean
        get() = prefs.getBoolean("run_several_accounts", false)
        set(value) = prefs.edit().putBoolean("run_several_accounts", value).apply()

    /** The saved accounts (by id) that stay connected when another is on screen. Only read with [runSeveralAccounts] on. */
    var keepRunningIds: Set<String>
        get() = prefs.getStringSet("keep_running_accounts", emptySet()).orEmpty().toSet()
        set(value) = prefs.edit().putStringSet("keep_running_accounts", value.toSet()).apply()

    fun useAccount(id: String) {
        val account = accounts.first { it.id == id }
        require(account.mode in ConnectionMode.available(BuildConfig.SUPPORTS_TERMINAL_BRIDGE)) { "This connection mode is unavailable in this app" }
        prefs.edit().putString(KEY_ACTIVE_ACCOUNT, id)
            .remove(KEY_CORE_URL).remove(KEY_CORE_TOKEN)
            .remove(KEY_PHONE_BRIDGE_URL).remove(KEY_PHONE_BRIDGE_TOKEN)
            .putString(KEY_ENGINE_MODE, if (account.onPhone) "phone" else "remote")
            .putString(KEY_PHONE_TRANSPORT, when (account.mode) {
                ConnectionMode.NATIVE -> "native"
                ConnectionMode.WEBTERM, ConnectionMode.REMOTE -> "webterm"
                ConnectionMode.BRIDGE -> error("The MT5 terminal bridge is retired")
            })
            .putString(KEY_MT5_LOGIN, account.mtLogin.toString())
            .putString(KEY_MT5_PASSWORD, account.mtPassword)
            .putString(KEY_MT5_SERVER, account.mtServer)
            .putBoolean(KEY_ONBOARDED, true)
            .commit().also { check(it) { "Could not save the selected account" } }
    }

    val connection: TradingAccount get() {
        activeAccount?.takeIf { it.connectionMode != null }?.let { return it }
        val old = activeAccount
        return TradingAccount(
            id = old?.id ?: "legacy", name = old?.name ?: "Account",
            engineUrl = if (engineMode == "remote") coreUrl else "", engineToken = coreToken,
            bridgeUrl = phoneBridgeUrl, bridgeToken = phoneBridgeToken,
            mtLogin = if (engineMode == "phone" && phoneTransport != "bridge") mt5Login else old?.mtLogin ?: 0,
            mtPassword = mt5Password, mtServer = if (engineMode == "phone" && phoneTransport != "bridge") mt5Server else old?.mtServer.orEmpty(),
            connectionMode = if (engineMode == "remote") ConnectionMode.REMOTE else when (phoneTransport) {
                "native" -> ConnectionMode.NATIVE
                "webterm" -> ConnectionMode.WEBTERM
                else -> ConnectionMode.BRIDGE
            },
        )
    }

    var telegramApiId: String
        get() = prefs.getString("telegram_api_id", "").orEmpty()
        set(value) = prefs.edit().putString("telegram_api_id", value).apply()
    var telegramApiHash: String
        get() = prefs.getString("telegram_api_hash", "").orEmpty()
        set(value) = prefs.edit().putString("telegram_api_hash", value).apply()

    /** The owner signed their own Telegram in on this account's engine and has not disconnected it. */
    fun telegramLinked(account: String): Boolean = prefs.getBoolean("telegram_linked_$account", false)
    fun setTelegramLinked(account: String, on: Boolean) = prefs.edit().putBoolean("telegram_linked_$account", on).apply()

    /** Bridge URL/token the phone-hosted engine should use for its transport. */
    var phoneBridgeUrl: String
        get() = prefs.getString(KEY_PHONE_BRIDGE_URL, "").orEmpty()
            .ifBlank { activeAccount?.bridgeUrl.orEmpty() }
            .ifBlank { if (BuildConfig.BRAND_CUSTOMER_APP) "" else bridgeUrl }
        set(value) = prefs.edit().putString(KEY_PHONE_BRIDGE_URL, value.trim()).apply()

    var phoneBridgeToken: String
        get() = prefs.getString(KEY_PHONE_BRIDGE_TOKEN, "").orEmpty()
            .ifBlank { activeAccount?.bridgeToken.orEmpty() }
            .ifBlank { if (BuildConfig.BRAND_CUSTOMER_APP) "" else bridgeToken }
        set(value) = prefs.edit().putString(KEY_PHONE_BRIDGE_TOKEN, value.trim()).apply()

    /**
     * How the phone-hosted engine reaches the broker: native MT5 or the web terminal.
     * Nothing saved means native MT5, the connection that places trades; the
     * web terminal cannot place trades yet. A saved legacy bridge choice
     * remains visible for a reconnect diagnostic.
     *
     * Webterm needs the MT5 account password on the phone. It is held in the
     * same encrypted, keystore-backed store as the desk token -- but a token
     * can be rotated and a broker password cannot, so the phone only ever
     * holds one because the owner typed it in deliberately.
     */
    var phoneTransport: String
        get() {
            val fallback = "native"
            return prefs.getString(KEY_PHONE_TRANSPORT, fallback).orEmpty().ifBlank { fallback }
        }
        set(value) = prefs.edit().putString(KEY_PHONE_TRANSPORT, value).apply()

    var mt5Login: Long
        get() = prefs.getString(KEY_MT5_LOGIN, null)?.toLongOrNull() ?: 0L
        set(value) = prefs.edit().putString(KEY_MT5_LOGIN, value.toString()).apply()

    var mt5Password: String
        get() = prefs.getString(KEY_MT5_PASSWORD, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_MT5_PASSWORD, value).apply()

    var mt5Server: String
        get() = prefs.getString(KEY_MT5_SERVER, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_MT5_SERVER, value.trim()).apply()

    /** All three present, so a web-terminal login can actually be attempted. */
    val mt5Ready: Boolean
        get() = mt5Login > 0 && mt5Password.isNotBlank() && mt5Server.isNotBlank()

    /** Forget the broker credentials; reconnect requires entering them again. */
    fun clearMt5() {
        prefs.edit().remove(KEY_MT5_LOGIN).remove(KEY_MT5_PASSWORD).remove(KEY_MT5_SERVER)
            .apply()
    }

    /**
     * Arming starts live trading. When the broker password lives on this phone
     * a lost handset would otherwise be enough to trade the account, so the
     * brand that stores one asks for a fingerprint first. Reading is never
     * gated -- only the act that moves money.
     */
    val requireBiometricToArm: Boolean get() = mt5Ready

    /**
     * Float a bubble over other apps showing the account. Off by default: a
     * chat head on your home screen is a choice, not a default, and it is
     * worth nothing to someone who never leaves the app.
     */
    var deskBubble: Boolean
        get() = prefs.getBoolean(KEY_DESK_BUBBLE, false)
        set(value) = prefs.edit().putBoolean(KEY_DESK_BUBBLE, value).apply()

    /** True when this owner build carries a desk preset (offered in "Connect a desk", never connected to by itself). */
    val hasBuiltInDesk: Boolean get() = Accounts.deskPreset().isNotBlank()
    val builtInDeskName: String get() = BuildConfig.DESK_NAME

    /** Notify on fills and closes, and keep a background watch to catch them. */
    var notifyTrades: Boolean
        get() = prefs.getBoolean(KEY_NOTIFY_TRADES, true)
        set(value) = prefs.edit().putBoolean(KEY_NOTIFY_TRADES, value).apply()

    /** How a waiting signal shows while the app is open: "discreet" a quiet
     *  banner out of the way, or "popup" a dialog that asks then and there.
     *  When the app is not open it is always the phone notification. */
    var signalAlertStyle: String
        get() = prefs.getString(KEY_SIGNAL_ALERT, "discreet").orEmpty().ifBlank { "discreet" }
        set(value) = prefs.edit().putString(KEY_SIGNAL_ALERT, value).apply()

    /** "system" | "light" | "dark". */
    var themeMode: String
        // Follow the phone unless the owner says otherwise: a trading screen
        // read at night should be dark without anyone asking for it.
        get() = prefs.getString(KEY_THEME, "system").orEmpty().ifBlank { "system" }
        set(value) = prefs.edit().putString(KEY_THEME, value).apply()

    /** Blue/orange instead of green/red, for red-green colour blindness. */
    var colourBlind: Boolean
        get() = prefs.getBoolean(KEY_COLOUR_BLIND, BuildConfig.BRAND_COLOUR_BLIND_DEFAULT)
        set(value) = prefs.edit().putBoolean(KEY_COLOUR_BLIND, value).apply()

    /** Check the engine for a newer build in the background and notify. */
    /** Vibrate on actions and signals (ui/Haptics.kt). */
    var haptics: Boolean
        get() = prefs.getBoolean(KEY_HAPTICS, true)
        set(value) = prefs.edit().putBoolean(KEY_HAPTICS, value).apply()

    /** Shake phone to trigger a haptic pulse and open an issue report with screenshot. */
    var shakeToReport: Boolean
        get() = prefs.getBoolean("shake_to_report", true)
        set(value) = prefs.edit().putBoolean("shake_to_report", value).apply()

    /** Trade sounds (data/TradeSounds.kt): on unless switched off. */
    var tradeSoundsEnabled: Boolean
        get() = prefs.getBoolean("trade_sounds_enabled", true)
        set(value) = prefs.edit().putBoolean("trade_sounds_enabled", value).apply()

    /**
     * Built-in strategies (LocalStrategies.Preset ids) the owner removed from the
     * Strategy lab list; they are offered again under "Removed strategies".
     */
    var hiddenPresets: Set<String>
        get() = prefs.getStringSet("hidden_strategy_presets", emptySet()).orEmpty().toSet()
        set(value) = prefs.edit().putStringSet("hidden_strategy_presets", value).apply()

    fun tradeSound(event: TradeSoundEvent): SoundChoice = SoundChoice.of(prefs.getString("trade_sound_${event.key}", null))

    fun setTradeSound(event: TradeSoundEvent, choice: SoundChoice) {
        prefs.edit().putString("trade_sound_${event.key}", choice.key).apply()
    }

    var autoUpdateCheck: Boolean
        get() = prefs.getBoolean(KEY_AUTO_UPDATE, true)
        set(value) = prefs.edit().putBoolean(KEY_AUTO_UPDATE, value).apply()

    /** Whether the user has seen the get-started page. */
    /**
     * Whether setup is done. A phone-only brand is not set up until it has an
     * account to talk to, however many times it was opened before -- otherwise
     * an install carried over from an earlier build never sees the new setup
     * screen and sits there unable to reach anything.
     */
    val setupComplete: Boolean get() = onboarded && isCoreConfigured

    var onboarded: Boolean
        get() = prefs.getBoolean(KEY_ONBOARDED, false)
        set(value) = prefs.edit().putBoolean(KEY_ONBOARDED, value).apply()

    /** The set-up guide's progress as stored text; null until the guide has opened once. */
    var firstRunStored: String?
        get() = prefs.getString("first_run_state", null)
        set(value) = prefs.edit().putString("first_run_state", value).apply()

    var firstRun: FirstRunState
        get() = FirstRunState.parse(firstRunStored)
        set(value) { firstRunStored = value.serialise() }

    /** Whether the guide should open by itself on this launch. */
    val firstRunOpensOnLaunch: Boolean
        get() = FirstRunState.opensOnLaunch(firstRunStored, onboarded, accounts.size, isConfigured || coreUrl.isNotBlank())

    /** Wipe the typed endpoints so the built-in desk applies again. */
    fun useBuiltInDesk() {
        prefs.edit().remove(KEY_CORE_URL).remove(KEY_CORE_TOKEN).remove(KEY_PHONE_BRIDGE_URL).remove(KEY_PHONE_BRIDGE_TOKEN).apply()
    }

    /** Stable id the phone engine holds the lease under. */
    val phoneEngineId: String
        get() {
            val existing = prefs.getString(KEY_PHONE_ENGINE_ID, "").orEmpty()
            if (existing.isNotBlank()) return existing
            val fresh = "phone-" + java.util.UUID.randomUUID().toString().take(8)
            prefs.edit().putString(KEY_PHONE_ENGINE_ID, fresh).apply()
            return fresh
        }

    /** Last chart symbol/timeframe, purely a convenience. */
    var chartSymbol: String
        get() = prefs.getString(KEY_CHART_SYMBOL, DefaultMarkets.FIRST).orEmpty().ifBlank { DefaultMarkets.FIRST }
        set(value) = prefs.edit().putString(KEY_CHART_SYMBOL, value).apply()

    var chartTimeframe: String
        get() = com.golddesk.mobile.chart.Timeframes.canonical(prefs.getString(KEY_CHART_TF, "M15").orEmpty()) ?: "M15"
        set(value) = prefs.edit().putString(KEY_CHART_TF, value).apply()

    /** Timeframes the member added ("Add your own": 90m, 2D, 3M …), in the order added. */
    var chartCustomTimeframes: List<String>
        get() = prefs.getString("chart_tf_custom", "").orEmpty().split(',').mapNotNull { com.golddesk.mobile.chart.Timeframes.canonical(it) }.distinct()
        set(value) = prefs.edit().putString("chart_tf_custom", value.mapNotNull { com.golddesk.mobile.chart.Timeframes.canonical(it) }.distinct().joinToString(",")).apply()

    /** Timeframes pinned as favourites in the chart's timeframe picker, in the member's order. */
    var chartFavouriteTimeframes: List<String>
        get() = com.golddesk.mobile.chart.Timeframes.parseFavourites(prefs.getString("chart_tf_favourites", null))
        set(value) = prefs.edit().putString("chart_tf_favourites", com.golddesk.mobile.chart.Timeframes.encodeFavourites(value)).apply()

    /** The member's changes to the chart's market drop-down for one account ([MyMarkets.accountKey]). */
    fun chartMarketEdits(account: String): MyMarkets.Edits =
        MyMarkets.Edits.decode(prefs.getString("chart_markets_added_$account", null), prefs.getString("chart_markets_removed_$account", null))

    fun setChartMarketEdits(account: String, edits: MyMarkets.Edits) {
        prefs.edit().putString("chart_markets_added_$account", edits.encodeAdded()).putString("chart_markets_removed_$account", edits.encodeRemoved()).apply()
    }

    /** The split chart view, as [com.golddesk.mobile.chart.SplitLayout.encode] writes it; blank is one chart. */
    var chartSplit: String
        get() = prefs.getString("chart_split", "").orEmpty()
        set(value) = prefs.edit().putString("chart_split", value).apply()

    /** Another market laid over the chart; blank for none. */
    var chartCompare: String
        get() = prefs.getString("chart_compare", "").orEmpty()
        set(value) = prefs.edit().putString("chart_compare", value).apply()

    /** SuperTrend, Ichimoku and the other advanced studies that are on. */
    var rustStudies: Set<String>
        get() = prefs.getStringSet("chart_rust_studies", emptySet()).orEmpty().toSet()
        set(value) = prefs.edit().putStringSet("chart_rust_studies", value).apply()

    /** Chart views saved while signed out, in the form every app shares (SavedViews). */
    var localChartViews: String
        get() = prefs.getString("local_chart_views", "").orEmpty()
        set(value) = prefs.edit().putString("local_chart_views", value).apply()

    var lineChart: Boolean
        get() = prefs.getBoolean("chart_line", false)
        set(value) = prefs.edit().putBoolean("chart_line", value).apply()

    /** Automatic markup layers that are on. None until you turn one on. */
    var overlays: Set<String>
        get() = prefs.getString(KEY_OVERLAYS, "").orEmpty().split(',').filter { it.isNotBlank() }.toSet()
        set(value) = prefs.edit().putString(KEY_OVERLAYS, value.joinToString(",")).apply()

    /** Saved custom Pine Script chart indicators/overlays (JSON array, synced cross-platform). */
    var pineChartScriptsJson: String
        get() = prefs.getString("chart_pine_scripts_json", "[]").orEmpty().ifBlank { "[]" }
        set(value) = prefs.edit().putString("chart_pine_scripts_json", value.ifBlank { "[]" }).apply()

    /**
     * Day, week and month levels on the chart (Chart settings): the previous
     * day, week and month, their colours and labels. The month is read from
     * a new key so it is on for everyone once (it used to start off).
     */
    var chartLevels: com.golddesk.mobile.chart.LevelChoice
        get() {
            fun colour(key: String): Long? = if (prefs.contains(key)) prefs.getLong(key, 0L) else null
            fun look(key: String) = prefs.getString(key, null)?.let { com.golddesk.mobile.chart.PeriodLook.decode(it) } ?: com.golddesk.mobile.chart.PeriodLook()
            return com.golddesk.mobile.chart.LevelChoice(
                day = prefs.getBoolean("chart_levels_day", true),
                week = prefs.getBoolean("chart_levels_week", true),
                month = prefs.getBoolean("chart_levels_month_v2", true),
                mids = prefs.getBoolean("chart_levels_mids", true),
                dayColour = colour("chart_levels_day_colour"),
                weekColour = colour("chart_levels_week_colour"),
                monthColour = colour("chart_levels_month_colour"),
                labels = runCatching { com.golddesk.mobile.chart.LabelStyle.valueOf(prefs.getString("chart_levels_labels", "SHORT")!!) }.getOrDefault(com.golddesk.mobile.chart.LabelStyle.SHORT),
                dayName = prefs.getString("chart_levels_day_name", "").orEmpty(),
                weekName = prefs.getString("chart_levels_week_name", "").orEmpty(),
                monthName = prefs.getString("chart_levels_month_name", "").orEmpty(),
                dayLook = look("chart_levels_day_look"),
                weekLook = look("chart_levels_week_look"),
                monthLook = look("chart_levels_month_look"),
            )
        }
        set(value) {
            val e = prefs.edit().putBoolean("chart_levels_day", value.day).putBoolean("chart_levels_week", value.week)
                .putBoolean("chart_levels_month_v2", value.month).putBoolean("chart_levels_mids", value.mids)
                .putString("chart_levels_labels", value.labels.name)
                .putString("chart_levels_day_name", value.dayName).putString("chart_levels_week_name", value.weekName)
                .putString("chart_levels_month_name", value.monthName)
                .putString("chart_levels_day_look", value.dayLook.encode()).putString("chart_levels_week_look", value.weekLook.encode())
                .putString("chart_levels_month_look", value.monthLook.encode())
            for ((key, c) in listOf("chart_levels_day_colour" to value.dayColour, "chart_levels_week_colour" to value.weekColour, "chart_levels_month_colour" to value.monthColour)) {
                if (c == null) e.remove(key) else e.putLong(key, c)
            }
            e.apply()
        }

    /** What the study sheets set (opening range, zones, VWAP bands, own colours, the OLTG study), as one text. */
    var studySettings: com.golddesk.mobile.chart.StudySettings
        get() = com.golddesk.mobile.chart.StudySettings.decode(prefs.getString("chart_study_settings", "").orEmpty())
        set(value) = prefs.edit().putString("chart_study_settings", value.encode()).apply()

    /**
     * Show the one-click Sell/Buy bar. A new key: before 1.0.46 the bar had a
     * collapse arrow, and that old choice hid the bar with no visible way back.
     */
    var showOrderBar: Boolean
        get() = prefs.getBoolean(KEY_ORDER_BAR_SHOWN, true)
        set(value) = prefs.edit().putBoolean(KEY_ORDER_BAR_SHOWN, value).apply()

    /**
     * Where Sell and Buy sit: "top", a bar under the chart toolbar as in MT5
     * (the default); "bottom", a bar above the tabs; or "chart", two pills
     * over the bottom left of the chart for anyone who chooses it.
     */
    var orderBarPosition: String
        get() = prefs.getString(KEY_ORDER_BAR_POSITION, null).let { if (it == "bottom" || it == "chart") it else "top" }
        set(value) = prefs.edit().putString(KEY_ORDER_BAR_POSITION, if (value == "bottom" || value == "chart") value else "top").apply()

    /** The place as every app saves it ("top", "bottom", "chart", "hidden"); null until one is chosen. Hiding keeps the last place. */
    var tradeBarPlace: String?
        get() = if (!showOrderBar) "hidden" else if (prefs.contains(KEY_ORDER_BAR_POSITION)) orderBarPosition else null
        set(value) {
            if (value != null && value !in TRADE_BAR_PLACES) return
            showOrderBar = value != "hidden"
            if (value == null) prefs.edit().remove(KEY_ORDER_BAR_POSITION).apply() else if (value != "hidden") orderBarPosition = value
        }

    /** Each study's own lengths, as `chart_study_settings` in the saved chart (StudyValues). [studySettings] has that name on this phone already. */
    var chartStudyValues: String
        get() = prefs.getString("chart_study_values", "").orEmpty()
        set(value) = prefs.edit().putString("chart_study_values", value).apply()

    /** What is on the chart but not drawn, as `chart_hidden` (ChartHidden). */
    var chartHidden: String
        get() = prefs.getString("chart_hidden", "").orEmpty()
        set(value) = prefs.edit().putString("chart_hidden", value).apply()

    /** What the Layout sheet turned off, as `chart_show` (ChartShown). */
    var chartShow: String
        get() = prefs.getString("chart_show", "").orEmpty()
        set(value) = prefs.edit().putString("chart_show", value).apply()

    /** Own scripts taken off the chart, as `pine_off` (PineShelf). */
    var pineOffJson: String
        get() = prefs.getString("chart_pine_off_json", "").orEmpty()
        set(value) = prefs.edit().putString("chart_pine_off_json", value).apply()

    /**
     * Which screens sit on the bottom bar, in order, as a comma-separated list
     * of keys. Chart, Trades and History are the three the owner uses all day;
     * anything else stays one swipe away in the drawer. An empty or unreadable
     * value falls back to that default rather than leaving no way to navigate.
     */
    var bottomTabs: List<String>
        get() {
            // The redesign (12 Nov 2026): every install moves once to Today,
            // Signals, Chart, Trades and History, with the menu behind the
            // top-left button; a choice made after that sticks.
            if (!prefs.getBoolean(KEY_REDESIGN_TABS, false)) {
                prefs.edit().putBoolean(KEY_REDESIGN_TABS, true).putBoolean(KEY_HOME_TAB_ADDED, true)
                    .putString(KEY_BOTTOM_TABS, DEFAULT_BOTTOM_TABS.joinToString(",")).apply()
                return DEFAULT_BOTTOM_TABS
            }
            // The Copy tab lasted a day (12-13 Nov 2026): History takes its place.
            val stored = (prefs.getString(KEY_BOTTOM_TABS, null) ?: "")
                .split(',').map { it.trim() }.filter { it.isNotEmpty() }
                .map { if (it == "copy") "history" else it }.distinct()
            // Home arrived after installs already had a bar. Once, on the first
            // read: an install that chose its own bar gets Home at the front of
            // it; one already set up on the old default keeps that default
            // (Chart, Trades, History) with Home in front, rather than
            // silently losing History. A new install takes the new default.
            // Any later choice -- including taking Home off -- sticks.
            if (!prefs.getBoolean(KEY_HOME_TAB_ADDED, false)) {
                val migrated = when {
                    stored.isNotEmpty() -> if ("home" in stored) null else listOf("home") + stored
                    onboarded || isConfigured || isCoreConfigured -> listOf("home") + PRE_HOME_BOTTOM_TABS
                    else -> null
                }
                val edit = prefs.edit().putBoolean(KEY_HOME_TAB_ADDED, true)
                if (migrated != null) edit.putString(KEY_BOTTOM_TABS, migrated.joinToString(","))
                edit.apply()
                if (migrated != null) return migrated
            }
            return stored.ifEmpty { DEFAULT_BOTTOM_TABS }
        }
        set(value) {
            val cleaned = value.map { it.trim() }.filter { it.isNotEmpty() }.distinct()
            prefs.edit()
                .putString(KEY_BOTTOM_TABS, cleaned.ifEmpty { DEFAULT_BOTTOM_TABS }.joinToString(","))
                // An explicit choice ends the one-time migrations.
                .putBoolean(KEY_HOME_TAB_ADDED, true)
                .putBoolean(KEY_REDESIGN_TABS, true)
                .apply()
        }

    /**
     * Send market orders straight from the chart buttons, MT5 one-click style.
     *
     * Off until the trader turns it on. An earlier version turned it on by
     * itself once, so an "on" from then says nothing about what was wanted:
     * [oneClickUnanswered] asks before the first order that would go at once.
     */
    var oneClick: Boolean
        get() = OneClickChoice.of(prefs.getBoolean(KEY_ONE_CLICK, false), prefs.getBoolean(KEY_ONE_CLICK_ADOPTED, false), prefs.getBoolean(KEY_ONE_CLICK_CHOSEN, false)) == OneClickChoice.ON
        set(value) = prefs.edit().putBoolean(KEY_ONE_CLICK, value).putBoolean(KEY_ONE_CLICK_CHOSEN, true).apply()

    /** One-click is on only because an earlier version turned it on: ask, and send nothing at once until it is answered. */
    val oneClickUnanswered: Boolean
        get() = OneClickChoice.of(prefs.getBoolean(KEY_ONE_CLICK, false), prefs.getBoolean(KEY_ONE_CLICK_ADOPTED, false), prefs.getBoolean(KEY_ONE_CLICK_CHOSEN, false)) == OneClickChoice.ASK

    /** Lot size the chart's quick buy/sell buttons use. */
    var quickLots: Double
        get() = prefs.getString(KEY_QUICK_LOTS, "0.01")?.toDoubleOrNull() ?: 0.01
        set(value) = prefs.edit().putString(KEY_QUICK_LOTS, value.toString()).apply()

    fun quickTrade(symbol: String): QuickTradeDefaults {
        val prefix = "quick_trade_${symbol}_"
        val fallback = if (symbol == "GLOBAL") QuickTradeDefaults(lots = quickLots, riskPct = riskPct) else quickTrade("GLOBAL")
        fun number(key: String, fallback: Double) = prefs.getString(prefix + key, null)?.toDoubleOrNull() ?: fallback
        return QuickTradeDefaults(
            mode = prefs.getString(prefix + "mode", fallback.mode).orEmpty(),
            lots = number("lots", fallback.lots), riskPct = number("risk_pct", fallback.riskPct), riskCash = number("risk_cash", fallback.riskCash),
            distanceUnit = prefs.getString(prefix + "unit", fallback.distanceUnit).orEmpty(),
            stopDistance = number("sl", fallback.stopDistance), targetDistance = number("tp", fallback.targetDistance),
        )
    }

    /**
     * Put the preset stop and target on quick trades: the chart's Buy and
     * Sell, the price ladder and the home-screen widget.
     *
     * Off until the trader turns it on: no stop or target is placed that they
     * did not ask for, and one is needed only when their own rules say so. A
     * new key, because the old one was switched on for everybody and so does
     * not say what anyone chose. The preset distances are kept.
     */
    var quickTradeProtection: Boolean
        get() = prefs.getBoolean(KEY_ATTACH_PROTECTION, false)
        set(value) = prefs.edit().putBoolean(KEY_ATTACH_PROTECTION, value).remove(KEY_PROTECTION_ADOPTED).apply()

    /**
     * True on a phone whose quick trades used to carry a stop and target
     * without being asked, until the trader has read that they no longer do.
     */
    val quickTradeChangeUnread: Boolean get() = prefs.getBoolean(KEY_PROTECTION_ADOPTED, false) && prefs.getBoolean(KEY_OLD_PROTECTION, true)
    fun quickTradeChangeRead() = prefs.edit().remove(KEY_PROTECTION_ADOPTED).apply()

    /**
     * Buy and Sell on the chart widget. Off by default: with it off the widget never sends
     * anything. With it on, a first tap only arms the button for 3 seconds.
     */
    var widgetTrading: Boolean
        get() = prefs.getBoolean(KEY_WIDGET_TRADING, false)
        set(value) = prefs.edit().putBoolean(KEY_WIDGET_TRADING, value).apply()

    /** The lot size the chart widget sends; never less than 0.01. */
    var widgetLots: Double
        get() = prefs.getString(KEY_WIDGET_LOTS, "0.01")?.toDoubleOrNull()?.takeIf { it.isFinite() && it >= 0.01 } ?: 0.01
        set(value) = prefs.edit().putString(KEY_WIDGET_LOTS, (if (value.isFinite() && value >= 0.01) value else 0.01).toString()).apply()

    /** A notification when a strategy on the strategy watch widget comes near its setup. Off by default. */
    var widgetNearAlerts: Boolean
        get() = prefs.getBoolean(KEY_WIDGET_NEAR_ALERTS, false)
        set(value) = prefs.edit().putBoolean(KEY_WIDGET_NEAR_ALERTS, value).apply()

    /** Hide exact balance and monetary P/L on home-screen widgets (privacy mode). Off by default. */
    var widgetHideBalances: Boolean
        get() = prefs.getBoolean(KEY_WIDGET_HIDE_BALANCES, false)
        set(value) = prefs.edit().putBoolean(KEY_WIDGET_HIDE_BALANCES, value).apply()

    /** Show live active session & countdown strip on tall widgets. On by default. */
    var widgetShowSession: Boolean
        get() = prefs.getBoolean(KEY_WIDGET_SHOW_SESSION, true)
        set(value) = prefs.edit().putBoolean(KEY_WIDGET_SHOW_SESSION, value).apply()

    /** Denser row layout on Markets, Watchlist & Open Trades widgets. Off by default. */
    var widgetCompact: Boolean
        get() = prefs.getBoolean(KEY_WIDGET_COMPACT, false)
        set(value) = prefs.edit().putBoolean(KEY_WIDGET_COMPACT, value).apply()

    /** Home-screen widget surface style: "obsidian" | "amoled" | "slate" | "contrast". */
    var widgetStyle: String
        get() = prefs.getString(KEY_WIDGET_STYLE, "obsidian").orEmpty().ifBlank { "obsidian" }
        set(value) = prefs.edit().putString(KEY_WIDGET_STYLE, value).apply()

    /** Home-screen widget accent key: "brand" | "emerald" | "sky" | "amber" | "rose". */
    var widgetAccent: String
        get() = prefs.getString(KEY_WIDGET_ACCENT, "brand").orEmpty().ifBlank { "brand" }
        set(value) = prefs.edit().putString(KEY_WIDGET_ACCENT, value).apply()

    fun hasQuickTradeOverride(symbol: String): Boolean = prefs.contains("quick_trade_${symbol}_mode")

    fun clearQuickTradeOverride(symbol: String) {
        val edit = prefs.edit()
        for (key in listOf("mode", "unit", "lots", "risk_pct", "risk_cash", "sl", "tp")) edit.remove("quick_trade_${symbol}_$key")
        edit.apply()
    }

    fun saveQuickTrade(symbol: String, value: QuickTradeDefaults) {
        require(value.valid)
        val prefix = "quick_trade_${symbol}_"
        prefs.edit().putString(prefix + "mode", value.mode).putString(prefix + "unit", value.distanceUnit)
            .putString(prefix + "lots", value.lots.toString()).putString(prefix + "risk_pct", value.riskPct.toString())
            .putString(prefix + "risk_cash", value.riskCash.toString()).putString(prefix + "sl", value.stopDistance.toString())
            .putString(prefix + "tp", value.targetDistance.toString()).apply()
    }

    /** How much of the chart each sub-pane takes, as dragged by the divider. */
    var subChartFraction: Float
        get() = prefs.getString(KEY_SUBCHART_FRACTION, "0.20")?.toFloatOrNull() ?: 0.20f
        set(value) = prefs.edit().putString(KEY_SUBCHART_FRACTION, value.toString()).apply()

    /** Sub-chart panes under the price, as "rsi:14,volume:1". */
    var subCharts: String
        get() = prefs.getString(KEY_SUBCHARTS, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_SUBCHARTS, value).apply()

    /**
     * Which period the history screen shows. It opens on today, then keeps
     * whatever you last picked — coming back to a screen you left on "month"
     * and finding "today" is the kind of thing you only notice as a loss.
     */
    var historyRange: String
        get() = prefs.getString(KEY_HISTORY_RANGE, "today").orEmpty().ifBlank { "today" }
        set(value) = prefs.edit().putString(KEY_HISTORY_RANGE, value).apply()

    /**
     * Apply a dragged stop or target the moment the finger lifts.
     *
     * Off to begin with: the first time you move a live level it is worth
     * seeing what you did before it reaches the broker. Once the gesture is
     * familiar the confirmation is just a tax on it.
     */
    var dragAutoConfirm: Boolean
        get() = prefs.getBoolean(KEY_DRAG_AUTO_CONFIRM, false)
        set(value) = prefs.edit().putBoolean(KEY_DRAG_AUTO_CONFIRM, value).apply()

    /**
     * Mark macro news on the chart as vertical lines. Off by default so a new
     * chart is clean; on, it shows a dashed line at each release, coloured red
     * for high impact, amber for medium.
     */
    /**
     * Send the app's reports (order results, refusals, broker link drops,
     * daily target changes, an hourly balance check) to the brand's support.
     * On by default; off deletes what waited and sends nothing.
     */
    var deviceLogsEnabled: Boolean
        get() = prefs.getBoolean("device_logs_enabled", true)
        set(value) = prefs.edit().putBoolean("device_logs_enabled", value).apply()
    var newsReleaseAlertsEnabled: Boolean
        get() = prefs.getBoolean("news_release_alerts_enabled", false)
        set(value) = prefs.edit().putBoolean("news_release_alerts_enabled", value).apply()
    var newsReleaseAlertsImportance: String
        get() = prefs.getString("news_release_alerts_importance", "high").orEmpty()
        set(value) = prefs.edit().putString("news_release_alerts_importance", value).apply()
    var newsAlertPermissionAsked: Boolean
        get() = prefs.getBoolean("news_alert_permission_asked", false)
        set(value) = prefs.edit().putBoolean("news_alert_permission_asked", value).apply()

    /** Whether Android 13+ notification permission has already been requested for signals/trades. */
    var signalNotificationPermissionAsked: Boolean
        get() = prefs.getBoolean("signal_notification_permission_asked", false)
        set(value) = prefs.edit().putBoolean("signal_notification_permission_asked", value).apply()

    /** This market's closed trades drawn on the chart; on unless switched off. */
    var pastTradesOnChart: Boolean
        get() = prefs.getBoolean("past_trades_on_chart", true)
        set(value) = prefs.edit().putBoolean("past_trades_on_chart", value).apply()

    /** Docked volume placement on the price chart: "off" | "bottom" | "left" | "right". */
    var chartVolumePlacement: String
        get() = prefs.getString("chart_volume_placement", "off").orEmpty()
        set(value) = prefs.edit().putString("chart_volume_placement", value).apply()

    /** Where the volume bars were put on the chart, as saved for every app; blank for the standard place. See ChartBoxStore. */
    var chartVolumeBox: String
        get() = prefs.getString("chart_volume_box", "").orEmpty()
        set(value) = prefs.edit().putString("chart_volume_box", value).apply()

    /** The lower studies put on the chart, by name, as saved for every app, with any this app does not know. */
    var chartStudyBoxes: String
        get() = prefs.getString("chart_study_boxes", "").orEmpty()
        set(value) = prefs.edit().putString("chart_study_boxes", value).apply()

    var newsOnChart: Boolean
        get() = prefs.getBoolean(KEY_NEWS_ON_CHART, false)
        set(value) = prefs.edit().putBoolean(KEY_NEWS_ON_CHART, value).apply()

    /** Lowest importance to mark: "high", "medium" or "low". */
    var newsMinImportance: String
        get() = prefs.getString(KEY_NEWS_MIN_IMP, "high").orEmpty().ifBlank { "high" }
        set(value) = prefs.edit().putString(KEY_NEWS_MIN_IMP, value).apply()

    /**
     * Which instrument History is filtered to, or blank for all of them.
     *
     * Blank is the safe default and the fallback: a saved symbol you have not
     * traded in the chosen period would otherwise show an empty screen that
     * looks like a fault rather than a filter.
     */
    var historySymbol: String
        get() = prefs.getString(KEY_HISTORY_SYMBOL, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_HISTORY_SYMBOL, value).apply()

    /** Source filter: "All", "Signals", "Auto" or "Manual". */
    var historySource: String
        get() = prefs.getString(KEY_HISTORY_SOURCE, "All").orEmpty().ifBlank { "All" }
        set(value) = prefs.edit().putString(KEY_HISTORY_SOURCE, value).apply()

    /** The signal channel the history is narrowed to; empty is every channel. */
    var historyChannel: String
        get() = prefs.getString(KEY_HISTORY_CHANNEL, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_HISTORY_CHANNEL, value).apply()

    /** The custom range's bounds, as epoch seconds. Zero means never picked. */
    var historyFrom: Long
        get() = prefs.getLong(KEY_HISTORY_FROM, 0L)
        set(value) = prefs.edit().putLong(KEY_HISTORY_FROM, value).apply()

    var historyTo: Long
        get() = prefs.getLong(KEY_HISTORY_TO, 0L)
        set(value) = prefs.edit().putLong(KEY_HISTORY_TO, value).apply()

    /** Moving averages / bands on the chart, as "ema:21,sma:200". */
    var indicators: String
        get() = prefs.getString(KEY_INDICATORS, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_INDICATORS, value).apply()

    /** App-open PIN / Biometric lock (toggleable on or off in Settings -> Account). */
    var appLockEnabled: Boolean
        get() = prefs.getBoolean(KEY_APP_LOCK_ENABLED, false)
        set(value) = prefs.edit().putBoolean(KEY_APP_LOCK_ENABLED, value).apply()

    /** "either" (Biometric + PIN), "pin" (PIN only), or "biometric" (Biometric / device credential). */
    var appLockMode: String
        get() = prefs.getString(KEY_APP_LOCK_MODE, "either").orEmpty().ifBlank { "either" }
        set(value) = prefs.edit().putString(KEY_APP_LOCK_MODE, value).apply()

    /** Salted SHA-256 hash of the user's 4-digit app-lock PIN (never plaintext). */
    var appLockPinHash: String
        get() = prefs.getString(KEY_APP_LOCK_PIN_HASH, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_APP_LOCK_PIN_HASH, value).apply()

    var appLockPinSalt: String
        get() = prefs.getString(KEY_APP_LOCK_PIN_SALT, "").orEmpty()
        set(value) = prefs.edit().putString(KEY_APP_LOCK_PIN_SALT, value).apply()

    /** Seconds in background before re-locking (0 = immediately every time the app opens). */
    var appLockGraceSeconds: Int
        get() = prefs.getInt(KEY_APP_LOCK_GRACE_SEC, 0).coerceIn(0, 300)
        set(value) = prefs.edit().putInt(KEY_APP_LOCK_GRACE_SEC, value.coerceIn(0, 300)).apply()

    val isConfigured: Boolean get() = baseUrl.isNotBlank() && token.isNotBlank()

    val isCoreConfigured: Boolean get() = if (engineMode == "phone") runCatching { ConnectionConfig.validate(connection); true }.getOrDefault(false) else coreUrl.isNotBlank()

    val isBridgeConfigured: Boolean get() = false

    fun clear() = prefs.edit().clear().apply()

    private companion object {
        const val KEY_BOTTOM_TABS = "bottom_tabs"
        const val KEY_HOME_TAB_ADDED = "home_tab_added"
        const val KEY_REDESIGN_TABS = "redesign_tabs_2026_11"
        const val KEY_URL = "base_url"
        const val KEY_TOKEN = "token"
        const val KEY_RISK = "risk_pct"
        const val KEY_BRIDGE = "bridge_url"
        const val KEY_BRIDGE_TOKEN = "bridge_token"
        const val KEY_ENGINE_MODE = "engine_mode"
        const val KEY_CORE_URL = "core_url"
        const val KEY_CORE_TOKEN = "core_token"
        const val KEY_PHONE_BRIDGE_URL = "phone_bridge_url"
        const val KEY_PHONE_BRIDGE_TOKEN = "phone_bridge_token"
        const val KEY_PHONE_TRANSPORT = "phone_transport"
        const val KEY_MT5_LOGIN = "mt5_login"
        const val KEY_MT5_PASSWORD = "mt5_password"
        const val KEY_MT5_SERVER = "mt5_server"
        const val KEY_DESK_BUBBLE = "desk_bubble"
        const val KEY_DESK_PURGED = "desk_purged"
        const val KEY_PHONE_ENGINE_ID = "phone_engine_id"
        const val KEY_CHART_SYMBOL = "chart_symbol"
        const val KEY_CHART_TF = "chart_tf"
        const val KEY_OVERLAYS = "overlays"
        const val KEY_INDICATORS = "indicators"
        const val KEY_SUBCHARTS = "subcharts"
        const val KEY_SUBCHART_FRACTION = "subchart_fraction"
        const val KEY_ORDER_BAR = "order_bar"
        const val KEY_ORDER_BAR_POSITION = "order_bar_position"
        val TRADE_BAR_PLACES = setOf("top", "bottom", "chart", "hidden")
        const val KEY_ORDER_BAR_SHOWN = "order_bar_shown"
        const val KEY_ONE_CLICK = "one_click"
        /** Set by an earlier version when it turned one-click on by itself. */
        const val KEY_ONE_CLICK_ADOPTED = "one_click_default_adopted"
        const val KEY_ONE_CLICK_CHOSEN = "one_click_chosen"
        const val KEY_ATTACH_PROTECTION = "quick_trade_add_stop_target"
        const val KEY_OLD_PROTECTION = "quick_trade_attach_protection"
        const val KEY_PROTECTION_ADOPTED = "quick_trade_protection_adopted"
        const val KEY_QUICK_LOTS = "quick_lots"
        const val KEY_WIDGET_TRADING = "widget_trading"
        const val KEY_WIDGET_LOTS = "widget_lots"
        const val KEY_WIDGET_NEAR_ALERTS = "widget_near_alerts"
        const val KEY_WIDGET_HIDE_BALANCES = "widget_hide_balances"
        const val KEY_WIDGET_SHOW_SESSION = "widget_show_session"
        const val KEY_WIDGET_COMPACT = "widget_compact"
        const val KEY_WIDGET_STYLE = "widget_style"
        const val KEY_WIDGET_ACCENT = "widget_accent"
        const val KEY_ONBOARDED = "onboarded"
        const val KEY_NOTIFY_TRADES = "notify_trades"
        const val KEY_SIGNAL_ALERT = "signal_alert_style"
        const val KEY_AUTO_UPDATE = "auto_update_check"
        const val KEY_HAPTICS = "haptics"
        const val KEY_THEME = "theme_mode"
        const val KEY_COLOUR_BLIND = "colour_blind"
        const val KEY_ACCOUNTS = "accounts"
        const val KEY_ACTIVE_ACCOUNT = "active_account"
        const val KEY_HISTORY_RANGE = "history_range"
        const val KEY_HISTORY_SYMBOL = "history_symbol"
        const val KEY_HISTORY_SOURCE = "history_source"
        const val KEY_HISTORY_CHANNEL = "history_channel"
        const val KEY_DRAG_AUTO_CONFIRM = "drag_auto_confirm"
        const val KEY_NEWS_ON_CHART = "news_on_chart"
        const val KEY_NEWS_MIN_IMP = "news_min_importance"
        const val KEY_HISTORY_FROM = "history_from"
        const val KEY_HISTORY_TO = "history_to"
        const val KEY_APP_LOCK_ENABLED = "app_lock_enabled"
        const val KEY_APP_LOCK_MODE = "app_lock_mode"
        const val KEY_APP_LOCK_PIN_HASH = "app_lock_pin_hash"
        const val KEY_APP_LOCK_PIN_SALT = "app_lock_pin_salt"
        const val KEY_APP_LOCK_GRACE_SEC = "app_lock_grace_sec"
    }
}
