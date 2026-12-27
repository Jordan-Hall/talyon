package com.golddesk.mobile.hub

import org.junit.Assert.assertEquals
import org.junit.Test

class AiRecordTest {
    @Test
    fun `losing calls are shown and what is not known is left out`() {
        val r = HubJson.decodeFromString<AiRecord>(
            """{"since_ms":1,"enough_calls":50,"sweep_minutes":15,"swept_markets":["GER40"],
               "total":{"calls":3,"open":1,"finished":2,"won":0,"lost":2,"win_rate":0.0,"net_r":-2.2,"average_r":-1.1,
                 "profit_factor":null,"max_drawdown_r":2.2,"worst_losing_run":2,"enough":false,"verdict":"Too few to judge."},
               "groups":[{"symbol":"GER40","made_by":"rule","calls":3,"won":0,"lost":2,"net_r":-2.2,"verdict":"Too few to judge."}],
               "open":[{"symbol":"GER40","side":"buy","entry":1.0,"stop":0.5,"target":2.0,"state":"open","r":null}],
               "finished":[{"symbol":"GER40","side":"sell","entry":1.0,"stop":2.0,"target":0.5,"state":"stop","r":-1.2}]}""",
        )
        assertEquals(listOf("2 of 3", "0 / 2", "0%", "−2.2R", "−1.10R", "—", "2.2R", "2"), r.total.figures().map { it.second })
        assertEquals("▼ Sell GER40: −1.2R", r.finished.single().title)
        assertEquals("Hit its stop", r.finished.single().ended)
        assertEquals("▲ Buy GER40", r.open.single().title)
        assertEquals("0 won, 2 lost, total −2.2R. Too few to judge.", r.groups.single().words)
        assertEquals("0.0R", inR(-0.01))
    }

    @Test
    fun `a withdrawn rule's calls stay and say so`() {
        assertEquals("a rule, since withdrawn", AiGroup(symbol = "GER40", madeBy = "rule", withdrawn = true).by)
        assertEquals("BTCUSD:m", AiGroup(madeBy = "BTCUSD:m").by)
        assertEquals("Hit its stop. Called by a rule, since withdrawn", AiCall(state = "stop", madeBy = "rule", withdrawn = true).ended)
    }

    @Test
    fun `the shared answer is read with its levels`() {
        val a = HubJson.decodeFromString<com.golddesk.mobile.engine.EdgeAiEngine.Answer>(
            """{"topic":"levels","answer":"Above: 101.","lines":[{"id":"ai-res-1","price":101.0,"label":"20-candle high","color":"#EC635E","dashed":false}]}""",
        )
        assertEquals("levels", a.topic)
        assertEquals(101.0, a.lines.single().price, 0.0)
    }
}
