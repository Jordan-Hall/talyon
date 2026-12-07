package com.golddesk.mobile.engine

object EngineRecoveryPolicy {
    /** Background WorkManager execution alone is not an Android 12+ FGS exemption. */
    fun mayStartFromBackground(sdk: Int): Boolean = sdk < 31
}
