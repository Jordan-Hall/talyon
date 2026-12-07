package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TrainingTest {

    @Test
    fun calculatesExactGoldPositionSizeAndPropGuardFlag() {
        val res = TrainingLogic.calculatePositionSize(
            balance = 10_000.0,
            riskPct = 1.0,
            entryPrice = 2650.0,
            stopPrice = 2642.0,
            contractSize = 100.0,
        )
        assertEquals(0.12, res.lots, 0.001)
        assertEquals(96.0, res.effectiveRiskMoney, 0.01)
        assertTrue(res.propSafe)

        val reckless = TrainingLogic.calculatePositionSize(
            balance = 10_000.0,
            riskPct = 3.5,
            entryPrice = 2650.0,
            stopPrice = 2645.0,
            contractSize = 100.0,
        )
        assertFalse(reckless.propSafe)
        assertTrue(reckless.warning?.contains("2%") == true)
    }

    @Test
    fun parsesTrainingCatalogueStateAndCoachJson() {
        val sample = """
            {
              "tracks": [
                {
                  "id": "01-risk-foundation",
                  "number": "01",
                  "title": "Risk & Vulnerability Foundation",
                  "subtitle": "Protect capital first.",
                  "badge": "Free",
                  "estimated_minutes": 25,
                  "lessons": [
                    {
                      "id": "01:l1",
                      "title": "Why traders blow up",
                      "minutes": 7,
                      "summary": "Math of ruin",
                      "body": "Keep risk <= 1%.",
                      "key_takeaways": ["Cap risk at 1%"]
                    }
                  ],
                  "quiz_id": "quiz:risk_knowledge",
                  "quiz_pass_pct": 90,
                  "quiz_questions": [
                    {"id": "q1", "prompt": "Max risk?", "options": ["1%", "20%"]}
                  ]
                }
              ],
              "state": {
                "risk_status": "cleared",
                "risk_reasons": [],
                "completed_lessons": ["01:l1"],
                "quiz_scores": {"quiz:risk_knowledge": {"passed": true, "best_pct": 100}},
                "streak_days": 4,
                "readiness_score": 45,
                "certificates": []
              },
              "uk_support": [
                {"name": "StepChange", "phone": "0800 138 1111", "url": "https://www.stepchange.org/", "note": "Free debt help"}
              ]
            }
        """.trimIndent()

        val (tracks, state, support) = TrainingLogic.parseCatalogueAndState(sample)
        assertEquals(1, tracks.size)
        assertEquals("01-risk-foundation", tracks[0].id)
        assertEquals("cleared", state?.riskStatus)
        assertEquals(4, state?.streakDays)
        assertTrue(state?.passedQuizzes?.contains("quiz:risk_knowledge") == true)
        assertEquals(1, support.size)
    }

    @Test
    fun calculatesPositiveExpectancyCorrectly() {
        val exp = TrainingLogic.calculateExpectancyR(winRatePct = 45.0, rewardToRisk = 2.0)
        assertEquals(0.35, exp, 0.001)
    }
}
