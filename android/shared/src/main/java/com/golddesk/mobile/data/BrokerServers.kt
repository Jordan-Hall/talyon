package com.golddesk.mobile.data

/**
 * The broker's MT5 servers, offered as a list so nobody has to type one.
 *
 * One wrong character in a server name is indistinguishable from a wrong
 * password -- the login is simply refused, with no clue which of the three
 * fields was wrong. Picking from a list removes a whole class of "it won't
 * connect".
 *
 * Read from MetaQuotes' own directory on 2026-09-22 via
 * `cargo run -p mt5_webterm --bin webterm-servers` (BROKER=Vantage), so these
 * are real names rather than a guess. The list can go stale as the broker adds
 * servers, which is why the field stays free text as well: pick yours if it is
 * here, type it if it is not.
 */
object BrokerServers {
    val vantage: List<String> = listOf(
        "VantageMarkets-Demo",
        "VantageMarkets-Live",
        "VantageMarkets-Live 2",
        "VantageMarkets-Live 3",
        "VantageMarkets-Live 4",
        "VantageMarkets-Live 5",
        "VantageMarkets-Live 6",
        "VantageMarkets-Live 7",
        "VantageMarkets-Live 8",
        "VantageMarkets-Live 9",
        "VantageMarkets-Live 10",
        "VantageMarkets-Live 11",
        "VantageMarkets-Live 12",
        "VantageMarkets-Live 13",
        "VantageMarkets-Live 14",
        "VantageMarkets-Live 15",
        "VantageMarkets-Live 17",
        "VantageMarkets-Live 19",
        "VantageMarkets-Live 21",
        "VantageGlobalPrimeAU-Demo",
        "VantageGlobalPrimeAU-Live",
        "VantageGlobalPrimeLLP-Demo",
        "VantageGlobalPrimeLLP-Live",
        "VantageGlobalPrimeLLP-Live 2",
        "VantageMarketsFutures-Demo",
        "VantageMarketsFutures-Live",
        "VantageMarketsMU-Demo",
        "VantageMarketsMU-Live",
        "VantageTradingLtd-Demo",
        "VantageTradingLtd-Live",
        "VantageTradingLtd-Live 2",
    )
}
