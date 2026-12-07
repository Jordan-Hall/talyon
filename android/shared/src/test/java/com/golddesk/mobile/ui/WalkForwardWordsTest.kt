package com.golddesk.mobile.ui

import com.golddesk.mobile.data.WalkForward
import com.golddesk.mobile.data.WalkForwardSummary
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class WalkForwardWordsTest {
    private val passed = WalkForward(
        training = WalkForwardSummary(closed = 40, wins = 24, losses = 16, net = 310.5),
        holdout = WalkForwardSummary(closed = 14, wins = 9, losses = 5, net = 123.4, profitFactor = 1.456),
        passed = true,
    )
    private val failed = WalkForward(
        holdout = WalkForwardSummary(closed = 3, wins = 1, losses = 2, net = -42.0, profitFactor = 0.6),
        passed = false, reason = "only 3 out-of-sample trades, need 10",
    )

    @Test fun aPassingResultSaysSoAndThatTheGateLetsItTrade() {
        assertEquals("Passed the walk-forward test", WalkForwardWords.headline(passed))
        assertEquals("On the latest candles it had not seen: 14 trades, 9 won, +$123.40, profit factor 1.46.", WalkForwardWords.outOfSample(passed, "USD"))
        assertTrue(WalkForwardWords.gate(passed).contains("trade on its own"))
        assertNull(WalkForwardWords.why(passed))
    }

    @Test fun aFailureSaysSoAndThatTheGateKeepsItAlertOnly() {
        assertEquals("Did not pass the walk-forward test", WalkForwardWords.headline(failed))
        assertEquals("On the latest candles it had not seen: 3 trades, 1 won, −$42.00, profit factor 0.60.", WalkForwardWords.outOfSample(failed, "USD"))
        assertTrue(WalkForwardWords.gate(failed).contains("alert-only") && WalkForwardWords.gate(failed).contains("will not place trades"))
        assertEquals("Why: Only 3 out-of-sample trades, need 10.", WalkForwardWords.why(failed))
    }

    @Test fun noTradesAndOneTradeReadNaturally() {
        assertEquals("On the latest candles it had not seen, it made no trades.", WalkForwardWords.outOfSample(WalkForward(), "USD"))
        assertEquals("", WalkForwardWords.training(WalkForwardSummary(), "USD"))
        assertTrue(WalkForwardWords.outOfSample(WalkForward(holdout = WalkForwardSummary(closed = 1, wins = 1, net = 5.0)), "").contains("1 trade, 1 won, +5.00."))
    }

    @Test fun theEnginesAnswerReadsIncludingTheFieldsItAddsToTheEvidence() {
        val json = Json { ignoreUnknownKeys = true }
        val w = json.decodeFromString(WalkForward.serializer(),
            """{"training":{"closed":5,"wins":3,"losses":2,"gross":1.0,"net":9.5,"expectancy":1.9,"profit_factor":2.0},"holdout":{"closed":12,"wins":7,"losses":5,"net":20.0,"profit_factor":1.3},"produced_ms":1,"trials":1,"passed":true,"reason":null}""")
        assertTrue(w.passed)
        assertEquals(12, w.holdout.closed)
        assertEquals(1.3, w.holdout.profitFactor!!, 1e-9)
        assertNull(w.reason)
    }
}
