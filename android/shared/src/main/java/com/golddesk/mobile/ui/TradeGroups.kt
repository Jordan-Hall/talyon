package com.golddesk.mobile.ui

import com.golddesk.mobile.data.ManagedTrade
import com.golddesk.mobile.data.SignalBasket

data class TradeGroup(val id: String, val label: String, val trades: List<ManagedTrade>)

/** Group the trades the owner merged, then broker-tagged layers and tickets of one signal basket. */
fun tradeGroups(trades: List<ManagedTrade>, baskets: List<SignalBasket>, merged: List<List<Long>> = emptyList()): List<TradeGroup> {
    val byTicket = trades.associateBy { it.ticket }
    // A merge is the owner's word, so it wins over where each ticket came from. Only the listed
    // tickets belong: a trade opened later on the same market is never pulled in.
    val mergedKey = buildMap {
        for (tickets in merged) {
            val found = tickets.mapNotNull { byTicket[it] }
            val first = found.firstOrNull() ?: continue
            val members = found.filter { it.symbol == first.symbol && it.buy == first.buy }
            if (members.size > 1) members.forEach { put(it.ticket, "merged:${members.minOf { m -> m.ticket }}") }
        }
    }
    val memberships = baskets.filter { it.id.isNotBlank() }.flatMap { b -> b.tickets.map { it to b } }.groupBy({ it.first }, { it.second })
    val layer = Regex("^layer:([1-9][0-9]*):([1-9][0-9]*)(?:#.*)?$")
    val roots = trades.mapNotNull { t -> layer.matchEntire(t.comment)?.groupValues?.get(1)?.toLongOrNull()?.let { Triple(it, t.symbol, t.buy) } }.toSet()
    return trades.groupBy { t ->
        val basket = memberships[t.ticket]?.singleOrNull()?.takeIf { it.symbol == t.symbol && (it.side == "buy") == t.buy }
        val root = layer.matchEntire(t.comment)?.groupValues?.get(1)?.toLongOrNull()
            ?: t.ticket.takeIf { Triple(it, t.symbol, t.buy) in roots }
        mergedKey[t.ticket] ?: when {
            basket != null -> "signal:${basket.id}:${t.symbol}:${t.buy}"
            root != null -> "layer:$root:${t.symbol}:${t.buy}"
            else -> "ticket:${t.pending}:${t.ticket}"
        }
    }.map { (key, members) ->
        val basket = memberships[members.first().ticket]?.singleOrNull()
        val label = when {
            key.startsWith("merged:") -> "Merged"
            key.startsWith("signal:") -> basket?.channel ?: "Signal layers"
            key.startsWith("layer:") -> "Layers of #${key.split(':')[1]}"
            else -> members.first().symbol
        }
        TradeGroup(key, label, members.sortedWith(compareBy<ManagedTrade> { it.pending }.thenBy { it.ticket }))
    }
}
