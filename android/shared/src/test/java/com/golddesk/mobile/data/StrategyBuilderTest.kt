package com.golddesk.mobile.data

import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StrategyBuilderTest {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }

    /** The keys research/setups.rs `Model` accepts; it denies any other and then never fires. */
    private val modelKeys = setOf(
        "setup", "lookback", "fast", "slow", "atr_period", "range_max_efficiency", "min_gap_atr",
        "session_start_utc", "session_range_minutes", "higher_timeframe_trend", "higher_timeframe_factor",
        "rsi_period", "rsi_level", "band_sd", "squeeze_bars", "session_zone", "long_only",
    )

    @Test fun everyTemplatePrefillsAStrategyThatSavesAsItIs() {
        for (t in StrategyBuilder.TEMPLATES) {
            // Daily index setups have their own test below.
            if (t.id in StrategyBuilder.DAILY_INDEX) continue
            val d = StrategyBuilder.draft(t.id, "XAUUSD", "M15", "Gold")
            assertNull("${t.id}: ${StrategyBuilder.problem(d)}", StrategyBuilder.problem(d))
            val s = StrategyBuilder.toStrategy(d)
            assertFalse("a new strategy starts off", s.enabled)
            assertEquals(listOf("XAUUSD"), s.symbols)
            assertEquals("M15", s.timeframe)
            assertTrue(s.id.startsWith("s"))
            if (s.entry.kind == "research") {
                assertTrue("${t.id} writes only the engine's keys: ${s.entry.model.keys}", modelKeys.containsAll(s.entry.model.keys))
                assertFalse("research setups do not need the markup bias", s.withBiasOnly)
            }
            assertTrue(s.entry.kind in setOf("research", "structure_break", "level_bounce", "trend_line_break", "failed_break", "level_cluster", "vwap", "order_block", "double_pattern", "ma_cross", "smt"))
        }
    }

    @Test fun theBuilderNeverOffersTheAdaptiveModelOrTheDesksBreakout() {
        val kinds = StrategyBuilder.TEMPLATES.filter { it.id !in StrategyBuilder.DAILY_INDEX }.map { StrategyBuilder.toStrategy(StrategyBuilder.draft(it.id, "XAUUSD", "H1")).entry.kind }
        assertFalse("deterministic" in kinds)
        assertFalse(LocalStrategies.KIND in kinds)
    }

    @Test fun limitsAreTheEnginesSoNothingIsSavedThatNeverFires() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1")
        assertNotNull(StrategyBuilder.problem(d.copy(values = d.values + ("lookback" to 2.0))))
        assertNotNull(StrategyBuilder.problem(d.copy(values = d.values + ("lookback" to 201.0))))
        assertNull(StrategyBuilder.problem(d.copy(values = d.values + ("lookback" to 200.0))))
        val p = StrategyBuilder.draft("pullback", "XAUUSD", "H1")
        assertEquals("The slow average needs more candles than the fast one",
            StrategyBuilder.problem(p.copy(values = p.values + ("fast" to 50.0) + ("slow" to 50.0))))
        assertNotNull("the bigger-trend filter needs 4 × slow ≤ 300 warm-up candles",
            StrategyBuilder.problem(p.copy(values = p.values + ("slow" to 100.0) + ("higher_timeframe_trend" to 1.0))))
        val s = StrategyBuilder.draft("session", "XAUUSD", "M15")
        assertNotNull(StrategyBuilder.problem(s.copy(values = s.values + ("session_hour" to 23.0) + ("session_range_minutes" to 120.0))))
    }

    @Test fun onlyTheEnginesTimeframesRunAStrategy() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1")
        assertEquals(listOf("M1", "M5", "M15", "M30", "H1", "H4", "D1"), StrategyBuilder.TIMEFRAMES)
        assertNotNull(StrategyBuilder.problem(d.copy(timeframe = "M90")))
        assertNotNull(StrategyBuilder.problem(d.copy(timeframe = "H2")))
    }

    @Test fun stopTargetAndRiskAreChecked() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1")
        assertNotNull(StrategyBuilder.problem(d.copy(stop = StopMode("atr", padAtr = null, multiple = 0.0))))
        assertNotNull(StrategyBuilder.problem(d.copy(stop = StopMode("pips", padAtr = null, pips = -1.0))))
        assertNotNull(StrategyBuilder.problem(d.copy(riskPct = 0.0)))
        assertNotNull(StrategyBuilder.problem(d.copy(riskPct = 101.0)))
        assertNotNull(StrategyBuilder.problem(d.copy(tpR = -1.0)))
        assertTrue("every strategy has a target", StrategyBuilder.problem(d.copy(tpR = 0.0))!!.startsWith("Target"))
        assertNull(StrategyBuilder.problem(StrategyBuilder.draft("failed_break", "XAUUSD", "H1").copy(tpR = 0.0)))
        assertNotNull(StrategyBuilder.problem(d.copy(name = " ")))
    }

    @Test fun knobsReachTheEngine() {
        val b = StrategyBuilder.toStrategy(StrategyBuilder.draft("breakout", "XAUUSD", "H1").let { it.copy(values = it.values + ("lookback" to 12.0) + ("higher_timeframe_trend" to 1.0)) })
        assertEquals("donchian_breakout", b.entry.model["setup"]!!.jsonPrimitive.content)
        assertEquals("12", b.entry.model["lookback"]!!.jsonPrimitive.content)
        assertEquals("true", b.entry.model["higher_timeframe_trend"]!!.jsonPrimitive.content)
        assertEquals("atr", b.stop.mode)
        val st = StrategyBuilder.toStrategy(StrategyBuilder.draft("structure", "XAUUSD", "H1").let { it.copy(values = it.values + ("choch" to 0.0) + ("with_bias_only" to 0.0)) })
        assertEquals(listOf("bos"), st.entry.kinds)
        assertFalse(st.withBiasOnly)
        val lv = StrategyBuilder.toStrategy(StrategyBuilder.draft("level", "XAUUSD", "H1").let { it.copy(values = it.values + ("min_touches" to 4.0)) })
        assertEquals(4, lv.entry.minTouches)
        assertTrue(lv.withBiasOnly)
        val ses = StrategyBuilder.toStrategy(StrategyBuilder.draft("session", "XAUUSD", "M15").let { it.copy(values = it.values + ("session_hour" to 8.0)) })
        assertEquals("480", ses.entry.model["session_start_utc"]!!.jsonPrimitive.content)
    }

    @Test fun cryptoRunsEveryDayAndEverythingElseWeekdays() {
        assertEquals(List(7) { true }, StrategyBuilder.toStrategy(StrategyBuilder.draft("breakout", "BTCUSD", "H1")).session.days)
        assertEquals(listOf(true, true, true, true, true, false, false), StrategyBuilder.toStrategy(StrategyBuilder.draft("breakout", "XAUUSD", "H1")).session.days)
    }

    @Test fun editingRoundTripsAndKeepsWhatTheBuilderDoesNotAsk() {
        for (t in StrategyBuilder.TEMPLATES) {
            // An opening range needs candles of an hour or shorter.
            val daily = t.id in StrategyBuilder.DAILY_INDEX
            val tf = if (t.id == "opening_range") "M15" else if (daily) "D1" else "H4"
            val original = StrategyBuilder.toStrategy(StrategyBuilder.draft(t.id, if (daily) "SP500" else "BTCUSD", tf, "Bitcoin"))
                .copy(enabled = true, maxPositions = 2, cooldownBars = 7, session = Session(60, 600))
            val d = StrategyBuilder.fromStrategy(original)!!
            assertEquals(t.id, d.template)
            assertEquals(original.id, d.id)
            val again = StrategyBuilder.toStrategy(d, original)
            assertEquals("${t.id} round trip", original, again)
        }
    }

    @Test fun presetsAndTheAdaptiveModelAreNotEditedInTheBuilder() {
        assertNull(StrategyBuilder.fromStrategy(LocalStrategies.strategy(LocalStrategies.Preset.BTC, "BTCUSD")))
        assertNull(StrategyBuilder.fromStrategy(Strategy(id = "d", entry = Entry(kind = "deterministic"))))
    }

    @Test fun aDraftTravelsAsJsonFromTheReactNativeApp() {
        val d = StrategyBuilder.draft("pullback", "XAUUSD", "M15", "Gold")
        val back = json.decodeFromString<StrategyBuilder.Draft>(json.encodeToString(d))
        assertEquals(d, back)
        val sent = json.decodeFromString<StrategyBuilder.Draft>("""{"name":"Mine","market":"XAUUSD","timeframe":"H1","template":"breakout","values":{"lookback":30},"stop":{"mode":"pips","pips":25},"tpR":3,"riskPct":1}""")
        val s = StrategyBuilder.toStrategy(sent)
        assertEquals("30", s.entry.model["lookback"]!!.jsonPrimitive.content)
        assertEquals(25.0, s.stop.pips!!, 0.0)
    }

    @Test fun switchingOnWatchesTheMarketAndABuiltInOneCanBeRemoved() {
        val own = StrategyBuilder.toStrategy(StrategyBuilder.draft("breakout", "EURUSD", "H1"))
        val settings = StrategyBuilder.upsert(CoreSettings(symbols = listOf("XAUUSD")), own)
        assertEquals(listOf("XAUUSD"), settings.symbols)
        val on = StrategyBuilder.switched(settings, own.id, true, emptyList())
        assertTrue(on.strategies.single { it.id == own.id }.enabled)
        assertEquals(listOf("XAUUSD", "EURUSD"), on.symbols)
        val preset = StrategyBuilder.switched(on, LocalStrategies.Preset.BTC.id, true, listOf("BTCUSD"))
        assertTrue(LocalStrategies.isOn(LocalStrategies.Preset.BTC, preset.strategies))
        // A built-in one is removed like any other: it stops (the engine runs only what is in its list).
        assertTrue(StrategyBuilder.remove(preset, LocalStrategies.Preset.BTC.id).strategies.none { it.id == LocalStrategies.Preset.BTC.id })
        assertTrue(StrategyBuilder.remove(preset, own.id).strategies.none { it.id == own.id })
        val copy = StrategyBuilder.duplicate(own.copy(enabled = true))
        assertFalse(copy.enabled)
        assertEquals("Copy of ${own.name}", copy.name)
        assertTrue(copy.id != own.id)
        // a duplicate of a session copy is a strategy of its own, not another copy
        assertEquals("", StrategyBuilder.duplicate(own.copy(id = "x-london", splitFrom = "x")).splitFrom)
    }

    @Test fun aFailedBreakAimsIntoTheRangeAndNeedsAPeriod() {
        val d = StrategyBuilder.draft("failed_break", "GER40", "H1", "DAX")
        val s = StrategyBuilder.toStrategy(d)
        assertEquals("failed_break", s.entry.kind)
        assertEquals(listOf("week"), s.entry.periods)
        assertEquals("opposite", s.entry.aim)
        assertNull("no target set: it aims at the range", s.target)
        val mid = d.copy(values = d.values + ("aim_opposite" to 0.0) + ("use_day" to 1.0) + ("use_week" to 0.0))
        assertEquals(listOf("day"), StrategyBuilder.toStrategy(mid).entry.periods)
        assertEquals("mid", StrategyBuilder.toStrategy(mid).entry.aim)
        assertEquals("Choose yesterday, last week or last month",
            StrategyBuilder.problem(d.copy(values = d.values + ("use_week" to 0.0))))
        // It reads back into the builder as it was.
        assertEquals(d.values, StrategyBuilder.fromStrategy(s)!!.values)
    }

    @Test fun aLevelTargetAndALevelCapNeverMeet() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1").copy(exits = StrategyExits(targetAtLevel = true))
        assertNull("an R target may be capped at a level", StrategyBuilder.levelExitBlocked(d))
        val next = d.copy(target = TargetMode.nextLevel())
        assertNotNull(StrategyBuilder.levelExitBlocked(next))
        assertNotNull("never saved", StrategyBuilder.problem(next))
        val fixed = StrategyBuilder.reconcile(next)
        assertNull("the cap is taken off, and with nothing else on the exits go back to the account's", fixed.exits)
        assertNull(StrategyBuilder.problem(fixed))
        val kept = StrategyBuilder.reconcile(next.copy(exits = StrategyExits(targetAtLevel = true, breakevenR = 1.0)))
        assertEquals(1.0, kept.exits!!.breakevenR, 0.0)
        assertFalse(kept.exits!!.targetAtLevel)
        val fb = StrategyBuilder.draft("failed_break", "XAUUSD", "H1").copy(exits = StrategyExits(targetAtLevel = true))
        assertNotNull(StrategyBuilder.levelExitBlocked(fb))
        assertNull("with an R target of its own it may be capped", StrategyBuilder.levelExitBlocked(fb.copy(target = TargetMode("r_multiple", r = 2.0))))
    }

    @Test fun aFailedBreakIsNeverAnExtraTrigger() {
        assertFalse(StrategyBuilder.TRIGGER_TEMPLATES.any { it.id == "failed_break" })
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1").copy(triggers = listOf(StrategyBuilder.Trigger("failed_break")))
        assertTrue(StrategyBuilder.reconcile(d).triggers.isEmpty())
    }

    @Test fun entryCandlesAndTrendCandlesAreSetApartAndNeverInvalid() {
        var d = StrategyBuilder.draft("breakout", "XAUUSD", "M15")
        assertNull(StrategyBuilder.trendOf(d))
        assertEquals(listOf("M30", "H1", "H4", "D1"), StrategyBuilder.trendTimeframes("M15"))
        assertEquals(16, StrategyBuilder.candlesInside("H4", "M15"))
        d = StrategyBuilder.withTrend(d, StrategyBuilder.Trend(StrategyBuilder.Trend.AVERAGES, "H4"))
        assertEquals(StrategyBuilder.Trend(StrategyBuilder.Trend.AVERAGES, "H4"), StrategyBuilder.trendOf(d))
        assertNull(StrategyBuilder.problem(d))
        // the engine gets its own check: averages on H4
        val c = StrategyBuilder.toStrategy(d).confirmations!!.single()
        assertEquals(listOf("ema_trend", "H4", "20", "50"), listOf(c.kind, c.timeframe, c.fast.toString(), c.slow.toString()))
        // switching to price structure keeps the chart; off removes it, leaving other checks alone
        d = StrategyBuilder.withTrend(d.copy(confirmations = d.confirmations + StrategyPlan.example("rsi", "M15")), StrategyBuilder.Trend(StrategyBuilder.Trend.STRUCTURE, "H4"))
        assertEquals("htf_bias", d.confirmations.first().kind)
        assertEquals(listOf("rsi"), StrategyBuilder.withTrend(d, null).confirmations.map { it.kind })
        // the entry chart moved up past the trend chart: the trend moves up with it
        val raised = StrategyBuilder.withEntryTimeframe(d, "H4")
        assertEquals("D1", StrategyBuilder.trendOf(raised)?.timeframe)
        assertNull(StrategyBuilder.problem(raised))
        // nothing bigger than D1: the trend goes
        assertNull(StrategyBuilder.trendOf(StrategyBuilder.withEntryTimeframe(d, "D1")))
        assertTrue(StrategyBuilder.withEntryTimeframe(d, "D1").confirmations.none { it.kind == "htf_bias" })
        // a smaller entry chart keeps the trend chart as it was
        assertEquals("H4", StrategyBuilder.trendOf(StrategyBuilder.withEntryTimeframe(d, "M5"))?.timeframe)
    }

    @Test fun theLevelClusterTemplateReachesTheEngineAndComesBack() {
        val d = StrategyBuilder.draft("level_cluster", "SP500", "H1")
        assertNull(StrategyBuilder.problem(d))
        val e = StrategyBuilder.toStrategy(d).entry
        assertEquals("level_cluster", e.kind)
        assertEquals(listOf("PDH", "PDL", "PDM", "PWH", "PWL", "PMH", "PML", "PMM"), e.lines)
        assertEquals(listOf(0.5, 2.0), listOf(e.widthAtr, e.minLines?.toDouble()))
        assertEquals("next_cluster", e.aim)
        val back = StrategyBuilder.fromStrategy(StrategyBuilder.toStrategy(d))!!
        assertEquals("level_cluster", back.template)
        assertEquals(e, StrategyBuilder.toStrategy(back).entry)
        // too few lines, or a cluster needing more lines than chosen, is refused before Save
        val few = d.copy(values = d.values + mapOf("lc_day" to 0.0, "lc_day_mid" to 0.0, "lc_week" to 0.0, "lc_month" to 0.0))
        assertNotNull(StrategyBuilder.problem(few))
        assertNotNull(StrategyBuilder.problem(d.copy(values = d.values + ("min_lines" to 9.0))))
        // it aims at its own levels: the level cap is off, and it is never an extra trigger
        assertNotNull(StrategyBuilder.levelExitBlocked(d))
        assertFalse(StrategyBuilder.TRIGGER_TEMPLATES.any { it.id == "level_cluster" })
    }

    @Test fun vwapAndOrderBlockTemplatesReachTheEngineAndComeBack() {
        for ((id, kind) in listOf("vwap_pullback" to "vwap", "vwap_fade" to "vwap", "order_block" to "order_block",
            "mw_second_top" to "double_pattern", "mw_break" to "double_pattern", "mw_retest" to "double_pattern")) {
            val d = StrategyBuilder.draft(id, "XAUUSD", "M15")
            assertNull(id, StrategyBuilder.problem(d))
            val s = StrategyBuilder.toStrategy(d)
            assertEquals(kind, s.entry.kind)
            val back = StrategyBuilder.fromStrategy(s)!!
            assertEquals(id, back.template)
            assertEquals(s.entry, StrategyBuilder.toStrategy(back).entry)
        }
        val fade = StrategyBuilder.toStrategy(StrategyBuilder.draft("vwap_fade", "XAUUSD", "H1"))
        assertEquals(listOf("fade", "day"), listOf(fade.entry.mode, fade.entry.anchor))
        assertEquals(2.0, fade.entry.band!!, 1e-9)
        assertEquals(0.0, fade.tpR, 1e-9)
        // a fade nearer VWAP than one deviation is refused before Save, as the engine would
        val near = StrategyBuilder.draft("vwap_fade", "XAUUSD", "H1").let { it.copy(values = it.values + ("band" to 0.5)) }
        assertNotNull(StrategyBuilder.problem(near))
        val ob = StrategyBuilder.toStrategy(StrategyBuilder.draft("order_block", "XAUUSD", "H1")).entry
        assertEquals(listOf(2, 120), listOf(ob.pivot, ob.maxAge))
        assertEquals(true, ob.fresh)
        // the fade aims at VWAP by itself, so it is only the main entry; a pullback can be an extra trigger
        assertFalse(StrategyBuilder.TRIGGER_TEMPLATES.any { it.id == "vwap_fade" })
        assertTrue(StrategyBuilder.TRIGGER_TEMPLATES.any { it.id == "vwap_pullback" })
        // the order-flow checks are offered, filled in and valid
        for (k in listOf("vwap_side", "flow", "volume", "in_order_block", "rsi_divergence")) {
            val c = StrategyPlan.example(k, "H1")
            assertNull(k, StrategyPlan.problem(c, "H1"))
            assertTrue(StrategyPlan.label(c).isNotBlank())
        }
        assertNotNull(StrategyPlan.problem(com.golddesk.mobile.data.Confirmation("flow", bars = 0), "H1"))
    }

    @Test fun orderFlowAgreesIsOnlyForBitcoinAndADayOfLiveFlow() {
        val flow = StrategyPlan.example("flow", "H1")
        // Live exchange order flow exists for Bitcoin only: the builder offers it there alone.
        assertTrue(StrategyPlan.flowAllowed(listOf("BTCUSD")))
        assertFalse(StrategyPlan.flowAllowed(listOf("XAUUSD")))
        assertFalse(StrategyPlan.flowAllowed(listOf("BTCUSD", "XAUUSD")))
        assertFalse(StrategyPlan.flowAllowed(emptyList()))
        val gold = StrategyBuilder.draft("breakout", "XAUUSD", "H1").copy(name = "Gold flow", confirmations = listOf(flow))
        assertEquals("Order flow agrees needs live exchange order flow. Only Bitcoin has it: pick Bitcoin as the only market, or remove this check.",
            StrategyBuilder.problem(gold))
        assertNull(StrategyBuilder.problem(gold.copy(market = "BTCUSD")))
        assertNotNull(StrategyBuilder.problem(gold.copy(market = "BTCUSD", alsoMarkets = listOf("XAUUSD"))))
        // VWAP side, volume and order blocks read the broker's candles: they run anywhere.
        val candles = listOf("vwap_side", "volume", "in_order_block").map { StrategyPlan.example(it, "H1") }
        assertNull(StrategyBuilder.problem(gold.copy(confirmations = candles)))
        // At most a day of live order flow: 24 candles on H1, one on D1.
        assertEquals(24, StrategyPlan.maxFlowBars("H1"))
        assertEquals(1, StrategyPlan.maxFlowBars("D1"))
        assertEquals(50, StrategyPlan.maxFlowBars("M5"))
        assertNotNull(StrategyPlan.flowProblem(listOf("BTCUSD"), "H1", listOf(flow.copy(bars = 25))))
    }

    @Test fun theMovingAveragesCrossPickersCannotReachARefusedCombination() {
        val t = StrategyBuilder.template("ma_cross")!!
        val v = { values: Map<String, Double> -> StrategyBuilder.valueOf(t, values) }
        val fast = t.knobs.first { it.key == "ma_fast" }
        val slow = t.knobs.first { it.key == "ma_slow" }
        val buys = t.knobs.first { it.key == "take_buys" }
        val sells = t.knobs.first { it.key == "take_sells" }
        // The steppers stop one candle short of each other.
        val d0 = StrategyBuilder.draft("ma_cross", "XAUUSD", "H1")
        assertEquals(1.0 to 20.0, StrategyBuilder.knobLimits(t.id, fast, v(d0.values)))
        assertEquals(10.0 to 500.0, StrategyBuilder.knobLimits(t.id, slow, v(d0.values)))
        assertEquals(1.0 to 499.0, StrategyBuilder.knobLimits(t.id, fast, v(d0.values + ("ma_slow" to 500.0))))
        // The last side on cannot be switched off, and says why.
        val buysOnly = d0.values + ("take_sells" to 0.0)
        assertEquals("Turn on sells first: the cross takes buys, sells or both.", StrategyBuilder.switchLock(t.id, buys, v(buysOnly)))
        assertNull(StrategyBuilder.switchLock(t.id, sells, v(buysOnly)))
        assertNull(StrategyBuilder.switchLock(t.id, buys, v(d0.values)))
        assertNull("other templates are not touched", StrategyBuilder.switchLock("breakout", buys, v(buysOnly)))
        // Whatever is tapped, in any order, the draft can always be saved:
        // a walk through the controls the way the builder offers them.
        val rnd = java.util.Random(7)
        var d = d0
        var nearest = Double.MAX_VALUE
        repeat(5000) {
            val k = t.knobs[rnd.nextInt(t.knobs.size)]
            val now = v(d.values)
            val next: Double? = when {
                k.switch -> if (StrategyBuilder.switchLock(t.id, k, now) == null) (if (now(k.key) >= 0.5) 0.0 else 1.0) else null
                k.choices.isNotEmpty() -> k.choices[rnd.nextInt(k.choices.size)].first
                else -> {
                    val (lo, hi) = StrategyBuilder.knobLimits(t.id, k, now)
                    val step = if (k.max > 100) 5.0 else 1.0
                    val tapped = now(k.key) + if (rnd.nextBoolean()) step else -step
                    // the stepper's own rule (SettingControls.kt StepperLine), and only while its button is enabled
                    if (tapped > now(k.key) && now(k.key) >= hi || tapped < now(k.key) && now(k.key) <= lo) null
                    else (Math.round(tapped / step) * step).toDouble().coerceIn(lo, hi)
                }
            }
            if (next != null) d = d.copy(values = d.values + (k.key to next))
            assertNull("after $it taps: ${d.values}", StrategyBuilder.problem(d))
            nearest = minOf(nearest, v(d.values)("ma_slow") - v(d.values)("ma_fast"))
        }
        assertEquals("the walk pressed the two averages together", 1.0, nearest, 0.0)
    }

    @Test fun theMovingAveragesCrossReachesTheEngineAndComesBack() {
        val t = StrategyBuilder.template("ma_cross")!!
        assertEquals("Moving averages cross", t.title)
        assertEquals(listOf("Simple", "Exponential"), t.knobs.first { it.key == "fast_ma" }.choices.map { it.second })
        assertEquals("Fast average", t.knobs.first { it.key == "fast_ma" }.label)
        assertEquals("Slow average", t.knobs.first { it.key == "slow_ma" }.label)
        val d = StrategyBuilder.draft("ma_cross", "XAUUSD", "H1")
        assertNull(StrategyBuilder.problem(d))
        val s = StrategyBuilder.toStrategy(d)
        assertEquals(listOf("ma_cross", 9, "ema", 21, "ema", true, true),
            listOf(s.entry.kind, s.entry.fast, s.entry.fastMa, s.entry.slow, s.entry.slowMa, s.entry.buy, s.entry.sell))
        assertFalse("the cross trades both ways unless the bias switch is on", s.withBiasOnly)
        // simple fast, sells only: written in the engine's words and read back the same
        val own = d.copy(values = d.values + mapOf("ma_fast" to 12.0, "fast_ma" to 0.0, "ma_slow" to 26.0, "take_buys" to 0.0))
        val e = StrategyBuilder.toStrategy(own).entry
        assertEquals(listOf<Any?>(12, "sma", 26, "ema", false, true), listOf(e.fast, e.fastMa, e.slow, e.slowMa, e.buy, e.sell))
        val back = StrategyBuilder.fromStrategy(StrategyBuilder.toStrategy(own))!!
        assertEquals("ma_cross", back.template)
        assertEquals(e, StrategyBuilder.toStrategy(back).entry)
        val json = StrategyBuilder.entryJson(e)
        assertEquals(setOf("kind", "fast", "fast_ma", "slow", "slow_ma", "buy", "sell"), json.keys)
        assertEquals("\"sma\"", json["fast_ma"].toString())
        // the slow average must be longer, and at least one side must trade: refused before Save
        assertEquals("The slow average needs more candles than the fast one",
            StrategyBuilder.problem(d.copy(values = d.values + mapOf("ma_fast" to 21.0, "ma_slow" to 21.0))))
        assertEquals("The slow average needs more candles than the fast one",
            StrategyBuilder.problem(d.copy(values = d.values + mapOf("ma_fast" to 50.0, "ma_slow" to 20.0))))
        assertNotNull(StrategyBuilder.problem(d.copy(values = d.values + mapOf("take_buys" to 0.0, "take_sells" to 0.0))))
        assertNotNull(StrategyBuilder.problem(d.copy(values = d.values + ("ma_slow" to 501.0))))
        assertNotNull(StrategyBuilder.problem(d.copy(values = d.values + ("ma_fast" to 0.0))))
        // as an extra trigger it is written in full and checked the same way
        assertTrue(StrategyBuilder.TRIGGER_TEMPLATES.any { it.id == "ma_cross" })
        val withTrigger = StrategyBuilder.draft("breakout", "XAUUSD", "H1").let { it.copy(triggers = listOf(StrategyBuilder.trigger("ma_cross"))) }
        assertNull(StrategyBuilder.problem(withTrigger))
        assertEquals("\"ma_cross\"", StrategyBuilder.toStrategy(withTrigger).also!!.single()["kind"].toString())
        val badTrigger = withTrigger.copy(triggers = listOf(StrategyBuilder.Trigger("ma_cross", mapOf("ma_fast" to 30.0, "ma_slow" to 10.0))))
        assertEquals("Moving averages cross: the slow average needs more candles than the fast one", StrategyBuilder.problem(badTrigger))
    }

    @Test fun oneStrategyRunsOnSeveralMarketsAndComesBack() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "M15").copy(alsoMarkets = listOf("NAS100", "XAUUSD"))
        assertNull(StrategyBuilder.problem(d))
        val s = StrategyBuilder.toStrategy(d)
        assertEquals(listOf("XAUUSD", "NAS100"), s.symbols)
        val back = StrategyBuilder.fromStrategy(s)!!
        assertEquals("XAUUSD", back.market)
        assertEquals(listOf("NAS100"), back.alsoMarkets)
        assertNotNull(StrategyBuilder.problem(d.copy(alsoMarkets = List(9) { "M$it" })))
    }

    @Test fun theNamedSystemsSettingsCannotReachARefusedCombination() {
        fun limits(id: String, key: String, d: StrategyBuilder.Draft): Pair<Double, Double> {
            val t = StrategyBuilder.template(id)!!
            return StrategyBuilder.knobLimits(id, t.knobs.first { it.key == key }, StrategyBuilder.valueOf(t, d.values))
        }
        // Sharp dip: the engine's fast average is 12, so the trend average starts at 13.
        val rsi = StrategyBuilder.draft("rsi_pullback", "NAS100", "D1")
        assertNull(StrategyBuilder.problem(rsi))
        assertNotNull(StrategyBuilder.problem(rsi.copy(values = rsi.values + ("slow" to 12.0))))
        assertNull(StrategyBuilder.problem(rsi.copy(values = rsi.values + ("slow" to 13.0) + ("rsi_period" to 50.0) + ("rsi_level" to 49.0))))
        assertNotNull(StrategyBuilder.problem(rsi.copy(values = rsi.values + ("rsi_level" to 50.0))))
        // Squeeze: the band length and the narrowest-of count share 298 candles.
        val sq = StrategyBuilder.draft("bollinger_squeeze", "NAS100", "H1")
        val wide = sq.copy(values = sq.values + ("lookback" to 200.0) + ("squeeze_bars" to 99.0))
        assertEquals("Band length plus \"Narrowest of the last\": at most 298 candles together", StrategyBuilder.problem(wide))
        assertEquals(10.0 to 98.0, limits("bollinger_squeeze", "squeeze_bars", sq.copy(values = sq.values + ("lookback" to 200.0))))
        assertEquals(3.0 to 178.0, limits("bollinger_squeeze", "lookback", sq))
        // Inside bar: the slow average stays longer than the fast one.
        val ib = StrategyBuilder.draft("inside_bar", "NAS100", "D1")
        assertEquals("The slow average needs more candles than the fast one", StrategyBuilder.problem(ib.copy(values = ib.values + ("fast" to 50.0))))
        assertEquals(2.0 to 49.0, limits("inside_bar", "fast", ib))
        assertEquals(21.0 to 250.0, limits("inside_bar", "slow", ib))
        // Opening range: whole candles from a candle's start, ending by midnight.
        val orb = StrategyBuilder.draft("opening_range", "NAS100", "M15")
        assertNull(StrategyBuilder.problem(orb))
        assertEquals("Range length: a whole number of M15 candles (15 minutes each)",
            StrategyBuilder.problem(orb.copy(values = orb.values + ("session_range_minutes" to 20.0))))
        assertEquals("The range must start where a H1 candle starts",
            StrategyBuilder.problem(orb.copy(timeframe = "H1", values = orb.values + ("open_minute" to 30.0))))
        assertEquals("An opening range needs candles of an hour or shorter (M1 to H1)", StrategyBuilder.problem(orb.copy(timeframe = "H4")))
        assertEquals("The range must end by midnight",
            StrategyBuilder.problem(orb.copy(values = orb.values + ("open_hour" to 23.0) + ("open_minute" to 45.0) + ("session_range_minutes" to 30.0))))
        assertEquals(5.0 to 15.0, limits("opening_range", "session_range_minutes", orb.copy(values = orb.values + ("open_hour" to 23.0) + ("open_minute" to 45.0))))
        assertEquals(0.0 to 22.0, limits("opening_range", "open_hour", orb.copy(values = orb.values + ("session_range_minutes" to 60.0) + ("open_minute" to 15.0))))
    }

    @Test fun theOpeningRangeFollowsItsClockAndComesBack() {
        val d = StrategyBuilder.draft("opening_range", "NAS100", "M5").let {
            it.copy(values = it.values + ("open_hour" to 9.0) + ("open_minute" to 30.0) + ("clock" to 2.0) + ("session_range_minutes" to 15.0))
        }
        val m = StrategyBuilder.toStrategy(d).entry.model
        assertEquals("session_breakout", m["setup"]!!.jsonPrimitive.content)
        assertEquals("570", m["session_start_utc"]!!.jsonPrimitive.content)
        assertEquals("15", m["session_range_minutes"]!!.jsonPrimitive.content)
        assertEquals("new_york", m["session_zone"]!!.jsonPrimitive.content)
        assertEquals(d.values, StrategyBuilder.fromStrategy(StrategyBuilder.toStrategy(d))!!.values.filterKeys { it in d.values })
        // On UTC the zone is the engine's default, so it is left out.
        val utc = StrategyBuilder.toStrategy(d.copy(values = d.values + ("clock" to 0.0))).entry.model
        assertFalse("session_zone" in utc)
    }

    @Test fun theCandleExitsSwitchOnAtASensibleCountAndAreChecked() {
        val on = StrategyPlan.switched(null, StrategyPlan.Exit.CANDLES, true)
        assertEquals(20, on?.trailBars)
        assertTrue(StrategyPlan.isOn(on, StrategyPlan.Exit.CANDLES))
        val avg = StrategyPlan.switched(on, StrategyPlan.Exit.AVERAGE, true)
        assertEquals(5, avg?.closePastAverage)
        assertEquals(0, StrategyPlan.switched(avg, StrategyPlan.Exit.CANDLES, false)?.trailBars)
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1")
        assertNull(StrategyBuilder.problem(d.copy(exits = avg)))
        assertEquals("Stop behind recent candles: 2 to 250 candles", StrategyBuilder.problem(d.copy(exits = avg!!.copy(trailBars = 1))))
        assertEquals("Close past an average: 2 to 250 candles", StrategyBuilder.problem(d.copy(exits = avg.copy(closePastAverage = 251))))
        val st = StrategyBuilder.toStrategy(d.copy(exits = avg))
        assertEquals(avg, StrategyBuilder.fromStrategy(st)!!.exits)
    }

    @Test fun partialPointsAreSuggestedAndChecked() {
        val pts = PartialWords.suggest(buy = true, entry = 3885.85, stop = 3879.51, target = 3898.05, pip = 0.1)
        assertEquals(2, pts.size)
        assertTrue(pts[0].price > 3885.85 && pts[1].price > pts[0].price && pts[1].price < 3898.05)
        assertNull(PartialWords.problem(true, 3885.85, pts))
        assertNotNull(PartialWords.problem(true, 3885.85, listOf(PartialPoint(3880.0, 50.0))))
        assertNotNull(PartialWords.problem(true, 3885.85, listOf(PartialPoint(3890.0, 60.0), PartialPoint(3895.0, 40.0))))
    }

    @Test fun dailyIndexSetupsBuyOnlyOnDailyIndexCandles() {
        for (id in StrategyBuilder.DAILY_INDEX) {
            val d = StrategyBuilder.draft(id, "SP500", "D1", "Index")
            assertNull(StrategyBuilder.problem(d))
            val s = StrategyBuilder.toStrategy(d)
            assertEquals(true, s.entry.model["long_only"]?.jsonPrimitive?.content?.toBoolean())
            assertEquals(id, s.entry.model["setup"]?.jsonPrimitive?.content)
            assertNotNull("not on H4", StrategyBuilder.problem(d.copy(timeframe = "H4")))
            assertNotNull("not on gold", StrategyBuilder.problem(d.copy(market = "XAUUSD")))
            assertNotNull("not with a non-index beside it", StrategyBuilder.problem(d.copy(alsoMarkets = listOf("EURUSD"))))
            assertNull(StrategyBuilder.problem(d.copy(market = "USTEC", alsoMarkets = listOf("GER40"))))
            // Not offered where it cannot run; kept when a saved one uses it.
            assertFalse(StrategyBuilder.offered(null, "H1", listOf("SP500")).any { it.id == id })
            assertFalse(StrategyBuilder.offered(null, "D1", listOf("XAUUSD")).any { it.id == id })
            assertTrue(StrategyBuilder.offered(null, "D1", listOf("NAS100")).any { it.id == id })
            assertTrue(StrategyBuilder.offered(id, "H1", listOf("XAUUSD")).any { it.id == id })
        }
        // One saved selling too is not the builder's: it keeps its own settings.
        val s = StrategyBuilder.toStrategy(StrategyBuilder.draft("turn_of_month", "SP500", "D1", "x"))
        val selling = s.copy(entry = s.entry.copy(model = kotlinx.serialization.json.JsonObject(s.entry.model - "long_only")))
        assertNull(StrategyBuilder.fromStrategy(selling))
    }

    @Test fun timeExitAndEntryGuardsSaveAndAreChecked() {
        val d = StrategyBuilder.draft("breakout", "XAUUSD", "H1", "x")
        val g = StrategyBuilder.EntryGuards(spreadGuardK = 3.0, rolloverGuard = true, openGuardMinutes = 15, gapGuardAtr = 1.5, volTargetPct = 10.0, volMaxLeverage = 2.0)
        val s = StrategyBuilder.toStrategy(d.copy(guards = g, exits = StrategyPlan.switched(null, StrategyPlan.Exit.AFTER, true)))
        assertEquals(3.0, s.spreadGuardK, 0.0); assertTrue(s.rolloverGuard); assertEquals(15, s.openGuardMinutes)
        assertEquals(5, s.exits?.exitAfterBars)
        val text = json.encodeToString(Strategy.serializer(), s)
        assertTrue(text.contains("\"exit_after_bars\":5") && text.contains("\"rollover_guard\":true") && text.contains("\"vol_max_leverage\":2.0"))
        assertEquals(g, StrategyBuilder.fromStrategy(s)!!.guards)
        // Off is left out, as the engine writes it.
        val off = json.encodeToString(Strategy.serializer(), StrategyBuilder.toStrategy(d))
        assertFalse(off.contains("spread_guard_k") || off.contains("exit_after_bars"))
        assertNotNull(StrategyBuilder.problem(d.copy(guards = g.copy(spreadGuardK = 0.5))))
        assertNotNull(StrategyBuilder.problem(d.copy(guards = g.copy(openGuardMinutes = 2000))))
        assertNotNull(StrategyBuilder.problem(d.copy(guards = g.copy(volMaxLeverage = 101.0))))
        assertNotNull(StrategyPlan.problem(StrategyExits(exitAfterBars = 251)))
    }
}
