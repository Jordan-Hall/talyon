package com.golddesk.mobile.engine

import com.golddesk.mobile.data.ConnectionConfig
import com.golddesk.mobile.data.ConnectionMode
import com.golddesk.mobile.data.TradingAccount

/**
 * "Run several accounts at once" (Settings, Account; off by default): which
 * accounts' engines should be running, which are armed, and the words every
 * confirmation and the ongoing notification use. Pure, so the rules are
 * tested without a phone.
 *
 * One engine per account, side by side. The account on screen is always
 * connected; any other runs only with "Keep running" on. Switching the
 * account on screen never disarms an account that keeps running, and a switch
 * is never silent: it names every account that stays armed.
 */
object SeveralAccounts {
    /**
     * The most accounts connected at once. Each holds its own broker session,
     * price stream, databases and worker threads, so each costs memory and
     * battery whether or not it is on screen. Three covers a live account, a
     * demo and one more. gd-core refuses a fourth as well (multi_host).
     */
    const val CAP = 3

    /** One account's engine, as Home, the account switcher and the notification show it. */
    data class Running(
        /** The account's storage key: what its engine is keyed by. */
        val key: String,
        val accountId: String,
        val name: String,
        val login: Long = 0,
        /** The engine answered. False while it starts or cannot be reached. */
        val connected: Boolean = false,
        /** Armed, as last read from that engine. Kept when a read fails: never under-reported. */
        val armed: Boolean = false,
        /** The engine is on a different login from this account: nothing of it is shown. */
        val wrongAccount: Boolean = false,
        /** Equity and open profit, already formatted in that account's currency. */
        val money: String? = null,
        val positions: Int = 0,
        val brokerUp: Boolean = false,
        val error: String? = null,
        val onScreen: Boolean = false,
    )

    /** Which accounts run, in order (the one on screen first), and which were left out by [CAP]. */
    data class Plan(val run: List<TradingAccount>, val overCap: List<TradingAccount>)

    /** What must change to get from the engines running now to a [Plan]. */
    data class Changes(val stop: Set<String>, val start: List<TradingAccount>)

    /** Can run on this phone and has what it needs to log in. */
    fun eligible(account: TradingAccount): Boolean =
        account.onPhone && account.mode != ConnectionMode.BRIDGE && runCatching { ConnectionConfig.validate(account); true }.getOrDefault(false)

    /**
     * With the setting off, the account on screen alone, as before. With it
     * on, the account on screen and every other account with Keep running,
     * in saved order, never the same account twice and never more than [CAP].
     */
    fun plan(enabled: Boolean, accounts: List<TradingAccount>, onScreen: TradingAccount?, keepRunning: Set<String>): Plan {
        val first = onScreen?.takeIf(::eligible)
        if (!enabled) return Plan(listOfNotNull(first), emptyList())
        val wanted = (listOfNotNull(first) + accounts.filter { it.id in keepRunning && it.id != first?.id && eligible(it) }).distinctBy { it.storageKey }
        return Plan(wanted.take(CAP), wanted.drop(CAP))
    }

    fun changes(runningKeys: Set<String>, plan: Plan): Changes {
        val wanted = plan.run.map { it.storageKey }.toSet()
        return Changes(stop = runningKeys - wanted, start = plan.run.filter { it.storageKey !in runningKeys })
    }

    /**
     * What an engine was started with, apart from the account's id and
     * nickname: a change here (a new password, another connection type) means
     * that engine must be started again, and asked to arm again.
     */
    fun identity(account: TradingAccount): Int = account.copy(id = "", name = "").hashCode()

    /**
     * Whether the engine the service says is on screen is the chosen
     * account's. A blank [engineKey] is the single engine of the setting-off
     * path, which is checked by login as before.
     */
    fun screenMatches(engineKey: String, account: TradingAccount?): Boolean = engineKey.isEmpty() || engineKey == account?.storageKey

    /**
     * The saved "may arm itself again" flags ([prefix] + storage key) to take
     * back: every account not in [wanted], and the one being logged in to again.
     */
    fun mustArmAgain(saved: Set<String>, prefix: String, wanted: Set<String>, again: String?): Set<String> =
        saved.filter { it.startsWith(prefix) && (it.removePrefix(prefix) !in wanted || it.removePrefix(prefix) == again) }.toSet()

    /**
     * Whether a notification raised while [raisedFor]'s engine was on screen
     * may act on the engine on screen now. Both are blank with the setting off.
     */
    fun mayAct(raisedFor: String, onScreen: String): Boolean = raisedFor == onScreen

    const val OTHER_ACCOUNT = "This was for another account. Open that account in the app to act on it. Nothing was sent."

    /**
     * [running] with the account on screen's armed state taken from its live
     * session, which is newer than the service's last look. Only when that
     * session is on this account's login ([login], as the broker reported
     * it): during a switch the session can still be the account being left,
     * and its armed state must never be put on another account's row.
     */
    fun withScreen(running: List<Running>, screenKey: String?, armed: Boolean?, login: Long): List<Running> =
        if (armed == null || screenKey == null || login <= 0) running
        else running.map { if (it.key == screenKey && it.login == login) it.copy(armed = armed) else it }

    /** What the account switcher says under an account: connected or not, armed or not. Null when it is not running. */
    fun pickerWords(running: List<Running>, account: TradingAccount): String? =
        running.firstOrNull { it.key == account.storageKey }?.let { r -> if (r.onScreen) "on screen · ${stateWords(r)}" else "running · ${stateWords(r)}" }

    /** Armed accounts, apart from [exceptKey]. An engine on the wrong login still counts: it is armed. */
    fun armed(running: List<Running>, exceptKey: String? = null): List<Running> = running.filter { it.armed && it.key != exceptKey }

    fun names(running: List<Running>): String = running.joinToString(", ") { it.name }

    /** "Also armed: Demo GBP, Prop 1", or null when no other account is armed. */
    fun alsoArmed(others: List<Running>): String? = others.takeIf { it.isNotEmpty() }?.let { "Also armed: ${names(it)}" }

    // ---- arming ----------------------------------------------------------------

    fun armTitle(name: String): String = "Arm $name?"

    /** Under the arm dialog's title: which account this is, and every other account already armed. */
    fun armDetail(name: String, othersArmed: List<Running>): String =
        "Live order management turns on for $name on this device." +
            (alsoArmed(othersArmed)?.let { " $it. ${if (othersArmed.size == 1) "It stays" else "They stay"} armed." } ?: " No other account is armed.")

    // ---- changing the account on screen ------------------------------------------

    data class Switch(val warning: String, val action: String, val loud: Boolean)

    /**
     * What changing the account on screen does, before it happens. [running]
     * is every engine now; [keepRunning] the ids with Keep running on.
     * [toOnPhone] false is a desk elsewhere: this phone then stops every
     * engine of its own.
     */
    fun switchWords(leaving: TradingAccount?, to: TradingAccount, running: List<Running>, keepRunning: Set<String>, toOnPhone: Boolean = to.onPhone): Switch {
        val leavingName = leaving?.name?.takeIf { it.isNotBlank() } ?: "the account in use"
        val left = running.firstOrNull { it.key == leaving?.storageKey }
        val leftArmed = left?.armed == true
        if (!toOnPhone) {
            val armedNow = armed(running)
            return if (armedNow.isEmpty()) Switch("${to.name} is a desk elsewhere. Every account running on this phone is stopped.", "Switch to ${to.name}", loud = false)
            else Switch("${to.name} is a desk elsewhere. Switching stops every account running on this phone and disarms ${names(armedNow)}.",
                "Disarm ${names(armedNow)} and switch", loud = true)
        }
        val target = running.firstOrNull { it.key == to.storageKey }
        val toWords = when {
            target?.armed == true -> "${to.name} is already armed."
            target != null && !target.brokerUp && !target.error.isNullOrBlank() -> "${to.name} could not log in to the broker: ${cleanError(target.error).trimEnd('.')}."
            target != null -> "${to.name} is connected and not armed until you arm it."
            else -> "${to.name} starts disarmed until you arm it."
        }
        val stays = leaving != null && leaving.id in keepRunning && leaving.storageKey != to.storageKey
        val others = armed(running).filter { it.key != leaving?.storageKey && it.key != to.storageKey }
        val alsoWords = alsoArmed(others)?.let { " $it." }.orEmpty()
        return when {
            stays && leftArmed -> Switch("$leavingName stays armed and keeps trading on its own while you look at ${to.name}. It still follows its own channels, but its trades and signals do not alert you until you switch back.$alsoWords $toWords",
                "Switch, $leavingName stays armed", loud = true)
            stays -> Switch("$leavingName stays connected in the background, not armed.$alsoWords $toWords", "Switch to ${to.name}", loud = others.isNotEmpty() || target?.armed == true)
            leftArmed -> Switch("$leavingName is armed and is not kept running: switching stops and disarms it.$alsoWords $toWords",
                "Disarm $leavingName and switch", loud = true)
            else -> Switch("This leaves $leavingName, which is not kept running.$alsoWords $toWords", "Switch to ${to.name}", loud = others.isNotEmpty() || target?.armed == true)
        }
    }

    /**
     * Said once the switch is done. [running] is what ran before it: an
     * account the switch stopped (no Keep running) is disarmed, so it is
     * never named as still armed.
     */
    fun switchedWords(to: TradingAccount, running: List<Running>, accounts: List<TradingAccount>, keepRunning: Set<String>): String {
        val staying = plan(true, accounts, to, keepRunning).run.map { it.storageKey }.toSet()
        val target = running.firstOrNull { it.key == to.storageKey }
        val others = armed(running, exceptKey = to.storageKey).filter { it.key in staying }
        val first = if (target?.armed == true) "Now showing ${to.name}, which is armed." else "Now showing ${to.name}. It is not armed until you arm it."
        return first + (if (others.isEmpty()) "" else " Still armed: ${names(others)}.")
    }

    // ---- the cap -------------------------------------------------------------------

    val capMessage: String get() =
        "$CAP accounts can run at once on this phone: each keeps its own broker connection, which uses memory and battery. Turn off Keep running on one first."

    /** Null when [account] may be put on screen; else why not (it would be a fourth engine). */
    fun switchRefusal(accounts: List<TradingAccount>, to: TradingAccount, keepRunning: Set<String>): String? =
        if (to.onPhone && plan(true, accounts, to, keepRunning).overCap.isNotEmpty()) "${to.name} cannot be opened yet. $capMessage" else null

    /** Null when Keep running may be turned on for [id]; else why not. */
    fun keepRunningRefusal(accounts: List<TradingAccount>, onScreen: TradingAccount?, keepRunning: Set<String>, id: String): String? =
        if (plan(true, accounts, onScreen, keepRunning + id).overCap.isNotEmpty()) capMessage else null

    // ---- the ongoing notification and Home ---------------------------------------------

    /** Drops the internal transport prefix so the broker's own reason reads plainly. */
    fun cleanError(error: String): String {
        val trimmed = error.trim()
        return if (trimmed.startsWith("transport unavailable:", ignoreCase = true)) {
            trimmed.substringAfter(':').trim()
        } else trimmed
    }

    /** Short broker failure label for compact lists and notifications. */
    fun shortBrokerError(error: String): String =
        if (error.contains("login refused", ignoreCase = true)) "broker login refused" else "broker link down"

    /** How one account reads in a list: armed or not first, because that is what matters. */
    fun stateWords(r: Running): String = when {
        r.wrongAccount && r.armed -> "ARMED on another login. Disarm it"
        r.wrongAccount -> "not on this account. Log in again"
        !r.error.isNullOrBlank() && !r.connected -> "not connected"
        !r.connected -> if (r.armed) "armed · not answering" else "connecting…"
        r.armed && !r.brokerUp -> if (!r.error.isNullOrBlank()) "armed · ${shortBrokerError(r.error)}" else "armed · broker link down"
        r.armed -> "armed"
        !r.brokerUp && !r.error.isNullOrBlank() -> "not armed · ${shortBrokerError(r.error)}"
        !r.brokerUp -> "not armed · logging in to the broker"
        else -> "not armed"
    }

    /** One line per account: its name, armed or not, then its own numbers (never under the wrong login). */
    fun line(r: Running): String {
        val numbers = if (r.wrongAccount || !r.connected) null else listOfNotNull(
            r.money, if (r.positions > 0) "${r.positions} position${if (r.positions == 1) "" else "s"}" else null,
        ).joinToString(" · ").ifBlank { null }
        return listOfNotNull(r.name, stateWords(r), numbers).joinToString(" · ")
    }

    fun notificationLines(running: List<Running>): List<String> = running.sortedByDescending { it.armed }.map(::line)

    fun notificationTitle(running: List<Running>): String {
        val on = armed(running)
        return when (on.size) {
            0 -> if (running.size == 1) "${running[0].name} · not armed" else "${running.size} accounts connected · none armed"
            1 -> "Armed: ${on[0].name}"
            else -> "${on.size} accounts armed: ${names(on)}"
        }
    }

    fun disarmAllWords(running: List<Running>): String {
        val on = armed(running)
        return if (on.isEmpty()) "No account is armed." else "Disarmed ${names(on)}. Nothing trades on its own. Stops and targets at the broker still hold."
    }

    /** What the setting says before it is changed while something runs. */
    fun settingChangeWords(turningOn: Boolean, running: List<Running>): String {
        val on = armed(running)
        val disarm = if (on.isEmpty()) "" else " ${names(on)} will be disarmed; arm again afterwards."
        return if (turningOn) "Accounts with Keep running stay connected when you look at another one.$disarm"
        else "Back to one account at a time: only the account on screen stays connected, and switching disarms the one you leave.$disarm"
    }
}
