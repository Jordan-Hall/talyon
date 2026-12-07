package com.golddesk.mobile.ui

import com.golddesk.mobile.data.LibraryStrategy
import com.golddesk.mobile.data.MarketResult
import com.golddesk.mobile.data.CoreSettings
import com.golddesk.mobile.data.RunMode
import com.golddesk.mobile.data.StrategyBuilder
import com.golddesk.mobile.data.mode
import com.golddesk.mobile.data.withMode
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class StrategyLibraryTest {
    private val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true; explicitNulls = false }

    /** The engine's own library file, as the phone receives it from /strategies/library. */
    private val library: List<LibraryStrategy> by lazy {
        val f = listOf("../../crates/talyon-core/src/rules/strategy_library.json", "../crates/talyon-core/src/rules/strategy_library.json")
            .map(::File).first { it.exists() }
        json.decodeFromString(ListSerializer(LibraryStrategy.serializer()), f.readText())
    }

    @Test fun resultsReadShortSoFiveMarketsFitAPhone() {
        assertEquals("+58R", LibraryWords.shortR(58.0))
        assertEquals("−44R", LibraryWords.shortR(-44.004))
        assertEquals("−4.9R", LibraryWords.shortR(-4.88))
        assertEquals("0R", LibraryWords.shortR(0.01))
    }

    /** The named systems the builder now has a template for, and the template each opens in. */
    private val named = mapOf("lib_connors_rsi2" to "rsi_pullback", "lib_bollinger_squeeze" to "bollinger_squeeze",
        "lib_orb_us" to "opening_range", "lib_orb_dax" to "opening_range", "lib_inside_bar" to "inside_bar")

    /** The engine's per-timeframe changes (strategy_library.json `on_timeframe`), which the desk serves as variants. */
    private val onTimeframe = mapOf(
        ("lib_orb_us" to "M5") to mapOf("session_range_minutes" to JsonPrimitive(15)),
        ("lib_orb_dax" to "M5") to mapOf("session_range_minutes" to JsonPrimitive(15)),
        ("lib_inside_bar" to "H4") to mapOf("fast" to JsonPrimitive(30), "slow" to JsonPrimitive(120)),
    )

    @Test fun everyReadyMadeStrategyOpensInTheBuilderWithNothingToFix() {
        assertTrue(library.size >= 8)
        for (s in library) {
            // The library screen offers each one only on its own markets (forMarket): an order-flow
            // check is Bitcoin-only, so those list BTCUSD alone and the builder would refuse them elsewhere.
            for (market in listOf("XAUUSD", "BTCUSD", "NAS100", "GER40", "SP500").filter(s::forMarket)) {
                val st = LibraryWords.strategyFor(s, market, "s1")
                assertFalse(st.enabled)
                assertTrue("${s.id}: on Alert when turned on", st.alert)
                assertEquals(listOf(market), st.symbols)
                val d = StrategyBuilder.fromStrategy(st) ?: continue
                if (st.tpR <= 0.0 && st.exits != null) continue
                assertNull("${s.id} on $market: ${StrategyBuilder.problem(d)}", StrategyBuilder.problem(d))
                assertEquals("${s.id}: the builder keeps its entry", st.entry.kind, StrategyBuilder.toStrategy(d).entry.kind)
            }
        }
    }

    @Test fun orderFlowStrategiesAreOfferedOnBitcoinAlone() {
        val flow = library.filter { s -> s.strategy.confirmations.orEmpty().any { it.kind == "flow" } }
        assertTrue("the library still has order-flow strategies", flow.isNotEmpty())
        for (s in flow) {
            assertEquals(s.id, listOf("BTCUSD"), listOf("XAUUSD", "BTCUSD", "NAS100", "GER40", "SP500").filter(s::forMarket))
            assertNotNull(s.id, StrategyBuilder.problem(StrategyBuilder.fromStrategy(LibraryWords.strategyFor(s, "XAUUSD", "s1"))!!))
        }
    }

    @Test fun eachNamedSystemRoundTripsThroughTheBuilderOnEveryTimeframeItOffers() {
        for ((id, template) in named) {
            val s = library.single { it.id == id }
            val market = s.markets.firstOrNull() ?: "NAS100"
            for (tf in s.offered) {
                val base = LibraryWords.strategyFor(s, market, "n", tf = tf)
                // gd-core's ATR and pips stops have no padding (StopMode::Atr { multiple }): the phone's default
                // pad_atr on them is dropped by the engine, and the builder writes none.
                val stop = if (base.stop.mode in setOf("atr", "pips")) base.stop.copy(padAtr = null) else base.stop
                val st = base.copy(timeframe = tf, stop = stop, entry = base.entry.copy(model = JsonObject(base.entry.model + onTimeframe[id to tf].orEmpty())))
                val d = StrategyBuilder.fromStrategy(st)
                assertNotNull("$id on $tf opens in the builder", d)
                assertEquals("$id on $tf", template, d!!.template)
                assertNull("$id on $tf: ${StrategyBuilder.problem(d)}", StrategyBuilder.problem(d))
                val back = StrategyBuilder.toStrategy(d)
                assertEquals("$id on $tf: the engine gets the same entry", st.entry, back.entry)
                assertEquals("$id on $tf: stop", st.stop, back.stop)
                assertEquals("$id on $tf: target", st.tpR, back.tpR, 0.0)
                assertEquals("$id on $tf: exits", st.exits, back.exits)
                assertEquals("$id on $tf: wait after a trade", st.cooldownBars, back.cooldownBars)
                assertEquals("$id on $tf: builder, engine, builder", d, StrategyBuilder.fromStrategy(back))
            }
        }
    }

    @Test fun theNamedSystemsKeepTheirOwnExitsThroughTheBuilder() {
        val turtle = library.single { it.id == "lib_turtle_system2" }
        assertEquals(listOf("D1"), turtle.offered)
        val st = LibraryWords.strategyFor(turtle, "XAUUSD", "t")
        assertEquals(20, st.exits?.trailBars)
        assertEquals("the builder keeps the 20-day stop", 20, StrategyBuilder.toStrategy(StrategyBuilder.fromStrategy(st)!!).exits?.trailBars)
        val connors = library.single { it.id == "lib_connors_rsi2" }
        assertEquals(5, LibraryWords.strategyFor(connors, "XAUUSD", "c").exits?.closePastAverage)
        assertEquals("H4 and D1", LibraryWords.timeframesLine(connors))
        assertEquals("M15 to D1", LibraryWords.timeframesLine(library.single { it.id == "lib_bollinger_squeeze" }))
        assertEquals(listOf("GER40"), library.single { it.id == "lib_orb_dax" }.markets)
    }

    @Test fun eachTimeframeUsesTheEnginesVersionAndAMarketWithoutCandlesSaysSo() {
        val m15 = com.golddesk.mobile.data.Strategy(id = "x", timeframe = "M15")
        val h1 = com.golddesk.mobile.data.Strategy(id = "x", timeframe = "H1")
        val s = LibraryStrategy(id = "x", name = "X", timeframe = "H1", timeframes = listOf("M15", "H1"), strategy = h1,
            variants = mapOf("M15" to m15, "H1" to h1),
            results = listOf(MarketResult(symbol = "XAUUSD", timeframe = "M15", verdict = "holds", totalR = 9.0)),
            byTimeframe = listOf(MarketResult(symbol = "XAUUSD", timeframe = "M15", verdict = "holds", totalR = 9.0),
                MarketResult(symbol = "XAUUSD", timeframe = "H1", verdict = "loses", totalR = -3.0),
                MarketResult(symbol = "NAS100", timeframe = "M15", verdict = "no_history"),
                MarketResult(symbol = "NAS100", timeframe = "H1", verdict = "too_few", totalR = 1.0)))
        assertEquals("M15", LibraryWords.strategyFor(s, "XAUUSD", "a", tf = "M15").timeframe)
        assertEquals("H1", LibraryWords.strategyFor(s, "XAUUSD", "a").timeframe)
        assertEquals(RunMode.ALERT, LibraryWords.trial(s, "XAUUSD", "a", tf = "M15").mode)
        assertEquals(-3.0, s.resultOn("XAUUSD", "H1")!!.totalR, 0.0)
        assertEquals("No history yet", LibraryWords.verdict(s.resultOn("NAS100", "M15")!!.verdict))
        assertEquals("M15", s.bestOn("XAUUSD")?.timeframe)
        assertNull("no market result: nothing best", s.bestOn("NAS100"))
        assertEquals("the page opens on the timeframe that did best", "M15", LibraryWords.leadTimeframe(s))
    }

    @Test fun anOlderDesksLibraryStillReads() {
        val old = json.decodeFromString(LibraryStrategy.serializer(),
            """{"id":"lib_x","name":"X","timeframe":"H1","strategy":{"id":"a","timeframe":"H1"},"results":[{"symbol":"XAUUSD","timeframe":"H1","verdict":"holds","total_r":4.0}]}""")
        assertEquals(listOf("H1"), old.offered)
        assertTrue(old.forMarket("BTCUSD"))
        assertEquals(4.0, old.resultOn("XAUUSD", "H1")!!.totalR, 0.0)
        assertEquals("H1", LibraryWords.strategyFor(old, "XAUUSD", "a").timeframe)
        assertEquals("an older result names no costs", "After the spread.", LibraryWords.costsLine(old.resultOn("XAUUSD", "H1")!!))
        assertEquals("After the spread and swap. No commission.", LibraryWords.costsLine(MarketResult(costs = "spread and swap")))
    }

    @Test fun cryptoTradesEveryDayAndTheRestOnWeekdays() {
        val s = library.first()
        assertEquals(List(7) { true }, LibraryWords.strategyFor(s, "BTCUSD", "a").session.days)
        assertFalse(LibraryWords.strategyFor(s, "XAUUSD", "a").session.days[5])
    }

    @Test fun strategiesThatHeldOnAMarketComeFirst() {
        fun lib(id: String, vararg v: Pair<String, Double>) = LibraryStrategy(id = id, results = v.map { MarketResult(symbol = "XAUUSD", verdict = it.first, totalR = it.second) })
        val ordered = LibraryWords.ordered(listOf(lib("a", "mixed" to 50.0), lib("b", "holds" to 10.0), lib("c", "loses" to -5.0)))
        assertEquals(listOf("b", "a", "c"), ordered.map { it.id })
        assertEquals("Held both halves", LibraryWords.verdict("holds"))
    }

    @Test fun onlyAProvenResultIsGreen() {
        assertEquals(Palette.up, LibraryWords.verdictColour("proven"))
        assertEquals("held both halves but not proven: amber, not green", WarnAmber, LibraryWords.verdictColour("holds"))
        assertEquals(WarnAmber, LibraryWords.verdictColour("mixed"))
        assertEquals(Palette.down, LibraryWords.verdictColour("loses"))
        // The legend names each colour once, in three words or fewer.
        assertEquals(listOf("Passed OOS", "Unverified", "Lost", "Too few trades"), LibraryWords.LEGEND.map(LibraryWords::verdict))
        assertTrue(LibraryWords.LEGEND.all { LibraryWords.verdict(it).split(' ').size <= 3 })
    }

    @Test fun aReadyMadeStrategyNeverStartsOnAuto() {
        val s = library.first()
        val st = LibraryWords.trial(s, "XAUUSD", "lib1")
        assertTrue("it starts on", st.enabled)
        assertTrue("it starts on Alert", st.alert)
        assertEquals(RunMode.ALERT, st.mode)
        // Even handed an Auto copy, the one path that turns it on saves it on Alert, with its market watched.
        val auto = st.withMode(RunMode.AUTO)
        assertFalse(auto.alert)
        val saved = LibraryWords.startOnAlert(CoreSettings(), auto)
        val on = saved.strategies.single { it.id == "lib1" }
        assertTrue(on.enabled)
        assertEquals("a ready-made strategy is never saved on Auto", RunMode.ALERT, on.mode)
        assertTrue("its market is watched, so it gets prices", "XAUUSD" in saved.symbols)
        // Saving it again over an existing copy still lands on Alert.
        assertTrue(LibraryWords.startOnAlert(saved, auto).strategies.single { it.id == "lib1" }.alert)
    }

    @Test fun provenOnlyWhenTheResultSaysSoAndProvenComesFirst() {
        val held = MarketResult(symbol = "XAUUSD", verdict = "holds", totalR = 30.0)
        val proven = MarketResult(symbol = "BTCUSD", verdict = "holds", totalR = 8.0, proven = true)
        assertEquals("holds", held.shown)
        assertEquals("Passed OOS", LibraryWords.verdict(proven.shown))
        val a = LibraryStrategy(id = "a", results = listOf(held))
        val b = LibraryStrategy(id = "b", results = listOf(held.copy(totalR = 1.0), proven))
        assertFalse(LibraryWords.proven(a))
        assertTrue(LibraryWords.proven(b))
        assertEquals(listOf("b", "a"), LibraryWords.ordered(listOf(a, b)).map { it.id })
        assertEquals("BTCUSD", LibraryWords.lead(b)?.symbol)
        // An older desk sends no "proven": it reads as not proven.
        assertFalse(json.decodeFromString(MarketResult.serializer(), """{"symbol":"XAUUSD","verdict":"holds"}""").proven)
        assertTrue(json.decodeFromString(MarketResult.serializer(), """{"symbol":"XAUUSD","verdict":"holds","proven":true}""").proven)
    }

    @Test fun aCardTriesItsBestOfferedMarketThatDidNotLose() {
        fun r(sym: String, v: String, total: Double) = MarketResult(symbol = sym, verdict = v, totalR = total)
        val s = LibraryStrategy(id = "x", results = listOf(r("XAUUSD", "loses", -4.0), r("NAS100", "holds", 12.0), r("BTCUSD", "mixed", 20.0)))
        assertEquals("NAS100" to "NAS100.r", LibraryWords.trialMarket(s, listOf("XAUUSD", "NAS100.r", "BTCUSD")) { true }?.let { it.first.symbol to it.second })
        // The held market is not offered in this app: the next best that did not lose.
        assertEquals("BTCUSD", LibraryWords.trialMarket(s, listOf("XAUUSD", "NAS100", "BTCUSD")) { it != "NAS100" }?.second)
        // Only a lost market is offered: no try, the card opens the strategy instead.
        assertNull(LibraryWords.trialMarket(s, listOf("XAUUSD")) { true })
    }

    @Test fun aMarketThisBrokerDoesNotListCannotBeChosen() {
        assertEquals("NAS100.r", LibraryWords.brokerSymbol("NAS100", listOf("XAUUSD", "NAS100.r")))
        assertEquals("US500", LibraryWords.brokerSymbol("SP500", listOf("US500")))
        assertNull(LibraryWords.brokerSymbol("GER40", listOf("XAUUSD")))
    }

    @Test fun filterAndSortBySearchMarketTimeframeStatusAndBacktestMetrics() {
        val a = LibraryStrategy(
            id = "a",
            name = "Opening Range Breakout",
            family = "Breakout",
            timeframe = "M15",
            timeframes = listOf("M5", "M15"),
            results = listOf(
                MarketResult(symbol = "XAUUSD", timeframe = "M15", verdict = "holds", proven = true, totalR = 14.0, trades = 45, wins = 24, profitFactor = 1.65, maxDrawdownR = 4.2),
                MarketResult(symbol = "BTCUSD", timeframe = "M15", verdict = "loses", proven = false, totalR = -5.0, trades = 30, wins = 10, profitFactor = 0.80, maxDrawdownR = 9.0),
            ),
            byTimeframe = listOf(
                MarketResult(symbol = "XAUUSD", timeframe = "M5", verdict = "mixed", proven = false, totalR = 4.0, trades = 80, wins = 36, profitFactor = 1.12, maxDrawdownR = 6.0),
                MarketResult(symbol = "XAUUSD", timeframe = "M15", verdict = "holds", proven = true, totalR = 14.0, trades = 45, wins = 24, profitFactor = 1.65, maxDrawdownR = 4.2),
                MarketResult(symbol = "BTCUSD", timeframe = "M15", verdict = "loses", proven = false, totalR = -5.0, trades = 30, wins = 10, profitFactor = 0.80, maxDrawdownR = 9.0),
            ),
        )
        val b = LibraryStrategy(
            id = "b",
            name = "Fair Value Gap Retest",
            family = "Reversal",
            timeframe = "H1",
            timeframes = listOf("M15", "H1", "H4"),
            results = listOf(
                MarketResult(symbol = "XAUUSD", timeframe = "H1", verdict = "holds", proven = false, totalR = 22.0, trades = 60, wins = 32, profitFactor = 1.40, maxDrawdownR = 7.5),
                MarketResult(symbol = "NAS100", timeframe = "H1", verdict = "holds", proven = false, totalR = 27.0, trades = 55, wins = 30, profitFactor = 1.90, maxDrawdownR = 3.1),
            ),
            byTimeframe = listOf(
                MarketResult(symbol = "XAUUSD", timeframe = "M15", verdict = "holds", proven = false, totalR = 9.0, trades = 90, wins = 45, profitFactor = 1.22, maxDrawdownR = 5.5),
                MarketResult(symbol = "XAUUSD", timeframe = "H1", verdict = "holds", proven = false, totalR = 22.0, trades = 60, wins = 32, profitFactor = 1.40, maxDrawdownR = 7.5),
                MarketResult(symbol = "NAS100", timeframe = "H1", verdict = "holds", proven = false, totalR = 27.0, trades = 55, wins = 30, profitFactor = 1.90, maxDrawdownR = 3.1),
            ),
        )
        val all = listOf(b, a)

        assertEquals(listOf("XAUUSD", "BTCUSD", "NAS100"), LibraryWords.availableMarkets(all))
        assertEquals(listOf("M5", "M15", "H1", "H4"), LibraryWords.availableTimeframes(all))

        // Search by name/family/market
        assertEquals(listOf("b"), LibraryWords.filterAndSort(all, LibraryFilter(query = "gap")).map { it.id })
        assertEquals(listOf("a"), LibraryWords.filterAndSort(all, LibraryFilter(query = "breakout")).map { it.id })
        assertEquals(listOf("b"), LibraryWords.filterAndSort(all, LibraryFilter(query = "nasdaq")).map { it.id })

        // Filter by timeframe & OOS status
        assertEquals(listOf("a"), LibraryWords.filterAndSort(all, LibraryFilter(timeframe = "M5")).map { it.id })
        assertEquals(listOf("a"), LibraryWords.filterAndSort(all, LibraryFilter(status = "passed")).map { it.id })
        assertEquals(listOf("b"), LibraryWords.filterAndSort(all, LibraryFilter(status = "unverified")).map { it.id })

        // Dynamic pair+TF focus result & sort modes
        assertEquals(14.0, LibraryWords.focusResult(a, market = "XAUUSD", timeframe = "M15")!!.totalR, 0.0)
        assertEquals(4.0, LibraryWords.focusResult(a, market = "XAUUSD", timeframe = "M5")!!.totalR, 0.0)
        assertEquals(listOf("a", "b"), LibraryWords.filterAndSort(all, LibraryFilter(market = "XAUUSD", timeframe = "M15", sort = LibrarySort.BEST_OOS)).map { it.id })
        assertEquals(listOf("b", "a"), LibraryWords.filterAndSort(all, LibraryFilter(sort = LibrarySort.HIGHEST_R)).map { it.id })
        assertEquals(listOf("b", "a"), LibraryWords.filterAndSort(all, LibraryFilter(sort = LibrarySort.PROFIT_FACTOR)).map { it.id })
        assertEquals(listOf("b", "a"), LibraryWords.filterAndSort(all, LibraryFilter(sort = LibrarySort.LOWEST_DD)).map { it.id })
        assertEquals(listOf("b", "a"), LibraryWords.filterAndSort(all, LibraryFilter(market = "XAUUSD", timeframe = "M15", sort = LibrarySort.MOST_TRADES)).map { it.id })
    }

    @Test fun confirmationBadgeAndConfirmedFilterMatchLibraryStrategies() {
        val confirmed = LibraryWords.filterAndSort(library, LibraryFilter(status = "confirmed"))
        assertTrue("at least 18 strategies require confirmation", confirmed.size >= 18)
        assertTrue(confirmed.all(LibraryWords::isConfirmed))

        val failedBreakBos = library.single { it.id == "lib_level_failed_break_bos" }
        assertTrue(LibraryWords.isConfirmed(failedBreakBos))
        assertEquals("✓ 2-step confirmed", LibraryWords.confirmationBadge(failedBreakBos))

        val bosObRetest = library.single { it.id == "lib_bos_ob_retest" }
        assertEquals("✓ 2-step + 2 checks", LibraryWords.confirmationBadge(bosObRetest))

        val bosRoom = library.single { it.id == "lib_bos_confirmed_room" }
        assertEquals("✓ 3 checks", LibraryWords.confirmationBadge(bosRoom))

        // Asset class filtering for Indices & Forex
        assertEquals("indices", LibraryWords.assetClassOf("NAS100"))
        assertEquals("indices", LibraryWords.assetClassOf("GER40"))
        assertEquals("forex", LibraryWords.assetClassOf("EURUSD"))
        assertEquals("metals", LibraryWords.assetClassOf("XAUUSD"))
        val indicesOnly = LibraryWords.filterAndSort(
            listOf(
                LibraryStrategy(id = "idx", results = listOf(MarketResult(symbol = "NAS100", verdict = "holds", totalR = 12.0))),
                LibraryStrategy(id = "fx", results = listOf(MarketResult(symbol = "EURUSD", verdict = "holds", totalR = 8.0))),
            ),
            LibraryFilter(assetClass = "indices"),
        )
        assertEquals(listOf("idx"), indicesOnly.map { it.id })
    }
}
