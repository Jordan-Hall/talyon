import { describe, expect, it } from "vitest";
import { lessonForHub, trackDecoder, trackDrill } from "../api/training";
import { blankCourse, blankLesson, courseProblem, courseSlug, draftOf, newLessonId } from "./training-cms";

// As the hub writes it (crates/talyon-hub/src/training.rs).
const fromHub = {
  id: "custom:london", slug: "london", number: "20", title: "London", subtitle: "Gold", free_public: false,
  requires_risk_gate: true, requires_risk_quiz: true, est_minutes: 12, quiz_id: "", quiz_pass_pct: 80, quiz_questions: [], custom: true, published: false,
  lessons: [
    { id: "custom:london:l1", title: "One", minutes: 5, format: "read", summary: "s", body_md: "**Rule:** wait." },
    { id: "custom:london:l2", title: "Two", minutes: 7, format: "drill", summary: "", body_md: "b", drill_id: "drill:xauusd-bos" },
  ],
};

describe("courses", () => {
  const track = trackDecoder(fromHub, "track");
  it("reads what the hub sends: the lesson's words, its length and its practice", () => {
    expect(track.lessons[0]!.body_md).toBe("**Rule:** wait.");
    expect(track.est_minutes).toBe(12);
    expect(track.published).toBe(false);
    expect(trackDrill(track)).toBe("drill:xauusd-bos");
  });
  it("opens a saved course with every lesson, and sends back what it was given", () => {
    const d = draftOf(track);
    expect(courseSlug(d)).toBe("custom:london");
    expect(d.lessons.map(lessonForHub)).toEqual(fromHub.lessons);
  });
  it("gives each new lesson an id no other has", () => {
    const lessons = [...draftOf(track).lessons, blankLesson(), blankLesson()];
    const ids = lessons.map((l, i) => l.id || newLessonId("custom:london", lessons, i));
    expect(new Set(ids).size).toBe(4);
  });
  it("says what is missing, and never writes over another course", () => {
    expect(courseProblem(blankCourse(), [])).toContain("title");
    const d = { ...blankCourse(), title: "London", lessons: [{ ...blankLesson(), title: "a", body_md: "b" }] };
    expect(courseProblem(d, [])).toBeNull();
    expect(courseProblem(d, [track])).toContain("already have");
  });
});
