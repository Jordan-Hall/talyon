package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The hub's live order flow, passed to the engine in the engine's own words. */
class LiveFlowFeedTest {
    @Test fun aLiveAnswerBecomesTheEnginesReportWithWholeMinuteStarts() {
        val a = LiveFlowFeed.decodeHub("""{"sym":"BTCUSD","live":true,"reason":"","last_ms":1795363925000,
            "minutes":[[1795363800000,12.0,7.5],[1795363860000,3,9],[1795363920000,1.0],[1795363980000,"x",2]]}""")
        val r = LiveFlowFeed.report("BTCUSDm", a)
        assertEquals("BTCUSDm", r.symbol)
        assertTrue(r.live)
        assertEquals("only well-formed minutes", 2, r.minutes.size)
        val text = kotlinx.serialization.json.Json.encodeToString(LiveFlowFeed.Report.serializer(), r)
        assertTrue(text, text.contains("[1795363800000,12.0,7.5]"))
    }

    @Test fun aStoppedOrSwitchedOffFeedSaysWhyAndSendsNoMinutes() {
        val off = LiveFlowFeed.report("BTCUSD", LiveFlowFeed.decodeHub("""{"sym":"BTCUSD","live":false,"reason":"off","minutes":[]}"""))
        assertFalse(off.live)
        assertEquals("off", off.reason)
        val stale = LiveFlowFeed.report("BTCUSD", LiveFlowFeed.HubAnswer(live = false))
        assertEquals("stale", stale.reason)
        assertTrue(stale.minutes.isEmpty())
        assertEquals(listOf("BTCUSD"), LiveFlowFeed.decodeWanted("""{"wanted":["BTCUSD"],"available":[]}""").wanted)
    }
}
