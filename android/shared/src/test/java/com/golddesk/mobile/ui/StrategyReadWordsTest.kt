package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Strategy
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StrategyReadWordsTest {
    private val json = Json { ignoreUnknownKeys = true; isLenient = true; explicitNulls = false }

    @Test fun defaultsAreMarkedAndTheMarkerIsRemoved() {
        val lines = StrategyReadWords.readBack(listOf("Buys when price breaks the 20-candle high", "(default) risk 0.5% of the account", "  "))
        assertEquals(2, lines.size)
        assertFalse(lines[0].isDefault)
        assertTrue(lines[1].isDefault)
        assertEquals("risk 0.5% of the account", lines[1].text)
        assertEquals("Default: risk 0.5% of the account. You can change it in the next step.", StrategyReadWords.defaultText(lines[1]))
    }

    @Test fun cantConvertLinesAreNotDoubled() {
        assertEquals(listOf("Can't convert: ta.sma crossover", "Can't convert: alerts"),
            StrategyReadWords.notConvertible(listOf("ta.sma crossover", "Can't convert: alerts", "")))
    }

    @Test fun unreadDropsBlanksOnly() {
        assertEquals(listOf("when the news is bad"), StrategyReadWords.unread(listOf(" when the news is bad ", "")))
    }

    @Test fun aReadStrategyIsAlwaysSwitchedOff() {
        val s = Strategy(id = "abc", name = "X", enabled = true, alert = true)
        val off = StrategyReadWords.switchedOff(s)
        assertFalse(off.enabled)
        assertFalse(off.alert)
        assertEquals("", off.id)
        assertEquals("Save, switched off", StrategyReadWords.saveLabel())
    }

    @Test fun theEnginesAnswersDecode() {
        val none = json.decodeFromString(StrategyReading.serializer(), """{"strategy":null,"read_back":[],"unread":["buy low"]}""")
        assertNull(none.strategy)
        assertEquals(listOf("buy low"), none.unread)
        val pine = json.decodeFromString(PineConversion.serializer(), """{"strategy":null,"notes":["n"],"not_convertible":["ta.sma"]}""")
        assertNull(pine.strategy)
        assertEquals(listOf("ta.sma"), pine.notConvertible)
        assertEquals(listOf("n"), pine.notes)
    }
}
