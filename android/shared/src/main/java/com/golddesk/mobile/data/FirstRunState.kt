package com.golddesk.mobile.data

/** The screens of the set-up guide, in order. */
enum class FirstRunStep(val key: String) {
    WELCOME("welcome"), ACCOUNT("account"), CONNECT("connect"), KEEP_RUNNING("keep"), HOW_YOU_TRADE("how"), RULES("rules"), ASSISTANT("assistant");

    companion object {
        fun of(key: String): FirstRunStep? = entries.firstOrNull { it.key == key }
    }
}

/** How someone means to trade. It only changes which checklist items Today shows. */
enum class TradeWay(val key: String, val title: String, val detail: String) {
    COPY("copy", "Copy signals", "Take the calls from the channels you follow."),
    STRATEGIES("strategies", "Run strategies", "Let rules you build place trades for you."),
    HAND("hand", "Trade by hand", "You place and manage each trade yourself.");

    companion object {
        fun of(key: String): TradeWay? = entries.firstOrNull { it.key == key }
    }
}

/** One line of the "Finish setting up" card on Today. */
enum class SetupItem(val label: String, val step: FirstRunStep) {
    CONNECTED("Connect your MT5 account", FirstRunStep.CONNECT),
    KEEP_RUNNING("Allow the app to keep running", FirstRunStep.KEEP_RUNNING),
    RULES("Add your rules", FirstRunStep.RULES),
    WAY("Choose how you trade", FirstRunStep.HOW_YOU_TRADE),
}

/**
 * Where the set-up guide has got to: which steps are done or skipped, how the
 * person trades, whether they added rules, and whether they closed the
 * checklist. Pure, so it can be tested and stored as one short string.
 */
data class FirstRunState(
    val done: Set<FirstRunStep> = emptySet(),
    val skipped: Set<FirstRunStep> = emptySet(),
    val ways: Set<TradeWay> = emptySet(),
    val rulesAdded: Boolean = false,
    val dismissed: Boolean = false,
) {
    fun complete(step: FirstRunStep) = copy(done = done + step, skipped = skipped - step)
    fun skip(step: FirstRunStep) = if (step in done) this else copy(skipped = skipped + step)
    fun withWays(chosen: Set<TradeWay>) = copy(ways = chosen)
    fun withRules() = copy(rulesAdded = true, done = done + FirstRunStep.RULES, skipped = skipped - FirstRunStep.RULES)
    fun dismiss() = copy(dismissed = true)

    /**
     * The steps shown, in order. A second account only connects and sets rules.
     * [brand]: this build has a brand account (a hub), so signing in or
     * creating one comes straight after the welcome, before MT5.
     */
    fun steps(secondAccount: Boolean = false, brand: Boolean = false): List<FirstRunStep> =
        if (secondAccount) listOf(FirstRunStep.CONNECT, FirstRunStep.RULES)
        // The assistant download step only while the app offers the model (ModelConfig.OFFERED).
        else FirstRunStep.entries.filter {
            (it != FirstRunStep.ASSISTANT || com.golddesk.mobile.engine.ModelConfig.OFFERED) && (it != FirstRunStep.ACCOUNT || brand)
        }

    /**
     * The step after [step], or null at the end. Keeping it running is offered
     * only once an account has connected.
     */
    fun next(step: FirstRunStep, connected: Boolean, secondAccount: Boolean = false, brand: Boolean = false): FirstRunStep? {
        val all = steps(secondAccount, brand)
        val from = all.indexOf(step)
        if (from < 0) return null
        return all.drop(from + 1).firstOrNull { it != FirstRunStep.KEEP_RUNNING || connected }
    }

    /** Every step offered has been done or skipped. */
    fun finished(connected: Boolean, brand: Boolean = false): Boolean =
        steps(brand = brand).filter { it != FirstRunStep.KEEP_RUNNING || connected }.all { it in done || it in skipped }

    /**
     * The checklist for Today. Keeping the app running is always on it: the phone
     * hosts the engine that watches open trades, however they were placed.
     */
    fun items(): List<SetupItem> = SetupItem.entries.toList()

    fun isDone(item: SetupItem, connected: Boolean, keepRunning: Boolean): Boolean = when (item) {
        SetupItem.CONNECTED -> connected
        SetupItem.KEEP_RUNNING -> keepRunning
        SetupItem.RULES -> rulesAdded
        SetupItem.WAY -> ways.isNotEmpty()
    }

    /** The items still to do; empty once everything is done. */
    fun todo(connected: Boolean, keepRunning: Boolean): List<SetupItem> = items().filter { !isDone(it, connected, keepRunning) }

    /** Today shows the card until everything is done or it is closed. */
    fun showChecklist(connected: Boolean, keepRunning: Boolean): Boolean = !dismissed && todo(connected, keepRunning).isNotEmpty()

    fun serialise(): String = listOf(
        "done=" + done.joinToString(",") { it.key },
        "skipped=" + skipped.joinToString(",") { it.key },
        "ways=" + ways.joinToString(",") { it.key },
        "rules=" + if (rulesAdded) "1" else "0",
        "dismissed=" + if (dismissed) "1" else "0",
    ).joinToString(";")

    companion object {
        /** Reads what [serialise] wrote; anything unreadable gives a clean state. */
        fun parse(text: String?): FirstRunState {
            if (text.isNullOrBlank()) return FirstRunState()
            val fields = text.split(';').mapNotNull { part ->
                val at = part.indexOf('=')
                if (at < 0) null else part.substring(0, at) to part.substring(at + 1)
            }.toMap()
            fun list(k: String) = fields[k].orEmpty().split(',').filter { it.isNotBlank() }
            return FirstRunState(
                done = list("done").mapNotNull(FirstRunStep::of).toSet(),
                skipped = list("skipped").mapNotNull(FirstRunStep::of).toSet(),
                ways = list("ways").mapNotNull(TradeWay::of).toSet(),
                rulesAdded = fields["rules"] == "1",
                dismissed = fields["dismissed"] == "1",
            )
        }

        /**
         * A fresh install: nothing stored, no account, never set up. Only
         * these open the guide by themselves; anyone else finds it in Settings.
         */
        fun isFreshInstall(stored: String?, onboarded: Boolean, accountCount: Int, deskConfigured: Boolean): Boolean =
            stored == null && !onboarded && accountCount == 0 && !deskConfigured

        /**
         * Whether the guide opens when the app starts: on a fresh install, and
         * again if it was left before any account was connected.
         */
        fun opensOnLaunch(stored: String?, onboarded: Boolean, accountCount: Int, deskConfigured: Boolean): Boolean {
            if (isFreshInstall(stored, onboarded, accountCount, deskConfigured)) return true
            if (stored == null || onboarded || accountCount > 0 || deskConfigured) return false
            val state = parse(stored)
            return !state.finished(connected = false)
        }
    }
}

/** Where a line of the "You are set up" card goes when tapped. */
enum class SetupTarget { CONNECT, RULES, KEEP_RUNNING, CHANNELS, STRATEGIES, ARM }

/**
 * What the engine says about the account, read fresh each time Today shows,
 * so the card agrees with every other device. [rules] is null when the engine
 * could not be asked (then the guide's own note stands in).
 */
data class SetupFacts(
    val connected: Boolean,
    val rules: Int?,
    val channelsOn: Int,
    val strategiesOn: Int,
    val armed: Boolean,
    /** The phone hosts the engine and the app may not yet keep running. */
    val needsKeepRunning: Boolean = false,
)

/** One numbered line of the card: [title] in words that change once it is [done]. */
data class SetupLine(val target: SetupTarget, val title: String, val detail: String?, val done: Boolean)

/**
 * The first run's last screen, on Today: the four steps that leave an account
 * ready to trade, in order (account, rules, something to follow, arm), each
 * done from the engine's own state rather than from what the guide recorded.
 * Keeping the app running joins them only where the phone hosts the engine.
 */
object SetupSteps {
    fun lines(facts: SetupFacts, state: FirstRunState): List<SetupLine> = buildList {
        add(
            if (facts.connected) SetupLine(SetupTarget.CONNECT, "Account connected", null, true)
            else SetupLine(SetupTarget.CONNECT, "Connect your MT5 account", "So you can trade with your broker", false),
        )
        if (facts.needsKeepRunning) add(SetupLine(SetupTarget.KEEP_RUNNING, "Allow the app to keep running", "It watches your trades with the screen off", false))
        val rules = facts.rules ?: if (state.rulesAdded) 1 else 0
        add(
            when {
                facts.rules == null && state.rulesAdded -> SetupLine(SetupTarget.RULES, "Rules added", null, true)
                rules > 0 -> SetupLine(SetupTarget.RULES, if (rules == 1) "1 rule in force" else "$rules rules in force", null, true)
                else -> SetupLine(SetupTarget.RULES, "Add your rules", "No rules set", false)
            },
        )
        source(facts, state.ways)?.let(::add)
        add(
            if (facts.armed) SetupLine(SetupTarget.ARM, "Account armed", null, true)
            else SetupLine(SetupTarget.ARM, "Arm the account when you are ready", "No real trade is placed until then", false),
        )
    }

    /**
     * Something to follow, by how they said they trade: a channel for copying
     * (the default when they did not say), a strategy for strategies. Trading
     * only by hand needs neither, so the line is left out.
     */
    private fun source(f: SetupFacts, ways: Set<TradeWay>): SetupLine? {
        val copy = ways.isEmpty() || TradeWay.COPY in ways
        val strategies = TradeWay.STRATEGIES in ways
        if (!copy && !strategies) return null
        if (f.channelsOn > 0 || f.strategiesOn > 0) {
            val parts = listOfNotNull(
                f.channelsOn.takeIf { it > 0 }?.let { if (it == 1) "1 channel" else "$it channels" },
                f.strategiesOn.takeIf { it > 0 }?.let { if (it == 1) "1 strategy" else "$it strategies" },
            )
            return SetupLine(if (copy) SetupTarget.CHANNELS else SetupTarget.STRATEGIES, "Following " + parts.joinToString(" and "), null, true)
        }
        return if (copy) SetupLine(SetupTarget.CHANNELS, "Pick a channel to follow", "Signals · each asks first", false)
        else SetupLine(SetupTarget.STRATEGIES, "Turn on a strategy", "Strategies · start on Alert", false)
    }

    /** The card shows until every line is done, or it is closed. */
    fun shows(lines: List<SetupLine>, state: FirstRunState): Boolean = !state.dismissed && lines.any { !it.done }
}
