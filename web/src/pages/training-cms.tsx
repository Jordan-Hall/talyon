import { useEffect, useState } from "react";
import type { Admin } from "../api/admin";
import type { RiskReviewReport, TrainingTrack } from "../api/training";
import { ErrorNote, Loading } from "../ui/ui";
import "./training.css";

export function TrainingCmsSection({ admin }: { admin: Admin }) {
  const [tracks, setTracks] = useState<TrainingTrack[]>([]);
  const [reviews, setReviews] = useState<RiskReviewReport | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);

  // New / Edit custom course form
  const [courseId, setCourseId] = useState("");
  const [title, setTitle] = useState("");
  const [summary, setSummary] = useState("");
  const [lessonTitle, setLessonTitle] = useState("");
  const [lessonBody, setLessonBody] = useState("");
  const [videoUrl, setVideoUrl] = useState("");
  const [published, setPublished] = useState(true);
  const [busy, setBusy] = useState(false);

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
    const cleanId = courseId.trim().toLowerCase().replace(/[^a-z0-9-_]/g, "-");
    if (!cleanId || !title.trim()) {
      setError("Enter both a course slug ID and title.");
      return;
    }
    setBusy(true);
    setError(null);
    setStatus(null);
    try {
      await admin.upsertTrainingCourse({
        id: cleanId,
        title: title.trim(),
        summary: summary.trim(),
        published,
        lessons: [
          {
            id: `custom:${cleanId}:l1`,
            title: lessonTitle.trim() || `${title.trim()} — Overview`,
            minutes: 8,
            summary: summary.trim() || "Brand-authored module",
            body:
              lessonBody.trim() ||
              "Add your brand's core playbook rules, screenshots, or video walkthrough here.",
            video_url: videoUrl.trim(),
            key_takeaways: ["Published via Staff Training CMS"],
          },
        ],
      });
      setStatus(`Saved custom course "${title.trim()}".`);
      setCourseId("");
      setTitle("");
      setSummary("");
      setLessonTitle("");
      setLessonBody("");
      setVideoUrl("");
      await reload();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not save course.");
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteCourse = async (id: string) => {
    setBusy(true);
    setError(null);
    try {
      await admin.deleteTrainingCourse(id);
      setStatus(`Deleted custom course ${id}.`);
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
      setStatus(`Cleared Safeguarding Hold for user #${userId}.`);
      await reload();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not clear safeguarding hold.");
    } finally {
      setBusy(false);
    }
  };

  if (loading) return <Loading what="training courses and safeguarding queue" />;

  const customCourses = tracks.filter((t) => t.custom);

  return (
    <div className="tr-cms-grid">
      <section className="tr-card">
        <p className="tr-eyebrow">Staff Course &amp; Lesson CMS</p>
        <h3>Publish Custom Brand Training Course</h3>
        <p className="tr-muted">
          Add brand-specific playbooks or video lessons alongside the 9 built-in risk-first tracks without code deploys.
        </p>
        <ErrorNote message={error} />
        {status && <p className="tr-note">{status}</p>}

        <div className="tr-form-grid">
          <label className="tr-field">
            <span>Course Slug ID</span>
            <input
              placeholder="e.g. london-gold-playbook"
              value={courseId}
              onChange={(e) => setCourseId(e.target.value)}
            />
          </label>
          <label className="tr-field">
            <span>Course Title</span>
            <input
              placeholder="London Open Gold Playbook"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
            />
          </label>
        </div>
        <label className="tr-field">
          <span>Summary</span>
          <input
            placeholder="Short description shown on the curriculum card"
            value={summary}
            onChange={(e) => setSummary(e.target.value)}
          />
        </label>
        <label className="tr-field">
          <span>Lesson 1 Title</span>
          <input
            placeholder="Pre-London liquidity map"
            value={lessonTitle}
            onChange={(e) => setLessonTitle(e.target.value)}
          />
        </label>
        <label className="tr-field">
          <span>Lesson Content</span>
          <textarea
            rows={4}
            placeholder="Write the lesson body here…"
            value={lessonBody}
            onChange={(e) => setLessonBody(e.target.value)}
          />
        </label>
        <label className="tr-field">
          <span>Optional Video URL (HTTPS)</span>
          <input
            placeholder="https://..."
            value={videoUrl}
            onChange={(e) => setVideoUrl(e.target.value)}
          />
        </label>
        <label className="tr-check-row">
          <input
            type="checkbox"
            checked={published}
            onChange={(e) => setPublished(e.target.checked)}
          />
          <span>Publish immediately to brand learners</span>
        </label>
        <button
          type="button"
          className="tr-btn-primary"
          disabled={busy}
          onClick={handleSaveCourse}
        >
          {busy ? "Saving…" : "Save Custom Course"}
        </button>

        <div className="tr-cms-list">
          <strong>Brand Custom Courses ({customCourses.length})</strong>
          {customCourses.length === 0 ? (
            <p className="tr-muted">No custom brand courses yet. The 9 built-in tracks are active.</p>
          ) : (
            customCourses.map((c) => (
              <div key={c.id} className="tr-cms-row">
                <div>
                  <strong>{c.title}</strong> ({c.id})
                  <p className="tr-muted">
                    {c.published ? "Published" : "Draft"} · {c.lessons.length} lesson(s)
                  </p>
                </div>
                <button
                  type="button"
                  className="tr-btn-ghost"
                  disabled={busy}
                  onClick={() => handleDeleteCourse(c.id)}
                >
                  Delete
                </button>
              </div>
            ))
          )}
        </div>
      </section>

      <section className="tr-card">
        <p className="tr-eyebrow">Safeguarding Oversight</p>
        <h3>Step 0 Safeguarding Hold Queue</h3>
        <p className="tr-muted">
          Learners who flagged vulnerability, borrowed funds, or emotional distress pause here until staff review and confirm readiness.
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
                <span className="tr-stat-label">On Safeguarding Hold</span>
              </div>
            </div>
            <div className="tr-cms-list">
              {reviews.holds.length === 0 ? (
                <p className="tr-muted">No learners currently waiting in the Safeguarding Hold queue.</p>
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
                      Clear Hold
                    </button>
                  </div>
                ))
              )}
            </div>
          </>
        ) : (
          <p className="tr-muted">Safeguarding review metrics require Users View permission.</p>
        )}
      </section>
    </div>
  );
}
