package com.golddesk.mobile

import com.golddesk.mobile.data.AlertDraft
import com.golddesk.mobile.data.AlertInfo
import com.golddesk.mobile.data.AlertList
import com.golddesk.mobile.data.AlertTrigger
import com.golddesk.mobile.data.FiredPriceAlert
import com.golddesk.mobile.data.PriceAlertWords
import com.golddesk.mobile.engine.EngineAlerts
import com.golddesk.mobile.hub.HubJson
import com.golddesk.mobile.ui.AlertForm
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Not run in this change (Gradle was owned by another build); run with :shared:testGolddeskDebugUnitTest. */
class PriceAlertsTest {
    @Test
    fun theHubsListDecodesWithEveryKindOfTrigger() {
        val list = HubJson.decodeFromString(AlertList.serializer(), """{"orderflow":true,"alerts":[
            {"id":"a","symbol":"XAUUSDm","trigger":{"type":"cross","level":2400.5,"direction":"up"},"repeat":"every","cooldown_ms":300000,
             "note":"London","sound":"chime","version":3,"status":"watching","fired_count":2,"last_fired_ms":9},
            {"id":"b","symbol":"BTCUSD","trigger":{"type":"pct_move","pct":1.5,"window_ms":3600000,"direction":"down"},"version":1,"status":"paused"},
            {"id":"c","symbol":"BTCUSD","trigger":{"type":"orderflow","event":"sweep"},"version":1,"status":"fired"}]}""")
        assertTrue(list.orderflow)
        assertEquals(2400.5, list.alerts[0].level!!, 0.0)
        assertNull("a % move has no line on the chart", list.alerts[1].level)
        assertEquals(AlertTrigger("cross", level = 2410.0, direction = "up"), list.alerts[0].movedTo(2410.0).trigger)
        assertEquals("Gold crosses up 2400.5", PriceAlertWords.describe("XAUUSDm", list.alerts[0].trigger))
        assertEquals("Bitcoin moves down 1.5% within 1 hour", PriceAlertWords.describe("BTCUSD", list.alerts[1].trigger))
        assertEquals("Bitcoin: a sweep in the order flow", PriceAlertWords.describe("BTCUSD", list.alerts[2].trigger))
        assertEquals("○ Paused", PriceAlertWords.status(list.alerts[1].status))
    }

    @Test
    fun orderFlowAlertsPausedForAStoppedFeedSaySoAndThePauseIsOneNotice() {
        val list = HubJson.decodeFromString(AlertList.serializer(), """{"orderflow":true,"alerts":[
            {"id":"s","symbol":"BTCUSD","trigger":{"type":"orderflow","event":"sweep"},"version":1,"status":"watching","flow_paused":true,"flow_note":"Paused: no live order flow"},
            {"id":"g","symbol":"XAUUSD","trigger":{"type":"above","level":2400},"version":1,"status":"watching"}]}""")
        assertTrue(list.alerts[0].flowPaused)
        assertEquals("○ Paused: no live order flow", PriceAlertWords.status(list.alerts[0]))
        assertEquals("● Watching", PriceAlertWords.status(list.alerts[1]))
        // The member's own pause reads as before.
        assertEquals("○ Paused", PriceAlertWords.status(list.alerts[0].copy(status = "paused")))
        val push = """{"event_id":0,"channel_id":0,"kind":"alert_pause","title":"Order-flow alerts paused","body":"Live order flow has stopped, so your order-flow alerts are paused. They start again by themselves when it is back."}"""
        assertEquals("Order-flow alerts paused", PriceAlertWords.pausePush(push)?.first)
        assertNull("not a price alert", FiredPriceAlert.fromPush(push))
        assertNull(PriceAlertWords.pausePush("""{"kind":"price_alert","title":"x","body":"y"}"""))
        assertEquals("Strategies" to "BTC flow reads live order flow, and the live Bitcoin order flow has stopped. You can switch it on when it is back.",
            com.golddesk.mobile.engine.plainWarning("BTC flow reads live order flow, and the live Bitcoin order flow has stopped. You can switch it on when it is back."))
        assertEquals("Strategies", com.golddesk.mobile.engine.plainWarning("Live order flow for Bitcoin is back. You can switch BTC flow on again now.")!!.first)
    }

    @Test
    fun aDraftIsRefusedUntilAWatcherCanCheckIt() {
        val base = AlertDraft(symbol = "XAUUSD", trigger = AlertTrigger("above", level = 2400.0))
        assertNull(PriceAlertWords.problem(base))
        assertEquals("Enter the price to watch.", PriceAlertWords.problem(base.copy(trigger = AlertTrigger("cross", level = null))))
        assertEquals("Order-flow alerts work on Bitcoin for now: gold's order flow is read on your phone, not by the engine.", PriceAlertWords.problem(base.copy(trigger = AlertTrigger("orderflow", event = "sweep"))))
        assertEquals("Choose a sound.", PriceAlertWords.problem(base.copy(sound = "siren")))
        assertNull(PriceAlertWords.problem(base.copy(symbol = "BTCUSD", trigger = AlertTrigger("orderflow", event = "iceberg"))))
    }

    @Test
    fun theFormRoundTripsAnAlert() {
        val alert = AlertInfo(id = "a", symbol = "XAUUSD", trigger = AlertTrigger("cross", level = 2400.0, direction = "down"),
            repeat = "every", cooldownMs = 120_000, note = "n", sound = "bell")
        val draft = AlertForm.of(alert, now = 0).draft(now = 0)
        assertEquals(alert.draft().copy(id = null), draft)
        assertEquals(AlertTrigger("pct_move", pct = 2.0, windowMs = 900_000, direction = "either"),
            AlertForm("XAUUSD", type = "pct_move", pct = "2", windowMs = 900_000).draft(0).trigger)
    }

    @Test
    fun theEnginesEventAndTheHubsPushBecomeOneNotification() {
        val event = Json.parseToJsonElement("""{"type":"price_alert","id":"a","version":2,"trigger_id":"a:2:99","symbol":"XAUUSD","level":2400.0,
            "price":2401.0,"upward":true,"at_ms":99,"title":"Gold price alert","body":"Price crossed above 2400. Now 2401.","sound":"silent"}""").jsonObject
        val fired = FiredPriceAlert.fromEvent(event)!!
        assertEquals(listOf("a", "a:2:99", "XAUUSD", "silent"), listOf(fired.id, fired.triggerId, fired.symbol, fired.sound))
        assertEquals(2L, fired.version)
        val push = FiredPriceAlert.fromPush("""{"event_id":0,"channel_id":0,"kind":"price_alert","title":"Gold price alert","body":"b",
            "alert":{"id":"a","symbol":"XAUUSDm","trigger_id":"hub:a:2:5","sound":"default"}}""")!!
        assertEquals("XAUUSDm", push.symbol)
        assertNull("a signal push is not an alert", FiredPriceAlert.fromPush("""{"event_id":9,"channel_id":-5,"kind":"call","title":"VIP","body":"BUY"}"""))
    }

    @Test
    fun alertNotificationsHaveTheirOwnIdBlock() {
        val id = EngineAlerts.priceAlertId("a:2:99")
        assertTrue(EngineAlerts.isPriceAlertId(id))
        assertFalse("never a live call's id", EngineAlerts.isLiveCallId(id))
        assertFalse("never a hub signal's id", EngineAlerts.isHubSignalId(id))
    }

    @Test
    fun oneMarketAcrossBrokerSpellings() {
        assertEquals("XAUUSD", PriceAlertWords.canonical("xauusd.m"))
        assertTrue(PriceAlertWords.sameMarket("XAUUSDm", "XAUUSD"))
        assertFalse(PriceAlertWords.sameMarket("BTCUSD", "XAUUSD"))
    }

    @Test
    fun theBackstopLineNamesTheBrand() {
        assertEquals("If your phone is off, TMT's server watches your alerts with its own prices; they can differ slightly from your broker's.",
            PriceAlertWords.backstop("TMT"))
    }

    /**
     * 1.0.46 closed the app on Price alerts with an account on the native
     * transport: its specs are every symbol the broker lists, the form drew a
     * button for each, and the row's width (337952 px for 1,500 symbols)
     * could not be measured ("Can't represent a width ... in Constraints").
     */
    @org.junit.Test fun theAlertFormOffersAFewMarketsNeverEveryBrokerSymbol() {
        val broker = (0 until 1500).map { "SYM%03d.r".format(it) } + listOf("XAUUSD.r", "BTCUSD.r")
        org.junit.Assert.assertEquals(listOf("XAUUSD.r", "BTCUSD.r"), PriceAlertWords.formMarkets(broker, listOf("XAUUSD.r", "BTCUSD.r"), emptySet()))
        org.junit.Assert.assertEquals(listOf("XAUUSD.r", "BTCUSD.r"), PriceAlertWords.formMarkets(broker, emptyList(), setOf("BTCUSD.r", "XAUUSD.r")))
        org.junit.Assert.assertEquals(listOf("XAUUSD.r", "BTCUSD.r"), PriceAlertWords.formMarkets(broker, emptyList(), emptySet()))
        org.junit.Assert.assertTrue(PriceAlertWords.formMarkets(broker.filter { it.startsWith("SYM") }, emptyList(), emptySet()).size <= 12)
    }
}
