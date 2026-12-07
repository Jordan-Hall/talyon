package com.golddesk.mobile.data

/**
 * The member's markets on the chart's market drop-down: the list the app
 * offers today (the defaults), plus the markets they added from the broker's
 * full list, minus the ones they removed. Kept per MT5 account, as edits on
 * top of the defaults, so a default the app adds later still shows.
 *
 * Adding a market only puts it on the drop-down: the chart asks the engine to
 * stream the market it shows, so prices flow while it is open. It never adds a
 * market for a strategy to trade.
 */
object MyMarkets {
    /** What the member changed: added in the order added, and removed. */
    data class Edits(val added: List<String> = emptyList(), val removed: Set<String> = emptySet()) {
        fun encodeAdded(): String = added.joinToString(",")
        fun encodeRemoved(): String = removed.sorted().joinToString(",")

        companion object {
            fun decode(added: String?, removed: String?): Edits = Edits(
                added = split(added).distinct(),
                removed = split(removed).toSet(),
            )

            private fun split(s: String?): List<String> = s.orEmpty().split(',').map { it.trim() }.filter { it.isNotEmpty() }
        }
    }

    /** The key the edits are saved under for one account: "login@server", or "none" before one answers. */
    fun accountKey(login: Long, server: String): String = if (login <= 0L) "none" else "$login@${server.trim()}"

    /** The drop-down: the defaults not removed, in their order, then the added ones. */
    fun list(defaults: List<String>, edits: Edits): List<String> =
        (defaults.filter { it !in edits.removed } + edits.added.filter { it !in edits.removed }).distinct()

    /** [edits] with [symbol] on the list. */
    fun add(edits: Edits, defaults: List<String>, symbol: String): Edits = Edits(
        added = if (symbol in defaults || symbol in edits.added) edits.added else edits.added + symbol,
        removed = edits.removed - symbol,
    )

    /** [edits] with [symbol] off the list. Check [whyKeep] first. */
    fun remove(edits: Edits, defaults: List<String>, symbol: String): Edits = Edits(
        added = edits.added - symbol,
        removed = if (symbol in defaults) edits.removed + symbol else edits.removed - symbol,
    )

    /**
     * Markets from [all] (every symbol the account offers) that are not on
     * [shown] and match [query] by broker name or by what the member reads
     * ([labelOf]): names starting with it first, then the rest, at most [limit].
     */
    fun search(all: Collection<String>, shown: List<String>, query: String, labelOf: (String) -> String = { it }, limit: Int = 60): List<String> {
        val q = query.trim()
        val candidates = all.filter { it !in shown }
        if (q.isEmpty()) return candidates.sorted().take(limit)
        fun starts(s: String) = s.startsWith(q, ignoreCase = true) || labelOf(s).startsWith(q, ignoreCase = true)
        fun has(s: String) = s.contains(q, ignoreCase = true) || labelOf(s).contains(q, ignoreCase = true)
        val matching = candidates.filter(::has)
        return (matching.filter(::starts).sorted() + matching.filterNot(::starts).sorted()).take(limit)
    }

    /**
     * Why [symbol] cannot leave the list yet, in plain words, or null when it
     * can: it is the last one, it has an open trade or a pending order, or a
     * strategy that is on watches it. A strategy with no markets of its own
     * runs on every market in [settings].
     */
    fun whyKeep(
        symbol: String,
        list: List<String>,
        positions: List<CorePosition>,
        orders: List<CoreOrder>,
        settings: CoreSettings?,
        labelOf: (String) -> String = { it },
    ): String? {
        val name = labelOf(symbol)
        if (list.size <= 1 && symbol in list) return "Keep at least one market on your list."
        if (positions.any { it.symbol.equals(symbol, ignoreCase = true) })
            return "$name has an open trade. Close it first, then remove the market."
        if (orders.any { it.symbol.equals(symbol, ignoreCase = true) })
            return "$name has a pending order. Cancel it first, then remove the market."
        val strategy = settings?.strategies?.firstOrNull { st ->
            st.enabled && (st.symbols.ifEmpty { settings.symbols }).any { it.equals(symbol, ignoreCase = true) }
        }
        if (strategy != null) return "Your strategy ${strategy.name} is on for $name. Turn it off first, then remove the market."
        return null
    }
}
