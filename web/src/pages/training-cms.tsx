import { useEffect, useState } from "react";
import type { Admin } from "../api/admin";
import type { RiskReviewReport, TrainingLesson, TrainingTrack } from "../api/training";
import { ErrorNote, Loading } from "../ui/ui";
import "./training.css";

export interface CourseDraft {
  /** The saved course being changed, or "" for a new one. */
  editing: string;
  title: string;
  summary: string;
  sortOrder: number;
  published: boolean;
  lessons: TrainingLesson[];
}

export const blankLesson = (): TrainingLesson => ({
  id: "", title: "", minutes: 5, format: "read", summary: "", body_md: "", video_url: "", drill_id: "", starter_pine: "",
});
export const blankCourse = (): CourseDraft => ({ editing: "", title: "", summary: "", sortOrder: 20, published: false, lessons: [blankLesson()] });

/** A saved course as the form shows it, with every lesson and what each one carries. */
export const draftOf = (t: TrainingTrack): CourseDraft => ({
  editing: t.id,
  title: t.title,
  summary: t.subtitle,
  sortOrder: Number(t.number) || 20,
  published: t.published ?? true,
  lessons: t.lessons.length ? t.lessons.map((l) => ({ ...l })) : [blankLesson()],
});

/** The course's id: kept when it is being changed, made from the title when it is new. */
export const courseSlug = (d: CourseDraft): string =>
  d.editing || d.title.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 60);

/** An id no other lesson has: progress is kept against it, so a saved lesson's never changes. */
export function newLessonId(course: string, lessons: TrainingLesson[], at: number): string {
  const base = `custom:${course.replace(/^custom:/, "")}:l`;
  const taken = new Set(lessons.map((l) => l.id));
  const free: string[] = [];
  for (let n = 1; free.length <= at; n++) if (!taken.has(`${base}${n}`)) free.push(`${base}${n}`);
  return free[at]!;
}

export function courseProblem(d: CourseDraft, saved: TrainingTrack[]): string | null {
  if (!d.title.trim()) return "Give the course a title.";
  const slug = courseSlug(d);
  if (!slug) return "The title needs at least one letter or number.";
  if (!d.editing && saved.some((t) => t.id === `custom:${slug}`)) return "You already have a course with this title. Edit that one, or choose another title.";
  for (const [i, l] of d.lessons.entries()) {
    if (!l.title.trim()) return `Lesson ${i + 1} needs a title.`;
    if (!l.body_md.trim() && !l.video_url.trim() && !l.drill_id) return `Lesson ${i + 1} needs some text or a video.`;
    if (l.video_url.trim() && !l.video_url.trim().startsWith("https://")) return `Lesson ${i + 1}: the video link must start with https://.`;
  }
  return null;
}

export function TrainingCmsSection({ admin }: { admin: Admin }) {
  const [tracks, setTracks] = useState<TrainingTrack[]>([]);
  const [reviews, setReviews] = useState<RiskReviewReport | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);

  const [draft, setDraft] = useState<CourseDraft>(blankCourse);
  const [busy, setBusy] = useState(false);
  const setLesson = (at: number, change: Partial<TrainingLesson>) =>
    setDraft((d) => ({ ...d, lessons: d.lessons.map((l, i) => (i === at ? { ...l, ...change } : l)) }));

  const reload = async () => {
    setLoading(true);
    setError(null);
    try {
      const [cRes, rRes] = await Promise.all([
        admin.trainingCourses(),
        admin.trainingRiskReviews().catch(() => null),
      ]);
      setTracks(cRes.tracks);
      setReviews(rRes);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not load training CMS.");
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void reload();
  }, [admin]);

  const handleSaveCourse = async () => {
    const problem = courseProblem(draft, tracks);
    if (problem) {
      setError(problem);
      return;
    }
    setBusy(true);
    setError(null);
    setStatus(null);
    try {
      const id = courseSlug(draft);
      await admin.upsertTrainingCourse({
        id,
        title: draft.title.trim(),
        summary: draft.summary.trim(),
        sort_order: draft.sortOrder,
        published: draft.published,
        lessons: draft.lessons.map((l, i) => ({
          ...l,
          id: l.id || newLessonId(id, draft.lessons, i),
          title: l.title.trim(),
          summary: l.summary.trim(),
          video_url: l.video_url.trim(),
        })),
      });
      setStatus(draft.published ? `Saved "${draft.title.trim()}". Learners can see it.` : `Saved "${draft.title.trim()}" as a draft. Only staff can see it.`);
      setDraft(blankCourse());
      await reload();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not save the course.");
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteCourse = async (id: string, name: string) => {
    if (!window.confirm(`Delete "${name}" and all its lessons? This can't be undone.`)) return;
    setBusy(true);
    setError(null);
    try {
      await admin.deleteTrainingCourse(id);
      setStatus(`Deleted "${name}".`);
      if (draft.editing === id) setDraft(blankCourse());
      await reload();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not delete course.");
    } finally {
      setBusy(false);
    }
  };

  const handleClearHold = async (userId: number) => {
    setBusy(true);
    setError(null);
    try {
      await admin.clearTrainingRiskHold(userId);
      setStatus(`User #${userId} is off hold.`);
      await reload();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not take them off hold.");
    } finally {
      setBusy(false);
    }
  };

  if (loading) return <Loading what="training courses and safeguarding queue" />;

  const customCourses = tracks.filter((t) => t.custom);

  return (
    <div className="tr-cms-grid">
      <section className="tr-card">
        <h3>{draft.editing ? `Edit "${draft.title || "course"}"` : "New course"}</h3>
        <p className="tr-muted">Your own lessons, shown to your learners beside the built-in courses.</p>
        <ErrorNote message={error} />
        {status && <p className="tr-note" role="status">{status}</p>}

        <label className="tr-field">
          <span>Course title</span>
          <input placeholder="London open on gold" value={draft.title} maxLength={140} onChange={(e) => setDraft({ ...draft, title: e.target.value })} />
        </label>
        <label className="tr-field">
          <span>Short description</span>
          <input value={draft.summary} onChange={(e) => setDraft({ ...draft, summary: e.target.value })} />
        </label>

        {draft.lessons.map((l, i) => (
          <fieldset key={i} className="tr-cms-lesson">
            <legend>Lesson {i + 1}</legend>
            <label className="tr-field">
              <span>Title</span>
              <input value={l.title} onChange={(e) => setLesson(i, { title: e.target.value })} />
            </label>
            <label className="tr-field">
              <span>Summary</span>
              <input value={l.summary} onChange={(e) => setLesson(i, { summary: e.target.value })} />
            </label>
            <label className="tr-field">
              <span>Lesson text (leave a blank line between paragraphs)</span>
              <textarea rows={6} value={l.body_md} onChange={(e) => setLesson(i, { body_md: e.target.value })} />
            </label>
            <div className="tr-form-grid">
              <label className="tr-field">
                <span>Minutes to read</span>
                <input type="number" min={1} max={600} value={l.minutes} onChange={(e) => setLesson(i, { minutes: Math.min(600, Math.max(1, Math.round(Number(e.target.value)) || 1)) })} />
              </label>
              <label className="tr-field">
                <span>Video link (optional)</span>
                <input placeholder="https://" value={l.video_url} onChange={(e) => setLesson(i, { video_url: e.target.value })} />
              </label>
            </div>
            {draft.lessons.length > 1 && (
              <button type="button" className="tr-btn-ghost" onClick={() => setDraft({ ...draft, lessons: draft.lessons.filter((_, k) => k !== i) })}>
                Remove lesson {i + 1}
              </button>
            )}
          </fieldset>
        ))}
        <button type="button" className="tr-btn-secondary" onClick={() => setDraft({ ...draft, lessons: [...draft.lessons, blankLesson()] })}>
          Add a lesson
        </button>

        <label className="tr-check-row">
          <input type="checkbox" checked={draft.published} onChange={(e) => setDraft({ ...draft, published: e.target.checked })} />
          <span>Show it to learners. Leave this off to keep it as a draft.</span>
        </label>
        <div className="tr-cms-actions">
          <button type="button" className="tr-btn-primary" disabled={busy} onClick={() => void handleSaveCourse()}>
            {busy ? "Saving…" : "Save course"}
          </button>
          {draft.editing && (
            <button type="button" className="tr-btn-ghost" disabled={busy} onClick={() => setDraft(blankCourse())}>
              Cancel
            </button>
          )}
        </div>

        <div className="tr-cms-list">
          <strong>Your courses ({customCourses.length})</strong>
          {customCourses.length === 0 ? (
            <p className="tr-muted">None yet. Learners see the built-in courses.</p>
          ) : (
            customCourses.map((c) => (
              <div key={c.id} className="tr-cms-row">
                <div>
                  <strong>{c.title}</strong>
                  <p className="tr-muted">
                    {c.published === null ? "" : c.published ? "Shown to learners, " : "Draft, "}{c.lessons.length} {c.lessons.length === 1 ? "lesson" : "lessons"}
                  </p>
                </div>
                <div className="tr-cms-actions">
                  <button type="button" className="tr-btn-secondary" disabled={busy} onClick={() => { setDraft(draftOf(c)); setError(null); setStatus(null); }}>
                    Edit
                  </button>
                  <button type="button" className="tr-btn-ghost" disabled={busy} onClick={() => void handleDeleteCourse(c.id, c.title)}>
                    Delete
                  </button>
                </div>
              </div>
            ))
          )}
        </div>
      </section>

      <section className="tr-card">
        <h3>Learners on hold</h3>
        <p className="tr-muted">
          Learners who said they are vulnerable, trading borrowed money or in distress wait here until someone on your team has spoken to them.
        </p>
        {reviews ? (
          <>
            <div className="tr-stats-row">
              <div className="tr-stat-card">
                <span className="tr-stat-val">{reviews.cleared_learners}</span>
                <span className="tr-stat-label">Cleared learners</span>
              </div>
              <div className="tr-stat-card">
                <span className="tr-stat-val">{reviews.hold_learners}</span>
                <span className="tr-stat-label">On hold</span>
              </div>
            </div>
            <div className="tr-cms-list">
              {reviews.holds.length === 0 ? (
                <p className="tr-muted">Nobody is on hold.</p>
              ) : (
                reviews.holds.map((h) => (
                  <div key={h.user_id} className="tr-cms-row">
                    <div>
                      <strong>{h.name || `User #${h.user_id}`}</strong> ({h.email})
                      <ul className="tr-takeaways">
                        {h.reasons.map((r, i) => (
                          <li key={i}>{r}</li>
                        ))}
                      </ul>
                    </div>
                    <button
                      type="button"
                      className="tr-btn-secondary"
                      disabled={busy}
                      onClick={() => handleClearHold(h.user_id)}
                    >
                      Take off hold
                    </button>
                  </div>
                ))
              )}
            </div>
          </>
        ) : (
          <p className="tr-muted">You need permission to view users to see this.</p>
        )}
      </section>
    </div>
  );
}
