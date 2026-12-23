package com.golddesk.mobile.data

import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** Protections, per-trade trailing and the brand's trailing lock, against the contract's JSON. */
class ProtectionsTest {
    private val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true; explicitNulls = false }

    private val live = Json.parseToJsonElement("""{
        "symbols": ["XAUUSD"], "poll_ms": 200, "future_engine_key": {"a": 1},
        "account_risk_cap_pct": 10.0, "signal_daily_loss_pct": 10.0,
        "allow_hedging": false, "forbid_hedging": false,
        "signals_ignore_risk_cap": true, "signals_keep_all_layers": false,
        "max_quote_age_ms": 60000, "max_stale_ms": 5000,
        "daily_target": {"enabled": false, "target_pct": 2.0, "mode": "reduce", "trail_pct": 0.3},
        "news_blackout": {"enabled": false, "minutes_before": 15, "minutes_after": 10, "importances": ["high"]},
        "admission": {"require_walkforward": false, "min_holdout_trades": 30},
        "auto_cull": {"enabled": false, "approved_holds": [-2], "ask_first": true},
        "risk_override": {"enabled": false},
        "signal_channels": [{"id": -1, "name": "A", "mode": "auto", "take_profit_plan": []}]
    }""").jsonObject

    @Test fun readsEveryProtection() {
        val p = ProtectionsJson.read(live)
        assertEquals(10.0, p.accountRiskCapPct, 0.0)
        assertEquals(10.0, p.signalDailyLossPct, 0.0)
        assertFalse(p.allowHedging)
        assertFalse(p.signalsKeepAllLayers)
        assertTrue(p.signalsIgnoreRiskCap)
        assertEquals(60_000L, p.maxQuoteAgeMs)
        assertEquals(15, p.newsMinutesBefore)
        assertEquals(10, p.newsMinutesAfter)
        assertFalse(p.qualityGateEnabled)
        assertFalse(p.autoCullEnabled)
    }

    @Test fun missingKeysReadAsTheEnginesNewDefaultsWithNothingOn() {
        val p = ProtectionsJson.read(JsonObject(emptyMap()))
        assertEquals(Protections(), p)
        assertEquals(0.0, p.accountRiskCapPct, 0.0)
        assertEquals(0.0, p.signalDailyLossPct, 0.0)
        assertFalse(p.allowHedging)
        assertFalse(p.forbidHedging)
        assertTrue(p.signalsKeepAllLayers)
        assertFalse(p.dailyTargetEnabled)
        assertFalse(p.newsBlackoutEnabled)
        assertFalse(p.qualityGateEnabled)
        assertFalse(p.autoCullEnabled)
    }

    @Test fun writingEditsOnlyItsKeysAndPassesEverythingElseThrough() {
        val edited = ProtectionsJson.read(live).copy(
            accountRiskCapPct = 0.0, allowHedging = true, signalsKeepAllLayers = true,
            dailyTargetEnabled = true, dailyTargetPct = 3.5,
            newsBlackoutEnabled = true, newsMinutesBefore = 30, newsMinutesAfter = 5,
            qualityGateEnabled = true, autoCullEnabled = true, maxQuoteAgeMs = 30_000,
        )
        val out = ProtectionsJson.write(live, edited)
        // Untouched top-level keys and the channels, exactly as they came.
        for (k in listOf("symbols", "poll_ms", "future_engine_key", "max_stale_ms", "risk_override", "signal_channels")) assertEquals(k, live[k], out[k])
        // Nested objects keep the keys the app does not model.
        val target = out["daily_target"]!!.jsonObject
        assertEquals("reduce", target["mode"]!!.jsonPrimitive.content)
        assertEquals(live["daily_target"]!!.jsonObject["trail_pct"], target["trail_pct"])
        assertEquals("true", target["enabled"]!!.jsonPrimitive.content)
        assertEquals(3.5, target["target_pct"]!!.jsonPrimitive.content.toDouble(), 0.0)
        val news = out["news_blackout"]!!.jsonObject
        assertEquals(live["news_blackout"]!!.jsonObject["importances"], news["importances"])
        assertEquals("30", news["minutes_before"]!!.jsonPrimitive.content)
        assertEquals("5", news["minutes_after"]!!.jsonPrimitive.content)
        assertEquals(live["admission"]!!.jsonObject["min_holdout_trades"], out["admission"]!!.jsonObject["min_holdout_trades"])
        assertEquals("true", out["admission"]!!.jsonObject["require_walkforward"]!!.jsonPrimitive.content)
        val cull = out["auto_cull"]!!.jsonObject
        assertEquals(live["auto_cull"]!!.jsonObject["approved_holds"], cull["approved_holds"])
        assertEquals(live["auto_cull"]!!.jsonObject["ask_first"], cull["ask_first"])
        assertEquals("true", cull["enabled"]!!.jsonPrimitive.content)
        // Integers stay integers: the engine refuses 30000.0 for a u64.
        assertEquals("30000", out["max_quote_age_ms"]!!.jsonPrimitive.content)
        assertEquals(edited, ProtectionsJson.read(out))
    }

    @Test fun missingNestedObjectsAreCreated() {
        val out = ProtectionsJson.write(JsonObject(mapOf("poll_ms" to JsonPrimitive(200))), Protections(newsBlackoutEnabled = true, autoCullEnabled = true))
        assertEquals("200", out["poll_ms"]!!.jsonPrimitive.content)
        assertEquals("true", out["news_blackout"]!!.jsonObject["enabled"]!!.jsonPrimitive.content)
        assertEquals("true", out["auto_cull"]!!.jsonObject["enabled"]!!.jsonPrimitive.content)
        assertEquals("false", out["admission"]!!.jsonObject["require_walkforward"]!!.jsonPrimitive.content)
    }

    @Test fun closeInProfitIsOffByDefaultAndKeepsItsSymbol() {
        val d = ProtectionsJson.read(JsonObject(emptyMap()))
        assertFalse(d.closeInProfitEnabled)
        assertEquals(0.0, d.closeInProfitCash, 0.0)
        assertEquals(0.0, d.closeInProfitPct, 0.0)
        val existing = JsonObject(mapOf("close_in_profit" to JsonObject(mapOf("symbol" to JsonPrimitive("XAUUSD")))))
        val out = ProtectionsJson.write(existing, Protections(closeInProfitEnabled = true, closeInProfitCash = 50.0, closeInProfitPct = 1.5))
        val cip = out["close_in_profit"]!!.jsonObject
        assertEquals("true", cip["enabled"]!!.jsonPrimitive.content)
        assertEquals(50.0, cip["target_cash"]!!.jsonPrimitive.content.toDouble(), 0.0)
        assertEquals(1.5, cip["target_pct"]!!.jsonPrimitive.content.toDouble(), 0.0)
        assertEquals("XAUUSD", cip["symbol"]!!.jsonPrimitive.content)
        val back = ProtectionsJson.read(out)
        assertTrue(back.closeInProfitEnabled)
        assertEquals(50.0, back.closeInProfitCash, 0.0)
    }

    @Test fun driftMonitorIsOffByDefaultAndKeepsItsOtherKeys() {
        assertFalse(ProtectionsJson.read(JsonObject(emptyMap())).driftMonitorEnabled)
        val existing = JsonObject(mapOf("drift_monitor" to JsonObject(mapOf("min_trades" to JsonPrimitive(30), "enabled" to JsonPrimitive(false)))))
        val out = ProtectionsJson.write(existing, Protections(driftMonitorEnabled = true))
        val drift = out["drift_monitor"]!!.jsonObject
        assertEquals("true", drift["enabled"]!!.jsonPrimitive.content)
        assertEquals("30", drift["min_trades"]!!.jsonPrimitive.content)
        assertTrue(ProtectionsJson.read(out).driftMonitorEnabled)
    }

    @Test fun accountCapsAreOffByDefaultAndBounded() {
        val none = ProtectionsJson.read(JsonObject(emptyMap()))
        assertEquals(0.0, none.currencyExposureCapPct, 0.0)
        assertEquals(0.0, none.accountMaxLeverage, 0.0)
        val out = ProtectionsJson.write(live, Protections(currencyExposureCapPct = 150.0, accountMaxLeverage = 20.0))
        assertEquals(100.0, out["currency_exposure_cap_pct"]!!.jsonPrimitive.content.toDouble(), 0.0)
        assertEquals(20.0, ProtectionsJson.read(out).accountMaxLeverage, 0.0)
        assertEquals(0.0, none.maxTradeRiskPct, 0.0)
        assertEquals(10.0, ProtectionsJson.read(ProtectionsJson.write(live, Protections(maxTradeRiskPct = 10.0))).maxTradeRiskPct, 0.0)
    }

    @Test fun theStalePriceCheckCannotBeTurnedOffOnlyBounded() {
        assertEquals("5000", ProtectionsJson.write(live, Protections(maxQuoteAgeMs = 0))["max_quote_age_ms"]!!.jsonPrimitive.content)
        assertEquals("300000", ProtectionsJson.write(live, Protections(maxQuoteAgeMs = 3_600_000))["max_quote_age_ms"]!!.jsonPrimitive.content)
    }

    @Test fun coreSettingsDefaultsLeaveTheCapAndDailyLossOff() {
        val s = CoreSettings()
        assertEquals(0.0, s.accountRiskCapPct, 0.0)
        assertEquals(0.0, s.signalDailyLossPct, 0.0)
        // A screen's save sends these; the encoded defaults must not switch anything on.
        val encoded = json.encodeToJsonElement(CoreSettings.serializer(), s).jsonObject
        assertEquals(0.0, encoded["account_risk_cap_pct"]!!.jsonPrimitive.content.toDouble(), 0.0)
        assertEquals(0.0, encoded["signal_daily_loss_pct"]!!.jsonPrimitive.content.toDouble(), 0.0)
        // Keys CoreSettings does not model pass through a screen's save untouched.
        assertFalse(encoded.containsKey("allow_hedging"))
        assertFalse(encoded.containsKey("signals_keep_all_layers"))
        val after = SettingsJson.overlay(live, encoded)
        assertEquals(live["allow_hedging"], after["allow_hedging"])
        assertEquals(live["auto_cull"], after["auto_cull"])
    }

    // ---- per-trade trailing ----------------------------------------------------

    @Test fun tradeTrailingHasTheContractsShape() {
        val o = json.encodeToJsonElement(TradeTrailing.serializer(), TradeTrailing()).jsonObject
        assertEquals(setOf("enabled", "start", "distance_pips", "step_pips"), o.keys)
        assertEquals("true", o["enabled"]!!.jsonPrimitive.content)
        assertEquals("pips", o["start"]!!.jsonObject["unit"]!!.jsonPrimitive.content)
        assertEquals(30.0, o["start"]!!.jsonObject["value"]!!.jsonPrimitive.content.toDouble(), 0.0)
        assertEquals(20.0, o["distance_pips"]!!.jsonPrimitive.content.toDouble(), 0.0)
        assertEquals(5.0, o["step_pips"]!!.jsonPrimitive.content.toDouble(), 0.0)
        val r = json.encodeToJsonElement(TradeTrailing.serializer(), TradeTrailing(start = TrailStart("r", 1.5))).jsonObject
        assertEquals("r", r["start"]!!.jsonObject["unit"]!!.jsonPrimitive.content)
    }

    @Test fun statusReadsTheOverrideAndTheLock() {
        val plain = json.decodeFromString(TradeTrailingStatus.serializer(), """{"ticket": 123, "override": null, "locked_channel": null}""")
        assertEquals(123L, plain.ticket)
        assertNull(plain.override)
        assertNull(plain.lockedChannel)
        val set = json.decodeFromString(TradeTrailingStatus.serializer(),
            """{"ticket": 9, "override": {"enabled": false, "start": {"unit": "r", "value": 2.0}, "distance_pips": 40.0, "step_pips": 10.0}, "locked_channel": "Pro Signals"}""")
        assertEquals(TradeTrailing(enabled = false, start = TrailStart("r", 2.0), distancePips = 40.0, stepPips = 10.0), set.override)
        assertEquals("Pro Signals", set.lockedChannel)
    }

    @Test fun theLockSaysWhoTurnedTrailingOff() {
        assertEquals("Talyon has turned trailing off for Pro Signals", TrailingLock.message("Talyon", "Pro Signals"))
    }

    @Test fun theThreeTrailingEndpoints() = runBlocking {
        val server = MockWebServer(); server.start()
        try {
            val client = CoreClient(server.url("/").toString(), "t")
            val status = """{"ticket": 77, "override": null, "locked_channel": null}"""
            repeat(3) { server.enqueue(MockResponse().setHeader("Content-Type", "application/json").setBody(status)) }
            assertEquals(77L, client.tradeTrailing(77).ticket)
            client.setTradeTrailing(77, TradeTrailing(start = TrailStart("r", 1.0)))
            client.clearTradeTrailing(77)
            val get = server.takeRequest()
            assertEquals("GET", get.method); assertEquals("/positions/77/trailing", get.path)
            assertEquals("Bearer t", get.getHeader("Authorization"))
            val put = server.takeRequest()
            assertEquals("PUT", put.method); assertEquals("/positions/77/trailing", put.path)
            val body = Json.parseToJsonElement(put.body.readUtf8()).jsonObject
            assertEquals(setOf("enabled", "start", "distance_pips", "step_pips"), body.keys)
            assertEquals("r", body["start"]!!.jsonObject["unit"]!!.jsonPrimitive.content)
            val del = server.takeRequest()
            assertEquals("DELETE", del.method); assertEquals("/positions/77/trailing", del.path)
        } finally { server.shutdown() }
    }

    @Test fun aLockedChannelsRefusalComesBackAsTheEnginesError() = runBlocking {
        val server = MockWebServer(); server.start()
        try {
            val client = CoreClient(server.url("/").toString(), "t")
            server.enqueue(MockResponse().setResponseCode(400).setHeader("Content-Type", "application/json")
                .setBody("""{"error": "trailing_not_allowed: Pro Signals"}"""))
            val e = runCatching { client.setTradeTrailing(5, TradeTrailing()) }.exceptionOrNull() as CoreError
            assertEquals(400, e.code)
            assertTrue(e.error.startsWith("trailing_not_allowed"))
        } finally { server.shutdown() }
    }

    @Test fun saveProtectionsWritesTheRawDocumentWithOnlyItsKeysChanged() = runBlocking {
        val server = MockWebServer(); server.start()
        try {
            val client = CoreClient(server.url("/").toString(), "t")
            server.enqueue(MockResponse().setHeader("Content-Type", "application/json").setBody(live.toString()))
            val wanted = ProtectionsJson.read(live).copy(accountRiskCapPct = 0.0, autoCullEnabled = true)
            server.enqueue(MockResponse().setHeader("Content-Type", "application/json").setBody(ProtectionsJson.write(live, wanted).toString()))
            assertEquals(wanted, client.saveProtections(wanted))
            assertEquals("/settings", server.takeRequest().path)
            val put = server.takeRequest()
            assertEquals("PUT", put.method)
            val sent = Json.parseToJsonElement(put.body.readUtf8()).jsonObject
            assertEquals(live["signal_channels"], sent["signal_channels"])
            assertEquals(live["future_engine_key"], sent["future_engine_key"])
            assertEquals(1, sent["signal_channels"]!!.jsonArray.size)
        } finally { server.shutdown() }
    }

    // ---- the brand's trailing policy onto the engine's channels -------------------

    private val channels = Json.parseToJsonElement("""{
        "poll_ms": 200,
        "signal_channels": [
            {"id": -1, "name": "A", "mode": "auto", "exit": {"ladder": true}},
            {"id": -2, "name": "B", "mode": "notify", "trailing_allowed": false}
        ]
    }""").jsonObject

    private fun channel(s: JsonObject, i: Int) = s["signal_channels"]!!.jsonArray[i].jsonObject

    @Test fun channelTrailingWritesOnlyWhenItDiffers() {
        // Missing key is allowed: allowing it again changes nothing.
        assertSame(channels, SettingsJson.channelTrailing(channels, -1, true))
        assertSame(channels, SettingsJson.channelTrailing(channels, -2, false))
        assertSame("an unknown channel is left alone", channels, SettingsJson.channelTrailing(channels, -9, false))
        val off = SettingsJson.channelTrailing(channels, -1, false)
        assertEquals("false", channel(off, 0)["trailing_allowed"]!!.jsonPrimitive.content)
        assertEquals(channel(channels, 0)["exit"], channel(off, 0)["exit"])
        assertEquals(channel(channels, 0)["mode"], channel(off, 0)["mode"])
        assertEquals(channel(channels, 1), channel(off, 1))
        assertEquals(channels["poll_ms"], off["poll_ms"])
        val on = SettingsJson.channelTrailing(channels, -2, true)
        assertEquals("true", channel(on, 1)["trailing_allowed"]!!.jsonPrimitive.content)
    }

    @Test fun channelRulesReadTheLockButNeverWriteIt() {
        val rules = ChannelRules.from(channels, -2)!!
        assertFalse(rules.trailingAllowed)
        assertTrue(ChannelRules.from(channels, -1)!!.trailingAllowed)
        val merged = ChannelRules.merge(channels, rules.copy(trailingAllowed = true, acceptRelayers = false))
        assertEquals("false", channel(merged, 1)["trailing_allowed"]!!.jsonPrimitive.content)
    }

    @Test fun hubChannelsAllowTrailingUnlessTheBrandSaysNot() {
        val list = com.golddesk.mobile.hub.HubJson.decodeFromString(
            kotlinx.serialization.builtins.ListSerializer(com.golddesk.mobile.hub.HubChannel.serializer()),
            """[{"id": -1, "name": "A"}, {"id": -2, "name": "B", "trailing_allowed": false}]""")
        assertTrue(list[0].trailingAllowed)
        assertFalse(list[1].trailingAllowed)
    }
}
