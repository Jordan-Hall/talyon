package com.golddesk.mobile.ui

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

data class TrainingLessonUi(
    val id: String,
    val title: String,
    val minutes: Int,
    val summary: String,
    val body: String,
    val keyTakeaways: List<String>,
)

data class TrainingQuizQuestionUi(
    val id: String,
    val prompt: String,
    val options: List<String>,
)

data class TrainingTrackUi(
    val id: String,
    val number: String,
    val title: String,
    val subtitle: String,
    val badge: String,
    val estimatedMinutes: Int,
    val lessons: List<TrainingLessonUi>,
    val quizId: String,
    val quizPassPct: Int,
    val quizQuestions: List<TrainingQuizQuestionUi>,
)

data class UkSupportUi(
    val name: String,
    val phone: String,
    val url: String,
    val note: String,
)

data class TrainingStateUi(
    val riskStatus: String = "not_started",
    val riskReasons: List<String> = emptyList(),
    val completedLessons: Set<String> = emptySet(),
    val passedQuizzes: Set<String> = emptySet(),
    val streakDays: Int = 0,
    val readinessScore: Int = 0,
    val certificateCount: Int = 0,
)

data class CoachRecUi(
    val severity: String,
    val title: String,
    val detail: String,
    val trackId: String,
)

data class TrainingCoachUi(
    val tradesAnalysed: Int = 0,
    val recommendations: List<CoachRecUi> = emptyList(),
)

object TrainingLogic {
    private val json = Json { ignoreUnknownKeys = true }

    fun calculateExpectancyR(winRatePct: Double, rewardToRisk: Double): Double {
        val p = (winRatePct / 100.0).coerceIn(0.0, 1.0)
        val rr = rewardToRisk.coerceAtLeast(0.05)
        return p * rr - (1.0 - p)
    }

    fun parseCatalogueAndState(rawJson: String): Triple<List<TrainingTrackUi>, TrainingStateUi?, List<UkSupportUi>> {
        val root = json.parseToJsonElement(rawJson).jsonObject
        val tracks = root["tracks"]?.jsonArray?.mapNotNull { el ->
            val o = el.jsonObject
            val id = o["id"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
            val lessons = o["lessons"]?.jsonArray?.mapNotNull { lEl ->
                val lo = lEl.jsonObject
                val lid = lo["id"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
                TrainingLessonUi(
                    id = lid,
                    title = lo["title"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                    minutes = lo["minutes"]?.jsonPrimitive?.intOrNull ?: 6,
                    summary = lo["summary"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                    body = lo["body"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                    keyTakeaways = lo["key_takeaways"]?.jsonArray?.mapNotNull { it.jsonPrimitive.contentOrNull }.orEmpty(),
                )
            }.orEmpty()
            val questions = o["quiz_questions"]?.jsonArray?.mapNotNull { qEl ->
                val qo = qEl.jsonObject
                val qid = qo["id"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
                TrainingQuizQuestionUi(
                    id = qid,
                    prompt = qo["prompt"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                    options = qo["options"]?.jsonArray?.mapNotNull { it.jsonPrimitive.contentOrNull }.orEmpty(),
                )
            }.orEmpty()
            TrainingTrackUi(
                id = id,
                number = o["number"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                title = o["title"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                subtitle = o["subtitle"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                badge = o["badge"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                estimatedMinutes = o["estimated_minutes"]?.jsonPrimitive?.intOrNull ?: 20,
                lessons = lessons,
                quizId = o["quiz_id"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                quizPassPct = o["quiz_pass_pct"]?.jsonPrimitive?.intOrNull ?: 80,
                quizQuestions = questions,
            )
        }.orEmpty()

        val stateObj = root["state"] as? JsonObject
        val state = stateObj?.let { parseStateObject(it) }
        val support = root["uk_support"]?.jsonArray?.mapNotNull { el ->
            val o = el.jsonObject
            UkSupportUi(
                name = o["name"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null,
                phone = o["phone"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                url = o["url"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                note = o["note"]?.jsonPrimitive?.contentOrNull.orEmpty(),
            )
        }.orEmpty()
        return Triple(tracks, state, support)
    }

    fun parseStateObject(so: JsonObject): TrainingStateUi {
        val passedQuizzes = so["quiz_scores"]?.jsonObject?.entries
            ?.filter { (_, v) -> (v as? JsonObject)?.get("passed")?.jsonPrimitive?.booleanOrNull == true }
            ?.map { it.key }
            ?.toSet()
            .orEmpty()
        return TrainingStateUi(
            riskStatus = so["risk_status"]?.jsonPrimitive?.contentOrNull ?: "not_started",
            riskReasons = so["risk_reasons"]?.jsonArray?.mapNotNull { it.jsonPrimitive.contentOrNull }.orEmpty(),
            completedLessons = so["completed_lessons"]?.jsonArray?.mapNotNull { it.jsonPrimitive.contentOrNull }?.toSet().orEmpty(),
            passedQuizzes = passedQuizzes,
            streakDays = so["streak_days"]?.jsonPrimitive?.intOrNull ?: 0,
            readinessScore = so["readiness_score"]?.jsonPrimitive?.intOrNull ?: 0,
            certificateCount = so["certificates"]?.jsonArray?.size ?: 0,
        )
    }

    fun parseCoach(rawJson: String): TrainingCoachUi {
        val root = json.parseToJsonElement(rawJson).jsonObject
        val recs = root["recommendations"]?.jsonArray?.mapNotNull { el ->
            val o = el.jsonObject
            CoachRecUi(
                severity = o["severity"]?.jsonPrimitive?.contentOrNull ?: "info",
                title = o["title"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null,
                detail = o["detail"]?.jsonPrimitive?.contentOrNull.orEmpty(),
                trackId = o["track_id"]?.jsonPrimitive?.contentOrNull.orEmpty(),
            )
        }.orEmpty()
        return TrainingCoachUi(
            tradesAnalysed = root["trades_analysed"]?.jsonPrimitive?.intOrNull ?: 0,
            recommendations = recs,
        )
    }
}
