package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Triggers, confirmations and exits in R: they survive every save, and the builder checks the engine's limits. */
class StrategyPlanTest {
    /** The engine client's own settings (CoreClient.json). */
    private val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true; explicitNulls = false }

    /** A strategy as gd-core writes it, with every new field set. */
    private val full = """
        {"id":"s1a2b3c4d5e6","name":"Breakout · Gold H1","enabled":true,"symbols":["XAUUSD"],"timeframe":"H1",
         "entry":{"kind":"research","model":{"setup":"donchian_breakout","lookback":20,"fast":12,"slow":48,"atr_period":14,
           "range_max_efficiency":0.3,"min_gap_atr":0.15,"session_start_utc":420,"session_range_minutes":60,
           "higher_timeframe_trend":false,"higher_timeframe_factor":4}},
         "with_bias_only":false,"risk_pct":0.5,"stop":{"mode":"atr","multiple":1.5},"tp_r":2.0,
         "session":{"start_minute":420,"end_minute":1200,"days":[true,true,true,true,true,false,false]},
         "max_positions":1,"cooldown_bars":3,"daily_loss_stop":0.0,
         "evidence":{"halves":[1.5,-0.2],"trades":40},"exit_h1_against":null,"alert":true,
         "exits":{"breakeven_r":1.0,"lock_r":0.05,"trail_after_r":1.5,"trail_atr":1.0,"target_at_level":true,
           "level_min_r":0.5,"level_buffer_atr":0.1,
           "pyramid":{"step_r":1.0,"max_adds":2,"require_protected":true,"lot_rule":{"rule":"same"}}},
         "confirmations":[
           {"kind":"ema_trend","fast":20,"slow":50,"timeframe":"H4"},
           {"kind":"rsi","period":14,"min":50.0,"max":80.0,"mirror":true},
           {"kind":"atr_band","period":14,"min_pips":10.0,"max_pips":0.0},
           {"kind":"htf_bias","timeframe":"D1"},
           {"kind":"near_level","levels":"period_levels","max_atr":0.5},
           {"kind":"away_from_level","max_atr":1.0},
           {"kind":"candle","pattern":"pin_bar"}],
         "also":[{"kind":"structure_break","kinds":["bos"]},{"kind":"level_bounce","min_touches":3}],
         "combine":"any","within_bars":4}
    """.trimIndent()

    /** One saved before any of the new fields existed, by an engine that still wrote silence_posts. */
    private val old = """
        {"id":"s0ld0ld0ld01","name":"Pullback · Gold M15","enabled":false,"symbols":["XAUUSD"],"timeframe":"M15",
         "entry":{"kind":"research","model":{"setup":"trend_pullback","fast":12,"slow":48,"higher_timeframe_trend":false,"higher_timeframe_factor":4}},
         "with_bias_only":false,"risk_pct":0.5,"stop":{"mode":"last_swing","pad_atr":0.25},"tp_r":2.0,
         "session":{"start_minute":0,"end_minute":0,"days":[true,true,true,true,true,false,false]},
         "max_positions":1,"cooldown_bars":3,"daily_loss_stop":0.0,"evidence":null,"exit_h1_against":null,
         "silence_posts":"strategy","alert":false}
    """.trimIndent()

    private val newKeys = setOf("exits", "confirmations", "also", "combine", "within_bars")

    private fun strategy(text: String) = json.decodeFromString(Strategy.serializer(), text)
    private fun encode(s: Strategy) = json.encodeToString(Strategy.serializer(), s)
    private fun raw(text: String): JsonObject = json.parseToJsonElement(text).jsonObject

    @Test fun everyNewFieldSurvivesLoadEditSave() {
        val s = strategy(full)
        val d = StrategyBuilder.fromStrategy(s)
        assertNotNull("a strategy with extra triggers still opens in the builder", d)
        d!!
        assertEquals(2, d.triggers.size)
        assertEquals("any", d.combine)
        assertEquals(7, d.confirmations.size)
        assertNull(StrategyBuilder.problem(d))
        val again = StrategyBuilder.toStrategy(d, s)
        assertEquals(s, again)
        val saved = raw(encode(again))
        val came = raw(full)
        for (k in newKeys + "evidence" + "alert") assertEquals(k, came[k], saved[k])
        // The app has always written its entry with every Entry field (the engine reads only its kind's);
        // what the engine runs, the model, comes back exactly.
        assertEquals((came["entry"] as JsonObject)["model"], (saved["entry"] as JsonObject)["model"])
    }

    @Test fun theDraftTravelsToTheHostAndBackWithItsPlan() {
        val s = strategy(full)
        val d = StrategyBuilder.fromStrategy(s)!!
        val back = json.decodeFromString(StrategyBuilder.Draft.serializer(), json.encodeToString(StrategyBuilder.Draft.serializer(), d))
        assertEquals(d, back)
        assertEquals(s, StrategyBuilder.toStrategy(back, s))
    }

    @Test fun anOldStrategySavesByteForByte() {
        val s = strategy(old)
        val before = encode(s)
        assertTrue("no new key appears: $before", newKeys.none { "\"$it\"" in before })
        val again = StrategyBuilder.toStrategy(StrategyBuilder.fromStrategy(s)!!, s)
        assertEquals(before, encode(again))
        // and a settings save that never opens the builder changes nothing either
        val settings = CoreSettings(strategies = listOf(s))
        val through = json.decodeFromString(CoreSettings.serializer(), json.encodeToString(CoreSettings.serializer(), settings))
        assertEquals(before, encode(through.strategies.single()))
    }

    @Test fun anOlderReactNativeDraftLeavesThePlanAsItWas() {
        val s = strategy(full)
        val sent = json.decodeFromString(StrategyBuilder.Draft.serializer(),
            """{"id":"s1a2b3c4d5e6","name":"Renamed","market":"XAUUSD","timeframe":"H1","template":"breakout","values":{"lookback":30},"stop":{"mode":"atr","multiple":2},"tpR":3,"riskPct":1}""")
        val saved = StrategyBuilder.toStrategy(sent, s)
        assertEquals("Renamed", saved.name)
        assertEquals(s.exits, saved.exits)
        assertEquals(s.confirmations, saved.confirmations)
        assertEquals(s.also, saved.also)
        assertEquals(s.combine, saved.combine)
        assertEquals(s.withinBars, saved.withinBars)
        assertEquals(s.session, saved.session)
    }

    @Test fun editsReachTheStrategyInTheEnginesShape() {
        var d = StrategyBuilder.draft("breakout", "NAS100", "M15", "Nasdaq 100")
        d = d.copy(triggers = listOf(StrategyBuilder.trigger("structure"), StrategyBuilder.trigger("trendline")), withinBars = 3,
            confirmations = listOf(StrategyPlan.example("ema_trend", "M15")),
            exits = StrategyPlan.switched(null, StrategyPlan.Exit.ADD, true))
        assertNull(StrategyBuilder.problem(d))
        val s = StrategyBuilder.toStrategy(d)
        val o = raw(encode(s))
        assertEquals(json.parseToJsonElement("""[{"kind":"structure_break","kinds":["bos","choch"]},{"kind":"trend_line_break","min_score":0.5}]"""), o["also"])
        assertFalse("all is the engine's default and is left out", "combine" in o)
        assertEquals("3", o["within_bars"].toString())
        assertEquals(raw("""{"kind":"ema_trend","fast":20,"slow":50,"timeframe":"H1"}"""), o["confirmations"]!!.let { (it as kotlinx.serialization.json.JsonArray)[0] })
        assertEquals(WithTrade(), s.exits!!.pyramid)
        // "Any of these" is written; turning the last exit off hands the trades back to the account
        val any = StrategyBuilder.toStrategy(d.copy(combine = "any", withinBars = 0, exits = StrategyPlan.switched(d.exits, StrategyPlan.Exit.ADD, false)))
        assertEquals("any", any.combine)
        assertNull(any.withinBars)
        assertNull(any.exits)
    }

    @Test fun theEnginesLimitsAreChecked() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1", "Gold")
        assertNotNull(StrategyBuilder.problem(d.copy(triggers = List(5) { StrategyBuilder.trigger("level") })))
        assertNull(StrategyBuilder.problem(d.copy(triggers = List(4) { StrategyBuilder.trigger("level") })))
        assertNotNull(StrategyBuilder.problem(d.copy(withinBars = 51)))
        assertNull(StrategyBuilder.problem(d.copy(withinBars = 50)))
        assertNotNull(StrategyBuilder.problem(d.copy(confirmations = List(11) { StrategyPlan.example("candle", "H1") })))
        assertNotNull("fast below slow", StrategyBuilder.problem(d.copy(confirmations = listOf(Confirmation("ema_trend", fast = 50, slow = 20)))))
        assertNotNull("a shorter timeframe than the strategy's", StrategyBuilder.problem(d.copy(confirmations = listOf(Confirmation("htf_bias", timeframe = "M30")))))
        assertNull(StrategyBuilder.problem(d.copy(confirmations = listOf(Confirmation("htf_bias", timeframe = "H4")))))
        assertNotNull(StrategyBuilder.problem(d.copy(confirmations = listOf(Confirmation("rsi", period = 14, min = 70.0, max = 30.0)))))
        assertNotNull(StrategyBuilder.problem(d.copy(confirmations = listOf(Confirmation("near_level", levels = "sr_levels", maxAtr = 25.0)))))
        assertNotNull("locked profit above the trigger", StrategyBuilder.problem(d.copy(exits = StrategyExits(breakevenR = 0.5, lockR = 0.6))))
        assertNotNull(StrategyBuilder.problem(d.copy(exits = StrategyExits(pyramid = WithTrade(maxAdds = 11)))))
        assertNotNull(StrategyBuilder.problem(d.copy(exits = StrategyExits(pyramid = WithTrade(lockR = 11.0)))))
        assertNull(StrategyBuilder.problem(d.copy(exits = StrategyExits(pyramid = WithTrade(lockR = 0.0)))))
        // the lock reaches the engine as lock_r, and off it is left out
        assertEquals("0.5", raw(json.encodeToString(WithTrade.serializer(), WithTrade(lockR = 0.5)))["lock_r"].toString())
        assertFalse("lock_r" in raw(json.encodeToString(WithTrade.serializer(), WithTrade())))
        // "at the next zone": always locked, and older settings read as every N R
        assertNull(StrategyBuilder.problem(d.copy(exits = StrategyExits(pyramid = WithTrade(at = WithTrade.ZONE, lockR = 0.0)))))
        assertEquals("Adds at the next zone always lock the trade at break-even or better",
            StrategyPlan.problem(StrategyExits(pyramid = WithTrade(at = WithTrade.ZONE))))
        assertNotNull(StrategyPlan.problem(StrategyExits(pyramid = WithTrade(at = "somewhere"))))
        assertFalse(json.decodeFromString(WithTrade.serializer(), """{"step_r":1.5,"max_adds":3}""").atZone)
        assertFalse("every N R is left out, as the engine writes it", "at" in raw(json.encodeToString(WithTrade.serializer(), WithTrade())))
        assertNull(StrategyPlan.problem(StrategyExits(pyramid = WithTrade(at = WithTrade.STEP))))
        assertEquals("\"zone\"", raw(json.encodeToString(WithTrade.serializer(), WithTrade(at = WithTrade.ZONE, lockR = 0.0)))["at"].toString())
        assertEquals("Add at the next zone after a reaction, up to 2, never below break-even",
            StrategyPlan.exitsLine(StrategyExits(pyramid = WithTrade(at = WithTrade.ZONE, lockR = 0.0))))
        // every add is profit-locked (owner, 22 Nov): no lock set still reads as break-even
        assertEquals("Add every 1R, up to 2, never below break-even", StrategyPlan.exitsLine(StrategyExits(pyramid = WithTrade())))
        assertNotNull(StrategyBuilder.problem(d.copy(exits = StrategyExits(trailAfterR = 1.0, trailAtr = 0.0))))
        for (k in StrategyPlan.KINDS) assertNull(k.kind, StrategyPlan.problem(StrategyPlan.example(k.kind, "M15"), "M15"))
    }

    @Test fun confirmationsReadInPlainWords() {
        assertEquals("Trend agrees (EMA 20 over 50 on H1)", StrategyPlan.label(StrategyPlan.example("ema_trend", "M15")))
        assertEquals("Momentum agrees (RSI 14 between 50 and 80, mirrored for sells)", StrategyPlan.label(StrategyPlan.example("rsi", "M15")))
        assertEquals("Bigger picture agrees (H4 bias)", StrategyPlan.label(StrategyPlan.example("htf_bias", "H1")))
        assertEquals("Room to run (no day, week or month level within 1 ATR ahead)", StrategyPlan.label(StrategyPlan.example("away_from_level", "H1")))
        assertEquals("Candle pattern (engulfing)", StrategyPlan.label(StrategyPlan.example("candle", "H1")))
        assertEquals("Candle pattern (strong close)", StrategyPlan.label(Confirmation("candle", pattern = "strong_close")))
        assertNull(StrategyPlan.problem(Confirmation("candle", pattern = "strong_close"), "H1"))
        assertEquals("The account's break-even and trailing", StrategyPlan.exitsLine(null))
        assertEquals("Break-even at 1R · Trail after 1.5R by 1 ATR",
            StrategyPlan.exitsLine(StrategyPlan.switched(StrategyPlan.switched(null, StrategyPlan.Exit.BREAKEVEN, true), StrategyPlan.Exit.TRAIL, true)))
        for (e in StrategyPlan.Exit.values()) assertFalse("${e.name} is off by default", StrategyPlan.isOn(null, e))
    }

    /**
     * Who moves a strategy's stop, as gd-core's Strategy::owns_management_under
     * decides: a stop or target set from market structure, or any exits of its
     * own, keeps the account's break-even and trailing off its trades. The
     * line must never promise the account's when they do not run, or when
     * they are switched off.
     */
    @Test fun theExitsLineSaysWhatReallyMovesTheStop() {
        val plain = Strategy(stop = StopMode("last_swing", padAtr = 0.25))
        assertTrue("a last-swing stop is not structural: the account's run it", StrategyPlan.accountRunsStops(plain, false))
        assertFalse(StrategyPlan.accountRunsStops(plain.copy(stop = StopMode.structural("structure_break")), false))
        assertFalse(StrategyPlan.accountRunsStops(plain.copy(target = TargetMode.nextLevel()), false))
        assertFalse(StrategyPlan.accountRunsStops(plain.copy(exits = StrategyExits(partials = listOf(Partial()))), false))
        assertFalse(StrategyPlan.accountRunsStops(plain.copy(entry = Entry(kind = "h1_breakout")), false))
        assertTrue("the account's picked", StrategyPlan.accountRunsStops(plain.copy(stop = StopMode.structural("structure_break"), management = Strategy.MANAGEMENT_ACCOUNT), false))
        assertTrue("used for all", StrategyPlan.accountRunsStops(plain.copy(exits = StrategyExits(breakevenR = 1.0)), true))

        assertEquals("The account's break-even and trailing", StrategyPlan.exitsLine(null, accountRuns = true, accountMoves = true))
        assertEquals(StrategyPlan.ACCOUNT_STOPS_OFF, StrategyPlan.exitsLine(null, accountRuns = true, accountMoves = false))
        assertEquals(StrategyPlan.NO_STOP_MOVES, StrategyPlan.exitsLine(null, accountRuns = false, accountMoves = true))
        assertEquals("Close 50% at 1R · no break-even or trailing",
            StrategyPlan.exitsLine(StrategyExits(partials = listOf(Partial())), accountRuns = false, accountMoves = true))
        assertEquals("Break-even at 1R", StrategyPlan.exitsLine(StrategyExits(breakevenR = 1.0), accountRuns = false, accountMoves = false))

        val settings = CoreSettings(rules = mapOf("XAUUSD" to SymbolRules(breakeven = BreakevenRule(enabled = true))))
        assertTrue(StrategyPlan.accountMovesStops(settings, listOf("xauusd")))
        assertFalse("other markets take the account's defaults, off", StrategyPlan.accountMovesStops(settings, listOf("BTCUSD")))
        assertFalse(StrategyPlan.accountMovesStops(CoreSettings(), emptyList()))
    }

    @Test fun partialsAreCheckedAsTheEngineChecksThem() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1", "Gold")
        fun with(vararg p: Partial) = d.copy(exits = StrategyExits(partials = p.toList()))
        assertNull(StrategyBuilder.problem(with(Partial(1.0, 50.0), Partial(2.0, 25.0))))
        assertEquals("Take partials: at most 4 steps",
            StrategyPlan.partialsProblem(listOf(Partial(1.0, 10.0), Partial(2.0, 10.0), Partial(3.0, 10.0), Partial(4.0, 10.0), Partial(5.0, 10.0))))
        assertEquals("Take partials: each step further on than the one before", StrategyBuilder.problem(with(Partial(2.0, 25.0), Partial(1.0, 25.0))))
        assertEquals("Take partials: each step further on than the one before", StrategyBuilder.problem(with(Partial(1.0, 25.0), Partial(1.0, 25.0))))
        assertEquals("Take partials: each step more than 0 and at most 20R", StrategyBuilder.problem(with(Partial(0.0, 50.0))))
        assertEquals("Take partials: each step more than 0 and at most 20R", StrategyBuilder.problem(with(Partial(21.0, 50.0))))
        assertEquals("Take partials: close more than 0% and at most 100%", StrategyBuilder.problem(with(Partial(1.0, 0.0))))
        assertEquals("Take partials: the steps close at most 100% in all", StrategyBuilder.problem(with(Partial(1.0, 60.0), Partial(2.0, 50.0))))
        assertNull("all of it at the last step is fine", StrategyBuilder.problem(with(Partial(1.0, 50.0), Partial(2.0, 50.0))))
        // words, and the plan counts as on with only partials set
        assertEquals("Close 50% at 1R", StrategyPlan.partialLine(Partial()))
        assertEquals("Break-even at 1R · Close 50% at 1R · Close 25% at 2.5R",
            StrategyPlan.exitsLine(StrategyExits(breakevenR = 1.0, partials = listOf(Partial(1.0, 50.0), Partial(2.5, 25.0)))))
        assertTrue(StrategyExits(partials = listOf(Partial())).anyOn)
        // add, change and remove: at most four, the last one off leaves the account's rules
        var x: StrategyExits? = null
        repeat(6) { x = StrategyPlan.withPartialAdded(x) }
        assertEquals("never past 100% in all", listOf(Partial(1.0, 50.0), Partial(2.0, 50.0)), x!!.partials)
        x = StrategyPlan.withPartial(x, 0, Partial(1.0, 10.0))
        x = StrategyPlan.withPartial(x, 1, Partial(2.0, 10.0))
        repeat(4) { x = StrategyPlan.withPartialAdded(x) }
        assertEquals("10 + 10 + 50 + the 30 left", listOf(Partial(1.0, 10.0), Partial(2.0, 10.0), Partial(3.0, 50.0), Partial(4.0, 30.0)), x!!.partials)
        assertEquals(StrategyPlan.MAX_PARTIALS, x!!.partials!!.size)
        assertNull(StrategyPlan.partialsProblem(x!!.partials))
        repeat(4) { x = StrategyPlan.withPartialRemoved(x, 0) }
        assertNull(x)
        // what reaches the engine: at_r and close_pct, and none at all is left out
        val o = raw(json.encodeToString(StrategyExits.serializer(), StrategyExits(partials = listOf(Partial(1.5, 30.0)))))
        assertEquals("""[{"at_r":1.5,"close_pct":30.0}]""", o["partials"].toString())
        assertFalse("partials" in raw(json.encodeToString(StrategyExits.serializer(), StrategyExits())))
        assertEquals(listOf(Partial(1.0, 50.0)), json.decodeFromString(StrategyExits.serializer(), """{"partials":[{"at_r":1,"close_pct":50}]}""").partials)
    }

    @Test fun tradeManagementIsTheStrategysOwnOrTheAccounts() {
        // its own is the default and is left out; the account's is written as the engine reads it
        val own = StrategyBuilder.toStrategy(StrategyBuilder.draft("breakout", "XAUUSD", "H1", "Gold"))
        assertNull(own.management)
        assertFalse(own.usesAccountManagement)
        assertFalse("management" in raw(json.encodeToString(Strategy.serializer(), own)))
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1", "Gold").copy(
            management = Strategy.MANAGEMENT_ACCOUNT, exits = StrategyExits(breakevenR = 1.0, partials = listOf(Partial())))
        val acct = StrategyBuilder.toStrategy(d)
        assertTrue(acct.usesAccountManagement)
        assertEquals("\"account\"", raw(json.encodeToString(Strategy.serializer(), acct))["management"].toString())
        assertEquals("its own exits are kept, unused", d.exits, acct.exits)
        assertEquals(Strategy.MANAGEMENT_ACCOUNT, StrategyBuilder.fromStrategy(acct)!!.management)
        assertNull("own saves as the engine's default", StrategyBuilder.toStrategy(d.copy(management = Strategy.MANAGEMENT_OWN)).management)
        // an editor that does not ask about it keeps what was saved
        assertEquals(Strategy.MANAGEMENT_ACCOUNT, StrategyBuilder.toStrategy(d.copy(plan = false), acct).management)
        assertEquals(Strategy.MANAGEMENT_ACCOUNT, json.decodeFromString(Strategy.serializer(), """{"management":"account"}""").management)
        assertEquals("Trade management: this strategy's own or the account's", StrategyBuilder.problem(d.copy(management = "both")))
        // the account-wide switch: off by default, written under the engine's name
        assertFalse(json.decodeFromString(CoreSettings.serializer(), "{}").strategiesUseAccountManagement)
        val on = raw(json.encodeToString(CoreSettings.serializer(), CoreSettings(strategiesUseAccountManagement = true)))
        assertEquals("true", on["strategies_use_account_management"].toString())
        assertEquals("Trade management", StrategyPlan.MANAGEMENT_TITLE)
        assertEquals("Using the account's Trade management", StrategyPlan.MANAGEMENT_ACCOUNT_LINE)
    }

    @Test fun indexCfdsCanBeChosen() {
        for (m in listOf("SP500", "NAS100", "GER40")) {
            val s = StrategyBuilder.toStrategy(StrategyBuilder.draft("breakout", m, "H1"))
            assertEquals(listOf(m), s.symbols)
            assertEquals("indices trade weekdays", listOf(true, true, true, true, true, false, false), s.session.days)
        }
    }

    @Test fun layeringIsNamedAsInTheOtherApps() {
        assertEquals("Add with the trade", LayeringWords.WITH_TRADE)
        assertEquals("Add on pullbacks (against the move)", LayeringWords.PULLBACKS)
        val with = LayeringWords.switchedTo(LayerMode("pips", spacingPips = 20.0), "with_trade")
        assertEquals(LayerMode("with_trade", stepR = 1.0, maxAdds = 2, requireProtected = true), with)
        val o = raw(json.encodeToString(LayerMode.serializer(), with))
        assertEquals(setOf("mode", "step_r", "max_adds", "require_protected"), o.keys)
        assertEquals(LayerMode("levels", minGapPips = 10.0), LayeringWords.switchedTo(with, "levels"))
        assertEquals(LayerMode("pips", spacingPips = 20.0), LayeringWords.switchedTo(with, "pips"))
    }

    @Test fun removingTheLastExtraTriggerLeavesNoCombineBehind() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1", "Gold").copy(triggers = emptyList(), combine = "any", withinBars = 3)
        val s = StrategyBuilder.toStrategy(d)
        assertNull(s.also); assertNull(s.combine); assertNull(s.withinBars)
    }

    @Test fun indexAliasesAreOneMarketForAlerts() {
        assertEquals("SP500", PriceAlertWords.canonical("US500.cash"))
        assertEquals("NAS100", PriceAlertWords.canonical("USTEC"))
        assertEquals("GER40", PriceAlertWords.canonical("GER30"))
        assertTrue(PriceAlertWords.sameMarket("SP500", "US500"))
        assertEquals("S&P 500", PriceAlertWords.market("US500"))
    }

    private fun structural(stop: String, target: String) = strategy(old.replace(
        "\"stop\":{\"mode\":\"last_swing\",\"pad_atr\":0.25}", "\"stop\":$stop").dropLast(1) + ",\"target\":$target}")

    @Test fun structuralStopsAndTargetsSurviveEveryEdit() {
        val stops = listOf(
            """{"mode":"swing","pad_atr":0.1,"pad_pips":0.0,"lookback":48,"min_stop_atr":0.25,"max_stop_atr":6.0}""",
            """{"mode":"level","kinds":["sr","period","fvg"],"pad_atr":0.2,"pad_pips":1.5,"min_stop_atr":0.5,"max_stop_atr":4.0}""",
            """{"mode":"structure_break","pad_atr":0.1,"pad_pips":0.0,"lookback":120,"min_stop_atr":0.25,"max_stop_atr":6.0}""",
        )
        val targets = listOf(
            """{"mode":"r_multiple","r":2.5}""",
            """{"mode":"next_level","kinds":["sr","period","session","swing"],"min_r":1.0,"buffer_atr":0.1,"buffer_pips":0.0,"fallback_r":0.0}""",
        )
        for (st in stops) for (tg in targets) {
            val s = structural(st, tg)
            val d = StrategyBuilder.fromStrategy(s)!!
            assertNull(StrategyBuilder.problem(d))
            val again = StrategyBuilder.toStrategy(d, s)
            assertEquals(s, again)
            val o = raw(encode(again))
            assertEquals(raw(st), o["stop"])
            assertEquals(raw(tg), o["target"])
            // a stop that changes keeps its own fields and only those
            val moved = StrategyBuilder.toStrategy(d.copy(stop = d.stop.copy(padAtr = 0.3)), s)
            assertEquals(d.stop.copy(padAtr = 0.3).mode, moved.stop.mode)
            assertEquals(d.stop.minStopAtr, moved.stop.minStopAtr)
            assertEquals(d.stop.kinds, moved.stop.kinds)
            // an older React Native draft never drops the target
            val sent = d.copy(plan = false, target = null)
            assertEquals(s.target, StrategyBuilder.toStrategy(sent, s).target)
        }
    }

    @Test fun anUnknownStopIsRefusedNotTurnedIntoAnother() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1").copy(stop = StopMode("someday"))
        assertNotNull(StrategyBuilder.problem(d))
        assertTrue(runCatching { StrategyBuilder.toStrategy(d) }.isFailure)
    }

    @Test fun structuralLimitsAreTheEngines() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1")
        for (m in StopMode.STRUCTURAL) assertNull(m, StrategyBuilder.problem(d.copy(stop = StopMode.structural(m))))
        assertNotNull(StrategyBuilder.problem(d.copy(stop = StopMode.structural("swing").copy(minStopAtr = 7.0))))
        assertNotNull(StrategyBuilder.problem(d.copy(stop = StopMode.structural("level").copy(kinds = emptyList()))))
        assertNotNull(StrategyBuilder.problem(d.copy(stop = StopMode.structural("structure_break").copy(lookback = 0))))
        assertNull(StrategyBuilder.problem(d.copy(target = TargetMode.nextLevel())))
        assertNotNull(StrategyBuilder.problem(d.copy(target = TargetMode.nextLevel().copy(minR = 21.0))))
        assertNotNull(StrategyBuilder.problem(d.copy(target = TargetMode("r_multiple", r = 0.0))))
        val s = StrategyBuilder.toStrategy(d.copy(stop = StopMode.structural("level"), target = TargetMode.nextLevel()))
        val o = raw(encode(s))
        assertEquals(setOf("mode", "kinds", "pad_atr", "pad_pips", "min_stop_atr", "max_stop_atr"), (o["stop"] as JsonObject).keys)
        assertEquals("next_level", (o["target"] as JsonObject)["mode"].toString().trim('"'))
    }

    @Test fun structureRefusalsReadInPlainWords() {
        for (c in listOf("NoStructure", "StopOutsideBand", "NoTarget")) {
            val w = com.golddesk.mobile.ui.StrategyLabWords.humanBlock(c)
            assertFalse(c, w == c)
        }
    }

    @Test fun conditionalWhenNearAndAnyOfConfirmationsValidateAndLabelCleanly() {
        val cond = StrategyPlan.example("when_near", "H1")
        assertNull(StrategyPlan.problem(cond, "H1"))
        assertTrue(StrategyPlan.label(cond).contains("Fair value gap"))
        assertTrue(StrategyPlan.label(cond).contains("strong close"))
        assertNotNull(StrategyPlan.problem(cond.copy(zones = emptyList()), "H1"))
        assertNotNull(StrategyPlan.problem(cond.copy(require = null), "H1"))

        val orGroup = StrategyPlan.example("any_of", "H1")
        assertNull(StrategyPlan.problem(orGroup, "H1"))
        assertTrue(StrategyPlan.label(orGroup).contains("1 of 2"))
        assertNotNull(StrategyPlan.problem(orGroup.copy(minPass = 3), "H1"))

        assertNull(StrategyPlan.problem(Confirmation("near_level", levels = "fvg", maxAtr = 0.5), "M15"))
    }
}
