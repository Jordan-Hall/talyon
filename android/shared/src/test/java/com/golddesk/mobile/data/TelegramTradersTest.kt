package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class TelegramTradersTest {
    private val deskalpha = -1001000000001L
    private val other = -1001234567890L
    private val known = listOf("personal", "vip", "premium", "numbered", "deskalpha", "teal")

    private fun settings(vararg channels: String): JsonObject =
        Json.parseToJsonElement("""{"risk_pct":1,"auto_cull":{"on":false},"signal_channels":[${channels.joinToString(",")}]}""").jsonObject

    private fun deskalphaChannel(mode: String, sources: String? = null) =
        """{"id":$deskalpha,"name":"SIGNAL FORUM","mode":"$mode","zone_entry":"middle","follow_management":false,"exit":{"broker_target":2,"lock_at_first_pips":0},"future_key":{"kept":true}""" +
            (sources?.let { ""","sources":$it""" } ?: "") + "}"

    // --- Reading ----------------------------------------------------------

    @Test
    fun theGeneratedFileReadsWithItsMissingAndOddValues() {
        val file = listOf("../../config/telegram_traders.json", "../config/telegram_traders.json", "config/telegram_traders.json").map(::File).firstOrNull { it.exists() }
        if (file != null) {
            val bundled = TelegramTraderList.parse(file.readText(Charsets.UTF_8))
            assertTrue("open-source config ships with zero pre-configured traders", bundled.traders.isEmpty())
        }
        val list = TelegramTraderList.parse(SAMPLE)
        assertTrue(list.traders.isNotEmpty())
        val first = list.traders.first { it.source == "premium" }
        assertEquals(deskalpha, first.channelId)
        assertEquals("middle", first.baseline.entry)
    }

    @Test
    fun aServedListReadsWithNullsAndKeysItDoesNotKnow() {
        val list = TelegramTraderList.parse(SAMPLE)
        assertEquals(2, list.traders.size)
        val gs = list.traders[1]
        assertNull(gs.source)
        assertNull(gs.profitFactor)
        assertEquals("not a forecast", list.note)
    }

    @Test
    fun theScreenHidesArchivedAndPutsTheBestVerdictFirst() {
        val rows = listOf(
            TelegramTrader(1, name = "a", verdict = "skip", sumR = 5.0),
            TelegramTrader(2, name = "b", verdict = "watch", sumR = -1.0),
            TelegramTrader(3, name = "c", verdict = "follow", sumR = 1.0, archived = true),
            TelegramTrader(4, name = "d", verdict = "watch", sumR = 3.0),
        )
        assertEquals(listOf("d", "b", "a"), rows.forScreen(false).map { it.name })
        assertEquals(listOf("d", "b", "a", "c"), rows.forScreen(true).map { it.name })
    }

    // --- Words ------------------------------------------------------------

    @Test
    fun numbersReadWithARealMinusAndNoSignOnZero() {
        assertEquals("+13.2R", TraderWords.r(13.17))
        assertEquals("−1.7R", TraderWords.r(-1.73))
        assertEquals("0.0R", TraderWords.r(-0.0))
        assertEquals("+3.1R · +10.1R", TraderWords.halves(3.06, 10.11))
        assertEquals("0.00", TraderWords.profitFactor(-0.0))
        assertEquals("no losing trades", TraderWords.profitFactor(null))
        assertEquals("41% won", TraderWords.winPct(40.91))
    }

    @Test
    fun settingsReadInPlainWords() {
        assertEquals(
            "Limit at the middle of the zone, stop to breakeven at TP1, out at TP2; the trader's replies ignored",
            TraderWords.setting(TraderSetting("middle", "be_tp1_tp2", false)),
        )
        assertEquals(
            "Limit at the far edge of the zone, stop to breakeven at TP1, out at the last target; the trader's replies followed",
            TraderWords.setting(TraderSetting("far", "be_tp1_last", true)),
        )
        assertTrue(TraderWords.setting(TraderSetting("edge", "half_tp1_be_tp3")).startsWith("Limit at the near edge of the zone, half off at TP1"))
        val best = TraderSetting("far", "be_tp1_last", firstHalfR = 16.43, secondHalfR = -2.08, secondHalfTrades = 36)
        assertEquals("first half +16.4R (it chose this setting); second half −2.1R over 36 trades (the honest test)", TraderWords.bestResult(best))
    }

    @Test
    fun thePeriodAndTheNoteNameTheDates() {
        // 1791523405 = 9 Oct 2026, 1794350485 = 10 Nov 2026 (UTC).
        assertEquals("9 Oct – 10 Nov", TraderWords.period(1791523405, 1794350485, thisYear = 2026))
        assertEquals("9 Oct 2026 – 10 Nov 2026", TraderWords.period(1791523405, 1794350485, thisYear = 2027))
        val t = TelegramTrader(deskalpha, from = 1791523405, to = 1794350485)
        assertTrue(TraderWords.note(t).contains("broker's ticks"))
        assertTrue(TraderWords.note(t).contains("not a forecast"))
    }

    @Test
    fun theSkipWarningCarriesItsNumbers() {
        val premium = TelegramTraderList.parse(SAMPLE).traders[0].copy(verdict = "skip")
        val w = TraderWords.skipWarning(premium)
        assertTrue(w, w.contains("−7.9R over 143 trades"))
        assertTrue(w, w.contains("profit factor 0.89"))
        assertTrue(w, w.contains("−24.7R in the second half"))
    }

    // --- Who a channel follows ---------------------------------------------

    @Test
    fun theStateIsReadFromTheChannelsOwnObject() {
        val s = settings(deskalphaChannel("auto", """["Personal","vip"]"""), """{"id":$other,"name":"Gold calls","mode":"off"}""")
        val b = TraderFollow.state(s, deskalpha)
        assertTrue(b.follows("personal"))
        assertTrue(b.follows("VIP"))
        assertFalse(b.follows("premium"))
        assertFalse(TraderFollow.state(s, other).follows(null))
        assertFalse(TraderFollow.state(s, 42).present)
        // Empty, or no key at all, follows every trader while the channel is on.
        assertTrue(TraderFollow.state(settings(deskalphaChannel("notify")), deskalpha).follows("premium"))
        assertFalse(TraderFollow.state(settings(deskalphaChannel("off")), deskalpha).follows("personal"))
    }

    @Test
    fun followingOnAChannelThatFollowsEveryoneChangesNothing() {
        // Writing [vip] here would silently drop every other trader.
        val all = ChannelFollow(true, "auto")
        assertEquals(FollowPlan.Unchanged, TraderFollow.plan(all, "vip", true, known))
    }

    @Test
    fun unfollowingOneTraderOfEveryoneKeepsAllTheOthers() {
        val plan = TraderFollow.plan(ChannelFollow(true, "notify"), "premium", false, known + "Personal")
        assertEquals(FollowPlan.Sources(listOf("personal", "vip", "numbered", "deskalpha", "teal")), plan)
    }

    @Test
    fun followingAddsToANarrowedListAndUnfollowingTakesOut() {
        val narrowed = ChannelFollow(true, "auto", listOf("personal"))
        assertEquals(FollowPlan.Sources(listOf("personal", "vip")), TraderFollow.plan(narrowed, "vip", true, known))
        val two = ChannelFollow(true, "auto", listOf("personal", "vip"))
        assertEquals(FollowPlan.Sources(listOf("personal")), TraderFollow.plan(two, "VIP", false, known))
        assertEquals(FollowPlan.Unchanged, TraderFollow.plan(two, "premium", false, known))
    }

    @Test
    fun theLastFollowedTraderTurnsTheChannelOffAndNeverWritesAnEmptyList() {
        assertEquals(FollowPlan.TurnOff, TraderFollow.plan(ChannelFollow(true, "auto", listOf("personal")), "personal", false, known))
        // A channel where only one trader is known and everyone is followed.
        assertEquals(FollowPlan.TurnOff, TraderFollow.plan(ChannelFollow(true, "auto"), "vip", false, listOf("vip")))
    }

    @Test
    fun aChannelThatIsOffFollowsThisTraderAloneAndAsksForTheMode() {
        assertEquals(FollowPlan.ChooseMode(listOf("vip")), TraderFollow.plan(ChannelFollow(true, "off"), "vip", true, known))
        // Off keeps its old list, but follows nobody: the old list does not come back.
        assertEquals(FollowPlan.ChooseMode(listOf("vip")), TraderFollow.plan(ChannelFollow(true, "off", listOf("personal")), "vip", true, known))
    }

    @Test
    fun aSingleTraderChannelIsItsMode() {
        assertEquals(FollowPlan.ChooseMode(null), TraderFollow.plan(ChannelFollow(true, "off"), null, true, emptyList()))
        assertEquals(FollowPlan.TurnOff, TraderFollow.plan(ChannelFollow(true, "notify"), null, false, emptyList()))
        assertEquals(FollowPlan.Unchanged, TraderFollow.plan(ChannelFollow(true, "auto"), null, true, emptyList()))
        assertEquals(FollowPlan.NotOnEngine, TraderFollow.plan(ChannelFollow.ABSENT, null, true, emptyList()))
    }

    @Test
    fun anEngineThatDroppedTheListIsCaught() {
        assertTrue(TraderFollow.kept(ChannelFollow(true, "off", listOf("Personal")), listOf("personal")))
        assertFalse(TraderFollow.kept(ChannelFollow(true, "off"), listOf("personal")))
    }

    // --- Writing keeps everything else ----------------------------------------

    @Test
    fun writingTheListChangesOnlyThatKey() {
        val before = settings(deskalphaChannel("auto"), """{"id":$other,"name":"Gold calls","mode":"notify","sources":["x"],"odd":[1,2]}""")
        val after = SettingsJson.channelFollow(before, deskalpha, sources = listOf("personal", "vip"))
        val b = SettingsJson.channels(after).first { SettingsJson.idOf(it) == deskalpha }
        assertEquals(listOf("personal", "vip"), b["sources"]!!.jsonArray.map { it.jsonPrimitive.content })
        assertEquals("auto", b["mode"]!!.jsonPrimitive.content)
        // Every other key on the channel, the other channel and the document as they came.
        val keysBefore = SettingsJson.channels(before).first { SettingsJson.idOf(it) == deskalpha }
        assertEquals(keysBefore - "sources", b - "sources")
        assertEquals(SettingsJson.channels(before)[1], SettingsJson.channels(after)[1])
        assertEquals(before - "signal_channels", after - "signal_channels")
        val mode = SettingsJson.channelFollow(after, deskalpha, mode = "off")
        assertEquals("off", SettingsJson.channels(mode)[0]["mode"]!!.jsonPrimitive.content)
        assertEquals(b["sources"], SettingsJson.channels(mode)[0]["sources"])
    }

    @Test(expected = IllegalArgumentException::class)
    fun anEmptyListIsNeverWritten() {
        SettingsJson.channelFollow(settings(deskalphaChannel("auto")), deskalpha, sources = emptyList())
    }

    @Test
    fun aBrandSetupNeverChangesWhoTheChannelFollows() {
        val before = settings(deskalphaChannel("auto", """["personal"]"""))
        val setup = Json.parseToJsonElement("""{"sources":["personal","vip","premium"],"mode":"auto","range_layers":1}""").jsonObject
        val after = SettingsJson.applySetup(before, deskalpha, setup)
        val c = SettingsJson.channels(after)[0]
        assertEquals(listOf("personal"), c["sources"]!!.jsonArray.map { it.jsonPrimitive.content })
        assertEquals("1", c["range_layers"]!!.jsonPrimitive.content)
        assertFalse(SetupAdoption.strip(setup).containsKey("sources"))
    }

    @Test
    fun theChannelModelCarriesTheNewFields() {
        val c = Json { ignoreUnknownKeys = true }.decodeFromString(SignalChannel.serializer(), deskalphaChannel("notify", """["personal","vip"]"""))
        assertEquals(listOf("personal", "vip"), c.sources)
        assertEquals("middle", c.zoneEntry)
        assertFalse(c.followManagement)
        // A channel with neither goes back out without them, as it came.
        val plain = Json { encodeDefaults = true }.encodeToJsonElement(SignalChannel.serializer(), SignalChannel(id = 1, name = "x")).jsonObject
        assertFalse(plain.containsKey("sources"))
        assertFalse(plain.containsKey("zone_entry"))
    }

    private companion object {
        val SAMPLE = """
            {"generated_by":"gd-config-fit --traders","traders":[
              {"archived":false,"avg_r":-0.05,"baseline":{"entry":"middle","exit":"be_tp1_tp2","follow_management":false},
               "best":{"chosen_on":"first_half","entry":"far","exit":"be_tp1_last","first_half_r":23.77,"follow_management":false,
                       "profit_factor":0.99,"second_half_r":-24.74,"second_half_trades":53,"sum_r":-0.96,"trades":112},
               "channel":"SIGNAL FORUM","channel_id":-1001000000001,"filled":143,"first_half_r":7.8,"from":1791523405,
               "max_drawdown_r":15.87,"name":"DeskAlpha · Premium","profit_factor":0.89,"second_half_r":-15.65,"signals":225,
               "source":"premium","sum_r":-7.85,"to":1794350485,"verdict":"skip","win_pct":30.0,"new_metric":1},
              {"archived":false,"channel":"Gold calls","channel_id":-1001112223334,"name":"Gold calls","source":null,
               "profit_factor":null,"verdict":"skip","filled":5}
            ],"note":"not a forecast"}
        """.trimIndent()
    }

    @Test fun aDeskAlphaTraderFollowsTheTopicRowThatReadsOnlyThem() {
        val group = -1001000000001L
        val onyxTopic = -1_000_061_000_000_001L
        assertEquals(group, TraderFollow.groupOf(onyxTopic))
        assertEquals(group, TraderFollow.groupOf(group))
        val onyx = TelegramTrader(channelId = group, channel = "SIGNAL FORUM", source = "personal", name = "DeskAlpha · ONYX")
        val follows = mapOf(onyxTopic to ChannelFollow(true, "off", listOf("personal")))
        val mapped = TraderFollow.onTopic(onyx, follows)
        assertEquals(onyxTopic, mapped.channelId)
        assertNull(mapped.source)
        assertEquals("personal", mapped.effectiveSource)
        assertEquals(FollowPlan.ChooseMode(null), TraderFollow.plan(follows.getValue(onyxTopic), mapped.source, true, emptyList()))
        // No topic row for this tag: left on the group as listed.
        assertEquals(onyx, TraderFollow.onTopic(onyx.copy(), mapOf(onyxTopic to ChannelFollow(true, "off", listOf("vip")))))
    }

    @Test fun liveProfileStatsOverrideGenericBaselineForDisplayAndSorting() {
        val sierra = TelegramTrader(
            channelId = deskalpha,
            name = "DeskAlpha · SIERRA",
            source = "numbered",
            filled = 192,
            sumR = -8.7,
            profitFactor = 0.91,
            winPct = 28.13,
            firstHalfR = -3.14,
            secondHalfR = -5.55,
            verdict = "follow",
            profile = TraderProfileStats(
                filled = 205,
                sumR = 17.51,
                avgR = 0.09,
                profitFactor = 1.43,
                winPct = 71.2,
                maxDrawdownR = 6.2,
                firstHalfR = 5.04,
                secondHalfR = 12.47,
            ),
        )
        assertEquals(17.51, sierra.displaySumR, 1e-6)
        assertEquals(1.43, sierra.displayProfitFactor!!, 1e-6)
        assertEquals(71.2, sierra.displayWinPct, 1e-6)
        assertEquals(205, sierra.displayFilled)
        assertEquals(5.04, sierra.displayFirstHalfR, 1e-6)
        assertEquals(12.47, sierra.displaySecondHalfR, 1e-6)
    }

    @Test
    fun notOnPhoneSaysWhereToSwitchItOn() {
        val words = TraderWords.notOnPhone("ONYX — SIGNAL FORUM")
        assertTrue(words.startsWith("Not added to this phone yet. Turn on to add ONYX — SIGNAL FORUM"))
        assertTrue("Ask me or Auto" in words)
        assertTrue("Channels in the CRM" in words)
    }
}
