package com.golddesk.mobile

import com.golddesk.mobile.data.QuickTradeDefaults
import com.golddesk.mobile.ui.canStep
import com.golddesk.mobile.ui.snapLots
import com.golddesk.mobile.ui.stepped
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LotStepTest {
    /**
     * Stepping repeatedly accumulates binary error: adding 0.01 eight times
     * does not give 0.08. A volume off the broker's grid is rejected, so every
     * step has to land back on a whole number of steps.
     */
    @Test
    fun repeated_steps_stay_on_the_brokers_grid() {
        var lots = 0.01
        repeat(8) { lots = snapLots(lots + 0.01, 0.01, 0.01, 100.0) }
        assertEquals(0.09, lots, 1e-12)

        // and back down again, landing exactly on the minimum
        repeat(8) { lots = snapLots(lots - 0.01, 0.01, 0.01, 100.0) }
        assertEquals(0.01, lots, 1e-12)
    }

    @Test
    fun it_never_leaves_the_brokers_limits() {
        assertEquals(0.01, snapLots(0.001, 0.01, 0.01, 5.0), 1e-12)
        assertEquals(5.0, snapLots(9.99, 0.01, 0.01, 5.0), 1e-12)
        assertEquals(0.01, snapLots(-3.0, 0.01, 0.01, 5.0), 1e-12)
    }

    @Test
    fun a_coarser_step_is_respected() {
        // Some symbols step in 0.1, not 0.01.
        assertEquals(0.5, snapLots(0.47, 0.1, 0.1, 10.0), 1e-12)
        // On the grid means a whole number of steps. Checking with % would be
        // testing floating-point modulo, not the snapping: 0.5 % 0.1 is not 0.
        val steps = snapLots(0.47, 0.1, 0.1, 10.0) / 0.1
        assertTrue(kotlin.math.abs(steps - Math.round(steps)) < 1e-9)
    }

    @Test
    fun a_zero_step_only_clamps_rather_than_dividing_by_it() {
        assertEquals(2.0, snapLots(2.0, 0.0, 0.01, 5.0), 1e-12)
        assertEquals(5.0, snapLots(50.0, 0.0, 0.01, 5.0), 1e-12)
    }

    /**
     * The buttons are shown whatever you size by, so each mode has to step its
     * own number. Stepping a risk percentage by a volume step would be
     * meaningless, and a button that does nothing looks broken.
     */
    @Test
    fun each_sizing_mode_steps_its_own_number() {
        val lots = QuickTradeDefaults(mode = "lots", lots = 0.01)
        assertEquals(0.02, stepped(lots, 1, 0.01, 0.01, 100.0).lots, 1e-12)

        val pct = QuickTradeDefaults(mode = "percent", riskPct = 0.5)
        assertEquals(0.55, stepped(pct, 1, 0.01, 0.01, 100.0).riskPct, 1e-9)
        assertEquals(0.45, stepped(pct, -1, 0.01, 0.01, 100.0).riskPct, 1e-9)

        val cash = QuickTradeDefaults(mode = "cash", riskCash = 5.0)
        assertEquals(6.0, stepped(cash, 1, 0.01, 0.01, 100.0).riskCash, 1e-9)
    }

    @Test
    fun a_step_that_would_change_nothing_is_disabled() {
        // Already at the broker minimum: minus must not offer a no-op.
        val atFloor = QuickTradeDefaults(mode = "lots", lots = 0.01)
        assertTrue(!canStep(atFloor, -1, 0.01, 0.01, 100.0))
        assertTrue(canStep(atFloor, 1, 0.01, 0.01, 100.0))

        // Risk cannot go below its own floor either.
        val tinyRisk = QuickTradeDefaults(mode = "percent", riskPct = 0.05)
        assertTrue(!canStep(tinyRisk, -1, 0.01, 0.01, 100.0))
    }

    @Test
    fun a_press_never_moves_a_size_from_outside_the_range_to_its_end() {
        val price = QuickTradeDefaults(mode = "lots", lots = 59990.29)
        assertTrue(!canStep(price, -1, 0.01, 0.01, 100.0))
        assertTrue(!canStep(price, 1, 0.01, 0.01, 100.0))
        assertTrue(!canStep(QuickTradeDefaults(mode = "lots", lots = 100.0), 1, 0.01, 0.01, 100.0))
        // Less must never become more.
        assertTrue(!canStep(QuickTradeDefaults(mode = "percent", riskPct = 0.03), -1, 0.01, 0.01, 100.0))
        assertTrue(!canStep(QuickTradeDefaults(mode = "cash", riskCash = 0.5), -1, 0.01, 0.01, 100.0))
    }
}
