package com.golddesk.mobile.data

import com.golddesk.mobile.BuildConfig

/**
 * The markets a brand shows. A white-label build can be limited to a few
 * instruments, and each has two names: the one the user reads, and the one the
 * broker uses, which is what the engine, the charts and every order need.
 * Brokers disagree about the second: Vantage lists the dollar index as `USDX`
 * (and hides it from market watch), others as `DXY`, `DX`, `USDIDX` or
 * `DXY.cash`. An empty allow-list means every market, under the broker's name.
 */
object BrandSymbols {
    /** This build's markets by display name, from the flavour. Empty: no limit. */
    val allowed: List<String> = parse(BuildConfig.BRAND_SYMBOLS)

    /**
     * Broker names tried for each display name, best first. Names the broker
     * uses exactly win over suffixed ones (`XAUUSD` before `XAUUSD.r`).
     */
    val ALIASES: Map<String, List<String>> = mapOf(
        "XAUUSD" to listOf("XAUUSD", "GOLD"),
        "BTCUSD" to listOf("BTCUSD", "BITCOIN"),
        "DXY" to listOf("DXY", "USDX", "DX", "USDIDX", "USDINDEX", "DOLLARINDEX"),
        // The index CFDs gd-core knows (model.rs `index_symbol`).
        "SP500" to listOf("SP500", "US500"),
        "NAS100" to listOf("NAS100", "US100", "USTEC"),
        "GER40" to listOf("GER40", "GER30"),
    )

    /**
     * Index CFDs anyone may choose on a chart, in a price alert or for a
     * strategy, though no brand watches them by default: choosing one never
     * adds it to anyone's markets.
     */
    val INDICES: List<String> = listOf("SP500", "NAS100", "GER40")

    /** The broker's names for the index CFDs it lists, by display name. */
    fun indices(broker: Collection<String>, allowed: List<String> = this.allowed): Map<String, String> =
        INDICES.filter { it !in allowed }.mapNotNull { d -> resolve(d, broker)?.let { d to it } }.toMap()

    // Broker suffixes follow a separator, or are Exness's lowercase "m". A bare
    // prefix is not enough: Vantage lists equities, and `DX` is not `DXCM`.
    private const val SEPARATORS = "._-+#"

    fun parse(csv: String): List<String> = csv.split(',').map { it.trim() }.filter { it.isNotEmpty() }.distinct()

    /** The broker's name for [display], or null when this broker does not list it. */
    fun resolve(display: String, broker: Collection<String>): String? {
        val aliases = (listOf(display) + ALIASES[display].orEmpty()).distinct()
        for (alias in aliases) broker.firstOrNull { it.equals(alias, ignoreCase = true) }?.let { return it }
        for (alias in aliases) {
            broker.filter { suffixed(it, alias) }.minWithOrNull(compareBy({ it.length }, { it }))?.let { return it }
        }
        return null
    }

    private fun suffixed(name: String, alias: String): Boolean {
        if (name.length <= alias.length || !name.startsWith(alias, ignoreCase = true)) return false
        val rest = name.substring(alias.length)
        return rest[0] in SEPARATORS || rest == "m"
    }

    /** What this build shows from [broker]'s list of symbols. */
    fun markets(broker: Collection<String>, allowed: List<String> = this.allowed): Markets =
        Markets(allowed, allowed.mapNotNull { d -> resolve(d, broker)?.let { d to it } }.toMap(), indices(broker, allowed))

    /**
     * [settings] watching every brand market the broker lists, or null when it
     * already does. The engine only streams prices for its own symbols, so a
     * market shown only as a chart still has to be on this list. A strategy
     * with no symbols of its own trades every symbol on it, so each such
     * strategy is pinned to the symbols it traded before: adding a market to
     * look at never adds a market to trade.
     */
    fun watched(settings: CoreSettings, markets: Markets): CoreSettings? {
        val missing = markets.symbols.filter { s -> settings.symbols.none { it.equals(s, ignoreCase = true) } }
        if (missing.isEmpty()) return null
        return settings.copy(
            symbols = settings.symbols + missing,
            strategies = settings.strategies.map { if (it.symbols.isEmpty()) it.copy(symbols = settings.symbols) else it },
        )
    }
}

/** One broker's names for a brand's markets. */
class Markets(
    val allowed: List<String>,
    private val brokerByDisplay: Map<String, String>,
    /** Index CFDs the broker lists that may be chosen, though not shown by default ([BrandSymbols.INDICES]). */
    private val optionalByDisplay: Map<String, String> = emptyMap(),
) {
    private val displayByBroker = (brokerByDisplay + optionalByDisplay).entries.associate { (d, b) -> b to d }

    /** True when this build shows only its own markets. */
    val restricted: Boolean get() = allowed.isNotEmpty()

    /** Broker names of the brand markets this broker lists, in brand order. */
    val symbols: List<String> = allowed.mapNotNull { brokerByDisplay[it] }

    /** Broker names of the index CFDs that may be chosen too: never watched or offered by default. */
    val optional: List<String> = BrandSymbols.INDICES.mapNotNull { optionalByDisplay[it] }

    /** What a market picker offers: the brand markets, then the index CFDs. */
    val choosable: List<String> get() = (symbols + optional).distinct()

    /** Whether [broker] may be offered: always, unless this build is restricted. */
    fun allows(broker: String): Boolean = !restricted || broker in displayByBroker

    /** [names] cut down to what may be offered, brand markets in brand order. */
    fun offer(names: List<String>): List<String> =
        if (!restricted) names else names.filter(::allows).sortedBy { symbols.indexOf(it) }

    /** What the user reads for a broker symbol: `DXY` for Vantage's `USDX`. */
    fun label(broker: String): String = displayByBroker[broker] ?: broker

    /** The broker's name for a display name, if this broker lists it. */
    fun broker(display: String): String? = if (restricted) brokerByDisplay[display] ?: optionalByDisplay[display] else display

    companion object {
        /** No limit and no renaming: every market under the broker's name. */
        val ALL = Markets(emptyList(), emptyMap())
    }
}
