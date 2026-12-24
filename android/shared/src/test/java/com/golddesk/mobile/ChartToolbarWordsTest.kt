package com.golddesk.mobile

import com.golddesk.mobile.chart.Timeframes
import com.golddesk.mobile.data.QuickTradeDefaults
import com.golddesk.mobile.engine.plainWarning
import com.golddesk.mobile.ui.ArmWords
import com.golddesk.mobile.ui.sizePresets
import com.golddesk.mobile.ui.withSize
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ChartToolbarWordsTest {
    @Test
    fun pickerGroupsEveryMt5TimeframeOnce() {
        assertEquals(listOf("Minutes", "Hours", "Days"), Timeframes.GROUPS.map { it.first })
        assertEquals(Timeframes.ALL, Timeframes.GROUPS.flatMap { it.second })
        assertEquals(Timeframes.ALL.toSet(), Timeframes.SECONDS.keys)
        assertEquals(listOf("D1", "W1", "MN1"), Timeframes.GROUPS.last().second)
        assertTrue(Timeframes.CORE.all { it in Timeframes.ALL })
    }

    @Test
    fun favouritesKeepTheMembersOrderAndDropUnknowns() {
        val start = Timeframes.parseFavourites(null)
        assertEquals(Timeframes.DEFAULT_FAVOURITES, start)
        val added = Timeframes.toggle(start, "M1")
        assertEquals(listOf("M15", "H1", "H4", "M1"), added)
        assertEquals(listOf("H1", "H4", "M1"), Timeframes.toggle(added, "M15"))
        assertEquals(listOf("M15", "H1", "M1", "H4"), Timeframes.move(added, "M1", -1))
        assertEquals("the last cannot move later", added, Timeframes.move(added, "M1", 1))
        // A stored empty list is a choice, not "never set".
        assertEquals(emptyList<String>(), Timeframes.parseFavourites(""))
        assertEquals(listOf("H1", "W1", "D1"), Timeframes.parseFavourites("h1, W1 ,D1,H1,x"))
        assertEquals("M5,MN1,H4", Timeframes.encodeFavourites(listOf("M5", "MN", "H4")))
        assertEquals("15 minutes", Timeframes.words("M15"))
        assertEquals("1 hour", Timeframes.words("H1"))
        assertEquals("3 months", Timeframes.words("MN3"))
    }

    /** The same table as gd-core chart_frame: both must name a timeframe alike, or the host refuses it. */
    @Test
    fun canonicalNamesMatchTheReactNativeAndEngineRules() {
        val cases = listOf(
            "90m" to "M90",
            "120m" to "H2",
            "1440m" to "D1",
            "24h" to "D1",
            "2h" to "H2",
            "2D" to "D2",
            "1W" to "W1",
            "3M" to "MN3",
            "MN" to "MN1",
            "mn1" to "MN1",
            "1M" to "MN1",
            "M1" to "M1",
            "1439m" to "M1439",
            "1380m" to "H23",
            "1500m" to null,
            "23h" to "H23",
            "365D" to "D365",
            "366D" to null,
            "52W" to "W52",
            "53W" to null,
            "12M" to "MN12",
            "13M" to null,
            "0m" to null,
            "5x" to null,
        )
        for ((typed, want) in cases) assertEquals(typed, want, Timeframes.canonical(typed))
        for ((_, want) in cases) if (want != null) assertTrue(want, Timeframes.isValid(want))
    }

    @Test
    fun customTimeframesAreCanonicalAndBuiltFromAStoredOne() {
        assertEquals("M90", Timeframes.canonical("90m"))
        assertEquals("H2", Timeframes.canonical("120m"))
        assertEquals("D2", Timeframes.canonical("2D"))
        assertEquals("MN3", Timeframes.canonical("3M"))
        assertEquals(null, Timeframes.canonical("13M"))
        assertEquals(listOf("M90"), Timeframes.addCustom(emptyList(), "90m"))
        assertEquals("already offered", emptyList<String>(), Timeframes.addCustom(emptyList(), "H4"))
        assertEquals("M30", Timeframes.base("M90"))
        assertEquals("H4", Timeframes.base("H12"))
        assertEquals("D1", Timeframes.base("W1"))
        assertEquals("M15", Timeframes.base("M15"))
    }

    @Test
    fun liveBarsOpenOnTheServerClockAsTheEngineBuildsThem() {
        // 15 July 2025 23:30 UTC on a GMT+3 (summer) broker is 02:30 server: H2 opened 23:00 UTC (02:00 server).
        val t = 1_752_622_200L
        assertEquals(1_752_620_400L, Timeframes.frameStart(t, "H2", 10_800))
        assertEquals(1_752_613_200L, Timeframes.frameStart(t - 3600, "H2", 10_800))
        assertEquals(1_752_616_800L, Timeframes.frameStart(t, "H2", 0))
        assertEquals("12:04", Timeframes.countdown(724))
        assertEquals("1:02:03", Timeframes.countdown(3723))
    }

    @Test
    fun armNeverNamesAccountZeroWhileConnecting() {
        val waiting = ArmWords.identity(0, "", null, savedLogin = 10000001, savedServer = "VantageInternational-Demo")
        assertTrue(waiting.connecting)
        assertEquals(null, waiting.failed)
        assertEquals("Connecting to your account… · Account 10000001 on VantageInternational-Demo", waiting.line)
        assertFalse("Account 0" in waiting.line)
        val refused = ArmWords.identity(
            0,
            "",
            null,
            savedLogin = 26162956,
            savedServer = "VantageMarkets-Demo",
            brokerError = "transport unavailable: login refused; check the account number, password and server (authentication rejected with status 1001)",
        )
        assertTrue(refused.connecting)
        assertEquals("Broker login failed · Account 26162956 on VantageMarkets-Demo", refused.line)
        assertEquals("login refused; check the account number, password and server (authentication rejected with status 1001)", refused.failed)
        val unknown = ArmWords.identity(null, null, null)
        assertEquals("Connecting to your account…", unknown.line)
        val demo = ArmWords.identity(10000001, "VantageInternational-Demo", "demo")
        assertFalse(demo.connecting); assertFalse(demo.real)
        assertEquals("Account 10000001 on VantageInternational-Demo · Demo", demo.line)
        val silent = ArmWords.identity(5, "Broker-Live", null)
        assertTrue(silent.real)
        assertFalse("unknown" in silent.line.lowercase())
    }

    @Test
    fun sizeMenuOffersOnlyWhatTheBrokerAccepts() {
        assertEquals(listOf(0.1, 0.2, 0.5, 1.0), sizePresets("lots", 0.1, 1.0))
        val d = QuickTradeDefaults(mode = "lots", lots = 0.01)
        assertEquals(0.07, withSize(d, 0.0712, 0.01, 0.01, 100.0).lots, 1e-9)
        assertEquals(0.01, withSize(d, 0.0001, 0.01, 0.01, 100.0).lots, 1e-9)
        assertEquals(1.5, withSize(d.copy(mode = "percent"), 1.5, 0.01, 0.01, 100.0).riskPct, 1e-9)
    }

    @Test
    fun aSlowFirstSnapshotIsSaidPlainly() {
        val (title, line) = plainWarning("initial snapshot failed: timeout")!!
        assertEquals("Broker connection", title)
        assertFalse("snapshot" in line || "timeout" in line)
        assertEquals("Account warning" to "Stop rejected", plainWarning("Stop rejected"))
        // Engine detail is not pushed.
        assertEquals(null, plainWarning("session resync took 3 tries"))
        assertEquals("Broker connection", plainWarning("Could not reach your broker account for a minute. It keeps trying in the background.")!!.first)
    }
}
