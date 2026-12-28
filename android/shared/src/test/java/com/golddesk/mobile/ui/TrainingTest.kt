package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TrainingTest {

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
