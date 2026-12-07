package com.golddesk.mobile.engine

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ServiceStartPolicyTest {
    @Test
    fun aRecordedPauseBlocksEveryBackgroundRestart() {
        for (sdk in 26..36) assertFalse(ServiceStartPolicy.allowBackgroundStart(sdk, paused = true))
    }
    @Test
    fun modernAndroidRequiresUserInteractionRatherThanAWatchdogLoop() {
        for (sdk in 31..36) assertFalse(ServiceStartPolicy.allowBackgroundStart(sdk, paused = false))
    }
    @Test
    fun olderAndroidMayRecoverOnlyWhenNotPaused() {
        for (sdk in 26..30) assertTrue(ServiceStartPolicy.allowBackgroundStart(sdk, paused = false))
    }
}
