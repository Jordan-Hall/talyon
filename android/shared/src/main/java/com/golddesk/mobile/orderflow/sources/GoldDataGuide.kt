package com.golddesk.mobile.orderflow.sources

import java.time.DayOfWeek
import java.time.Instant
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * What a member needs to buy their own COMEX gold data, one entry per
 * provider. Plain text only, so prices, plan names and links are easy to
 * update in one place (docs/ORDERFLOW_GOLD.md, "Getting your own data").
 */
data class GoldSignup(
    val provider: GoldProvider,
    /** The product to pick, as the provider names it. */
    val plan: String,
    /** What it costs the member, in one line, with the date it was checked. */
    val price: String,
    /** Why this one, in one line. */
    val why: String,
    /** The provider's sign-up page. */
    val link: String,
    val linkLabel: String,
    /** The non-professional declaration, in one line. */
    val declaration: String,
    val steps: List<String>,
    /** Where the key or token is found, for the "Paste your key" step. */
    val keyWhere: String,
)

object GoldDataGuide {
    /** When the prices below were last checked against the providers' own pages. */
    const val PRICES_AS_OF = "15 Nov 2026"

    /** What it is, for step 1. */
    const val WHAT_YOU_NEED =
        "Gold order flow comes from COMEX gold futures, and the exchange sells that data. " +
            "You sign up with a data provider yourself and pay them a monthly fee; we take nothing. " +
            "The provider sends the data straight to this phone with your own key, and your key stays on this phone, encrypted."

    val DATABENTO = GoldSignup(
        provider = GoldProvider.DATABENTO,
        plan = "Standard plan, with live CME Globex data (GLBX.MDP3)",
        price = "About \$199 a month, paid to Databento. CME's fee for personal use is included, for up to 2 devices. Prices as published on $PRICES_AS_OF; check Databento's page.",
        why = "You can sign up yourself in a few minutes and get the key straight away.",
        link = "https://databento.com/signup",
        linkLabel = "Open Databento sign-up",
        declaration = "You tell CME the data is only for your own trading and research, not for a company or to pass on.",
        steps = listOf(
            "Create a Databento account and confirm your email.",
            "In the portal, open Plans and live data and subscribe to the Standard plan.",
            "Choose Activate live data for CME Globex. Answer the short licence questions as a personal, non-professional user.",
            "Wait for CME live data to show as active. CME can take a little while to approve it.",
            "In the portal, open API keys, create a key and copy it.",
        ),
        keyWhere = "From API keys in your Databento portal. It starts with db-.",
    )

    val DXFEED = GoldSignup(
        provider = GoldProvider.DXFEED,
        plan = "Real-time CME / COMEX futures data for individuals, with a dxLink token",
        price = "dxFeed sells data from \$19 a month for the trading platforms on its list (its page, 30 Nov 2026). This platform is not on that list, so ask for a dxLink token and its price, with CME's fee, before you pay.",
        why = "May cost less, but dxFeed sets it up by hand, you must ask for a dxLink token, and CME's personal rate usually needs an active futures trading account.",
        link = "https://dxfeed.com/support-for-individuals/",
        linkLabel = "Open dxFeed for individuals",
        declaration = "You tell CME the data is only for your own trading and research, not for a company or to pass on.",
        steps = listOf(
            "Open dxFeed's page for individuals and create an account.",
            "Ask for real-time CME (COMEX) gold futures, GC or MGC, with market depth, for non-professional use. For other markets too, name them: each exchange (CME, CBOT, NYMEX, COMEX) is priced separately.",
            "Say you want a dxLink token and the wss:// address that goes with it.",
            "Sign the CME non-professional declaration when dxFeed sends it.",
            "Copy the wss:// address and the token dxFeed gives you.",
        ),
        keyWhere = "From dxFeed, once they set up your account: the wss:// address and a token.",
    )

    /** The cheapest option that works without waiting on anyone. */
    val recommended: GoldSignup = DATABENTO
    val alternative: GoldSignup = DXFEED
    val all: List<GoldSignup> = listOf(recommended, alternative)

    private val ADDRESS = Regex("wss://[^\\s\"'<>]+")
    private val LABELLED = Regex("(?:token|key)\\b\\s*(?:is)?\\s*[:=]?\\s*([^\\s\"'<>]{8,})", RegexOption.IGNORE_CASE)

    /**
     * The address and key in a provider's whole message, so one paste fills
     * both boxes. A key is taken only when it is labelled, or when nothing
     * else in the message could be one.
     */
    fun splitPasted(text: String): Pair<String, String>? {
        val address = ADDRESS.find(text)?.value?.trimEnd('.', ',', ';', ')') ?: return null
        val rest = text.replace(ADDRESS, " ")
        val long = rest.split(Regex("[\\s\"'<>]+")).filter { it.length >= 16 && '@' !in it && "://" !in it }
        val labelled = LABELLED.find(rest)?.groupValues?.get(1)?.takeIf { w -> w.any { it.isDigit() } || w.length >= 16 }
        return (labelled ?: long.singleOrNull())?.let { address to it }
    }

    fun forProvider(p: GoldProvider): GoldSignup? = all.firstOrNull { it.provider == p }

    private val NEW_YORK = ZoneId.of("America/New_York")
    private val LONDON = ZoneId.of("Europe/London")

    /**
     * When COMEX gold (and every other [CmeMarket], on the same hours) reopens, or null while it trades. It is shut from
     * Friday 5 pm to Sunday 6 pm New York time, and for an hour (5 pm to 6 pm)
     * every other day.
     */
    fun reopensAt(now: Instant): ZonedDateTime? {
        val ny = now.atZone(NEW_YORK)
        val day = ny.dayOfWeek
        val minutes = ny.hour * 60 + ny.minute
        val open = 18 * 60
        val close = 17 * 60
        val reopenDay = when {
            day == DayOfWeek.SATURDAY -> ny.toLocalDate().plusDays(1)
            day == DayOfWeek.FRIDAY && minutes >= close -> ny.toLocalDate().plusDays(2)
            day == DayOfWeek.SUNDAY && minutes < open -> ny.toLocalDate()
            day != DayOfWeek.FRIDAY && day != DayOfWeek.SATURDAY && day != DayOfWeek.SUNDAY && minutes in close until open -> ny.toLocalDate()
            else -> return null
        }
        return reopenDay.atTime(18, 0).atZone(NEW_YORK)
    }

    /** "COMEX gold is closed now. It reopens on Sunday at 23:00 UK time." or null while it trades. */
    fun closedNote(now: Instant, market: CmeMarket = CmeMarket.GOLD): String? {
        val at = reopensAt(now) ?: return null
        val uk = at.withZoneSameInstant(LONDON)
        val words = uk.format(DateTimeFormatter.ofPattern("EEEE 'at' HH:mm", Locale.UK))
        return "${market.exchange} ${market.label} is closed now. It reopens on $words UK time."
    }
}
