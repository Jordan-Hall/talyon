package com.golddesk.mobile.ui

import android.content.Context
import com.golddesk.mobile.hub.HubSession
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** What is typed when a paper account is made or changed. Limits are optional: empty is none. */
data class PaperForm(
    /** The account being changed; null makes a new one. */
    val id: Long? = null,
    val name: String = "Paper 10k",
    val balance: String = "10000",
    val currency: String = "USD",
    val leverage: String = "100",
    val daily: String = "",
    val total: String = "",
    val target: String = "",
) {
    /** What has to be put right before it can be saved, in words; null when it is fine. */
    fun problem(): String? {
        fun limit(s: String, most: Double) = s.isBlank() || number(s)?.let { it in 0.0..most } == true
        return when {
            name.isBlank() -> "Give it a name."
            name.trim().length > NAME_MAX -> "The name can be up to $NAME_MAX letters."
            number(balance)?.let { it in 100.0..10_000_000.0 } != true -> "The balance has to be from 100 to 10,000,000."
            leverage.trim().toIntOrNull()?.let { it in 1..2000 } != true -> "Leverage has to be from 1 to 2,000."
            // The hub's own limits; past them it would quietly save something smaller than was typed.
            !limit(daily, 50.0) -> "The daily loss limit is a percent from 0 to 50, or empty."
            !limit(total, 90.0) -> "The total loss limit is a percent from 0 to 90, or empty."
            !limit(target, 500.0) -> "The profit target is a percent from 0 to 500, or empty."
            else -> null
        }
    }

    val balanceValue: Double get() = Math.round((number(balance) ?: 10_000.0) * 100.0) / 100.0
    val leverageValue: Int get() = leverage.trim().toIntOrNull() ?: 100
    val dailyValue: Double get() = number(daily) ?: 0.0
    val totalValue: Double get() = number(total) ?: 0.0
    val targetValue: Double get() = number(target) ?: 0.0

    /** Saving this over [a] starts the account again: its balance or its currency is a new one. */
    fun restarts(a: PaperAccountUi): Boolean = balanceValue != a.startingBalance || currency != a.currency

    /** [a] with this saved over it. */
    fun over(a: PaperAccountUi): PaperAccountUi =
        if (restarts(a)) fresh(a.id, this)
        else a.copy(name = name.trim(), leverage = leverageValue, dailyDdLimitPct = dailyValue, maxDdLimitPct = totalValue, profitTargetPct = targetValue)

    fun preset(p: Preset): PaperForm = copy(name = p.account, balance = p.balance, leverage = p.leverage, daily = p.daily, total = p.total, target = p.target)

    data class Preset(val label: String, val account: String, val balance: String, val leverage: String, val daily: String = "", val total: String = "", val target: String = "")

    companion object {
        const val MOST = 10
        const val NAME_MAX = 40
        const val FULL = "Ten paper accounts is the most. Remove one first."
        val CURRENCIES = listOf("USD", "GBP", "EUR")
        val LEVERAGES = listOf(10, 30, 100, 200, 500, 1000)
        val PRESETS = listOf(
            Preset("10k personal", "Paper 10k", "10000", "100"),
            Preset("100k prop 5/10", "Paper 100k prop", "100000", "100", "5", "10", "10"),
            Preset("50k prop 4/8", "Paper 50k prop", "50000", "100", "4", "8", "8"),
        )

        /** What is typed for a number: spaces and thousands commas are how people write one. */
        private fun number(s: String): Double? = s.trim().replace(",", "").replace(" ", "").toDoubleOrNull()?.takeIf { it.isFinite() }

        fun of(a: PaperAccountUi) = PaperForm(a.id, a.name, plain(a.startingBalance), a.currency, a.leverage.toString(), limit(a.dailyDdLimitPct), limit(a.maxDdLimitPct), limit(a.profitTargetPct))

        private fun limit(v: Double) = if (v <= 0.0) "" else plain(v)
        private fun plain(v: Double): String = java.math.BigDecimal.valueOf(v).stripTrailingZeros().toPlainString()

        /** A new account with nothing traded on it. */
        fun fresh(id: Long, form: PaperForm): PaperAccountUi {
            val bal = form.balanceValue
            return PaperAccountUi(
                id = id, name = form.name.trim(), currency = form.currency, startingBalance = bal, balance = bal, equity = bal, floatingPnl = 0.0,
                leverage = form.leverageValue, marginUsed = 0.0, freeMargin = bal, marginLevelPct = 0.0, dailyDdPct = 0.0, maxDdPct = 0.0, profitPct = 0.0,
                dailyDdLimitPct = form.dailyValue, maxDdLimitPct = form.totalValue, profitTargetPct = form.targetValue,
                status = "active", positions = emptyList(), recentTrades = emptyList(),
            )
        }
    }
}

/** The words on a paper account's own page. */
internal object PaperWords {
    const val NO_PARTIALS = "Nothing was sent. A paper account can't close part of a trade by itself. Turn off the part closes and place it again."
    const val NO_LINKS = "Nothing was sent. A paper account can't link two orders, end one at a set time or cancel it by itself. Turn those off and place it again."
    fun status(a: PaperAccountUi): String = when (a.status) {
        "breached" -> "▲ Limit hit: new trades are blocked until you reset it"
        "passed" -> "✓ Passed: profit target reached"
        else -> "● Active"
    }

    fun money(v: Double, currency: String): String = com.golddesk.mobile.data.Money.format(v, currency)

    /** "1.2% of 5%", or "1.2%, no limit". */
    fun used(pct: Double, limit: Double): String = "%.1f%%".format(java.util.Locale.UK, pct) + if (limit > 0.0) " of ${trim(limit)}%" else ", no limit"

    fun target(a: PaperAccountUi): String = if (a.profitTargetPct > 0.0) trim(a.profitTargetPct) + "%" else "None"

    fun change(pct: Double): String = when {
        pct > 0.0 -> "▲ +%.2f%%".format(java.util.Locale.UK, pct)
        pct < 0.0 -> "▼ −%.2f%%".format(java.util.Locale.UK, -pct)
        else -> "0.00%"
    }

    private fun trim(v: Double) = java.math.BigDecimal.valueOf(v).stripTrailingZeros().toPlainString()
}

/**
 * A member's paper accounts, wherever they are kept: with the brand's hub when
 * signed in, so stops run all day and every device shows them, and on this
 * phone when not. The Accounts sheet and the Paper desk both go through this,
 * and share which one is in use.
 */
internal class PaperAccounts(private val context: Context, private val hub: HubSession?, signedIn: Boolean) {
    private val prefs = context.getSharedPreferences("gd_anon_paper_v1", Context.MODE_PRIVATE)
    val onPhone: Boolean = !signedIn || hub == null
    val local = AnonymousPaperStore(prefs)

    private val selectedKey = if (onPhone) "selected_phone" else "selected_hub"

    /** The paper account in use; an id that is gone falls back to the first one ([inUse]). */
    var selected: Long
        get() = prefs.getLong(selectedKey, 0L)
        set(v) = prefs.edit().putLong(selectedKey, v).apply()

    fun inUse(accounts: List<PaperAccountUi>): PaperAccountUi? = accounts.firstOrNull { it.id == selected } ?: accounts.firstOrNull()

    /** The accounts and the live prices they are marked at. Prices that did not come leave [last]. */
    suspend fun load(last: List<PaperSymbolUi> = emptyList()): Pair<List<PaperAccountUi>, List<PaperSymbolUi>> {
        if (!onPhone) return PaperLogic.parseList(hub!!.client.paperAccountsJson())
        val quotes = hub?.client?.let { c -> runCatching { PaperLogic.parsePublicQuotes(c.publicMarketQuotesJson()) }.getOrNull() } ?: last
        return local.list(quotes) to quotes
    }

    /** Makes a new account or changes one; [before] is the account being changed. Answers the accounts and the one saved. */
    suspend fun save(form: PaperForm, before: PaperAccountUi?, quotes: List<PaperSymbolUi>): Pair<List<PaperAccountUi>, Long> {
        form.problem()?.let { error(it) }
        if (onPhone) {
            val all = if (before == null) local.create(form, quotes) else local.edit(before.id, form, quotes)
            return all to (before?.id ?: all.last().id)
        }
        val client = hub!!.client
        val limits = buildJsonObject {
            put("name", form.name.trim()); put("currency", form.currency); put("leverage", form.leverageValue)
            put("daily_dd_limit_pct", form.dailyValue); put("max_dd_limit_pct", form.totalValue); put("profit_target_pct", form.targetValue)
            // The hub starts the account's figures again when a balance is sent, so it goes only when it is a new one.
            if (before == null) put("starting_balance", form.balanceValue) else if (form.restarts(before)) put("balance", form.balanceValue)
        }
        if (before == null) {
            val all = PaperLogic.parseList(client.createPaperAccount(limits)).first
            return all to (all.maxOfOrNull { it.id } ?: 0L)
        }
        // Its open trades go first: they were sized for the old balance, in the old currency.
        if (form.restarts(before)) client.resetPaperAccount(before.id)
        return PaperLogic.parseList(client.updatePaperAccount(before.id, limits)).first to before.id
    }

    suspend fun reset(id: Long, quotes: List<PaperSymbolUi>): List<PaperAccountUi> =
        if (onPhone) local.reset(id, quotes) else PaperLogic.parseList(hub!!.client.resetPaperAccount(id)).first

    suspend fun remove(id: Long, quotes: List<PaperSymbolUi>): List<PaperAccountUi> =
        (if (onPhone) local.remove(id, quotes) else { hub!!.client.deletePaperAccount(id); PaperLogic.parseList(hub.client.paperAccountsJson()).first })
            .also { PaperDesks.forget(context, (if (onPhone) "paper-phone:" else "paper-hub:") + id) }
}
