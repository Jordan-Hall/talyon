package com.golddesk.mobile.widget

import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.CoreTick
import com.golddesk.mobile.data.EngineStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TapAgainTest {
    private val t0 = 1_800_000_000_000L

    @Test
    fun firstTapOnlyArms() {
        val d = TapAgain.onTap(enabled = true, armedBuy = null, armedUntilMs = 0, buy = true, nowMs = t0)
        assertEquals(TapDecision.Arm(true, t0 + 3_000), d)
    }

    @Test
    fun sameSideInsideThreeSecondsSends() {
        val arm = TapAgain.onTap(true, null, 0, buy = false, nowMs = t0) as TapDecision.Arm
        assertEquals(TapDecision.Send(false), TapAgain.onTap(true, false, arm.untilMs, buy = false, nowMs = t0 + 2_999))
        assertEquals(TapDecision.Send(false), TapAgain.onTap(true, false, arm.untilMs, buy = false, nowMs = t0 + 3_000))
    }

    @Test
    fun sameSideAfterThreeSecondsArmsAgain() {
        val arm = TapAgain.onTap(true, null, 0, buy = true, nowMs = t0) as TapDecision.Arm
        assertEquals(TapDecision.Arm(true, t0 + 3_001 + 3_000), TapAgain.onTap(true, true, arm.untilMs, buy = true, nowMs = t0 + 3_001))
    }

    @Test
    fun otherSideArmsThatSideInstead() {
        val arm = TapAgain.onTap(true, null, 0, buy = true, nowMs = t0) as TapDecision.Arm
        assertEquals(TapDecision.Arm(false, t0 + 500 + 3_000), TapAgain.onTap(true, true, arm.untilMs, buy = false, nowMs = t0 + 500))
    }

    @Test
    fun tradingOffIgnoresEveryTap() {
        assertTrue(TapAgain.onTap(false, null, 0, true, t0) is TapDecision.Ignore)
        // Even with a live arm left over from before the switch went off.
        assertTrue(TapAgain.onTap(false, true, t0 + 3_000, true, t0 + 100) is TapDecision.Ignore)
    }

    @Test
    fun tapAfterASendArmsAgain() {
        // A send clears the arm, so the state is back to nothing armed.
        assertEquals(TapDecision.Arm(true, t0 + 3_000), TapAgain.onTap(true, null, 0, true, t0))
    }

    @Test
    fun anArmFromTheFutureDoesNotSend() {
        // A clock set back must not stretch the window.
        assertTrue(TapAgain.onTap(true, true, t0 + 60_000, true, t0) is TapDecision.Arm)
        assertFalse(TapAgain.armed(t0 + 60_000, t0))
        assertTrue(TapAgain.armed(t0 + 3_000, t0 + 10))
        assertFalse(TapAgain.armed(0, t0))
    }

    @Test
    fun wordsAndLots() {
        assertEquals("Tap again to buy 0.01", TapAgain.again(true, 0.01))
        assertEquals("Tap again to sell 0.02", TapAgain.again(false, 0.02))
        assertEquals(0.01, TapAgain.validLots(0.0), 1e-9)
        assertEquals(0.01, TapAgain.validLots(Double.NaN), 1e-9)
        assertEquals(0.05, TapAgain.validLots(0.05), 1e-9)
    }

    private fun spec() = CoreSpec(symbol = "XAUUSD")

    private fun state(up: Boolean = true, armed: Boolean = true, quoteAt: Long = t0 - 1_000, spec: Boolean = true) = CoreState(
        engine = EngineStatus(armed = armed, transportUp = up),
        quotes = mapOf("XAUUSD" to CoreTick("XAUUSD", quoteAt, 2400.0, 2400.3)),
        specs = if (spec) mapOf("XAUUSD" to spec()) else emptyMap(),
    )

    @Test
    fun refusalChecksTheLiveState() {
        assertNull(TapAgain.refusal(state(), "XAUUSD", t0))
        assertNotNull(TapAgain.refusal(state(up = false), "XAUUSD", t0))
        assertNotNull(TapAgain.refusal(state(armed = false), "XAUUSD", t0))
        assertNotNull(TapAgain.refusal(state(quoteAt = t0 - 10_001), "XAUUSD", t0))
        assertNull(TapAgain.refusal(state(quoteAt = t0 - 10_000), "XAUUSD", t0))
        assertNotNull(TapAgain.refusal(state(spec = false), "XAUUSD", t0))
        assertNotNull(TapAgain.refusal(state(), "BTCUSD", t0))
    }

    @Test
    fun barIsGreyedFromTheSnapshot() {
        val ok = WidgetSnapshot(connected = true, armed = true, quotes = mapOf("XAUUSD" to WidgetQuote(1.0, 1.1, t0, 2)))
        assertNull(TapAgain.barDisabled(ok, "XAUUSD"))
        assertNotNull(TapAgain.barDisabled(null, "XAUUSD"))
        assertNotNull(TapAgain.barDisabled(ok.copy(connected = false), "XAUUSD"))
        assertNotNull(TapAgain.barDisabled(ok.copy(armed = false), "XAUUSD"))
        assertNotNull(TapAgain.barDisabled(ok, "BTCUSD"))
    }

    @Test
    fun chartModelSumsOpenTradesOnItsMarket() {
        val s = WidgetSnapshot(
            quotes = mapOf("XAUUSD" to WidgetQuote(2400.12, 2400.42, t0, 2)),
            lines = listOf(
                WidgetLine("XAUUSD", true, 2390.0, 0.01, 10.2),
                WidgetLine("XAUUSD", false, 2410.0, 0.02, -15.0),
                WidgetLine("BTCUSD", true, 60000.0, 0.01, 99.0),
            ),
        )
        val m = ChartWidgetModel.of(ChartConfig("XAUUSD", "M15"), s, emptyList())
        assertEquals(2, m.entries.size)
        assertEquals(-4.8, m.openNet!!, 1e-9)
        assertTrue(m.openNetWords.contains("−"))
        assertEquals("2,400.12", m.price)
        val lines = ChartWidgetModel.lines(m, WidgetTheme.colours(false, WidgetTheme.GOLD))
        assertEquals(3, lines.size)
        assertTrue(lines.last().dashed)
        assertNull(ChartWidgetModel.of(ChartConfig("EURUSD", "H1"), s, emptyList()).openNet)
    }
}
