// Typed API client for the Unified Training Platform (public, member, and staff CMS).

import {
  array,
  bool,
  nullable,
  num,
  object,
  str,
  unknownValue,
  withDefault,
  type Decoder,
  type Infer,
} from "./decode";
import { request, seg } from "./http";
import type { Hub } from "./hub";

const text = withDefault(str, "");
const dictDecoder: Decoder<Record<string, unknown>> = (v) =>
  v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {};

export const ukSupportDecoder = object({
  name: str,
  phone: text,
  url: str,
  note: text,
});

/** A lesson as the hub keeps it (`TrainingLesson` in crates/talyon-hub/src/training.rs). */
export const lessonDecoder = object({
  id: str,
  title: str,
  minutes: withDefault(num, 6),
  format: withDefault(str, "read"),
  summary: text,
  body_md: text,
  video_url: text,
  drill_id: text,
  starter_pine: text,
});

export const quizQuestionDecoder = object({
  id: str,
  prompt: str,
  options: array(str),
});

export const trackDecoder = object({
  id: str,
  number: text,
  slug: str,
  title: str,
  subtitle: text,
  free_public: withDefault(bool, false),
  custom: withDefault(bool, false),
  /** Null from a hub that does not say. */
  published: withDefault(nullable(bool), null),
  est_minutes: withDefault(num, 20),
  lessons: withDefault(array(lessonDecoder), []),
  quiz_id: text,
  quiz_pass_pct: withDefault(num, 80),
  quiz_questions: withDefault(array(quizQuestionDecoder), []),
});

export const trainingStateDecoder = object({
  risk_status: text,
  risk_reasons: withDefault(array(str), []),
  risk_updated_ms: withDefault(num, 0),
  completed_lessons: withDefault(array(str), []),
  quiz_scores: withDefault(dictDecoder, {}),
  drills_passed: withDefault(dictDecoder, {}),
  certificates: withDefault(array(unknownValue), []),
  streak_days: withDefault(num, 0),
  last_active_day: text,
  readiness_score: withDefault(num, 0),
});

export const publicCatalogueDecoder = object({
  tracks: array(trackDecoder),
  uk_support: withDefault(array(ukSupportDecoder), []),
});

export const trainingMeDecoder = object({
  state: trainingStateDecoder,
  tracks: array(trackDecoder),
  uk_support: withDefault(array(ukSupportDecoder), []),
});

export const quizResultDecoder = object({
  quiz_id: str,
  score_pct: num,
  pass_pct: num,
  passed: bool,
  feedback: array(
    object({
      question_id: str,
      correct: bool,
      explanation: text,
    }),
  ),
  state: trainingStateDecoder,
});

export const drillSubmitResultDecoder = object({
  drill_id: str,
  passed: bool,
  certificate_issued: unknownValue,
  state: trainingStateDecoder,
});

export const coachRecommendationDecoder = object({
  severity: text,
  title: str,
  detail: text,
  track_id: text,
  drill_id: text,
});

export const coachDecoder = object({
  trades_analysed: withDefault(num, 0),
  readiness_score: withDefault(num, 0),
  risk_status: text,
  recommendations: withDefault(array(coachRecommendationDecoder), []),
});

export const riskReviewHoldDecoder = object({
  user_id: num,
  name: text,
  email: text,
  reasons: withDefault(array(str), []),
  updated_ms: withDefault(num, 0),
});

export const riskReviewsDecoder = object({
  cleared_learners: withDefault(num, 0),
  hold_learners: withDefault(num, 0),
  holds: withDefault(array(riskReviewHoldDecoder), []),
});

export type UkSupportResource = Infer<typeof ukSupportDecoder>;
export type TrainingLesson = Infer<typeof lessonDecoder>;
export type TrainingTrack = Infer<typeof trackDecoder>;

/** The first practice a track's lessons offer, or "" when it has none. */
export const trackDrill = (t: TrainingTrack): string => t.lessons.find((l) => l.drill_id)?.drill_id ?? "";

/** A lesson in the shape the hub takes: what is empty is left out. */
export function lessonForHub(l: TrainingLesson) {
  const { video_url, drill_id, starter_pine, ...rest } = l;
  return { ...rest, ...(video_url && { video_url }), ...(drill_id && { drill_id }), ...(starter_pine && { starter_pine }) };
}
export type TrainingState = Infer<typeof trainingStateDecoder>;
export type QuizAttemptResult = Infer<typeof quizResultDecoder>;
export type CoachReport = Infer<typeof coachDecoder>;
export type RiskReviewReport = Infer<typeof riskReviewsDecoder>;

export interface RiskGateSubmission {
  is_18_or_older: boolean;
  can_afford_loss: boolean;
  using_borrowed_money: boolean;
  in_financial_distress: boolean;
  trading_under_emotional_distress: boolean;
  understands_no_guarantees: boolean;
  commits_to_risk_cap: boolean;
}

export function fetchPublicTrainingCatalogue() {
  return request("/v1/public/training/catalogue", publicCatalogueDecoder);
}

export class TrainingApi {
  constructor(private readonly hub: Hub) {}

  me() {
    return this.hub.call("/v1/training/me", trainingMeDecoder);
  }

  submitRiskGate(answers: RiskGateSubmission) {
    return this.hub.call("/v1/training/risk-gate", object({
      state: trainingStateDecoder,
      uk_support: withDefault(array(ukSupportDecoder), []),
    }), {
      method: "POST",
      body: answers,
    });
  }

  completeLesson(lessonId: string) {
    return this.hub.call(
      `/v1/training/lessons/${seg(lessonId)}/complete`,
      object({ state: trainingStateDecoder }),
      { method: "POST", body: {} },
    );
  }

  submitQuiz(quizId: string, answers: number[]) {
    return this.hub.call(
      `/v1/training/quizzes/${seg(quizId)}/attempt`,
      quizResultDecoder,
      { method: "POST", body: { answers } },
    );
  }

  submitDrill(
    drillId: string,
    payload: { passed: boolean; score_pct: number; summary: string; max_risk_pct: number },
  ) {
    return this.hub.call(
      `/v1/training/drills/${seg(drillId)}/submit`,
      drillSubmitResultDecoder,
      { method: "POST", body: payload },
    );
  }

  coach() {
    return this.hub.call("/v1/training/coach", coachDecoder);
  }
}
