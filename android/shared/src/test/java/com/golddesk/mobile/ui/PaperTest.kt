package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PaperTest {
    @Test
    fun parsesPaperAccountsPositionsTradesAndQuotes() {
        val raw = """
            {
              "accounts": [
                {
                  "id": 7,
                  "name": "100k Prop Practice",
                  "currency": "USD",
                  "starting_balance": 100000.0,
                  "balance": 101250.0,
                  "equity": 101500.0,
                  "floating_pnl": 250.0,
                  "leverage": 200,
                  "margin_used": 662.5,
                  "free_margin": 100837.5,
                  "margin_level_pct": 15320.75,
                  "daily_dd_pct": 0.0,
                  "max_dd_pct": 0.5,
                  "profit_pct": 1.5,
                  "daily_dd_limit_pct": 5.0,
                  "max_dd_limit_pct": 10.0,
                  "profit_target_pct": 8.0,
                  "status": "active",
                  "positions": [
                    {"id": 11, "symbol": "XAUUSD", "side": "buy", "volume": 0.5, "entry_price": 2650.0, "mark_price": 2655.0, "sl": 2642.0, "tp": 2670.0, "floating_pnl": 250.0, "margin_used": 662.5}
                  ],
                  "recent_trades": [
                    {"id": 9, "symbol": "XAUUSD", "side": "buy", "volume": 0.5, "entry_price": 2640.0, "exit_price": 2665.0, "pnl": 1250.0, "r_multiple": 2.5, "reason": "TP hit"}
                  ]
                }
              ],
              "symbols": [
                {"symbol": "XAUUSD", "contract_size": 100.0, "price": 2655.0, "bid": 2654.9, "ask": 2655.1, "updated_ms": 1000},
                {"symbol": "EURUSD", "contract_size": 100000.0, "price": 1.1, "spread": 0.0001}
              ]
            }
        """.trimIndent()
        val (accounts, symbols) = PaperLogic.parseList(raw)
        assertEquals(1, accounts.size)
        assertEquals("100k Prop Practice", accounts[0].name)
        assertEquals(101500.0, accounts[0].equity, 0.01)
        assertEquals(200, accounts[0].leverage)
        assertEquals(662.5, accounts[0].marginUsed, 0.01)
        assertEquals(100837.5, accounts[0].freeMargin, 0.01)
        assertEquals(15320.75, accounts[0].marginLevelPct, 0.01)
        assertEquals(1, accounts[0].positions.size)
        assertEquals(662.5, accounts[0].positions[0].marginUsed, 0.01)
        assertEquals(1, accounts[0].recentTrades.size)
        assertEquals(2.5, accounts[0].recentTrades[0].rMultiple, 0.01)
        assertEquals(1, symbols.size)
        assertEquals("XAUUSD", symbols[0].symbol)
        assertEquals(100.0, symbols[0].contractSize, 0.01)
    }

    @Test
    fun nothingIsPricedWithoutALiveQuote() {
        val now = System.currentTimeMillis()
        val gold = PaperSymbolUi("XAUUSD", 2500.0, 2500.3, 100.0, now)
        assertNull(PaperLogic.liveQuote("XAUUSD", listOf(gold.copy(updatedMs = now - 6 * 60_000L))))
        assertNull(PaperLogic.liveQuote("US30", listOf(gold)))
        assertNull(PaperLogic.moneyPerUnit("GBPJPY", "USD", listOf(gold.copy(symbol = "GBPJPY"))))
        assertEquals(100.0, PaperLogic.moneyPerUnit("XAUUSD", "USD", listOf(gold))!!, 0.0)
        assertEquals(
            100_000.0 / 150.0,
            PaperLogic.moneyPerUnit("USDJPY", "USD", listOf(PaperSymbolUi("USDJPY", 150.0, 150.0, 100_000.0, now)))!!,
            0.01,
        )
        assertEquals(0.04, PaperLogic.lotsForRisk(100.0, 10_000.0, 0.5, 2500.3, 2490.0), 0.0)
    }
}
