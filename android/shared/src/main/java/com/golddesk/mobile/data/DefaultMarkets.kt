package com.golddesk.mobile.data

/**
 * The one default market list a new account, chart or strategy starts from:
 * FX majors, indices, BTC and ETH (gd-core `settings::DEFAULT_MARKETS`, web
 * `trading/markets.ts`). No metal or single brand's market is a default;
 * anything else is the member's choice. Saved settings are never rewritten
 * from this.
 */
object DefaultMarkets {
    val FX_MAJORS = listOf("EURUSD", "GBPUSD", "USDJPY", "AUDUSD", "USDCAD", "USDCHF", "NZDUSD")
    val INDICES = listOf("SP500", "NAS100", "GER40")
    val LIST: List<String> = FX_MAJORS + INDICES + listOf("BTCUSD", "ETHUSD")
    /** The market a screen opens on when nothing else is known. */
    val FIRST: String get() = LIST.first()
}
