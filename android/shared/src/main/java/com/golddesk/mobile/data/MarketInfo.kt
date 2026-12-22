package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.net.URLEncoder
import java.util.Locale
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.ln
import kotlin.math.roundToInt

/** `GET /v1/market-info`: what the company behind a chart earns, from its own official reports. */
@Serializable
data class MarketInfo(
    /** `ok`, `off`, `not_a_company` or `unavailable`. */
    val state: String,
    val company: CompanyFacts? = null,
)

@Serializable
data class CompanyFacts(
    val ticker: String,
    val name: String,
    val industry: String = "",
    val last12: CompanyPeriod? = null,
    /** Full financial years, oldest first. */
    val years: List<CompanyPeriod> = emptyList(),
    val shares: Double? = null,
    @SerialName("shares_changed") val sharesChanged: Boolean = false,
    val cash: Double? = null,
    val debt: Double? = null,
    val announcements: List<CompanyAnnouncement> = emptyList(),
)

@Serializable
data class CompanyPeriod(val to: String, val revenue: Double? = null, val profit: Double? = null)

@Serializable
data class CompanyAnnouncement(val date: String, val title: String, val url: String)

/** One figure: its name, its value, and what it means. */
data class MarketFigure(val name: String, val value: String, val meaning: String)

/** The price measures of a company, worked out from its reports and the broker's price on the chart. */
class CompanyValue(val facts: CompanyFacts, price: Double) {
    private val price = price.takeIf { it.isFinite() && it > 0 }
    val worth: Double? = this.price?.let { p -> facts.shares?.let { it * p } }
    private val revenue = facts.last12?.revenue?.takeIf { it > 0 }
    private val profit = facts.last12?.profit

    /** Price over yearly profit; null without a profit to divide by. */
    val toProfit: Double? = worth?.let { w -> profit?.takeIf { it > 0 }?.let { w / it } }
    val toSales: Double? = worth?.let { w -> revenue?.let { w / it } }
    /** Profit as a share of sales. */
    val margin: Double? = revenue?.let { r -> profit?.let { it / r } }
    val salesGrowth: Double? = growth { it.revenue }
    val profitGrowth: Double? = growth { it.profit }

    /** The last full year against the one before; null when that one was not above zero or a year is missing between them. */
    private fun growth(of: (CompanyPeriod) -> Double?): Double? {
        val (before, last) = facts.years.takeLast(2).takeIf { it.size == 2 } ?: return null
        val gap = (last.to.take(4).toIntOrNull() ?: return null) - (before.to.take(4).toIntOrNull() ?: return null)
        val b = of(before)?.takeIf { it > 0 && gap == 1 } ?: return null
        return of(last)?.let { it / b - 1 }
    }

    fun figures(): List<MarketFigure> = buildList {
        val last = facts.last12
        if (last != null) {
            revenue?.let { add(MarketFigure("Sales (revenue)", MarketInfoWords.money(it), "Everything customers paid in the 12 months to ${last.to}")) }
            profit?.let {
                add(MarketFigure(if (it < 0) "Loss" else "Profit", MarketInfoWords.money(abs(it)), if (it < 0) "It spent more than it made over the same 12 months" else "What was left after every cost and tax"))
            }
        }
        margin?.takeIf { it > 0 }?.let { add(MarketFigure("Profit kept from sales", MarketInfoWords.percent(it), "Out of every $100 of sales, about $${(it * 100).roundToInt()} is profit")) }
        salesGrowth?.let { add(MarketFigure("Sales growth", MarketInfoWords.signed(it), "Last full year against the year before")) }
        profitGrowth?.let { add(MarketFigure("Profit growth", MarketInfoWords.signed(it), "Last full year against the year before")) }
        worth?.let { add(MarketFigure("Whole company at this price", MarketInfoWords.money(it), "The price on your chart times every share")) }
        toProfit?.let { add(MarketFigure("Price to profit (P/E)", MarketInfoWords.times(it), "You pay about $${MarketInfoWords.plain(it)} for each $1 of yearly profit")) }
        toSales?.let { add(MarketFigure("Price to sales (P/S)", MarketInfoWords.times(it), "You pay about $${MarketInfoWords.plain(it)} for each $1 of yearly sales")) }
        facts.cash?.let { add(MarketFigure("Cash", MarketInfoWords.money(it), "In the bank at the last report")) }
        facts.debt?.let { add(MarketFigure("Long-term debt", MarketInfoWords.money(it), "Owed at the last report")) }
    }

    /** What the price is counting on, in plain words. It weighs the price up; it does not say buy or sell. */
    fun reading(): List<String> = buildList {
        val pe = toProfit
        val g = profitGrowth
        when {
            price == null -> add("Waiting for a price from your broker to compare with the reports.")
            worth == null -> add("The reports don't give a share count, so the price can't be compared with the profit.")
            profit == null -> add("The reports don't give a yearly profit to compare the price with.")
            pe == null -> add("It is losing money, so the price rests on hopes of a profit later. That makes it a riskier kind of share, and price to sales is the measure to compare with similar companies.")
            pe <= AVERAGE_PE -> add("${MarketInfoWords.times(pe)} yearly profit is no higher than the long-run average for US shares (about ${AVERAGE_PE.roundToInt()}). A low number can mean good value, or that investors expect trouble.")
            else -> {
                add("${MarketInfoWords.times(pe)} yearly profit is above the long-run average for US shares (about ${AVERAGE_PE.roundToInt()}), so the price counts on profit growing.")
                if (g != null && g > 0.005) {
                    val years = ceil(ln(pe / AVERAGE_PE) / ln(1 + g)).toInt()
                    add(
                        if (years > 20) "Profit grew ${MarketInfoWords.percent(g)} last year. At that pace it would take over 20 years to grow into the price."
                        else "Profit grew ${MarketInfoWords.percent(g)} last year. It would have to keep that up for about $years ${if (years == 1) "year" else "years"} to bring the number down to average.",
                    )
                } else if (g != null) add("Profit did not grow last year, so the price needs a turnaround.")
            }
        }
        if (facts.sharesChanged) add("The number of shares changed a lot recently, often because of a share split. Treat the price measures as unreliable until the next report.")
    }

    companion object {
        /** Roughly the long-run average price-to-profit of US shares. */
        const val AVERAGE_PE = 16.0
    }
}

object MarketInfoWords {
    const val SOURCE = "Sales, profit and announcements come from the company's official US filings (SEC). The price is your broker's. This is information to help you decide, not advice."

    /** `$478.8bn`, `$950m`, `$12,000`. */
    fun money(v: Double): String {
        val (n, unit) = when {
            v >= 999.5e9 -> v / 1e12 to "tn"
            v >= 999.5e6 -> v / 1e9 to "bn"
            v >= 999.5e3 -> v / 1e6 to "m"
            else -> return "$" + String.format(Locale.UK, "%,.0f", v)
        }
        return "$" + String.format(Locale.UK, "%.1f", n).removeSuffix(".0") + unit
    }

    /** One decimal place under 100, none above. */
    fun plain(v: Double): String = String.format(Locale.UK, if (v < 99.95) "%.1f" else "%,.0f", v).removeSuffix(".0")
    fun times(v: Double): String = plain(v) + "×"
    fun percent(v: Double): String = plain(v * 100) + "%"
    fun signed(v: Double): String = (if (v < 0) "−" else "+") + percent(abs(v))

    /** Why there are no company figures. */
    fun missing(state: String): String = when (state) {
        "not_a_company" -> "This market isn't a US-listed company, so it has no sales or profit to show."
        "off" -> "Company figures aren't switched on for your account's hub yet."
        else -> "The company's reports can't be reached right now. Try again in a few minutes."
    }

    /** Where to read the latest news: label to address. [market] is the chart's plain name. */
    fun newsLinks(company: CompanyFacts?, market: String): List<Pair<String, String>> {
        fun enc(s: String) = URLEncoder.encode(s, "UTF-8")
        if (company == null) return listOf("Latest news on $market" to "https://news.google.com/search?q=${enc("$market market")}")
        return listOf(
            "Latest news on ${company.name}" to "https://news.google.com/search?q=${enc(company.name + " shares")}",
            "${company.ticker} on Yahoo Finance" to "https://finance.yahoo.com/quote/${enc(company.ticker)}/news/",
        )
    }
}
