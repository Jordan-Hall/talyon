package com.golddesk.mobile.ui

/**
 * The page the assistant was opened on. The engine reader (`POST /assistant/read`) reads the words alone; the page
 * only decides what happens to a reading here, on the phone. Pure Kotlin, tested on the JVM.
 */
enum class AssistantPage { TODAY, CHART, TRADES, HISTORY, SIGNALS, STRATEGIES, RULES, ALERTS, CALENDAR, OTHER }

object AssistantPages {
    const val DEFAULT_PLACEHOLDER = "Gold M15, add VWAP, alert at 3950, buy 0.02 lots stop 3940"

    fun of(screen: Screen): AssistantPage = when (screen) {
        Screen.Home -> AssistantPage.TODAY
        Screen.Chart -> AssistantPage.CHART
        Screen.Positions -> AssistantPage.TRADES
        Screen.History -> AssistantPage.HISTORY
        Screen.Signals -> AssistantPage.SIGNALS
        Screen.Strategies -> AssistantPage.STRATEGIES
        Screen.Rules -> AssistantPage.RULES
        Screen.Alerts -> AssistantPage.ALERTS
        Screen.Calendar -> AssistantPage.CALENDAR
        else -> AssistantPage.OTHER
    }

    /**
     * The floating assistant button belongs on this screen: not during set-up, and not on the chart, which keeps its
     * own Assistant button in its toolbar so nothing floats over the chart's controls or trade bar.
     */
    fun offeredOn(screen: Screen): Boolean =
        screen !is Screen.Onboarding && screen !is Screen.FirstRun && screen !is Screen.Chart

    /**
     * Whether the button shows now. It stays out of the way of anything open over the page: a sheet or dialog (they
     * take the window's focus), the menu drawer, the keyboard, or the assistant itself.
     */
    fun buttonShown(
        screen: Screen, supported: Boolean, hasEngine: Boolean,
        assistantOpen: Boolean, drawerOpen: Boolean, windowFocused: Boolean, keyboardOpen: Boolean,
    ): Boolean = supported && hasEngine && offeredOn(screen) && !assistantOpen && !drawerOpen && windowFocused && !keyboardOpen

    /** The example in the empty box: what people usually ask on this page. */
    fun placeholder(page: AssistantPage): String = when (page) {
        AssistantPage.RULES -> "Never risk more than 1% a trade"
        AssistantPage.TRADES -> "Buy gold 0.02 lots stop 3940, or show my trades"
        AssistantPage.HISTORY -> "Show my history, or open gold H1"
        AssistantPage.ALERTS -> "Alert me when gold is above 3950"
        AssistantPage.SIGNALS -> "Open gold M15, or alert at 3950"
        else -> DEFAULT_PLACEHOLDER
    }

    /** One line under the title where the page changes what words do; null where it does not. */
    fun hint(page: AssistantPage): String? = when (page) {
        AssistantPage.RULES -> "Say a rule in your own words and it opens in Add rules. Nothing is kept until you add it."
        else -> null
    }

    /**
     * What a reading comes to on [page]. On Trade management words the reader could not place as a request go to the
     * rules flow as they were said: the rule reader then reads them back, asks when unclear, and keeps nothing until
     * the owner adds it, so nothing is guessed. Everything else, and every order, is left exactly as read.
     */
    fun route(page: AssistantPage, reading: AssistantReading, said: String): AssistantReading {
        val words = said.trim()
        if (page == AssistantPage.RULES && reading is AssistantReading.Unknown && words.length >= MIN_RULE_CHARS) {
            return AssistantReading.Action(AssistantAction.StartRule(words), "Start a rule: $words")
        }
        return reading
    }

    private const val MIN_RULE_CHARS = 4
}
