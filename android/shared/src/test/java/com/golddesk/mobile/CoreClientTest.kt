package com.golddesk.mobile

import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreCommands
import com.golddesk.mobile.data.CoreSettings
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.LayerMode
import com.golddesk.mobile.data.LayeringRule
import com.golddesk.mobile.data.LotRule
import com.golddesk.mobile.data.Markup
import com.golddesk.mobile.data.SlMode
import com.golddesk.mobile.data.SymbolRules
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CoreClientTest {

    private val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true; explicitNulls = false }

    @Test
    fun sseLinesCarryEventNameThenData() {
        var (name, ev) = CoreClient.parseSseLine("event: tick", "")
        assertEquals("tick", name)
        assertNull(ev)
        val (_, ev2) = CoreClient.parseSseLine("data: {\"type\":\"tick\",\"symbol\":\"XAUUSD\",\"bid\":1.5,\"ask\":1.7}", name)
        assertEquals("tick", ev2!!.type)
        assertEquals(1.5, ev2.data["bid"]!!.jsonPrimitive.content.toDouble(), 0.0)
        // keepalive and blank lines are ignored
        assertNull(CoreClient.parseSseLine(": keepalive", "").second)
        assertNull(CoreClient.parseSseLine("", "").second)
        // data without a preceding event name falls back to the payload's type
        val (_, ev3) = CoreClient.parseSseLine("data: {\"type\":\"snapshot\"}", "")
        assertEquals("snapshot", ev3!!.type)
    }

    @Test
    fun stateDecodesWithEngineBlock() {
        val body = """
            {"login":1,"server":"Sim","currency":"USD","balance":1000.0,"equity":1010.5,"margin":0.0,"margin_free":1010.5,"margin_level":0.0,
             "positions":[{"ticket":7,"symbol":"XAUUSD","side":"sell","volume":0.1,"price_open":2000.0,"sl":2010.0,"tp":0.0,"profit":-3.0,"swap":0.0,"commission":-0.7,"time_open":1,"comment":"c","magic":0}],
             "orders":[{"ticket":8,"symbol":"XAUUSD","kind":"buy_limit","volume":0.2,"price":1990.0,"sl":0.0,"tp":0.0,"time_setup":1,"comment":"layer:7:1"}],
             "specs":{"XAUUSD":{"symbol":"XAUUSD","digits":2,"point":0.01,"tick_size":0.01,"tick_value":1.0,"volume_min":0.01,"volume_step":0.01,"volume_max":100.0,"contract_size":100.0,"stops_level_points":0,"freeze_level_points":0}},
             "quotes":{"XAUUSD":{"symbol":"XAUUSD","time_ms":5,"bid":2001.0,"ask":2001.2}},
             "timestamp_ms":9,
             "engine":{"engine_id":"desk","armed":true,"lease":{"engine_id":"desk","acquired_ms":1,"heartbeat_ms":2,"expires_ms":3},"lease_mine":true,"transport":"bridge","capabilities":{"ticks":true,"history":true,"deals":true,"orders":true},"transport_up":true,"stale_ms":120,"uncertain":[],"version":"0.1.0"}}
        """.trimIndent()
        val s = json.decodeFromString(CoreState.serializer(), body)
        assertEquals(1, s.positions.size)
        assertFalse(s.positions[0].isBuy)
        assertEquals(-3.7, s.positions[0].net, 1e-9)
        assertTrue(s.orders[0].isBuy)
        assertEquals(0.1, s.specs["XAUUSD"]!!.pipSize, 1e-12)
        assertEquals(1.0, s.specs["XAUUSD"]!!.pipValue(0.1), 1e-9)
        assertTrue(s.engine.armed && s.engine.leaseMine)
        assertEquals("desk", s.engine.lease!!.engineId)
    }

    @Test
    fun goldIsATenthHoweverTheBrokerQuotesIt() {
        for ((name, digits, point) in listOf(Triple("XAUUSD", 2, 0.01), Triple("XAUUSD", 3, 0.001), Triple("XAUUSD.r", 3, 0.001), Triple("GOLD", 1, 0.1))) {
            assertEquals("$name $digits", 0.1, CoreSpec(symbol = name, digits = digits, point = point).pipSize, 1e-12)
        }
        // the sell on the owner's phone: 3891.27 to 3869.02 is 222.5 pips
        assertEquals(222.5, (3891.27 - 3869.02) / CoreSpec(symbol = "XAUUSD").pipSize, 1e-6)
        assertEquals(1.0, CoreSpec(symbol = "SP500", digits = 2, point = 0.01, referencePrice = 6000.0).pipSize, 1e-12)
        assertEquals(1.0, CoreSpec(symbol = "BTCUSD", digits = 2, point = 0.01).pipSize, 1e-12)
        assertEquals(0.01, CoreSpec(symbol = "XAGUSD", digits = 3, point = 0.001).pipSize, 1e-12)
        assertEquals(0.0001, CoreSpec(symbol = "EURUSD", digits = 5, point = 0.00001).pipSize, 1e-12)
        assertEquals(0.01, CoreSpec(symbol = "USDJPY", digits = 3, point = 0.001).pipSize, 1e-12)
    }

    @Test
    fun settingsRoundTripKeepsTaggedEnumsCompact() {
        val rules = SymbolRules(
            layering = LayeringRule(
                enabled = true,
                mode = LayerMode(mode = "levels", spacingPips = null, minGapPips = 10.0),
                count = 3,
                lotRule = LotRule("scale", 1.5),
                slMode = SlMode("per_layer", 15.0),
                tpPips = null,
            ),
        )
        val s = CoreSettings(defaultRules = rules)
        val text = json.encodeToString(CoreSettings.serializer(), s)
        assertFalse("nulls must be omitted so the core's tagged enums parse", text.contains("null"))
        assertTrue(text.contains("\"mode\":\"levels\""))
        assertTrue(text.contains("\"min_gap_pips\":10.0"))
        val back = json.decodeFromString(CoreSettings.serializer(), text)
        assertEquals(s, back)
        // the core's own encoding of the same enum decodes too
        val fromCore = json.decodeFromString(CoreSettings.serializer(), """{"default_rules":{"layering":{"enabled":true,"mode":{"mode":"pips","spacing_pips":20.0},"count":2,"lot_rule":{"rule":"same"},"sl_mode":{"mode":"shared"},"tp_pips":null}}}""")
        assertEquals("pips", fromCore.defaultRules.layering.mode.mode)
        assertNull(fromCore.defaultRules.layering.lotRule.factor)
    }

    @Test
    fun markupAndCommandsShape() {
        val m = json.decodeFromString(Markup.serializer(), """{"symbol":"XAUUSD","timeframe":"M5","atr":1.2,"swings":[{"index":3,"time":10,"price":2.0,"high":true,"label":"HH"}],"trend_lines":[],"levels":[{"price":1.0,"lo":0.9,"hi":1.1,"touches":3,"last_index":4,"kind":"support","score":3.5}],"structure":[{"index":9,"time":99,"price":1.5,"bullish":false,"kind":"choch"}]}""")
        assertEquals("HH", m.swings[0].label)
        assertEquals("choch", m.structure[0].kind)
        val c = CoreCommands.pending("XAUUSD", "buy_limit", 0.1, 1990.0, 1980.0, 0.0)
        assertEquals("pending", c["type"]!!.jsonPrimitive.content)
        assertEquals("buy_limit", c["kind"]!!.jsonPrimitive.content)
        val close = CoreCommands.close(5)
        assertNull(close["volume"])
        assertEquals("close_position", close.jsonObject["type"]!!.jsonPrimitive.content)
    }
}
