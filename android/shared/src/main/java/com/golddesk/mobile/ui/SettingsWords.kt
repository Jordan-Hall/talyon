package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Protections
import com.golddesk.mobile.data.QuickTradeDefaults

/** The pages of Settings, in the order the home lists them. */
internal enum class SettingsPage(val title: String) {
    HOME("Settings"), ACCOUNT("Account settings"), TRADING("Trading settings"), CHART("Chart defaults"), ORDER_FLOW("Order flow data"),
    NOTIFICATIONS("Notifications"), APPEARANCE("Appearance"), UPDATES("Updates"), ASSISTANT("AI and voice"), VOICE("Offline voice"), WIDGETS("Widgets"), ABOUT("About"),
}

/**
 * The one line under each Settings row: what the page is set to now, short
 * enough for one line on a phone.
 */
internal object SettingsWords {
    /** "Trading from the chart widget off · near alerts off". */
    fun widgets(trading: Boolean, lots: Double, nearAlerts: Boolean): String =
        (if (trading) "Trading from the chart widget on, ${com.golddesk.mobile.widget.TapAgain.lots(lots)} lots" else "Trading from the chart widget off") +
            " · near alerts ${if (nearAlerts) "on" else "off"}"

    fun assistant(installed: Boolean, bytes: Long): String =
        if (installed) "Installed · ${com.golddesk.mobile.engine.ModelConfig.sizeWords(bytes)} · runs only on this phone"
        else "Not installed · about ${com.golddesk.mobile.engine.ModelConfig.sizeWords(com.golddesk.mobile.engine.ModelConfig.APPROX_BYTES)} to download"

    fun voice(installed: Boolean): String =
        if (installed) "Installed · reads answers aloud on this phone"
        else "Not installed · ${com.golddesk.mobile.voice.TinyVocaConfig.title().substringAfter('(').substringBefore(')')} to download"

    fun account(signedInAs: String?, mt5Accounts: Int): String = listOf(
        signedInAs?.takeIf { it.isNotBlank() }?.let { "Signed in as $it" } ?: "Not signed in",
        when (mt5Accounts) { 0 -> "No MT5 account"; 1 -> "1 MT5 account"; else -> "$mt5Accounts MT5 accounts" },
    ).joinToString(" · ")

    fun size(d: QuickTradeDefaults): String = when (d.mode) {
        "percent" -> "Risk ${plainNumber(d.riskPct)}% a trade"
        "cash" -> "Risk ${plainNumber(d.riskCash)} a trade"
        else -> if (d.forMarket(null).lots > 0) "${plainNumber(d.lots)} lots" else "Size not set"
    }

    fun riskCap(p: Protections): String =
        if (p.accountRiskCapPct > 0) "Risk cap ${plainNumber(p.accountRiskCapPct)}%" else "No risk cap"

    fun trading(oneClick: Boolean, size: QuickTradeDefaults, protections: Protections?): String = listOfNotNull(
        if (oneClick) "1-click on" else "1-click off",
        size(size),
        protections?.let(::riskCap),
    ).joinToString(" · ")

    fun chart(barShown: Boolean, barPosition: String): String = listOfNotNull(
        when {
            !barShown -> "Sell and Buy hidden"
            barPosition == "bottom" -> "Trade bar at the bottom"
            barPosition == "chart" -> "Sell and Buy on the chart"
            else -> "Trade bar on top"
        },
    ).joinToString(" · ")

    fun newsImportance(key: String): String = when (key) {
        "medium_high" -> "Medium & high"
        "all" -> "All releases"
        else -> "High impact"
    }

    fun notifications(fills: Boolean, news: Boolean, importance: String): String = listOf(
        if (fills) "Fills and closes on" else "Fills and closes off",
        if (news) "News: ${newsImportance(importance).replaceFirstChar { it.lowercase() }}" else "News off",
    ).joinToString(" · ")

    fun theme(mode: String): String = when (mode) { "light" -> "Light"; "dark" -> "Dark"; else -> "Follows the phone" }

    fun appearance(themeMode: String, colourBlind: Boolean): String =
        theme(themeMode) + " · " + if (colourBlind) "Colour-blind palette" else "Green and red"

    fun tabs(keys: List<String>): String = keys.joinToString(" · ") { it.replaceFirstChar(Char::uppercase) }

    fun updates(version: String, waiting: String?): String =
        if (waiting != null) "Update ready" + (if (waiting.isNotBlank()) " · $waiting" else "") else "Version $version"

    fun about(brand: String, version: String): String = "$brand $version"

    /** Wake-up pushes, as one line: signed out there is nothing to set up yet. */
    fun pushes(signedIn: Boolean, status: String): String =
        if (!signedIn) "Sign in first" else status.substringBefore(". ").trimEnd('.')
}
