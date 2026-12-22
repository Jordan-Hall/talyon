package com.golddesk.mobile.data

import kotlinx.serialization.Serializable

/** One MT5 server as the hub's broker list has it (`GET /v1/mt5/servers`). */
@Serializable
data class Mt5Server(
    /** Exactly as the broker spells it: the login compares it character for character. */
    val name: String,
    val company: String = "",
    /** "demo" or "real". */
    val mode: String = "real",
    /** Empty when the broker publishes no address this phone could reach. */
    val addresses: List<String> = emptyList(),
)

@Serializable
data class Mt5Broker(val company: String = "", val servers: List<Mt5Server> = emptyList())

/** A broker to offer before anything is typed, and what to search for to list its servers. */
@Serializable
data class SuggestedBroker(val name: String, val query: String)

@Serializable
data class Mt5Search(
    val brokers: List<Mt5Broker> = emptyList(),
    val suggested: List<SuggestedBroker> = emptyList(),
    /** More matched than is listed. */
    val truncated: Boolean = false,
) {
    fun lists(server: String): Boolean = brokers.any { b -> b.servers.any { it.name.equals(server.trim(), ignoreCase = true) } }
}
