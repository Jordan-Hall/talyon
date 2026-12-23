package com.golddesk.mobile.engine

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ServiceStartPolicyTest {
    @Test
    fun aRecordedPauseBlocksEveryBackgroundRestart() {
        for (sdk in 26..36) assertFalse(ServiceStartPolicy.allowBackgroundStart(sdk, paused = true, unrestricted = true))
    }
    @Test
    fun modernAndroidRequiresUserInteractionRatherThanAWatchdogLoop() {
        for (sdk in 31..36) assertFalse(ServiceStartPolicy.allowBackgroundStart(sdk, paused = false, unrestricted = false))
    }
    @Test
    fun anAppLetRunWithoutBatteryLimitsComesBackByItself() {
        for (sdk in 31..37) {
            assertTrue(ServiceStartPolicy.allowBackgroundStart(sdk, paused = false, unrestricted = true))
            assertTrue(ServiceStartPolicy.restartAtOnce(sdk, unrestricted = true))
            assertFalse(ServiceStartPolicy.restartAtOnce(sdk, unrestricted = false))
        }
    }
    @Test
    fun olderAndroidMayRecoverOnlyWhenNotPaused() {
        for (sdk in 26..30) assertTrue(ServiceStartPolicy.allowBackgroundStart(sdk, paused = false, unrestricted = false))
    }
}
