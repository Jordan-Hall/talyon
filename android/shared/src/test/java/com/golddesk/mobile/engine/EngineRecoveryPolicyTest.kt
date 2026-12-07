package com.golddesk.mobile.engine

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class EngineRecoveryPolicyTest {
    @Test fun legacyDevicesCanAttemptBackgroundRecovery() {
        for (sdk in 26..30) assertTrue(EngineRecoveryPolicy.mayStartFromBackground(sdk))
    }

    @Test fun workersAndBootDoNotBypassModernForegroundStartRules() {
        for (sdk in 31..37) assertFalse(EngineRecoveryPolicy.mayStartFromBackground(sdk))
    }
}
