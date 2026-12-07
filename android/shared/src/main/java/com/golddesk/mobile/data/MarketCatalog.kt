package com.golddesk.mobile.data

import java.util.Locale
import kotlin.math.abs
import kotlin.math.pow
import kotlin.math.roundToLong

/** Asset class tabs on the Quotes / Markets screen and broker catalog picker. */
enum class MarketCategory(val label: String) {
    ALL("All"),
    POSITIONS("Open"),
    METALS("Metals"),
    FOREX("Forex"),
    INDICES("Indices"),
    CRYPTO("Crypto"),
    ENERGY("Energy"),
    OTHER("Other"),
}

/** MT5 / cTrader style split of a price into leading figure, bold pip digits, and trailing pipette. */
data class PriceParts(val prefix: String, val bigPips: String, val pipette: String)

/**
 * Pure domain logic for the Quotes / Markets watchlist and MT5 broker symbol catalog:
 * asset-class classification, friendly names, MT5/cTrader big-figure price splitting,
 * spread formatting, categorized search, and auto-adding symbols traded on MT5.
 */
object MarketCatalog {

    private val CURRENCY_NAMES: Map<String, String> = mapOf(
        "USD" to "US Dollar",
        "EUR" to "Euro",
        "GBP" to "British Pound",
        "JPY" to "Japanese Yen",
        "CHF" to "Swiss Franc",
        "AUD" to "Australian Dollar",
        "NZD" to "New Zealand Dollar",
        "CAD" to "Canadian Dollar",
        "SEK" to "Swedish Krona",
        "NOK" to "Norwegian Krone",
        "SGD" to "Singapore Dollar",
        "HKD" to "Hong Kong Dollar",
        "MXN" to "Mexican Peso",
        "ZAR" to "South African Rand",
        "TRY" to "Turkish Lira",
        "PLN" to "Polish Zloty",
        "CNH" to "Chinese Yuan",
        "XAU" to "Gold",
        "XAG" to "Silver",
        "XPT" to "Platinum",
        "XPD" to "Palladium",
    )

    private val CRYPTO_CODES: Map<String, String> = mapOf(
        "BTC" to "Bitcoin",
        "ETH" to "Ethereum",
        "SOL" to "Solana",
        "XRP" to "XRP",
        "LTC" to "Litecoin",
        "ADA" to "Cardano",
        "DOGE" to "Dogecoin",
        "BNB" to "BNB",
        "DOT" to "Polkadot",
        "AVAX" to "Avalanche",
        "LINK" to "Chainlink",
    )

    private val INDEX_DESCRIPTIONS: List<Pair<String, String>> = listOf(
        "NAS100" to "Nasdaq 100 Index",
        "USTEC" to "Nasdaq 100 Index",
        "NDX" to "Nasdaq 100 Index",
        "US100" to "Nasdaq 100 Index",
        "US30" to "Dow Jones 30 Index",
        "DJ30" to "Dow Jones 30 Index",
        "WS30" to "Dow Jones 30 Index",
        "SPX500" to "S&P 500 Index",
        "US500" to "S&P 500 Index",
        "SP500" to "S&P 500 Index",
        "GER40" to "DAX 40 Index",
        "DE40" to "DAX 40 Index",
        "GER30" to "DAX Index",
        "DAX" to "DAX 40 Index",
        "UK100" to "FTSE 100 Index",
        "FTSE" to "FTSE 100 Index",
        "JP225" to "Nikkei 225 Index",
        "NIKKEI" to "Nikkei 225 Index",
        "FRA40" to "CAC 40 Index",
        "EU50" to "Euro Stoxx 50",
        "AUS200" to "ASX 200 Index",
        "HK50" to "Hang Seng Index",
        "DXY" to "US Dollar Index",
        "USDX" to "US Dollar Index",
    )

    private val ENERGY_DESCRIPTIONS: List<Pair<String, String>> = listOf(
        "USOIL" to "WTI Crude Oil",
        "XTI" to "WTI Crude Oil",
        "WTI" to "WTI Crude Oil",
        "CL" to "WTI Crude Oil",
        "UKOIL" to "Brent Crude Oil",
        "XBR" to "Brent Crude Oil",
        "BRENT" to "Brent Crude Oil",
        "NGAS" to "Natural Gas",
        "XNG" to "Natural Gas",
        "NATGAS" to "Natural Gas",
    )

    /** Strip common broker suffixes (.pro, .raw, .cash, +, m, _i, etc.) to inspect the core root. */
    fun root(symbol: String): String {
        val upper = symbol.trim().uppercase(Locale.ROOT)
        val noDot = upper.substringBefore('.').substringBefore('_').substringBefore('-').trimEnd('+', '#')
        // 6-char FX/metal/crypto with a single trailing lowercase broker tag like EURUSDm or XAUUSDc
        val raw = symbol.trim().substringBefore('.').substringBefore('_').substringBefore('-').trimEnd('+', '#')
        if (raw.length == 7 && raw[6].isLowerCase() && raw.substring(0, 6).all { it.isUpperCase() }) {
            return raw.substring(0, 6)
        }
        return noDot
    }

    /** Classify any broker symbol into its asset class. */
    fun categoryOf(symbol: String): MarketCategory {
        val r = root(symbol)
        if (r.isEmpty()) return MarketCategory.OTHER
        if (r.startsWith("XAU") || r.startsWith("XAG") || r.startsWith("XPT") || r.startsWith("XPD") ||
            r.startsWith("GOLD") || r.startsWith("SILVER")) return MarketCategory.METALS
        if (ENERGY_DESCRIPTIONS.any { (k, _) -> r == k || r.startsWith(k) && (k.length >= 3 || r.length <= 4) }) {
            return MarketCategory.ENERGY
        }
        if (CRYPTO_CODES.keys.any { c -> r == c || r.startsWith("${c}USD") || r.startsWith("${c}EUR") || r.startsWith("${c}USDT") }) {
            return MarketCategory.CRYPTO
        }
        if (INDEX_DESCRIPTIONS.any { (k, _) -> r == k || r.startsWith(k) }) {
            return MarketCategory.INDICES
        }
        if (r.length >= 6) {
            val base = r.substring(0, 3)
            val quote = r.substring(3, 6)
            if (base in CURRENCY_NAMES && quote in CURRENCY_NAMES) return MarketCategory.FOREX
        }
        return MarketCategory.OTHER
    }

    /** Friendly human-readable description for any FX, metal, index, crypto or energy pair. */
    fun descriptionOf(symbol: String): String {
        val r = root(symbol)
        if (r.startsWith("GOLD")) return "Gold vs US Dollar"
        if (r.startsWith("SILVER")) return "Silver vs US Dollar"
        for ((k, desc) in ENERGY_DESCRIPTIONS) {
            if (r == k || (k.length >= 3 && r.startsWith(k))) return desc
        }
        for ((k, desc) in INDEX_DESCRIPTIONS) {
            if (r == k || r.startsWith(k)) return desc
        }
        for ((code, name) in CRYPTO_CODES) {
            if (r == code || r.startsWith("${code}USD")) return "$name vs US Dollar"
            if (r.startsWith("${code}EUR")) return "$name vs Euro"
        }
        if (r.length >= 6) {
            val base = CURRENCY_NAMES[r.substring(0, 3)]
            val quote = CURRENCY_NAMES[r.substring(3, 6)]
            if (base != null && quote != null) return "$base vs $quote"
        }
        return when (categoryOf(symbol)) {
            MarketCategory.METALS -> "Precious Metal"
            MarketCategory.FOREX -> "Foreign Exchange"
            MarketCategory.INDICES -> "Stock Index CFD"
            MarketCategory.CRYPTO -> "Digital Asset"
            MarketCategory.ENERGY -> "Energy Commodity"
            else -> "MT5 Instrument"
        }
    }

    /**
     * Split a formatted quote into MT5/cTrader big-figure + bold pip digits + optional pipette.
     * Examples:
     * - 3640.29 (digits=2) -> ("3640.", "29", "")
     * - 1.08425 (digits=5) -> ("1.08", "42", "5")
     * - 154.325 (digits=3) -> ("154.", "32", "5")
     */
    fun formatPriceParts(price: Double, digits: Int): PriceParts {
        if (!price.isFinite() || price <= 0.0) return PriceParts("", "—", "")
        val d = digits.coerceIn(0, 8)
        val formatted = String.format(Locale.UK, "%.${d}f", price)
        val dot = formatted.indexOf('.')
        if (dot < 0 || d == 0) return PriceParts("", formatted, "")
        val frac = formatted.substring(dot + 1)
        return when {
            d == 5 || d == 3 -> {
                // 5-digit FX (1.08425) or 3-digit JPY (154.325): last char is fractional pipette, 2 before are pips.
                val pipStart = formatted.length - 3
                PriceParts(formatted.substring(0, pipStart), formatted.substring(pipStart, formatted.length - 1), formatted.substring(formatted.length - 1))
            }
            d >= 2 -> {
                // Gold (3640.29), Indices, 2-digit crypto: last 2 decimals are bold pips.
                val pipStart = formatted.length - 2
                PriceParts(formatted.substring(0, pipStart), formatted.substring(pipStart), "")
            }
            else -> PriceParts(formatted.substring(0, dot + 1), frac, "")
        }
    }

    /** Spread expressed in pips (using spec.pipSize when available, else point heuristic). */
    fun spreadPips(bid: Double, ask: Double, spec: CoreSpec?): Double? {
        if (!bid.isFinite() || !ask.isFinite() || bid <= 0.0 || ask < bid) return null
        val diff = ask - bid
        val pip = spec?.pipSize?.takeIf { it.isFinite() && it > 0.0 }
            ?: run {
                val d = spec?.digits ?: 2
                when (d) {
                    5 -> 0.0001
                    3 -> 0.01
                    2 -> 0.1
                    else -> 10.0.pow(-d)
                }
            }
        return (diff / pip).coerceAtLeast(0.0)
    }

    /** Compact spread badge text: "1.8p" or "12p". */
    fun formatSpread(bid: Double, ask: Double, spec: CoreSpec?): String? {
        val pips = spreadPips(bid, ask, spec) ?: return null
        return if (pips < 10.0) String.format(Locale.UK, "%.1fp", pips)
        else "${pips.roundToLong()}p"
    }

    /**
     * Resolve a curated starter pack of broker-native symbols for [category]
     * (handling broker suffixes and aliases like USTEC/US100, US500, DE40, EURUSDm).
     */
    fun starterPack(category: MarketCategory, brokerSymbols: Collection<String>): List<String> {
        val groups: List<List<String>> = when (category) {
            MarketCategory.FOREX -> listOf(
                listOf("EURUSD"), listOf("GBPUSD"), listOf("USDJPY"), listOf("AUDUSD"),
                listOf("USDCAD"), listOf("USDCHF"), listOf("EURGBP"), listOf("GBPJPY"),
            )
            MarketCategory.INDICES -> listOf(
                listOf("NAS100", "US100", "USTEC", "NDX"),
                listOf("SP500", "US500", "SPX500"),
                listOf("GER40", "DE40", "GER30", "DAX"),
                listOf("US30", "DJ30", "WS30"),
                listOf("UK100", "FTSE"),
                listOf("JP225", "NIKKEI"),
            )
            MarketCategory.METALS -> listOf(listOf("XAUUSD", "GOLD"), listOf("XAGUSD", "SILVER"))
            MarketCategory.CRYPTO -> listOf(listOf("BTCUSD", "BITCOIN"), listOf("ETHUSD"))
            MarketCategory.ENERGY -> listOf(listOf("USOIL", "WTI", "XTIUSD", "XTI"), listOf("UKOIL", "BRENT", "XBRUSD", "XBR"))
            else -> return emptyList()
        }
        return groups.mapNotNull { aliases ->
            aliases.firstNotNullOfOrNull { alias -> BrandSymbols.resolve(alias, brokerSymbols) }
        }.distinct()
    }

    /**
     * Automatically ensure every symbol with an open MT5 position or pending order
     * is present in the user's watchlist edits (and un-removed if it was hidden).
     * Returns null when nothing changed.
     */
    fun autoAddTraded(
        edits: MyMarkets.Edits,
        defaults: List<String>,
        positions: List<CorePosition>,
        orders: List<CoreOrder>,
    ): MyMarkets.Edits? {
        val traded = (positions.map { it.symbol } + orders.map { it.symbol })
            .map { it.trim() }
            .filter { it.isNotEmpty() }
            .distinct()
        if (traded.isEmpty()) return null
        val currentList = MyMarkets.list(defaults, edits)
        var next = edits
        var changed = false
        for (sym in traded) {
            if (currentList.none { it.equals(sym, ignoreCase = true) }) {
                next = MyMarkets.add(next, defaults, sym)
                changed = true
            }
        }
        return if (changed) next else null
    }

    /** Categorized broker catalog search — keeps already-added symbols visible when requested so multi-select toggles cleanly. */
    fun searchCatalog(
        all: Collection<String>,
        query: String,
        category: MarketCategory = MarketCategory.ALL,
        labelOf: (String) -> String = { it },
        limit: Int = 80,
    ): List<String> {
        val q = query.trim()
        val byCat = all.filter { sym ->
            category == MarketCategory.ALL || category == MarketCategory.POSITIONS || categoryOf(sym) == category
        }
        if (q.isEmpty()) return byCat.sorted().take(limit)
        fun starts(s: String) = s.startsWith(q, ignoreCase = true) || labelOf(s).startsWith(q, ignoreCase = true)
        fun has(s: String) = s.contains(q, ignoreCase = true) ||
            labelOf(s).contains(q, ignoreCase = true) ||
            descriptionOf(s).contains(q, ignoreCase = true) ||
            categoryOf(s).label.contains(q, ignoreCase = true)
        val matching = byCat.filter(::has)
        return (matching.filter(::starts).sorted() + matching.filterNot(::starts).sorted()).take(limit)
    }

    /** Percentage change between reference (e.g. session open) and current bid. */
    fun changePct(open: Double, now: Double): Double? {
        if (!open.isFinite() || !now.isFinite() || open <= 0.0 || now <= 0.0) return null
        val pct = ((now - open) / open) * 100.0
        return if (abs(pct) < 500.0) pct else null
    }
}
