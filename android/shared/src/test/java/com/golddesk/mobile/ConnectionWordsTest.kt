package com.golddesk.mobile

import com.golddesk.mobile.data.TradingAccount
import com.golddesk.mobile.ui.removeConnectionWords
import org.junit.Assert.assertTrue
import org.junit.Test

class ConnectionWordsTest {
    @Test
    fun removingAConnectionNamesWhereItPointsAndWhatStaysUntouched() {
        val words = removeConnectionWords(TradingAccount("a1", "Demo 3", mtLogin = 5_046_123, mtServer = "Vantage-Demo"))
        assertTrue(words, "5046123 on Vantage-Demo" in words)
        assertTrue(words, "not touched" in words)
        val desk = removeConnectionWords(TradingAccount("a2", "Laptop", engineUrl = "http://100.64.0.2:8791"))
        // A desk is named, never shown by its address.
        assertTrue(desk, "desk “Laptop”" in desk)
        assertTrue(desk, "100.64" !in desk)
    }
}
