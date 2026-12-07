package com.golddesk.mobile.orderflow.sources

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant

class GoldDataGuideTest {
    @Test fun everyEntryHasALinkAPlanAndSteps() {
        assertTrue(GoldDataGuide.all.size >= 2)
        for (s in GoldDataGuide.all) {
            assertTrue(s.provider.id, s.link.startsWith("https://"))
            assertTrue(s.provider.id, s.plan.isNotBlank())
            assertTrue(s.provider.id, s.steps.size >= 3 && s.steps.all { it.isNotBlank() })
            assertTrue(s.provider.id, s.declaration.isNotBlank() && s.keyWhere.isNotBlank() && s.price.isNotBlank())
            assertTrue(s.provider.id, s.provider.usable)
        }
        assertNotNull(GoldDataGuide.forProvider(GoldProvider.DATABENTO))
        assertTrue(GoldDataGuide.recommended != GoldDataGuide.alternative)
    }

    @Test fun marketHours() {
        // Wednesday 14:00 UTC is 09:00 in New York: trading.
        assertNull(GoldDataGuide.closedNote(Instant.parse("2026-11-11T14:00:00Z")))
        // Saturday: reopens Sunday 6 pm New York = 23:00 UK in November.
        val sat = GoldDataGuide.closedNote(Instant.parse("2026-11-14T12:00:00Z"))
        assertEquals("COMEX gold is closed now. It reopens on Sunday at 23:00 UK time.", sat)
        // Friday 23:00 UTC is 18:00 in New York, after the 5 pm close.
        assertTrue(GoldDataGuide.closedNote(Instant.parse("2026-11-13T23:00:00Z"))!!.contains("Sunday"))
        // Tuesday 22:30 UTC is 17:30 in New York: the daily break, back at 23:00 UK.
        assertEquals(
            "COMEX gold is closed now. It reopens on Tuesday at 23:00 UK time.",
            GoldDataGuide.closedNote(Instant.parse("2026-11-10T22:30:00Z")),
        )
    }

    @Test
    fun onePasteFillsBothBoxesAndNeverGuessesAKey() {
        val a = "wss://feed.example/dxlink-ws"
        assertEquals(a to "tok-SECRET-123", GoldDataGuide.splitPasted("Your address is $a. Your token: tok-SECRET-123"))
        assertEquals(a to "abcdefgh12345678", GoldDataGuide.splitPasted("$a abcdefgh12345678"))
        assertNull(GoldDataGuide.splitPasted(a))
        assertNull(GoldDataGuide.splitPasted("$a abcdefgh12345678 abcdefgh87654321"))
        assertNull(GoldDataGuide.splitPasted("token: abcdefgh12345678"))
    }
}
