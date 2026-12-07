package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Test

class AccountNicknameTest {
    private val live = TradingAccount(id = "a", name = "10000003 on VantageInternational-Live", mtLogin = 10000003, mtServer = "VantageInternational-Live")
    private val demo = TradingAccount(id = "b", name = "Demo", mtLogin = 10000001, mtServer = "VantageInternational-Demo")

    @Test fun aNicknameRenamesOnlyThatAccountTrimmedAndCapped() {
        val out = Accounts.rename(listOf(live, demo), "a", "  Live gold  ")
        assertEquals(listOf("Live gold", "Demo"), out.map { it.name })
        assertEquals(live.copy(name = "Live gold"), out[0])
        assertEquals(Accounts.NICKNAME_MAX, Accounts.rename(listOf(live), "a", "x".repeat(80))[0].name.length)
    }

    @Test fun aBlankNicknamePutsTheLoginAndServerBack() {
        assertEquals("10000001 on VantageInternational-Demo", Accounts.rename(listOf(demo), "b", "   ")[0].name)
        assertEquals("10000001 · VantageInternational-Demo", Accounts.detail(demo))
        assertEquals("Desk", Accounts.detail(TradingAccount(id = "d", name = "VPS", engineUrl = "https://x")))
    }
}
