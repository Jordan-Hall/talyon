package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class OrderFlowPaceTest {
    private fun status(extra: String): OfStatus {
        val text = """{"type":"orderflow","v":1,"sym":"BTCUSD","k":"status","venues":[{"id":0,"state":"live","gaps":0,"basis":0,"age":5}]$extra}"""
        return OrderFlowFrames.parse(text) as OfStatus
    }

    @Test
    fun a_status_without_pace_has_none() {
        assertNull(status("").pace)
    }

    @Test
    fun a_fast_pace_is_read_with_both_rates() {
        val p = status(""","pace":"fast","tps_s":5.25,"tps_l":1.5""").pace
        assertEquals(OfPace("fast", 5.25, 1.5), p)
    }

    @Test
    fun slow_and_normal_are_read() {
        assertEquals("slow", status(""","pace":"slow","tps_s":0.00,"tps_l":2.00""").pace?.pace)
        assertEquals("normal", status(""","pace":"normal","tps_s":1.00,"tps_l":1.00""").pace?.pace)
    }

    @Test
    fun a_bad_pace_drops_the_badge_but_keeps_the_frame() {
        assertNull(status(""","pace":"warp","tps_s":1.0,"tps_l":1.0""").pace)
        assertNull(status(""","pace":"fast","tps_s":"x","tps_l":1.0""").pace)
        assertNull(status(""","pace":"fast","tps_s":1.0""").pace)
        assertNotNull(status(""","pace":"fast","tps_s":-1.0,"tps_l":1.0""").venues)
    }

    @Test
    fun the_badge_words() {
        assertEquals("Fast · 5.3/s", OrderFlowWords.pace(OfPace("fast", 5.25, 1.5)))
        assertEquals("Normal · 1.0/s", OrderFlowWords.pace(OfPace("normal", 1.0, 1.0)))
        assertEquals("Slow · 0.0/s", OrderFlowWords.pace(OfPace("slow", 0.0, 2.0)))
    }
}
