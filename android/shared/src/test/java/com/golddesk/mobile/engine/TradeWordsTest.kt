package com.golddesk.mobile.engine

import com.golddesk.mobile.data.CoreEvent
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class TradeWordsTest {
    private val scalps = "Alpha Desks & Rooms 2:0"

    @Before
    fun background() {
        AppVisibility.foreground = false
    }

    private fun ev(type: String, data: JsonObject) = CoreEvent(type, data)

    @Test
    fun aChannelsShortNameDropsItsDecoration() {
        assertEquals("Alpha Desks Rooms", TradeWords.shortChannel(scalps))
        assertEquals("ALPHA FORUM", TradeWords.shortChannel("ALPHA FORUM"))
        assertEquals("TT signals", TradeWords.shortChannel("TT signals"))
        assertEquals("Pro", TradeWords.shortChannel("Pro Signals 2:0").take(3))
    }

    @Test
    fun theChannelFollowsTheNewsOnlyWhenBothFit() {
        assertEquals("Gold buy placed · Alpha Desks Rooms", TradeWords.title("Gold buy placed", "Alpha Desks Rooms"))
        assertEquals("Pending gold order cancelled", TradeWords.title("Pending gold order cancelled", "Alpha Desks Rooms"))
        assertEquals("Gold stop moved", TradeWords.title("Gold stop moved", ""))
    }

    @Test
    fun aCancelledOrderLeadsWithWhatHappenedNotTheChannel() {
        val body = "Price reached the signal's target or stop before your buy at 4185.00 (0.02 lots) filled, so it was cancelled. Nothing was lost."
        val (title, text) = EngineAlerts.alertFor(ev("signal_managed", buildJsonObject {
            put("id", "bkt-1"); put("channel", scalps); put("what", body)
            put("title", "Pending gold order cancelled"); put("symbol", "XAUUSD")
        }), true)!!
        assertEquals("Pending gold order cancelled", title)
        assertEquals(body, text)
        assertEquals("Alpha Desks Rooms", TradeWords.source(buildJsonObject { put("channel", scalps) }))
    }

    @Test
    fun anOlderEnginesLineIsTidiedIntoASentence() {
        val (title, text) = EngineAlerts.alertFor(ev("signal_managed", buildJsonObject {
            put("id", "bkt-1"); put("channel", "Ox Pulses")
            put("what", "the move happened before the entry filled - cancelled 1 pending order(s)")
        }), true)!!
        assertEquals("Trade update · Ox Pulses", title)
        assertEquals("The move happened before the entry filled, cancelled 1 pending order.", text)
        assertEquals("Cancelled 2 unfilled orders.", TradeWords.sentence("cancelled 2 unfilled order(s)"))
        assertFalse(TradeWords.sentence("TP2 reached \u2014 cancelled 3 unfilled layer(s)").contains("\u2014"))
    }

    @Test
    fun aPlacedSignalSaysWhatWentOn() {
        val (title, text) = EngineAlerts.alertFor(ev("signal_placed", buildJsonObject {
            put("id", "bkt-1"); put("channel", scalps); put("title", "Gold buy placed"); put("symbol", "XAUUSD")
            put("summary", "Buy gold at 4185.00, 0.02 lots. Stop 4175.00, target 4195.00.")
        }), true)!!
        assertEquals("Gold buy placed · Alpha Desks Rooms", title)
        assertEquals("Buy gold at 4185.00, 0.02 lots. Stop 4175.00, target 4195.00.", text)
        val (old, _) = EngineAlerts.alertFor(ev("signal_placed", buildJsonObject {
            put("id", "bkt-1"); put("channel", scalps); put("summary", "BUY XAUUSD @ 4185.00  SL 4175.00")
        }), true)!!
        assertEquals("Signal placed · Alpha Desks Rooms", old)
    }

    @Test
    fun withTheAppOpenItsOwnBannerSpeaks() {
        AppVisibility.foreground = true
        assertNull(EngineAlerts.alertFor(ev("signal_managed", buildJsonObject {
            put("id", "b"); put("channel", scalps); put("what", "x"); put("title", "t")
        }), true))
    }

    @Test
    fun fillsAndClosesSayTheSizePriceAndResult() {
        assertEquals("Gold buy filled" to "Bought 0.02 lots of gold at 4185.00.", EngineAlerts.alertFor(ev("position_opened", buildJsonObject {
            put("ticket", 1); put("symbol", "XAUUSD"); put("side", "buy"); put("volume", 0.02); put("price", 4185.0)
        }), true))
        assertEquals("Bitcoin sell filled" to "Sold 1 lot of bitcoin at 64000.50.", EngineAlerts.alertFor(ev("position_opened", buildJsonObject {
            put("ticket", 1); put("symbol", "BTCUSD"); put("side", "sell"); put("volume", 1.0); put("price", 64000.5)
        }), true))
        assertEquals("Gold buy closed, -4.10 · ZQ Band Trader" to "Your gold buy of 0.02 lots closed with a loss of 4.10.",
            EngineAlerts.alertFor(ev("position_closed", buildJsonObject {
                put("ticket", 1); put("symbol", "XAUUSD"); put("side", "buy"); put("volume", 0.02); put("profit", -4.1); put("source", "ZQ Band Trader")
            }), true))
        val (title, text) = EngineAlerts.alertFor(ev("position_closed", buildJsonObject {
            put("ticket", 1); put("symbol", "XAUUSD"); put("side", "sell"); put("volume", 0.01); put("profit", 12.3); put("source", "")
        }), true)!!
        assertEquals("Gold sell closed, +12.30", title)
        assertEquals("Your gold sell of 0.01 lots closed with a profit of 12.30.", text)
    }

    @Test
    fun aWaitingSignalLeadsWithTheMarketAndSaysTheRisk() {
        val (title, body) = TradeWords.waiting(scalps, "Buy gold at 4185.00, 0.02 lots.", 12.3, "Gold buy signal waiting")
        assertEquals("Gold buy signal waiting", title)
        assertEquals("Buy gold at 4185.00, 0.02 lots.\nRisk if the stop is hit: 12.30", body)
        assertEquals("New signal · Ox Pulses", TradeWords.waiting("Ox Pulses", "s", 0.0).first)
    }

    @Test
    fun waitingNotificationAlwaysIncludesChannelEvenWhenTitleIsLong() {
        val notice = TradeWords.waitingNotification(
            channel = "ONYX — ALPHA FORUM",
            summary = "Buy gold at 4185.00, 0.02 lots.",
            risk = 12.3,
            headline = "Gold buy signal waiting",
        )
        assertEquals("ONYX ALPHA FORUM", notice.channelTag)
        assertTrue(notice.collapsed.startsWith("ONYX ALPHA FORUM · "))
        assertTrue(notice.expanded.startsWith("Channel: ONYX ALPHA FORUM\n"))
        assertTrue(notice.expanded.contains("Risk if the stop is hit: 12.30"))
    }

    @Test
    fun placeItSaysWhatWentOnOrAtLeastThatItDid() {
        assertEquals("Gold buy placed" to "Buy gold at 4185.00, 0.02 lots.",
            TradeWords.approved("""{"ok":true,"basket":"bkt-1","title":"Gold buy placed","summary":"Buy gold at 4185.00, 0.02 lots."}"""))
        assertEquals("Signal placed" to "Its orders are at the broker.", TradeWords.approved("""{"ok":true,"basket":"bkt-1"}"""))
        assertEquals("Signal placed" to "Its orders are at the broker.", TradeWords.approved("not json"))
    }

    @Test
    fun aSendAwaitingTheBrokerIsSentNotFailed() {
        // The engine's answer to Place it while the broker has yet to confirm.
        assertEquals("Gold buy sent, awaiting broker" to "Waiting for the broker to confirm it. Buy gold at market, 0.01 lots.",
            TradeWords.approved("""{"ok":true,"basket":"bkt-1","status":"awaiting","title":"Gold buy sent, awaiting broker","summary":"Waiting for the broker to confirm it. Buy gold at market, 0.01 lots."}"""))
        assertEquals(TradeWords.SENT_TITLE to TradeWords.SENT_BODY, TradeWords.approved("""{"ok":true,"basket":"bkt-1","status":"awaiting"}"""))
        // And the event an Auto signal sends.
        val (title, body) = EngineAlerts.alertFor(ev("signal_sent", buildJsonObject {
            put("id", "bkt-1"); put("channel", scalps); put("title", "Gold buy sent, awaiting broker"); put("symbol", "XAUUSD")
            put("summary", "Waiting for the broker to confirm it. Buy gold at 4185.00, 0.02 lots.")
        }), true)!!
        assertEquals("Gold buy sent, awaiting broker", title)
        assertEquals("Waiting for the broker to confirm it. Buy gold at 4185.00, 0.02 lots.", body)
        AppVisibility.foreground = true
        assertNull(EngineAlerts.alertFor(ev("signal_sent", buildJsonObject { put("id", "bkt-1"); put("channel", scalps) }), true))
    }

    @Test
    fun anOlderEnginesLegInDoubtReadsAsSentNeverAsItsRawText() {
        val raw = "basket bkt-1001234567890-263: 0/3 receipts recorded; leg 0: transport:native trade outcome uncertain: trade result deadline exceeded; still awaiting final broker result"
        val (title, body) = TradeWords.approveFailed("invalid", raw)
        assertEquals(TradeWords.SENT_TITLE, title)
        assertEquals(TradeWords.SENT_BODY, body)
        assertEquals(TradeWords.SENT_TITLE, TradeWords.approveFailed("uncertain", "bkt-1-leg0").first)
        for ((t, b) in listOf(title to body, TradeWords.approveFailed("invalid", "basket bkt-1: 0/2 receipts recorded; leg 0: invalid:market closed; leg 1: invalid:market closed"))) {
            assertFalse(t.contains("receipts") || b.contains("receipts") || b.contains("basket"))
        }
    }

    @Test
    fun onlyARefusalSaysItWasNotPlacedAndSaysWhyPlainly() {
        assertEquals("Signal not placed" to "None of it went on: market closed.",
            TradeWords.approveFailed("invalid", "basket bkt-1: 0/2 receipts recorded; leg 0: invalid:market closed; leg 1: invalid:market closed"))
        assertEquals("Signal partly placed" to "1 of the 3 orders went on. The rest did not: it would go over your risk limit.",
            TradeWords.approveFailed("invalid", "basket bkt-1: 1/3 receipts recorded; leg 1: risk_cap_exceeded; leg 2: risk_cap_exceeded"))
        // A current engine's refusal is already in words.
        assertEquals("Signal not placed" to "None of it went on: market closed.", TradeWords.approveFailed("invalid", "None of it went on: market closed."))
        assertEquals("Signal not placed", TradeWords.approveFailed("not_armed", "").first)
        assertTrue(TradeWords.approveFailed("not_armed", "").second.contains("not armed"))
        assertEquals("Signal not placed" to "It would go over your risk limit. Nothing went on.", TradeWords.approveFailed("risk_cap_exceeded", "http_409"))
        assertEquals("Signal already answered", TradeWords.approveFailed("invalid", "no such signal waiting").first)
        // No answer at all: it may have gone, so it does not say it did not.
        assertEquals("No answer from the desk", TradeWords.approveFailed(java.net.SocketTimeoutException("timeout")).first)
        assertEquals(TradeWords.SENT_TITLE, TradeWords.approveFailed(com.golddesk.mobile.data.CoreError(409, "uncertain", "")).first)
    }

    @Test
    fun lotsAreSingularOrPlural() {
        assertEquals("1 lot", TradeWords.lots(1.0))
        assertEquals("2 lots", TradeWords.lots(2.0))
        assertEquals("0.02 lots", TradeWords.lots(0.02))
        assertTrue(TradeWords.price(4185.0) == "4185.00")
    }

    @Test
    fun anAutoTradeHeldByAnEarlierOrderInDoubtSaysWhy() {
        val (title, body) = TradeWords.autoMutation(buildJsonObject {
            put("command", buildJsonObject { put("type", "market"); put("symbol", "BTCUSD"); put("side", "sell") })
            put("result", buildJsonObject { put("ok", false); put("error", "supervision:unresolved_entry") })
        })
        assertTrue(title, title.endsWith("not placed"))
        assertTrue(body, body.contains("earlier order") && body.contains("paused"))
        assertFalse(body, body.contains("supervision"))
    }

    @Test
    fun anEntryTheBrokerNeverReceivedIsNotPlacedNotStillWaiting() {
        val (title, body) = TradeWords.autoMutation(buildJsonObject {
            put("command", buildJsonObject { put("type", "market"); put("symbol", "BTCUSD"); put("side", "sell") })
            put("result", buildJsonObject { put("ok", false); put("error", "not at the broker: no order, position or deal carried its tag 10 minutes after the send") })
        })
        assertTrue(title, title.endsWith("not placed"))
        assertTrue(body, body.contains("never reached the broker"))
        assertFalse(body, body.contains("tag"))
        val (_, leg) = TradeWords.approveFailed("invalid", "basket bkt-1: 0/1 receipts recorded; leg 0: supervision:unresolved_entry")
        assertTrue(leg, leg.contains("earlier order"))
    }

    private fun autoRefused(error: String): JsonObject = kotlinx.serialization.json.Json.parseToJsonElement(
        """{"auto":true,"command":{"type":"market","symbol":"XAUUSD","side":"buy"},"result":{"ok":false,"error":"$error"}}"""
    ) as JsonObject

    @Test fun engineOwnPreSendRefusalsAreQuiet() {
        // The owner, 16 Nov: "Protective_stop_required_on_correct_side" came too often and alarmed.
        assertTrue(TradeWords.isQuietAutoRefusal(autoRefused("protective_stop_required_on_correct_side")))
        assertTrue(TradeWords.isQuietAutoRefusal(autoRefused("invalid: target_on_wrong_side")))
        assertTrue(TradeWords.isQuietAutoRefusal(autoRefused("invalid_quote")))
        assertTrue(TradeWords.isQuietAutoRefusal(autoRefused("supervision:provider_owned_position")))
        assertTrue(TradeWords.isQuietAutoRefusal(autoRefused("Supervision:provider_owned_position")))
        // Still told: settings the owner chose, and the broker's own refusals.
        assertFalse(TradeWords.isQuietAutoRefusal(autoRefused("risk_cap_exceeded")))
        assertFalse(TradeWords.isQuietAutoRefusal(autoRefused("hedging_not_allowed")))
        assertFalse(TradeWords.isQuietAutoRefusal(autoRefused("market closed")))
    }
}
