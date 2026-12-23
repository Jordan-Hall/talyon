package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PropGuardModelsTest {
    // The same settings CoreClient reads the engine with.
    private val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true; explicitNulls = false }

    /** The engine writes "no limit" as null, which is also what it answers when the Guardian is turned off. */
    @Test
    fun aGuardianWithNoLimitIsRead() {
        val off = json.decodeFromString(
            PropGuardStatusDto.serializer(),
            """{"level":"off","daily_loss_used_pct":0.0,"daily_buffer_cash":null,"total_dd_used_pct":0.0,"total_buffer_cash":null,"blocked_reasons":[]}""",
        )
        assertEquals("off", off.level)
        assertNull(off.dailyBufferCash)
        assertNull(off.totalBufferCash)
        val verdict = json.decodeFromString(
            PropPreTradeVerdictDto.serializer(),
            """{"allowed":true,"level":"off","reasons":[],"max_safe_risk_cash":null}""",
        )
        assertNull(verdict.maxSafeRiskCash)
    }

    @Test
    fun theRoomLeftIsRead() {
        val on = json.decodeFromString(PropGuardStatusDto.serializer(), """{"level":"clear","daily_buffer_cash":500.5}""")
        assertEquals(500.5, on.dailyBufferCash!!, 1e-9)
    }
}
