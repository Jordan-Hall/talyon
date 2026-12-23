package com.golddesk.mobile

import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.QuickTradeDefaults
import com.golddesk.mobile.data.quickTradePlan
import org.junit.Assert.*
import org.junit.Test

class QuickTradePlanTest {
    @Test fun protectedOneClickKeepsStopAndTargetOnCorrectSideForBothDirections() {
        val spec = CoreSpec(symbol = "XAUUSD")
        for (buy in listOf(true, false)) {
            val plan = quickTradePlan(QuickTradeDefaults(), spec, 1000.0, 2000.0, buy, attachProtection = true)
            assertNull(plan.error)
            assertTrue(plan.stop > 0 && plan.target > 0)
            val sign = if (buy) 1 else -1
            assertTrue((2000.0 - plan.stop) * sign > 0)
            assertTrue((plan.target - 2000.0) * sign > 0)
        }
    }
    @Test fun withThePresetOffThereIsNoStopOrTargetAndTheSizeIsTheOneChosen() {
        val plan = quickTradePlan(QuickTradeDefaults(lots = 0.05), CoreSpec(stopsLevelPoints = 100_000), 1000.0, 2000.0, true, attachProtection = false)
        assertNull(plan.error)
        assertEquals(0.05, plan.volume, 1e-9)
        assertEquals(0.0, plan.stop, 0.0)
        assertEquals(0.0, plan.target, 0.0)
    }
    @Test fun invalidPresetIsRefusedInsteadOfSilentlyDroppingProtection() {
        val plan = quickTradePlan(QuickTradeDefaults(), CoreSpec(stopsLevelPoints = 1000), 1000.0, 2000.0, true, attachProtection = true)
        assertNotNull(plan.error)
        assertEquals(0.0, plan.volume, 0.0)
    }
}
