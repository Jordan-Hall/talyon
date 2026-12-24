package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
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

    /** "Lock out these hours" reads the rules, changes one thing and sends them back. */
    @Test
    fun limitsInMoneySurviveBeingReadAndSentBack() {
        val sent = """{"enabled":true,"preset_name":"Custom","initial_balance":50000.0,"day_reset":"chicago","custom":{"daily_loss":1000.0,"total_loss":2000.0,"trail_day_end":true,"lock_at":50000.0,"highest_day_end":51000.0}}"""
        val rules = json.decodeFromString(PropRuleSetDto.serializer(), sent)
        val back = json.parseToJsonElement(json.encodeToString(PropRuleSetDto.serializer(), rules.copy(blockedUtcHours = listOf(3)))).jsonObject
        val was = json.parseToJsonElement(sent).jsonObject
        assertEquals(was["custom"], back["custom"])
        assertEquals(was["day_reset"], back["day_reset"])
    }

    /** An older engine's rules are sent back without the new parts, not with made-up ones. */
    @Test
    fun rulesWithoutLimitsInMoneyStayThatWay() {
        val back = json.parseToJsonElement(json.encodeToString(PropRuleSetDto.serializer(), PropRuleSetDto(enabled = true, presetName = "FTMO"))).jsonObject
        assertNull(back["custom"])
        assertNull(back["day_reset"])
    }

    @Test
    fun aFirmsLimitsAreSentAsTypedWithNothingFilledIn() {
        val off = PropRuleSetDto(blockedUtcHours = listOf(3), hardBlock = false)
        assertEquals(OwnLimits(), OwnLimits.of(off))
        val made = OwnLimits(start = "50,000", daily = "1000", total = "2000", trail = true, lock = "50000", reset = "chicago").build(off)
        assertEquals(CustomLimitsDto(1000.0, 2000.0, true, 50000.0, 0.0), made.custom)
        assertEquals("Custom", made.presetName)
        assertEquals(0.0, made.maxTradeRiskPct, 0.0)
        assertEquals(0.0, made.consistencyCapPct, 0.0)
        assertEquals(listOf(3), made.blockedUtcHours)
        assertFalse(made.hardBlock)
        assertEquals(OwnLimits("50000", "1000", "2000", true, "50000", "", "", "chicago"), OwnLimits.of(made))
        // A floor that does not move has nowhere to stop.
        assertNull(OwnLimits(start = "50000", lock = "50000").build(off).custom!!.lockAt)
        for (bad in listOf(OwnLimits(), OwnLimits(start = "ten"), OwnLimits(start = "50000", daily = "-5"), OwnLimits(start = "50000", total = "NaN"))) {
            assertThrows(IllegalArgumentException::class.java) { bad.build(off) }
        }
    }

    @Test
    fun theBestDayIsSaidPlainly() {
        val pounds = { v: Double -> "£%.0f".format(v) }
        assertEquals("Best day: no profit to compare it with yet. The most allowed is 40% of the profit.", OwnLimits.bestDay(BestDayDto(capPct = 40.0), pounds))
        assertEquals("▲ Best day: £600, 60% of the £1000 profit, above the 40% allowed. £500 more profit on other days would bring it within.",
            OwnLimits.bestDay(BestDayDto(600.0, 1000.0, 60.0, 40.0, false, 500.0), pounds))
    }
}
