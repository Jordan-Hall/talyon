package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AssistantModelsTest {
    private fun order(body: String) =
        (AssistantModels.parse("""{"reading":"action","action":$body,"words":"w"}""") as AssistantReading.Action).action as AssistantAction.PrepareOrder

    @Test fun openChartWithAndWithoutTimeframe() {
        val r = AssistantModels.parse("""{"reading":"action","action":{"action":"open_chart","symbol":"XAUUSD","timeframe":"M15"},"words":"Open gold M15"}""")
        assertEquals(AssistantReading.Action(AssistantAction.OpenChart("XAUUSD", "M15"), "Open gold M15"), r)
        val bare = AssistantModels.parse("""{"reading":"action","action":{"action":"open_chart","symbol":"BTCUSD"},"words":"Open bitcoin"}""")
        assertEquals(AssistantAction.OpenChart("BTCUSD", null), (bare as AssistantReading.Action).action)
    }

    @Test fun unknownAndAskMapCorrectly() {
        assertEquals(AssistantReading.Unknown("I can't do that yet"), AssistantModels.parse("""{"reading":"unknown","message":"I can't do that yet"}"""))
        assertEquals(AssistantReading.Ask("At what price?"), AssistantModels.parse("""{"reading":"ask","question":"At what price?"}"""))
    }

    @Test fun unreadableAnswersAreUnknownNeverAnAction() {
        val unknown = AssistantReading.Unknown(AssistantModels.UNKNOWN_WORDS)
        assertEquals(unknown, AssistantModels.parse("not json"))
        assertEquals(unknown, AssistantModels.parse("""{"reading":"action","action":{"action":"close_all"},"words":"x"}"""))
        assertEquals(unknown, AssistantModels.parse("""{"reading":"action","action":{"action":"draw_level"},"words":"x"}"""))
        assertEquals(unknown, AssistantModels.parse("""{"reading":"action","action":{"action":"prepare_order","side":"hold"},"words":"x"}"""))
    }

    @Test fun simpleActionsMap() {
        fun act(body: String) = (AssistantModels.parse("""{"reading":"action","action":$body,"words":"w"}""") as AssistantReading.Action).action
        assertEquals(AssistantAction.AddStudy("ema:21"), act("""{"action":"add_study","study":"ema:21"}"""))
        assertEquals(AssistantAction.RemoveStudy("vwap"), act("""{"action":"remove_study","study":"vwap"}"""))
        assertEquals(AssistantAction.DrawLevel(3950.0), act("""{"action":"draw_level","price":3950.0}"""))
        assertEquals(AssistantAction.MarkPrice(3900.5), act("""{"action":"mark_price","price":3900.5}"""))
        assertEquals(AssistantAction.SetAlert(null, 3950.0, true), act("""{"action":"set_alert","price":3950.0,"above":true}"""))
        assertEquals(AssistantAction.SetAlert("XAUUSD", 3950.0, null), act("""{"action":"set_alert","symbol":"XAUUSD","price":3950.0}"""))
        assertEquals(AssistantAction.ShowPositions, act("""{"action":"show_positions"}"""))
        assertEquals(AssistantAction.ShowHistory, act("""{"action":"show_history"}"""))
        assertEquals(AssistantAction.ReadMarket("XAUUSD"), act("""{"action":"read_market","symbol":"XAUUSD"}"""))
        assertEquals(AssistantAction.StartRule("no trades on Friday"), act("""{"action":"start_rule","text":"no trades on Friday"}"""))
        assertEquals(AssistantAction.ToggleOverlay("fvg", true), act("""{"action":"toggle_overlay","overlay":"fvg","show":true}"""))
        assertEquals(AssistantAction.ToggleOverlay("structure", false), act("""{"action":"toggle_overlay","overlay":"structure","show":false}"""))
        assertEquals(AssistantAction.StartStrategy("gold H1 BOS with strong close"), act("""{"action":"start_strategy","text":"gold H1 BOS with strong close"}"""))
        assertEquals(AssistantAction.OpenPine("EMA 9 and 21 crossover"), act("""{"action":"open_pine","prompt":"EMA 9 and 21 crossover"}"""))
    }

    @Test fun prepareOrderWithMissingLotsNeverShowsALotsNumber() {
        val o = order("""{"action":"prepare_order","side":"buy","symbol":"XAUUSD"}""")
        assertNull(o.lots); assertNull(o.sl); assertNull(o.tp)
        val facts = AssistantModels.orderFacts(o, "Gold")
        assertEquals(listOf(AssistantFact("Buy", "Gold")), facts)
        assertTrue(facts.none { it.label == "Size" || it.value.contains("lot") })
        assertFalse(AssistantModels.canConfirmInBar(o))
        assertEquals(listOf("size", "stop"), AssistantModels.missingForOrder(o))
        assertTrue(AssistantModels.orderSentence(facts).none { it.isDigit() })
    }

    @Test fun lotsWithoutAStopAreNotAOneTapBar() {
        val o = order("""{"action":"prepare_order","side":"sell","symbol":"XAUUSD","lots":0.02}""")
        assertFalse(AssistantModels.canConfirmInBar(o))
        assertEquals(listOf("stop"), AssistantModels.missingForOrder(o))
    }

    @Test fun aRiskPercentOrderGoesToTheTicket() {
        val o = order("""{"action":"prepare_order","side":"buy","symbol":"XAUUSD","sl":3940.0,"risk_pct":1.0}""")
        assertFalse(AssistantModels.canConfirmInBar(o))
        assertEquals(emptyList<String>(), AssistantModels.missingForOrder(o))
    }

    @Test fun aFullOrderIsStatedExactlyAsRequested() {
        val o = order("""{"action":"prepare_order","side":"sell","symbol":"XAUUSD","lots":0.02,"sl":3960.0,"tp":3900.0}""")
        assertTrue(AssistantModels.canConfirmInBar(o))
        val facts = AssistantModels.orderFacts(o, "Gold", riskMoney = 12.5, currency = "USD")
        assertEquals(
            listOf(
                AssistantFact("Sell", "Gold"), AssistantFact("Size", "0.02 lots"), AssistantFact("Stop", "3960"),
                AssistantFact("Target", "3900"), AssistantFact("Risk in money", "$12.50"),
            ),
            facts,
        )
        assertEquals("Sell Gold, size 0.02 lots, stop 3960, target 3900, risk in money $12.50", AssistantModels.orderSentence(facts))
    }

    @Test fun riskMoneyIsLeftOutWhenItCannotBeWorkedOut() {
        val o = order("""{"action":"prepare_order","side":"buy","symbol":"XAUUSD","lots":1.0,"sl":3940.0}""")
        val facts = AssistantModels.orderFacts(o, "Gold", riskMoney = null)
        assertTrue(facts.none { it.label == "Risk in money" })
        assertEquals("1 lot", facts.first { it.label == "Size" }.value)
    }

    @Test fun studiesMapToTheChartsOwnKinds() {
        assertEquals(AssistantStudy.Average("ema", 21), AssistantModels.study("ema:21"))
        assertEquals(AssistantStudy.Average("sma", 200), AssistantModels.study("sma:200"))
        assertNull(AssistantModels.study("ema"))
        assertNull(AssistantModels.study("ema:1"))
        assertEquals(AssistantStudy.Vwap(false), AssistantModels.study("vwap"))
        assertEquals(AssistantStudy.Vwap(true), AssistantModels.study("vwap_week"))
        assertEquals(AssistantStudy.Rsi(14), AssistantModels.study("rsi"))
        assertEquals(AssistantStudy.Rsi(9), AssistantModels.study("rsi:9"))
        assertEquals(AssistantStudy.Bollinger, AssistantModels.study("bollinger"))
        assertEquals(AssistantStudy.Macd, AssistantModels.study("macd"))
        assertNull(AssistantModels.study("ichimoku"))
    }
}
