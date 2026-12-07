package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SourceRulesTest {
    private val deskalpha = -1001000000001L
    private val other = -1001234567890L

    /** The six traders' rules exactly as the engine's config carries them. */
    private val defaults: JsonObject = Json.parseToJsonElement(
        """
        {
          "deskalpha":   {"layer_only_when_told": true, "breakeven": {"at_tp1": true, "at_pips": 60.0}, "follow_management": true, "cool_off": {"losses": 2, "hours": 3.0}},
          "numbered": {"layers": {"count": 4, "spacing_pips": 10.0}, "breakeven": {"at_tp1": true}, "exit": {"partials": [{"target": 1, "close_pct": 50.0}], "runner": "last_target"}},
          "personal": {"zone_entry": "middle", "breakeven": {"at_tp1": true}, "exit": {"partials": [{"target": 1, "close_pct": 50.0}], "runner": "ladder"}},
          "premium":  {"zone_entry": "split", "max_stop_pips": 120.0, "breakeven": {"at_tp1": true}, "exit": {"partials": [{"target": 1, "close_pct": 50.0}], "runner": "last_target"}},
          "teal":     {"zone_entry": "split", "exit": {"partials": [{"target": 1, "close_pct": 33.0}, {"target": 2, "close_pct": 33.0}], "runner": "ladder"}, "follow_management": true, "pending_ttl_minutes": 1440},
          "vip":      {"breakeven": {"at_tp1": true}, "exit": {"partials": [{"target": 1, "close_pct": 50.0}], "runner": "last_target"}}
        }
        """.trimIndent(),
    ).jsonObject

    private fun rules(source: String): SourceRules = SourceRules.read(defaults[source])!!

    private fun settings(rules: String? = null): JsonObject = Json.parseToJsonElement(
        """{"risk_pct":1,"signal_channels":[""" +
            """{"id":$deskalpha,"name":"SIGNAL FORUM","mode":"auto","sources":["personal"],"future_key":{"kept":true}""" +
            (rules?.let { ""","source_rules":$it""" } ?: "") + "}," +
            """{"id":$other,"name":"Gold calls","mode":"notify","source_rules":{"x":{"max_stop_pips":50}}}]}""",
    ).jsonObject

    private fun channel(s: JsonObject, id: Long): JsonObject = SettingsJson.channels(s).first { SettingsJson.idOf(it) == id }

    // --- Reading and writing the model ---------------------------------------

    @Test
    fun theSixTradersReadWithEveryField() {
        val b = rules("deskalpha")
        assertEquals(true, b.layerOnlyWhenTold)
        assertEquals(SourceBreakeven(atTp1 = true, atPips = 60.0), b.breakeven)
        assertEquals(SourceCoolOff(2, 3.0), b.coolOff)
        assertNull(b.zoneEntry)
        val n = rules("numbered")
        assertEquals(SourceLayers(4, 10.0), n.layers)
        assertEquals(SourceExit(listOf(SourcePartial(1, 50.0)), "last_target"), n.exit)
        val t = rules("teal")
        assertEquals(1440, t.pendingTtlMinutes)
        assertEquals(listOf(SourcePartial(1, 33.0), SourcePartial(2, 33.0)), t.exit!!.partials)
        assertEquals(120.0, rules("premium").maxStopPips!!, 0.0)
    }

    @Test
    fun eachTradersRulesGoBackOutAsTheyCame() {
        for ((source, raw) in defaults) {
            val back = SourceRules.encode(rules(source))
            // Only the fields set, and the same values: 60 and 60.0 are one number.
            assertEquals(source, raw.jsonObject.keys, back.keys)
            assertTrue(source, SetupAdoption.holds(back, raw) && SetupAdoption.holds(raw, back))
            assertEquals(source, rules(source), SourceRules.read(back))
        }
    }

    @Test
    fun keysItDoesNotKnowAreReadPastAndBadOnesReadAsNothing() {
        val r = SourceRules.read(Json.parseToJsonElement("""{"max_stop_pips":80,"new_rule":{"a":1},"exit":{"runner":"trail","later":true}}"""))
        assertEquals(SourceRules(maxStopPips = 80.0, exit = SourceExit(runner = "trail")), r)
        assertNull(SourceRules.read(Json.parseToJsonElement("""{"layers":"four"}""")))
        assertNull(SourceRules.read(null))
        assertTrue(SourceRules().isEmpty)
        assertTrue(SourceRules.encode(SourceRules()).isEmpty())
    }

    @Test
    fun writingOverKeepsUnknownKeysAndDropsAClearedField() {
        val old = Json.parseToJsonElement(
            """{"max_stop_pips":120,"zone_entry":"split","new_rule":7,"breakeven":{"at_tp1":true,"at_pips":60,"lock_pips":2}}""",
        ).jsonObject
        val out = SourceRules.writeOver(old, SourceRules(zoneEntry = "far", breakeven = SourceBreakeven(atTp1 = true)))!!
        assertEquals("far", out["zone_entry"]!!.jsonPrimitive.content)
        // Set back to the channel's: gone, not kept from before.
        assertFalse(out.containsKey("max_stop_pips"))
        assertFalse(out["breakeven"]!!.jsonObject.containsKey("at_pips"))
        // What this app does not model stays, on the object and inside its objects.
        assertEquals("7", out["new_rule"]!!.jsonPrimitive.content)
        assertEquals("2", out["breakeven"]!!.jsonObject["lock_pips"]!!.jsonPrimitive.content)
        assertNull(SourceRules.writeOver(null, SourceRules()))
        assertEquals(setOf("new_rule"), SourceRules.writeOver(old, SourceRules())!!.keys)
    }

    // --- The settings document -------------------------------------------------

    @Test
    fun savingOneTradersRulesChangesOnlyThatTrader() {
        val before = settings("""{"vip":{"breakeven":{"at_tp1":true}},"Personal":{"zone_entry":"middle","odd":1}}""")
        val mine = SourceRules.writeOver(SourceRules.rawFor(before, deskalpha, "personal"), rules("premium"))
        val after = SettingsJson.channelSourceRules(before, deskalpha, "personal", mine)
        val all = channel(after, deskalpha)["source_rules"]!!.jsonObject
        // The tag keeps the spelling it had: never both "Personal" and "personal".
        assertEquals(setOf("vip", "Personal"), all.keys)
        assertEquals("split", all["Personal"]!!.jsonObject["zone_entry"]!!.jsonPrimitive.content)
        assertEquals("1", all["Personal"]!!.jsonObject["odd"]!!.jsonPrimitive.content)
        assertEquals(channel(before, deskalpha)["source_rules"]!!.jsonObject["vip"], all["vip"])
        // Every other key on the channel, the other channel and the document as they came.
        assertEquals(channel(before, deskalpha) - "source_rules", channel(after, deskalpha) - "source_rules")
        assertEquals(channel(before, other), channel(after, other))
        assertEquals(before - "signal_channels", after - "signal_channels")
        assertEquals(rules("premium"), SourceRules.read(SourceRules.rawFor(after, deskalpha, "PERSONAL")))
    }

    @Test
    fun aFirstTradersRulesAddTheKeyAndTheLastOneTakesItOff() {
        val before = settings()
        assertNull(channel(before, deskalpha)["source_rules"])
        val added = SettingsJson.channelSourceRules(before, deskalpha, "vip", SourceRules.encode(rules("vip")))
        assertEquals(setOf("vip"), channel(added, deskalpha)["source_rules"]!!.jsonObject.keys)
        val removed = SettingsJson.channelSourceRules(added, deskalpha, "VIP", null)
        assertFalse(channel(removed, deskalpha).containsKey("source_rules"))
        assertEquals(channel(before, deskalpha), channel(removed, deskalpha))
        // Taking one off of two keeps the other.
        val two = SettingsJson.channelSourceRules(added, deskalpha, "teal", SourceRules.encode(rules("teal")))
        val one = SettingsJson.channelSourceRules(two, deskalpha, "vip", null)
        assertEquals(setOf("teal"), channel(one, deskalpha)["source_rules"]!!.jsonObject.keys)
        // A channel that is not there: nothing changes.
        assertEquals(before, SettingsJson.channelSourceRules(before, 42, "vip", SourceRules.encode(rules("vip"))))
    }

    @Test
    fun theFollowStateCarriesEachTradersRules() {
        val s = settings(defaults.toString())
        val state = TraderFollow.state(s, deskalpha)
        assertEquals(rules("teal"), state.rulesFor("TEAL"))
        assertNull(state.rulesFor("nobody"))
        assertNull(state.rulesFor(null))
        assertNull(TraderFollow.state(settings(), deskalpha).rulesFor("vip"))
    }

    @Test
    fun aBrandSetupNeverChangesATradersRules() {
        val before = settings("""{"vip":{"max_stop_pips":80}}""")
        val setup = Json.parseToJsonElement("""{"source_rules":{"vip":{"max_stop_pips":300}},"range_layers":1}""").jsonObject
        val after = SettingsJson.applySetup(before, deskalpha, setup)
        assertEquals(channel(before, deskalpha)["source_rules"], channel(after, deskalpha)["source_rules"])
        assertEquals("1", channel(after, deskalpha)["range_layers"]!!.jsonPrimitive.content)
        assertFalse(SetupAdoption.strip(setup).containsKey("source_rules"))
    }

    @Test
    fun theChannelModelKeepsTheRulesAndLeavesThemOutWhenThereAreNone() {
        val json = Json { ignoreUnknownKeys = true; encodeDefaults = true; explicitNulls = false }
        val c = json.decodeFromJsonElement(SignalChannel.serializer(), channel(settings(defaults.toString()), deskalpha))
        assertEquals(defaults, c.sourceRules)
        assertEquals(defaults, json.encodeToJsonElement(SignalChannel.serializer(), c).jsonObject["source_rules"])
        val plain = json.encodeToJsonElement(SignalChannel.serializer(), SignalChannel(id = 1, name = "x")).jsonObject
        assertFalse(plain.containsKey("source_rules"))
    }

    // --- Words ---------------------------------------------------------------

    @Test
    fun eachTradersRulesReadInPlainWords() {
        assertEquals(
            "One entry; a second only when he says to layer · Breakeven at TP1 or +60 pips · Follows his updates · Steps away 3 h after 2 losses in a row",
            SourceRuleWords.summary(rules("deskalpha")),
        )
        assertEquals(
            "4 layers, 10 pips apart · Breakeven at TP1 · Half off at TP1, the rest rides to the last target",
            SourceRuleWords.summary(rules("numbered")),
        )
        assertEquals(
            "Limit at the middle of the zone · Breakeven at TP1 · Half off at TP1, the rest rides to the last target, the stop stepping up behind each target",
            SourceRuleWords.summary(rules("personal")),
        )
        assertEquals(
            "Two limits, one at each edge of the zone · Stop 120 pips at most · Breakeven at TP1 · Half off at TP1, the rest rides to the last target",
            SourceRuleWords.summary(rules("premium")),
        )
        assertEquals(
            "Two limits, one at each edge of the zone · 33% off at TP1, 33% at TP2, the rest rides to the last target, the stop stepping up behind each target · Follows his updates · An unfilled limit waits 24 h",
            SourceRuleWords.summary(rules("teal")),
        )
        assertEquals(
            "Breakeven at TP1 · Half off at TP1, the rest rides to the last target",
            SourceRuleWords.summary(rules("vip")),
        )
    }

    @Test
    fun noRulesUseTheChannelsAndTheOddCasesStillRead() {
        assertEquals("Uses the channel's trading rules", SourceRuleWords.summary(null))
        assertEquals("Uses the channel's trading rules", SourceRuleWords.summary(SourceRules()))
        assertEquals(
            "One entry · Breakeven at +25 pips · The trade has no target: the stop steps up behind each target, then trails 30 pips behind · Ignores his updates · Steps away 1.5 h after a loss · An unfilled limit waits 90 min",
            SourceRuleWords.summary(
                SourceRules(
                    layers = SourceLayers(1), breakeven = SourceBreakeven(atPips = 25.0), exit = SourceExit(runner = "trail", trailPips = 30.0),
                    followManagement = false, coolOff = SourceCoolOff(1, 1.5), pendingTtlMinutes = 90,
                ),
            ),
        )
        assertEquals(
            "Half off at TP1, the rest by the channel's take-profit plan",
            SourceRuleWords.summary(SourceRules(exit = SourceExit(listOf(SourcePartial(1, 50.0))))),
        )
        assertEquals("4 layers, the channel's spacing", SourceRuleWords.summary(SourceRules(layers = SourceLayers(4))))
    }

    // --- The editor's form -------------------------------------------------

    @Test
    fun anUntouchedFormGivesBackTheSameRules() {
        for (source in defaults.keys) {
            val r = rules(source)
            assertEquals(source, r, SourceRulesForm.from(r).toRules(r))
            assertNull(source, SourceRulesForm.from(r).problem(r))
        }
        assertTrue(SourceRulesForm().toRules(null).isEmpty)
    }

    @Test
    fun theFormKeepsWhatItDoesNotShow() {
        val teal = rules("teal")
        val r = SourceRulesForm.from(teal).copy(tp1ClosePct = 40.0).toRules(teal)
        assertEquals(listOf(SourcePartial(1, 40.0), SourcePartial(2, 33.0)), r.exit!!.partials)
        assertEquals(1440, r.pendingTtlMinutes)
        // TP1 to none: the TP2 share stays.
        val none = SourceRulesForm.from(teal).copy(tp1ClosePct = 0.0).toRules(teal)
        assertEquals(listOf(SourcePartial(2, 33.0)), none.exit!!.partials)
        // The trail distance stays while the runner trails, and goes with it.
        val trail = SourceRules(exit = SourceExit(runner = "trail", trailPips = 30.0))
        assertEquals(30.0, SourceRulesForm.from(trail).toRules(trail).exit!!.trailPips!!, 0.0)
        assertNull(SourceRulesForm.from(trail).copy(runner = "ladder").toRules(trail).exit!!.trailPips)
    }

    @Test
    fun theFormBuildsEachRuleAndLeavesUntouchedSwitchesToTheChannel() {
        val r = SourceRulesForm(
            entry = "far", layerCount = 3, layerSpacingPips = 15.0, maxStopPips = 90.0, breakevenAtTp1 = true,
            tp1ClosePct = 50.0, runner = "ladder", coolOffLosses = 2, coolOffHours = 4.0,
        ).toRules(null)
        assertEquals(
            SourceRules(
                zoneEntry = "far", layers = SourceLayers(3, 15.0), maxStopPips = 90.0, breakeven = SourceBreakeven(atTp1 = true),
                exit = SourceExit(listOf(SourcePartial(1, 50.0)), "ladder"), coolOff = SourceCoolOff(2, 4.0),
            ),
            r,
        )
        // Switches never touched write nothing, so the channel's own setting holds.
        val back = SourceRules.encode(r)
        assertFalse(back.containsKey("follow_management"))
        assertFalse(back.containsKey("layer_only_when_told"))
        assertEquals(1, back["exit"]!!.jsonObject["partials"]!!.jsonArray.size)
        // Turned off on purpose, it is written as off.
        assertEquals(false, SourceRulesForm(followUpdates = false).toRules(null).followManagement)
        // Everything back on the channel's: nothing left.
        val cleared = SourceRulesForm.from(rules("premium")).copy(entry = null, maxStopPips = 0.0, breakevenAtTp1 = null, tp1ClosePct = 0.0, runner = null)
        assertTrue(cleared.toRules(rules("premium")).isEmpty)
    }

    @Test
    fun theFormSaysWhatTheEngineWouldRefuse() {
        assertNotNull(SourceRulesForm(layerCount = 21).problem(null))
        assertNotNull(SourceRulesForm(layerSpacingPips = -1.0, layerCount = 2).problem(null))
        assertNotNull(SourceRulesForm(tp1ClosePct = 101.0).problem(null))
        assertNotNull(SourceRulesForm(coolOffLosses = 2, coolOffHours = 0.0).problem(null))
        assertNotNull(SourceRulesForm(coolOffLosses = 2, coolOffHours = 169.0).problem(null))
        assertNotNull(SourceRulesForm(maxStopPips = Double.NaN).problem(null))
        // 80% at TP1 over the 33% at TP2 is more than the whole trade.
        val teal = rules("teal")
        assertEquals("The partials close 113% in all; at most 100%", SourceRulesForm.from(teal).copy(tp1ClosePct = 80.0).problem(teal))
        assertNull(SourceRulesForm(coolOffLosses = 2, coolOffHours = 168.0).problem(null))
        assertNotNull(SourceRulesForm(sessionStartHour = 8, sessionEndHour = -1).problem(null))
        assertNotNull(SourceRulesForm(sessionStartHour = 8, sessionEndHour = 8).problem(null))
        assertNotNull(SourceRulesForm(maxTradesPerDay = 101).problem(null))
    }

    @Test
    fun sessionDailyCapAndCloseWorstFirstRoundTripAndReadInPlainWords() {
        val raw = Json.parseToJsonElement(
            """{"layers":{"count":5,"spacing_pips":10.0},"breakeven":{"at_tp1":true},"follow_management":true,"session":{"start_hour":8,"end_hour":17},"max_trades_per_day":10,"close_worst_first":true,"exit":{"partials":[{"target":1,"close_pct":50.0}],"runner":"ladder"}}""",
        ).jsonObject
        val r = SourceRules.read(raw)!!
        assertEquals(SourceActiveHours(8, 17), r.session)
        assertEquals(10, r.maxTradesPerDay)
        assertEquals(true, r.closeWorstFirst)
        assertEquals(r, SourceRulesForm.from(r).toRules(r))
        assertNull(SourceRulesForm.from(r).problem(r))
        val text = SourceRuleWords.summary(r)
        assertTrue(text, "Active 08:00–17:00 UK" in text)
        assertTrue(text, "At most 10 trades/day" in text)
        assertTrue(text, "Closes worst entries first" in text)
        assertEquals("Active 07:00–04:00 UK", SourceRuleWords.session(SourceActiveHours(7, 4)))
    }
}
