package com.golddesk.mobile

import com.golddesk.mobile.data.CoreLeg
import com.golddesk.mobile.data.CorePending
import com.golddesk.mobile.data.CorePlan
import com.golddesk.mobile.ui.SignalWords
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SignalWordsTest {
    @Test
    fun engineReasonsBecomeSentences() {
        // The strings gd-core records: Debug of inbox::Ignored, plus its literals.
        assertEquals("No trade in this message: chat, results or commentary.", SignalWords.reason("NotASignal"))
        assertEquals("Refused: the stop is on the wrong side of the entry.", SignalWords.reason("Refused(\"the stop is on the wrong side of the entry\")"))
        assertEquals("The same call as a trade already open, so it was not placed twice.", SignalWords.reason("duplicate_of_open_basket"))
        assertTrue(SignalWords.reason("prior_delivery_uncertain; no automatic replay").contains("Check MT5"))
        assertTrue(SignalWords.reason("TooManyOpen").contains("as many trades open"))
        assertEquals("Something new", SignalWords.reason("something_new"))
    }

    @Test
    fun everyOutcomeCarriesAMarkAsWellAsAWord() {
        for (o in listOf("placed", "managed", "queued", "failed", "withdrawn", "ignored", "uncertain")) {
            val s = SignalWords.outcome(o)
            assertTrue(s, !s.first().isLetterOrDigit() && s.contains(' '))
        }
    }

    @Test
    fun anOfferSaysWhenTheStopIsTheDesksOwn() {
        val p = CorePending(channel = "TT signals", plan = CorePlan(symbol = "XAUUSD", side = "sell", legs = listOf(CoreLeg(0.0, 0.02)),
            stop = 2370.0, targets = listOf(2355.0, 2350.0), stopAssumed = true, riskCash = 5.2))
        val (head, detail) = SignalWords.offer(p)
        assertEquals("Sell Gold at market", head)
        assertEquals("Stop 2370.00 (the channel gave none; this is the desk's) · TP1 2355.00, TP2 2350.00 · risks 5.20 if stopped", detail)
    }
}
