package com.golddesk.mobile.hub

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class OwnComputersTest {
    @Test
    fun `install commands name the hub`() = assertEquals(
        listOf(
            "\$hub='https://h.example'; irm \"\$hub/pkg/computer/install.ps1\" | iex",
            "curl -fsSL https://h.example/pkg/computer/install.sh | sh -s -- https://h.example",
        ),
        computerInstallCommands("https://h.example").map { it.second },
    )

    private val studies = mapOf("supertrend" to "Supertrend")
    private val symbols = listOf("XAUUSD.r", "BTCUSD")
    private fun read(name: String, args: String) =
        Suggestions.read(name, HubJson.parseToJsonElement(args) as JsonObject, studies, symbols)

    @Test fun `an order needs its stop and target on the right sides`() {
        val o = { side: String, e: Int, s: Int, t: Int -> read("propose_order", """{"symbol":"XAUUSD","side":"$side","entry":$e,"stop":$s,"target":$t}""") }
        assertEquals(Suggestion.Order("XAUUSD.r", true, 10.0, 9.0, 12.0), o("buy", 10, 9, 12))
        assertEquals(Suggestion.Order("XAUUSD.r", false, 10.0, 11.0, 8.0), o("sell", 10, 11, 8))
        assertNull(o("buy", 10, 11, 12))
        assertNull(o("hold", 10, 9, 12))
        assertNull(read("propose_order", """{"symbol":"XAUUSD","side":"buy","entry":10,"stop":9}"""))
    }

    @Test fun `what this app cannot do is not offered`() {
        assertNull(read("propose_study", """{"study":"magic"}"""))
        assertNull(read("propose_chart", """{"symbol":"NVDA","timeframe":"H1"}"""))
        assertNull(read("propose_chart", """{"symbol":"BTCUSD","timeframe":"H3"}"""))
        assertNull(read("propose_drawing", """{"symbol":"BTCUSD","kind":"trend","price":1,"price2":2,"time":5,"time2":5}"""))
        assertNull(read("close_trade", """{"ticket":1}"""))
        assertEquals(Suggestion.Study("supertrend", "Supertrend"), read("propose_study", """{"study":"SUPERTREND"}"""))
    }

    @Test fun `a computer says what to do when it cannot answer`() {
        val c = OwnComputer(1, "Study PC", online = true, tools = listOf(OwnComputerTool("claude", "Claude Code", "signed_out")))
        assertNull(c.ready)
        assertEquals("Connected. Sign in to Claude Code on it.", c.words)
        assertEquals("Not connected. Turn it on and start the computer app.", c.copy(online = false).words)
    }

    @Test fun `the chart is sent as data`() {
        val c = Suggestions.context("BTCUSD", "H1", false, listOf(doubleArrayOf(1764547200.0, 1.0, 2.0, 0.5, 1.5, 10.0)), studies, setOf("supertrend"))
        assertEquals("1764547200", c["candles"]!!.jsonArray[0].jsonArray[0].toString())
        assertEquals("\"Supertrend\"", c["indicators_available"]!!.jsonObject["supertrend"].toString())
        assertNull(c["note"])
    }
}
