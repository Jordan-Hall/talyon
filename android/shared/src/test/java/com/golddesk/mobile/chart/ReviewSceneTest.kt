package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.double
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * The review's pure logic against the fixture gd-core's market_review test
 * writes: the same
 * marks, the same words, as the engine.
 */
class ReviewSceneTest {
    private val doc: JsonObject = Json.parseToJsonElement(
        listOf("../../fixtures/trade-review-btc.json", "fixtures/trade-review-btc.json")
            .map(::File).first { it.isFile }.readText(),
    ).jsonObject
    private val bars = doc["bars"]!!.jsonArray.map { b ->
        val o = b.jsonObject
        CoreBar(o["time"]!!.jsonPrimitive.long, o["open"]!!.jsonPrimitive.double, o["high"]!!.jsonPrimitive.double, o["low"]!!.jsonPrimitive.double, o["close"]!!.jsonPrimitive.double, 0.0)
    }
    private val times = LongArray(bars.size) { bars[it].time }
    private val r = doc["review"]!!.jsonObject
    private fun num(key: String) = r[key]!!.jsonPrimitive.double
    private val openTime = r["openTime"]!!.jsonPrimitive.long
    private val closeTime = r["closeTime"]!!.jsonPrimitive.long
    private val review = TradeReview(
        symbol = "BTCUSD", isBuy = true, openTime = openTime, closeTime = closeTime, entry = num("entry"), exit = num("exit"), stop = num("stop"),
        targets = listOf(85_400.0), net = num("net"),
        marks = buildList {
            add(TradeMark(MarkKind.ENTRY, openTime, num("entry"), 0.02))
            for (p in r["partials"]!!.jsonArray) add(TradeMark(MarkKind.PARTIAL, p.jsonObject["time"]!!.jsonPrimitive.long, p.jsonObject["price"]!!.jsonPrimitive.double, 0.01))
            add(TradeMark(MarkKind.EXIT, closeTime, num("exit"), 0.01))
        },
        stopChanges = r["stopChanges"]!!.jsonArray.map { StopChange(it.jsonObject["time"]!!.jsonPrimitive.long, it.jsonObject["price"]!!.jsonPrimitive.double) },
    )
    private val structure = ReviewScene.decode(doc["expected"].toString())

    @Test
    fun pricesAndRReadAsPeopleWriteThem() {
        assertEquals("85,300", ReviewScene.price(85_300.0, 2))
        assertEquals("85,134.26", ReviewScene.price(85_134.26, 2))
        assertEquals("2,650.45", ReviewScene.price(2650.45, 2))
        assertEquals("1.08420", ReviewScene.price(1.0842, 5))
        assertEquals("1,000", ReviewScene.price(999.999, 2))
        assertEquals("−41.50", ReviewScene.price(-41.5, 2))
        assertEquals(listOf("+2.1R", "−1R", "0R", "+2R"), listOf(2.1, -1.0, 0.04, 1.96).map(ReviewScene::r))
    }

    @Test
    fun theRequestNamesTheTradeByItsCandlesAndTheAnswerReadsTheEnginesMarks() {
        val request = Json.parseToJsonElement(ReviewScene.request(bars, true, 150, 174, 84_980.0, 2)).jsonObject
        val trade = request["trade"]!!.jsonObject
        assertEquals(150, trade["entry_index"]!!.jsonPrimitive.int)
        assertEquals(174, trade["exit_index"]!!.jsonPrimitive.int)
        assertEquals(bars.size, request["bars"]!!.jsonArray.size)
        assertTrue("exit_index" !in Json.parseToJsonElement(ReviewScene.request(bars, true, 150, null, 84_980.0, 2)).jsonObject["trade"]!!.jsonObject)
        assertEquals(
            listOf(true to "Liquidity", true to "Swept", true to "Support", true to "CHoCH ▲", true to "Resistance",
                false to "BOS ▲", false to "Now support", false to "BOS ▲", false to "Taken"),
            structure.focus.map { it.setup to it.label },
        )
        assertTrue(structure.focus.any { it.caption == "CHoCH ▲ — buyers took control" })
        assertTrue(runCatching { ReviewScene.decode("""{"ok":false,"error":"invalid_trade"}""") }.isFailure)
    }

    @Test
    fun atMostFiveMarksShowAndATakenMarkFadesForThreeCandlesThenGoes() {
        for (cursor in 1..bars.size) {
            val shown = ReviewScene.shown(structure.focus, cursor)
            assertTrue(shown.size <= ReviewScene.MAX_ON_SCREEN)
            assertTrue(shown.all { it.focus.knownAt < cursor })
        }
        val resistance = structure.focus.first { it.label == "Resistance" }
        assertEquals(151, resistance.until)
        fun at(cursor: Int) = ReviewScene.shown(listOf(resistance), cursor).firstOrNull { it.focus == resistance }?.alpha
        assertEquals(listOf(1f, 0.35f, 0.35f, null), listOf(at(151), at(152), at(154), at(155)))
        assertTrue(ReviewScene.shown(structure.focus, 151).all { it.focus.setup })
        // Past the cap a past event goes before the liquidity still in play.
        assertEquals(listOf("Liquidity", "Support", "CHoCH ▲", "BOS ▲", "Now support"), ReviewScene.shown(structure.focus, 166).map { it.focus.label })
    }

    @Test
    fun aMarkAnimatesInOnlyWhenTheReplayStepsForwardOntoItsCandle() {
        val choch = structure.focus.first { it.label == "CHoCH ▲" }
        assertEquals(listOf(choch), ReviewScene.arrived(structure.focus, choch.knownAt, choch.knownAt + 1))
        assertEquals(emptyList<ReviewFocus>(), ReviewScene.arrived(structure.focus, choch.knownAt - 3, choch.knownAt + 1))
        assertEquals(emptyList<ReviewFocus>(), ReviewScene.arrived(structure.focus, choch.knownAt + 2, choch.knownAt + 1))
    }

    @Test
    fun theTradeIsAPositionToolWithAStopThatStepsToBreakeven() {
        val tool = PositionTool.of(review, times, times.size, 900, 2)!!
        assertEquals(150, tool.entryIndex)
        assertEquals(174, tool.exitIndex)
        assertEquals(listOf(150 to 84_780.0, 160 to 84_980.0), tool.stops)
        assertEquals("TP 85,400 · +2.1R", tool.targetLabel)
        assertEquals("SL 84,780 · −1R", tool.stopLabel(155))
        assertEquals(84_780.0, tool.stopAt(159)!!, 0.0)
        assertEquals("SL 84,980 · breakeven", tool.stopLabel(160))
        assertEquals("Exit 85,400 · +2.1R · +138.62", tool.exitLabel)
        assertEquals(true, tool.won)
        assertEquals(listOf(156, 158, 175, 175), listOf(151, 158, 175, 190).map { tool.blockEnd(it) })
        assertEquals("▲ Buy BTCUSD · +138.62", reviewHeadline(review))
        assertEquals("84,980 → 85,400", reviewSubline(review, 2))
        assertEquals(listOf("entry in 10 candles", "in the trade, candle 1", "in the trade, candle 6", "closed", "after the exit"),
            listOf(140, 150, 155, 174, 180).map { replayWhere(it + 1, tool) })
        assertEquals(0f, sliderFraction(0, 205)); assertEquals(1f, sliderFraction(204, 205))
    }

    @Test
    fun withoutAStopThereIsNoRedBlockAndNoR() {
        val tool = PositionTool.of(review.copy(stop = null, stopChanges = emptyList()), times, times.size, 900, 2)!!
        assertEquals(emptyList<Pair<Int, Double>>(), tool.stops)
        assertNull(tool.stopLabel(160))
        assertEquals("TP 85,400", tool.targetLabel)
        assertEquals("Exit 85,400 · +138.62", tool.exitLabel)
        val wrong = PositionTool.of(review.copy(stop = 85_100.0, stopChanges = emptyList()), times, times.size, 900, 2)!!
        assertEquals("TP 85,400", wrong.targetLabel)
        assertEquals("SL 85,100", wrong.stopLabel(160))
        val outside = PositionTool.of(review.copy(stopChanges = listOf(StopChange(closeTime + 3600, 85_000.0), StopChange(openTime + 900, 84_780.0))), times, times.size, 900, 2)!!
        assertEquals(listOf(150 to 84_780.0), outside.stops)
        assertNull(PositionTool.of(review.copy(marks = emptyList(), openTime = 1), times, times.size, 900, 2))
    }
}
