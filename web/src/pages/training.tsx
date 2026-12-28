import { lazy, Suspense, useEffect, useMemo, useState } from "react";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import {
  TrainingApi,
  fetchPublicTrainingCatalogue,
  type CoachReport,
  type QuizAttemptResult,
  type RiskGateSubmission,
  type TrainingState,
  trackDrill,
  type TrainingTrack,
  type UkSupportResource,
} from "../api/training";
import {
  INSTRUMENT_SPECS,
  calculateExpectancy,
  calculatePositionSize,
  getMarketSessions,
  runMonteCarloRiskOfRuin,
} from "../training/calculators";
import { ErrorNote, Loading, Page } from "../ui/ui";
import "./training.css";

const ChartDrillLab = lazy(() =>
  import("../training/ChartDrillLab").then((m) => ({ default: m.ChartDrillLab })),
);
const PineTrainingLab = lazy(() =>
  import("../training/PineTrainingLab").then((m) => ({ default: m.PineTrainingLab })),
);

type TrainingTab = "curriculum" | "drills" | "pine" | "tools";

function FreeSeoTools() {
  const [specId, setSpecId] = useState("XAUUSD");
  const spec = INSTRUMENT_SPECS.find((s) => s.id === specId) ?? INSTRUMENT_SPECS[0]!;
  const [balance, setBalance] = useState("");
  const [riskPct, setRiskPct] = useState("");
  const [entry, setEntry] = useState("");
  const [stop, setStop] = useState("");

  const [winRate, setWinRate] = useState("45");
  const [rr, setRr] = useState("2.0");
  const [mcRisk, setMcRisk] = useState("0.75");
  const [mcTrades, setMcTrades] = useState("100");
  const [ruinDd, setRuinDd] = useState("10");

  const [clockTick, setClockTick] = useState(() => Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setClockTick(Date.now()), 30_000);
    return () => window.clearInterval(t);
  }, []);

  const selectInstrument = (nextId: string) => {
    setSpecId(nextId);
    // Another market's prices are no use for this one.
    setEntry("");
    setStop("");
  };

  const pos = useMemo(
    () =>
      calculatePositionSize({
        balance: Number(balance),
        riskPct: Number(riskPct),
        entryPrice: Number(entry),
        stopPrice: Number(stop),
        contractSize: spec.contractSize,
      }),
    [balance, riskPct, entry, stop, spec.contractSize],
  );

  const exp = useMemo(
    () =>
      calculateExpectancy({
        winRatePct: Number(winRate),
        rewardToRisk: Number(rr),
        riskPctPerTrade: Number(mcRisk),
        tradesCount: Number(mcTrades),
      }),
    [winRate, rr, mcRisk, mcTrades],
  );

  const mc = useMemo(
    () =>
      runMonteCarloRiskOfRuin({
        winRatePct: Number(winRate),
        rewardToRisk: Number(rr),
        riskPctPerTrade: Number(mcRisk),
        tradesPerRun: Number(mcTrades),
        runs: 400,
        ruinDrawdownPct: Number(ruinDd),
      }),
    [winRate, rr, mcRisk, mcTrades, ruinDd],
  );

  const sessions = useMemo(() => getMarketSessions(new Date(clockTick)), [clockTick]);

  return (
    <div className="tr-tools-grid">
      <section className="tr-card">
        <p className="tr-eyebrow">Free Risk Tool #1</p>
        <h2>Position Size Calculator (Gold, Forex, Indices &amp; BTC)</h2>
        <p className="tr-muted">
          Calculate exact lots before clicking Buy or Sell so one stop-out never breaks your daily limit.
        </p>
        <div className="tr-form-grid">
          <label className="tr-field">
            <span>Instrument</span>
            <select value={specId} onChange={(e) => selectInstrument(e.target.value)}>
              {INSTRUMENT_SPECS.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.label}
                </option>
              ))}
            </select>
          </label>
          <label className="tr-field">
            <span>Account Balance ($)</span>
            <input type="number" value={balance} onChange={(e) => setBalance(e.target.value)} />
          </label>
          <label className="tr-field">
            <span>Risk Per Trade (%)</span>
            <input type="number" step="0.1" value={riskPct} onChange={(e) => setRiskPct(e.target.value)} />
          </label>
          <label className="tr-field">
            <span>Entry Price</span>
            <input type="number" step="any" value={entry} onChange={(e) => setEntry(e.target.value)} />
          </label>
          <label className="tr-field">
            <span>Stop Loss Price</span>
            <input type="number" step="any" value={stop} onChange={(e) => setStop(e.target.value)} />
          </label>
        </div>
        {/* Nothing is called safe before it is filled in. */}
        {[balance, riskPct, entry, stop].every((v) => v.trim() !== "") && (
        <div className="tr-output-grid">
          <div className="tr-stat-card">
            <span className="tr-stat-val">{pos.lots.toFixed(2)} lots</span>
            <span className="tr-stat-label">Recommended size</span>
          </div>
          <div className="tr-stat-card">
            <span className="tr-stat-val">${pos.effectiveRiskMoney.toFixed(2)}</span>
            <span className="tr-stat-label">Effective risk ({pos.effectiveRiskPct.toFixed(2)}%)</span>
          </div>
          <div className="tr-stat-card">
            <span className="tr-stat-val">{pos.stopDistance.toFixed(spec.pipSize < 0.01 ? 4 : 2)}</span>
            <span className="tr-stat-label">Stop distance</span>
          </div>
          <div className="tr-stat-card">
            <span className="tr-stat-val">{pos.propSafe ? "Prop Safe" : "Review Risk"}</span>
            <span className="tr-stat-label">PropGuard check</span>
          </div>
        </div>
        )}
        {pos.warning && <div className="tr-result tr-result-warn">{pos.warning}</div>}
      </section>

      <section className="tr-card">
        <p className="tr-eyebrow">Free Risk Tool #2 &amp; #3</p>
        <h2>Monte Carlo Risk-of-Ruin &amp; R-Multiple Expectancy</h2>
        <p className="tr-muted">
          400-run seeded drawdown simulator showing how position risk controls your chance of blowing a prop or personal account.
        </p>
        <div className="tr-form-grid">
          <label className="tr-field">
            <span>Win Rate (%)</span>
            <input type="number" value={winRate} onChange={(e) => setWinRate(e.target.value)} />
          </label>
          <label className="tr-field">
            <span>Reward : Risk (R)</span>
            <input type="number" step="0.1" value={rr} onChange={(e) => setRr(e.target.value)} />
          </label>
          <label className="tr-field">
            <span>Risk / Trade (%)</span>
            <input type="number" step="0.1" value={mcRisk} onChange={(e) => setMcRisk(e.target.value)} />
          </label>
          <label className="tr-field">
            <span>Trades Simulated</span>
            <input type="number" value={mcTrades} onChange={(e) => setMcTrades(e.target.value)} />
          </label>
          <label className="tr-field">
            <span>Max Drawdown Limit (%)</span>
            <input type="number" value={ruinDd} onChange={(e) => setRuinDd(e.target.value)} />
          </label>
        </div>
        <div className="tr-output-grid">
          <div className="tr-stat-card">
            <span className="tr-stat-val">{mc.ruinProbabilityPct}%</span>
            <span className="tr-stat-label">Breach probability ({ruinDd}% DD)</span>
          </div>
          <div className="tr-stat-card">
            <span className="tr-stat-val">
              {exp.expectancyR >= 0 ? "+" : ""}
              {exp.expectancyR.toFixed(2)}R
            </span>
            <span className="tr-stat-label">Expectancy / trade</span>
          </div>
          <div className="tr-stat-card">
            <span className="tr-stat-val">{mc.p95MaxDrawdownPct}%</span>
            <span className="tr-stat-label">95th pct max DD</span>
          </div>
          <div className="tr-stat-card">
            <span className="tr-stat-val">{mc.longestLosingStreak95}</span>
            <span className="tr-stat-label">95th pct loss streak</span>
          </div>
        </div>
        <p className="tr-note">
          Breakeven win rate: {exp.breakevenWinRatePct.toFixed(1)}% · {exp.verdict}
        </p>
      </section>

      <section className="tr-card">
        <p className="tr-eyebrow">Free Risk Tool #4</p>
        <h2>Live Gold &amp; Forex Session Clock ({sessions.utcClock})</h2>
        <p className="tr-muted">
          {sessions.overlapActive
            ? "London / New York overlap is ACTIVE — peak XAU/USD liquidity window."
            : "Outside London/NY overlap — watch spreads closely and respect session levels."}
        </p>
        <div className="tr-session-list">
          {sessions.sessions.map((s) => (
            <div key={s.id} className="tr-session-row">
              <div>
                <strong>{s.name}</strong> · <span className="tr-muted">{s.utcRange}</span>
                <p className="tr-muted">{s.goldNote}</p>
              </div>
              <span className={s.open ? "tr-badge tr-badge-pass" : "tr-badge tr-badge-lock"}>
                {s.open ? "OPEN" : "CLOSED"}
              </span>
            </div>
          ))}
        </div>
      </section>
    </div>
  );
}

/** A lesson's words: blank lines part paragraphs and **bold** is bold. Nothing else is read as markup. */
export function LessonText({ text }: { text: string }) {
  return (
    <>
      {text.split(/\n\s*\n/).filter((p) => p.trim()).map((p, i) => (
        <p key={i} style={{ whiteSpace: "pre-line" }}>
          {p.split("**").map((part, k) => (k % 2 ? <strong key={k}>{part}</strong> : part))}
        </p>
      ))}
    </>
  );
}

export function TrainingPage({
  initialTab = "curriculum",
  initialSlug,
}: {
  initialTab?: TrainingTab | undefined;
  initialSlug?: string | undefined;
}) {
  const { user, hub } = useApp();
  const api = useMemo(() => (user ? new TrainingApi(hub) : null), [user, hub]);

  const [tab, setTab] = useState<TrainingTab>(initialTab);
  const [tracks, setTracks] = useState<TrainingTrack[]>([]);
  const [ukSupport, setUkSupport] = useState<UkSupportResource[]>([]);
  const [state, setState] = useState<TrainingState | null>(null);
  const [coach, setCoach] = useState<CoachReport | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const [selectedTrackId, setSelectedTrackId] = useState<string>("");
  const [selectedLessonIdx, setSelectedLessonIdx] = useState(0);
  const [activeDrillId, setActiveDrillId] = useState<string | undefined>(undefined);

  // Step 0 Safeguarding Gate form state
  const [gate, setGate] = useState<RiskGateSubmission>({
    is_18_or_older: false,
    can_afford_loss: false,
    using_borrowed_money: false,
    in_financial_distress: false,
    trading_under_emotional_distress: false,
    understands_no_guarantees: false,
    commits_to_risk_cap: false,
  });
  const [gateBusy, setGateBusy] = useState(false);

  // Quiz state
  const [quizAnswers, setQuizAnswers] = useState<Record<number, number>>({});
  const [quizResult, setQuizResult] = useState<QuizAttemptResult | null>(null);
  const [quizBusy, setQuizBusy] = useState(false);
  const [lessonBusy, setLessonBusy] = useState(false);

  // Web Speech API Listen Mode
  const [speaking, setSpeaking] = useState(false);
  const [speechRate, setSpeechRate] = useState(1.0);

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab]);

  useEffect(() => {
    let alive = true;
    (async () => {
      setLoading(true);
      setError(null);
      try {
        if (api) {
          const [meRes, coachRes] = await Promise.all([
            api.me(),
            api.coach().catch(() => null),
          ]);
          if (!alive) return;
          setTracks(meRes.tracks);
          setUkSupport(meRes.uk_support);
          setState(meRes.state);
          setCoach(coachRes);
          const initialTrack =
            meRes.tracks.find((t) => t.slug === initialSlug || t.id === initialSlug) ??
            meRes.tracks[0];
          if (initialTrack) setSelectedTrackId(initialTrack.id);
        } else {
          const pub = await fetchPublicTrainingCatalogue();
          if (!alive) return;
          setTracks(pub.tracks);
          setUkSupport(pub.uk_support);
          setState(null);
          setCoach(null);
          const initialTrack =
            pub.tracks.find((t) => t.slug === initialSlug || t.id === initialSlug) ??
            pub.tracks[0];
          if (initialTrack) setSelectedTrackId(initialTrack.id);
        }
      } catch (e) {
        if (alive) setError(e instanceof Error ? e.message : "Could not load training.");
      } finally {
        if (alive) setLoading(false);
      }
    })();
    return () => {
      alive = false;
      if (typeof window !== "undefined" && "speechSynthesis" in window) {
        window.speechSynthesis.cancel();
      }
    };
  }, [api, initialSlug]);

  const riskCleared = state?.risk_status === "cleared";
  const riskHold = state?.risk_status === "hold";
  const selectedTrack = tracks.find((t) => t.id === selectedTrackId) ?? tracks[0];
  const selectedLesson = selectedTrack?.lessons[selectedLessonIdx] ?? selectedTrack?.lessons[0];

  const handleGateSubmit = async () => {
    if (!api) return;
    setGateBusy(true);
    setError(null);
    try {
      const res = await api.submitRiskGate(gate);
      setState(res.state);
      setUkSupport(res.uk_support);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not save risk assessment.");
    } finally {
      setGateBusy(false);
    }
  };

  const handleCompleteLesson = async (lessonId: string) => {
    if (!api) return;
    setLessonBusy(true);
    setError(null);
    try {
      const res = await api.completeLesson(lessonId);
      setState(res.state);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not mark lesson complete.");
    } finally {
      setLessonBusy(false);
    }
  };

  const handleQuizSubmit = async () => {
    if (!api || !selectedTrack) return;
    const total = selectedTrack.quiz_questions.length;
    const answers: number[] = [];
    for (let i = 0; i < total; i++) {
      const ans = quizAnswers[i];
      if (ans === undefined) {
        setError("Please select an answer for every question first.");
        return;
      }
      answers.push(ans);
    }
    setQuizBusy(true);
    setError(null);
    try {
      const res = await api.submitQuiz(selectedTrack.quiz_id, answers);
      setQuizResult(res);
      setState(res.state);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not grade quiz.");
    } finally {
      setQuizBusy(false);
    }
  };

  const handleDrillSubmit = async (
    drillId: string,
    payload: { passed: boolean; score_pct: number; summary: string; max_risk_pct: number },
  ) => {
    if (!api) return;
    const res = await api.submitDrill(drillId, payload);
    setState(res.state);
  };

  const toggleListen = (text: string) => {
    if (typeof window === "undefined" || !("speechSynthesis" in window)) return;
    if (speaking) {
      window.speechSynthesis.cancel();
      setSpeaking(false);
      return;
    }
    window.speechSynthesis.cancel();
    const utt = new SpeechSynthesisUtterance(text);
    utt.rate = speechRate;
    utt.onend = () => setSpeaking(false);
    utt.onerror = () => setSpeaking(false);
    setSpeaking(true);
    window.speechSynthesis.speak(utt);
  };


  return (
    <Page
      title="Training"
      intro="Risk-first structured trading education, interactive live-chart & bar-by-bar replay labs, personalised journal coaching, and free risk calculators. Education only — capital at risk — not financial advice."
    >
      <div className="tr-shell">
        <header className="tr-hero">
          <div>
            <p className="tr-eyebrow">Education Only · Capital at Risk · Adults 18+</p>
            <h2>Learn to protect capital before you risk a penny.</h2>
            <p className="tr-muted">
              Nine structured tracks from Risk &amp; Vulnerability Foundations to Order Flow, PropGuard, and Pine Script v6 — unified across Web and native Android.
            </p>
          </div>
          <div className="tr-stats-row">
            <div className="tr-stat-card">
              <span className="tr-stat-val">{state ? `${state.readiness_score}%` : "9 Tracks"}</span>
              <span className="tr-stat-label">{state ? "Readiness score" : "Full curriculum"}</span>
            </div>
            <div className="tr-stat-card">
              <span className="tr-stat-val">{state ? `${state.streak_days}d` : "Free"}</span>
              <span className="tr-stat-label">{state ? "Study streak" : "Track 01 + 4 Tools"}</span>
            </div>
            <div className="tr-stat-card">
              <span className="tr-stat-val">
                {!user
                  ? "Sign In"
                  : riskCleared
                    ? "Cleared"
                    : riskHold
                      ? "On Hold"
                      : "Step 0 Due"}
              </span>
              <span className="tr-stat-label">Safeguarding Gate</span>
            </div>
          </div>
        </header>

        <nav className="tr-nav-tabs" aria-label="Training sections">
          <button
            type="button"
            className={tab === "curriculum" ? "tr-pill tr-pill-active" : "tr-pill"}
            onClick={() => setTab("curriculum")}
          >
            9-Track Curriculum
          </button>
          <button
            type="button"
            className={tab === "drills" ? "tr-pill tr-pill-active" : "tr-pill"}
            onClick={() => setTab("drills")}
          >
            Chart Drills &amp; Replay Lab
          </button>
          <button
            type="button"
            className={tab === "pine" ? "tr-pill tr-pill-active" : "tr-pill"}
            onClick={() => setTab("pine")}
          >
            Pine Script v6 Lab
          </button>
          <button
            type="button"
            className={tab === "tools" ? "tr-pill tr-pill-active" : "tr-pill"}
            onClick={() => setTab("tools")}
          >
            Free Risk Calculators (Public)
          </button>
          {user && (
            <Link className="tr-btn-secondary" to="/settings/accounts">
              Practise on a paper account
            </Link>
          )}
          {!user && (
            <Link className="tr-btn-primary" to="/sign-in">
              Sign in to track progress &amp; earn certificate
            </Link>
          )}
        </nav>

        <ErrorNote message={error} />
        {loading && <Loading what="training curriculum" />}

        {/* Step 0 Mandatory Safeguarding Gate ("Should You Be Trading?") */}
        {!loading && user && state && !riskCleared && (
          <section className={riskHold ? "tr-card tr-hold-card" : "tr-card tr-gate-card"}>
            <p className="tr-eyebrow">Mandatory Step 0 · Safeguarding Assessment</p>
            <h2>Should You Be Trading Right Now?</h2>
            {riskHold ? (
              <div>
                <p className="tr-muted">
                  Your answers indicate circumstances where leveraged trading could cause real financial or personal harm. We have paused course progression on a calm Safeguarding Hold to protect you.
                </p>
                {state.risk_reasons.length > 0 && (
                  <ul className="tr-takeaways">
                    {state.risk_reasons.map((r, i) => (
                      <li key={i}>{r}</li>
                    ))}
                  </ul>
                )}
                <p className="tr-note">
                  Free, confidential UK support is available right now. Once your situation stabilises, you may re-submit the assessment or contact our team for a Safeguarding review.
                </p>
                <div className="tr-support-grid">
                  {ukSupport.map((s) => (
                    <div key={s.name} className="tr-support-item">
                      <strong>{s.name}</strong>
                      <span>{s.phone}</span>
                      <span className="tr-muted">{s.note}</span>
                      <a href={s.url} target="_blank" rel="noreferrer">
                        Visit {s.name} →
                      </a>
                    </div>
                  ))}
                </div>
              </div>
            ) : (
              <p className="tr-muted">
                Every learner completes this 60-second check honestly before trading tracks, chart drills, or Replay challenges unlock.
              </p>
            )}

            <div className="tr-check-list">
              <label className="tr-check-row">
                <input
                  type="checkbox"
                  checked={gate.is_18_or_older}
                  onChange={(e) => setGate({ ...gate, is_18_or_older: e.target.checked })}
                />
                <span>I confirm I am aged 18 or older.</span>
              </label>
              <label className="tr-check-row">
                <input
                  type="checkbox"
                  checked={gate.can_afford_loss}
                  onChange={(e) => setGate({ ...gate, can_afford_loss: e.target.checked })}
                />
                <span>Any money I would ever risk is strictly discretionary — losing 100% would not affect rent, bills, or family essentials.</span>
              </label>
              <label className="tr-check-row">
                <input
                  type="checkbox"
                  checked={gate.using_borrowed_money}
                  onChange={(e) => setGate({ ...gate, using_borrowed_money: e.target.checked })}
                />
                <span>I am planning to fund trading with borrowed money, credit cards, overdrafts, or loans. (Check only if true)</span>
              </label>
              <label className="tr-check-row">
                <input
                  type="checkbox"
                  checked={gate.in_financial_distress}
                  onChange={(e) => setGate({ ...gate, in_financial_distress: e.target.checked })}
                />
                <span>I am currently behind on essential bills or hoping trading will solve urgent debt. (Check only if true)</span>
              </label>
              <label className="tr-check-row">
                <input
                  type="checkbox"
                  checked={gate.trading_under_emotional_distress}
                  onChange={(e) =>
                    setGate({ ...gate, trading_under_emotional_distress: e.target.checked })
                  }
                />
                <span>I am experiencing severe emotional distress or urge to chase past losses right now. (Check only if true)</span>
              </label>
              <label className="tr-check-row">
                <input
                  type="checkbox"
                  checked={gate.understands_no_guarantees}
                  onChange={(e) =>
                    setGate({ ...gate, understands_no_guarantees: e.target.checked })
                  }
                />
                <span>I understand this platform is educational only, not financial advice, and most retail CFD accounts lose money.</span>
              </label>
              <label className="tr-check-row">
                <input
                  type="checkbox"
                  checked={gate.commits_to_risk_cap}
                  onChange={(e) => setGate({ ...gate, commits_to_risk_cap: e.target.checked })}
                />
                <span>I commit to learning strict position sizing (&le; 1% risk per trade) and mandatory Stop Losses before risking real capital.</span>
              </label>
            </div>
            <button
              type="button"
              className="tr-btn-primary"
              disabled={gateBusy}
              onClick={handleGateSubmit}
            >
              {gateBusy ? "Evaluating…" : riskHold ? "Re-submit Safeguarding Assessment" : "Complete Step 0 & Unlock Training"}
            </button>
          </section>
        )}

        {/* Readiness Certificates */}
        {state && state.certificates.length > 0 && (
          <section className="tr-cert-card">
            <p className="tr-eyebrow">Verified Readiness Certificate</p>
            {state.certificates.map((raw, i) => {
              const cert = raw as Record<string, unknown>;
              return (
                <div key={i}>
                  <strong>{String(cert.title ?? "Risk-First Trading Readiness Certificate")}</strong>
                  <p className="tr-muted">
                    Awarded to {String(cert.holder ?? "Member")} · ID: {String(cert.id ?? "cert")}
                  </p>
                </div>
              );
            })}
          </section>
        )}

        {/* Personalised Journal Coach Card */}
        {coach && coach.recommendations.length > 0 && tab === "curriculum" && (
          <section className="tr-card tr-coach-card">
            <div className="tr-lab-header">
              <div>
                <p className="tr-eyebrow">Journal-Driven Personalised Coach</p>
                <h2>Your Next Highest-Impact Focus ({coach.trades_analysed} closed trades analysed)</h2>
              </div>
              <Link className="tr-btn-secondary" to="/journal">
                Open Trade Journal
              </Link>
            </div>
            <div className="tr-coach-list">
              {coach.recommendations.map((rec, i) => (
                <div
                  key={i}
                  className={`tr-coach-item tr-coach-item-${rec.severity === "high" ? "high" : rec.severity === "medium" ? "medium" : "info"}`}
                >
                  <strong>{rec.title}</strong>
                  <p className="tr-muted">{rec.detail}</p>
                  <div className="tr-replay-actions">
                    {rec.track_id && (
                      <button
                        type="button"
                        className="tr-btn-secondary"
                        onClick={() => {
                          setSelectedTrackId(rec.track_id);
                          setSelectedLessonIdx(0);
                          setQuizResult(null);
                        }}
                      >
                        Open Prescribed Track
                      </button>
                    )}
                    {rec.drill_id && (
                      <button
                        type="button"
                        className="tr-btn-ghost"
                        onClick={() => {
                          setActiveDrillId(rec.drill_id);
                          setTab(rec.drill_id.startsWith("pine:") ? "pine" : "drills");
                        }}
                      >
                        Launch Drill
                      </button>
                    )}
                  </div>
                </div>
              ))}
            </div>
          </section>
        )}

        {/* Tab 1: 9-Track Curriculum + Lesson Reader + Listen Mode + Quizzes */}
        {!loading && tab === "curriculum" && (
          <>
            <section className="tr-tracks-grid" aria-label="Training tracks">
              {tracks.map((tr) => {
                const doneLessons = tr.lessons.filter((l) =>
                  state?.completed_lessons.includes(l.id),
                ).length;
                const quizInfo = state?.quiz_scores[tr.quiz_id] as
                  | { passed?: boolean; best_pct?: number }
                  | undefined;
                const isSelected = selectedTrack?.id === tr.id;
                return (
                  <article
                    key={tr.id}
                    className={isSelected ? "tr-track-card tr-track-card-selected" : "tr-track-card"}
                  >
                    <div>
                      <div className="tr-track-top">
                        <span className="tr-track-num">TRACK {tr.number}</span>
                        <span
                          className={
                            quizInfo?.passed
                              ? "tr-badge tr-badge-pass"
                              : "tr-badge"
                          }
                        >
                          {quizInfo?.passed
                            ? `Quiz Passed (${quizInfo.best_pct ?? 100}%)`
                            : tr.free_public ? "Free" : tr.custom ? "From your desk" : "Members"}
                        </span>
                      </div>
                      <h3>{tr.title}</h3>
                      <p className="tr-muted">{tr.subtitle}</p>
                    </div>
                    <div className="tr-track-footer">
                      <span className="tr-muted">
                        {doneLessons}/{tr.lessons.length} lessons · {tr.est_minutes} min
                      </span>
                      <button
                        type="button"
                        className={isSelected ? "tr-btn-primary" : "tr-btn-secondary"}
                        onClick={() => {
                          setSelectedTrackId(tr.id);
                          setSelectedLessonIdx(0);
                          setQuizAnswers({});
                          setQuizResult(null);
                        }}
                      >
                        {isSelected ? "Reading" : "Open Track"}
                      </button>
                    </div>
                  </article>
                );
              })}
            </section>

            {selectedTrack && (
              <section className="tr-card">
                <div className="tr-lab-header">
                  <div>
                    <p className="tr-eyebrow">
                      Track {selectedTrack.number}
                    </p>
                    <h2>{selectedTrack.title}</h2>
                  </div>
                  {trackDrill(selectedTrack) && (
                    <button
                      type="button"
                      className="tr-btn-primary"
                      onClick={() => {
                        setActiveDrillId(trackDrill(selectedTrack));
                        setTab(trackDrill(selectedTrack).startsWith("pine:") ? "pine" : "drills");
                      }}
                    >
                      Launch Interactive Lab →
                    </button>
                  )}
                </div>

                <div className="tr-reader-layout">
                  <aside className="tr-lesson-list" aria-label="Track lessons">
                    {selectedTrack.lessons.map((l, idx) => {
                      const done = Boolean(state?.completed_lessons.includes(l.id));
                      return (
                        <button
                          key={l.id}
                          type="button"
                          className={
                            idx === selectedLessonIdx
                              ? "tr-lesson-btn tr-lesson-btn-active"
                              : "tr-lesson-btn"
                          }
                          onClick={() => setSelectedLessonIdx(idx)}
                        >
                          <span>
                            {idx + 1}. {l.title}
                          </span>
                          <span className="tr-muted">{done ? "✓" : `${l.minutes}m`}</span>
                        </button>
                      );
                    })}
                  </aside>

                  <div>
                    {selectedLesson && (
                      <article>
                        <h3>{selectedLesson.title}</h3>
                        <p className="tr-muted">{selectedLesson.summary}</p>

                        <div className="tr-audio-bar">
                          <button
                            type="button"
                            className="tr-btn-secondary"
                            onClick={() =>
                              toggleListen(
                                `${selectedLesson.title}. ${selectedLesson.summary}. ${selectedLesson.body_md.replace(/\*\*/g, "")}`,
                              )
                            }
                          >
                            {speaking ? "Stop Audio" : "Listen to Lesson (Audio)"}
                          </button>
                          <label className="tr-field-inline">
                            <span>Speed</span>
                            <select
                              value={String(speechRate)}
                              onChange={(e) => setSpeechRate(Number(e.target.value))}
                            >
                              <option value="1">1.0×</option>
                              <option value="1.25">1.25×</option>
                              <option value="1.5">1.5×</option>
                            </select>
                          </label>
                        </div>

                        <LessonText text={selectedLesson.body_md} />
                        {selectedLesson.video_url.startsWith("https://") && (
                          <p>
                            <a href={selectedLesson.video_url} target="_blank" rel="noreferrer">Watch the video</a>
                          </p>
                        )}

                        {user ? (
                          <button
                            type="button"
                            className="tr-btn-primary"
                            disabled={lessonBusy || !riskCleared}
                            onClick={() => handleCompleteLesson(selectedLesson.id)}
                          >
                            {state?.completed_lessons.includes(selectedLesson.id)
                              ? "Lesson Completed ✓"
                              : lessonBusy
                                ? "Saving…"
                                : riskCleared
                                  ? "Mark Lesson Complete"
                                  : "Complete Step 0 First"}
                          </button>
                        ) : (
                          <Link className="tr-btn-primary" to="/sign-in">
                            Sign in to mark lessons complete
                          </Link>
                        )}
                      </article>
                    )}

                    {/* Track Assessment Quiz */}
                    {selectedTrack.quiz_questions.length > 0 && (
                      <div className="tr-quiz-box">
                        <h3>
                          Track {selectedTrack.number} Knowledge Check (Pass: {selectedTrack.quiz_pass_pct}%)
                        </h3>
                        {selectedTrack.quiz_questions.map((q, qIdx) => (
                          <div key={q.id} className="tr-quiz-q">
                            <strong>
                              Q{qIdx + 1}. {q.prompt}
                            </strong>
                            <div className="tr-quiz-options">
                              {q.options.map((opt, optIdx) => (
                                <label key={optIdx} className="tr-quiz-opt">
                                  <input
                                    type="radio"
                                    name={q.id}
                                    checked={quizAnswers[qIdx] === optIdx}
                                    onChange={() =>
                                      setQuizAnswers((prev) => ({ ...prev, [qIdx]: optIdx }))
                                    }
                                  />
                                  <span>{opt}</span>
                                </label>
                              ))}
                            </div>
                          </div>
                        ))}
                        {user ? (
                          <button
                            type="button"
                            className="tr-btn-primary"
                            disabled={quizBusy || !riskCleared}
                            onClick={handleQuizSubmit}
                          >
                            {quizBusy
                              ? "Grading…"
                              : riskCleared
                                ? "Submit Knowledge Check"
                                : "Complete Step 0 First"}
                          </button>
                        ) : (
                          <Link className="tr-btn-secondary" to="/sign-in">
                            Sign in to take the graded Knowledge Check
                          </Link>
                        )}

                        {quizResult && (
                          <div
                            className={
                              quizResult.passed
                                ? "tr-result tr-result-pass"
                                : "tr-result tr-result-warn"
                            }
                          >
                            <strong>
                              Score: {quizResult.score_pct}% (Required: {quizResult.pass_pct}%) —{" "}
                              {quizResult.passed ? "PASSED!" : "Review explanations & retry"}
                            </strong>
                            <ul className="tr-takeaways">
                              {quizResult.feedback.map((f) => (
                                <li key={f.question_id}>
                                  <strong>{f.correct ? "✓ Correct:" : "✗ Review:"}</strong>{" "}
                                  {f.explanation}
                                </li>
                              ))}
                            </ul>
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                </div>
              </section>
            )}
          </>
        )}

        {/* Tab 2: Interactive Chart Drills & Bar-by-Bar Replay Lab */}
        {tab === "drills" && (
          <Suspense fallback={<Loading what="interactive chart drill lab" />}>
            <ChartDrillLab
              initialDrillId={activeDrillId}
              canSubmit={Boolean(user && riskCleared)}
              onSubmitResult={handleDrillSubmit}
            />
          </Suspense>
        )}

        {/* Tab 3: Guided Pine Script v6 Lab */}
        {tab === "pine" && (
          <Suspense fallback={<Loading what="Pine Script training lab" />}>
            <PineTrainingLab
              hub={user ? hub : null}
              canSubmit={Boolean(user && riskCleared)}
              onCompleteLab={async (drillId, summary) => {
                await handleDrillSubmit(drillId, {
                  passed: true,
                  score_pct: 100,
                  summary,
                  max_risk_pct: 0,
                });
              }}
            />
          </Suspense>
        )}

        {/* Tab 4: Free Public SEO Calculators & Live Session Clock */}
        {tab === "tools" && <FreeSeoTools />}
      </div>
    </Page>
  );
}
