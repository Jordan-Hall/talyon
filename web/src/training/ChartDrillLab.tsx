import { useMemo, useState } from "react";
import { UnifiedChart, type PineVisualOverlay } from "../chart/UnifiedChart";
import type { Timeframe } from "../chart/bars";
import { useDark } from "../app/theme";
import {
  TRAINING_DRILLS,
  gradeChartMark,
  gradeReplaySession,
  stepReplayPosition,
  type ChartDrillScenario,
  type MarkGrade,
  type ReplayGrade,
  type ReplayTrade,
} from "./drill-grader";

interface Props {
  initialDrillId?: string | undefined;
  canSubmit: boolean;
  onSubmitResult?: (
    drillId: string,
    result: { passed: boolean; score_pct: number; summary: string; max_risk_pct: number },
  ) => Promise<void>;
}

const RISK_PRESETS = [
  { id: "prop", label: "Prop Safe (0.25%)", pct: 0.25 },
  { id: "scalp", label: "Scalp (0.50%)", pct: 0.5 },
  { id: "intraday", label: "Intraday (1.00%)", pct: 1.0 },
  { id: "over", label: "Over-Risk Test (2.50%)", pct: 2.5 },
] as const;

export function ChartDrillLab({ initialDrillId, canSubmit, onSubmitResult }: Props) {
  const dark = useDark();
  const defaultDrill = TRAINING_DRILLS[0]!;
  const [scenarioId, setScenarioId] = useState<string>(
    TRAINING_DRILLS.some((d) => d.id === initialDrillId)
      ? (initialDrillId as string)
      : defaultDrill.id,
  );
  const scenario: ChartDrillScenario =
    TRAINING_DRILLS.find((d) => d.id === scenarioId) ?? defaultDrill;

  // Mark-the-chart state
  const [markPrice, setMarkPrice] = useState("");
  const [markGrade, setMarkGrade] = useState<MarkGrade | null>(null);

  // Replay simulator state (zero future bars revealed!)
  const [revealCount, setRevealCount] = useState(scenario.initialRevealCount);
  const [riskPct, setRiskPct] = useState(0.5);
  const [slPts, setSlPts] = useState("6.0");
  const [tpPts, setTpPts] = useState("12.0");
  const [trades, setTrades] = useState<ReplayTrade[]>([]);
  const [replayGrade, setReplayGrade] = useState<ReplayGrade | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [submitNote, setSubmitNote] = useState<string | null>(null);

  const selectScenario = (id: string) => {
    const next = TRAINING_DRILLS.find((d) => d.id === id) ?? defaultDrill;
    setScenarioId(next.id);
    setRevealCount(next.initialRevealCount);
    setTrades([]);
    setMarkGrade(null);
    setReplayGrade(null);
    setSubmitNote(null);
  };

  const visibleBars = useMemo(
    () =>
      scenario.mode === "mark"
        ? scenario.bars.slice(0, scenario.initialRevealCount)
        : scenario.bars.slice(0, Math.min(revealCount, scenario.bars.length)),
    [scenario, revealCount],
  );

  const currentBar = visibleBars[visibleBars.length - 1];
  const openTradeIdx = trades.findIndex((t) => t.exitBar === undefined);
  const openTrade = openTradeIdx >= 0 ? trades[openTradeIdx] : null;

  // Render marked horizontal price line or open replay position directly on UnifiedChart
  const pineOverlays = useMemo<PineVisualOverlay[]>(() => {
    if (scenario.mode !== "mark") {
      if (!openTrade) return [];
      return [{
        title: "Open trade",
        overlay: true,
        hlines: [
          { price: openTrade.entryPrice, title: openTrade.side === "buy" ? "Buy" : "Sell", color: "#d9a441" },
          { price: openTrade.sl, title: "Stop", color: "#ef4444" },
          { price: openTrade.tp, title: "Target", color: "#22c55e" },
        ],
      }];
    }
    const parsed = Number(markPrice);
    const hlines: { price: number; title?: string; color?: string | null }[] = [];
    if (Number.isFinite(parsed) && parsed > 0) {
      hlines.push({ price: parsed, title: "Your Mark", color: "#d9a441" });
    }
    if (markGrade && scenario.targetPrice) {
      hlines.push({
        price: scenario.targetPrice,
        title: "Reference HL / BOS",
        color: "#22c55e",
      });
    }
    return hlines.length > 0
      ? [{ title: "Drill Mark", overlay: true, hlines }]
      : [];
  }, [scenario, markPrice, markGrade, openTrade]);

  const handleMarkSubmit = async () => {
    const grade = gradeChartMark(scenario, Number(markPrice));
    setMarkGrade(grade);
    setSubmitNote(null);
    if (canSubmit && onSubmitResult) {
      setSubmitting(true);
      try {
        await onSubmitResult(scenario.id, {
          passed: grade.passed,
          score_pct: grade.scorePct,
          summary: grade.feedback,
          max_risk_pct: 0,
        });
        setSubmitNote(grade.passed ? "Drill recorded on your profile." : "Attempt saved — adjust your level and retry.");
      } catch (e) {
        setSubmitNote(e instanceof Error ? e.message : "Could not record drill.");
      } finally {
        setSubmitting(false);
      }
    }
  };

  const openReplayOrder = (side: "buy" | "sell") => {
    if (!currentBar || openTrade) return;
    const slD = Number(slPts);
    const tpD = Number(tpPts);
    if (!(slD > 0) || !(tpD > 0)) return;
    const entry = currentBar.close;
    const sl = side === "buy" ? entry - slD : entry + slD;
    const tp = side === "buy" ? entry + tpD : entry - tpD;
    setTrades((prev) => [
      ...prev,
      {
        side,
        entryBar: visibleBars.length - 1,
        entryPrice: Number(entry.toFixed(2)),
        sl: Number(sl.toFixed(2)),
        firstSl: Number(sl.toFixed(2)),
        tp: Number(tp.toFixed(2)),
        riskPct,
        mfeR: 0,
        maeR: 0,
        movedToBe: false,
      },
    ]);
    setReplayGrade(null);
  };

  const stepBars = (count: number) => {
    let nextReveal = revealCount;
    let nextTrades = [...trades];
    for (let i = 0; i < count; i++) {
      if (nextReveal >= scenario.bars.length) break;
      const bar = scenario.bars[nextReveal];
      if (!bar) break;
      nextTrades = nextTrades.map((t) => stepReplayPosition(t, nextReveal, bar));
      nextReveal += 1;
    }
    setRevealCount(nextReveal);
    setTrades(nextTrades);
  };

  const moveOpenToBreakeven = () => {
    if (openTradeIdx < 0) return;
    setTrades((prev) =>
      prev.map((t, i) =>
        i === openTradeIdx ? { ...t, sl: t.entryPrice, movedToBe: true } : t,
      ),
    );
  };

  const closeOpenManual = () => {
    if (openTradeIdx < 0 || !currentBar) return;
    setTrades((prev) =>
      prev.map((t, i) => {
        if (i !== openTradeIdx) return t;
        const riskDist = Math.max(0.01, Math.abs(t.entryPrice - t.sl));
        const r =
          t.side === "buy"
            ? (currentBar.close - t.entryPrice) / riskDist
            : (t.entryPrice - currentBar.close) / riskDist;
        return {
          ...t,
          exitBar: visibleBars.length - 1,
          exitPrice: currentBar.close,
          outcomeR: Number(r.toFixed(2)),
          reason: "Manual exit",
        };
      }),
    );
  };

  const finishAndGradeReplay = async () => {
    // Auto-close any open trade at current bar close before grading
    const finalized = trades.map((t) => {
      if (t.exitBar !== undefined || !currentBar) return t;
      const riskDist = Math.max(0.01, Math.abs(t.entryPrice - t.sl));
      const r =
        t.side === "buy"
          ? (currentBar.close - t.entryPrice) / riskDist
          : (t.entryPrice - currentBar.close) / riskDist;
      return {
        ...t,
        exitBar: visibleBars.length - 1,
        exitPrice: currentBar.close,
        outcomeR: Number(r.toFixed(2)),
        reason: "Closed at end of replay",
      };
    });
    setTrades(finalized);
    const graded = gradeReplaySession(finalized);
    setReplayGrade(graded);
    setSubmitNote(null);
    if (canSubmit && onSubmitResult) {
      setSubmitting(true);
      try {
        await onSubmitResult(scenario.id, {
          passed: graded.passed,
          score_pct: graded.scorePct,
          summary: graded.summary,
          max_risk_pct: graded.maxRiskPct,
        });
        setSubmitNote(
          graded.passed
            ? "Replay Challenge passed & saved! Check your Readiness Certificate above."
            : "Attempt saved. Reset the replay and stay within <= 1.0% risk with >= 1.5R targets.",
        );
      } catch (e) {
        setSubmitNote(e instanceof Error ? e.message : "Could not record replay result.");
      } finally {
        setSubmitting(false);
      }
    }
  };

  return (
    <section className="tr-lab">
      <div className="tr-lab-tabs" role="tablist" aria-label="Interactive chart drills">
        {TRAINING_DRILLS.map((d) => (
          <button
            key={d.id}
            type="button"
            role="tab"
            aria-selected={d.id === scenario.id}
            className={d.id === scenario.id ? "tr-pill tr-pill-active" : "tr-pill"}
            onClick={() => selectScenario(d.id)}
          >
            {d.mode === "mark" ? "Mark the Chart" : "Bar-by-Bar Replay"} · {d.symbol}
          </button>
        ))}
      </div>

      <div className="tr-lab-header">
        <div>
          <h3>{scenario.title}</h3>
          <p className="tr-muted">{scenario.prompt}</p>
        </div>
        <span className="tr-badge">
          {scenario.symbol} · {scenario.timeframe} · {visibleBars.length}/{scenario.bars.length} bars
        </span>
      </div>

      <div className="tr-chart-frame">
        <UnifiedChart
          bars={visibleBars}
          symbol={scenario.symbol}
          timeframe={scenario.timeframe as Timeframe}
          dark={dark}
          pineOverlays={pineOverlays}
          liveLabel={
            scenario.mode === "replay"
              ? `Recorded candles · ${visibleBars.length}/${scenario.bars.length}`
              : "Recorded candles"
          }
        />
      </div>

      {scenario.mode === "mark" ? (
        <div className="tr-drill-controls">
          <label className="tr-field">
            <span>Marked {scenario.symbol} Structure Price</span>
            <input
              type="number"
              step="0.5"
              value={markPrice}
              onChange={(e) => setMarkPrice(e.target.value)}
            />
          </label>
          <button
            type="button"
            className="tr-btn-primary"
            disabled={submitting}
            onClick={handleMarkSubmit}
          >
            {submitting ? "Grading…" : "Grade My Chart Mark"}
          </button>
          {markGrade && (
            <div className={markGrade.passed ? "tr-result tr-result-pass" : "tr-result tr-result-warn"}>
              <strong>{markGrade.passed ? `Passed (${markGrade.scorePct}%)` : `Try Again (${markGrade.scorePct}%)`}</strong>
              <p>{markGrade.feedback}</p>
            </div>
          )}
        </div>
      ) : (
        <div className="tr-replay-panel">
          <div className="tr-replay-row">
            <div className="tr-preset-group">
              <span className="tr-label">ATM Risk Preset:</span>
              {RISK_PRESETS.map((p) => (
                <button
                  key={p.id}
                  type="button"
                  className={riskPct === p.pct ? "tr-pill tr-pill-active" : "tr-pill"}
                  onClick={() => setRiskPct(p.pct)}
                >
                  {p.label}
                </button>
              ))}
            </div>
            <div className="tr-replay-inputs">
              <label className="tr-field-inline">
                <span>SL ($ pts)</span>
                <input type="number" step="0.5" value={slPts} onChange={(e) => setSlPts(e.target.value)} />
              </label>
              <label className="tr-field-inline">
                <span>TP ($ pts)</span>
                <input type="number" step="0.5" value={tpPts} onChange={(e) => setTpPts(e.target.value)} />
              </label>
            </div>
          </div>

          <div className="tr-replay-actions">
            <button
              type="button"
              className="tr-btn-buy"
              disabled={Boolean(openTrade) || revealCount >= scenario.bars.length}
              onClick={() => openReplayOrder("buy")}
            >
              Buy @ {currentBar?.close.toFixed(2)}
            </button>
            <button
              type="button"
              className="tr-btn-sell"
              disabled={Boolean(openTrade) || revealCount >= scenario.bars.length}
              onClick={() => openReplayOrder("sell")}
            >
              Sell @ {currentBar?.close.toFixed(2)}
            </button>
            <button
              type="button"
              className="tr-btn-secondary"
              disabled={revealCount >= scenario.bars.length}
              onClick={() => stepBars(1)}
            >
              Step +1 Bar
            </button>
            <button
              type="button"
              className="tr-btn-secondary"
              disabled={revealCount >= scenario.bars.length}
              onClick={() => stepBars(4)}
            >
              Step +4 Bars
            </button>
            <button
              type="button"
              className="tr-btn-secondary"
              disabled={!openTrade || openTrade.movedToBe}
              onClick={moveOpenToBreakeven}
            >
              Move SL to BE
            </button>
            <button
              type="button"
              className="tr-btn-secondary"
              disabled={!openTrade}
              onClick={closeOpenManual}
            >
              Close Position
            </button>
            <button
              type="button"
              className="tr-btn-primary"
              disabled={submitting || trades.length === 0}
              onClick={finishAndGradeReplay}
            >
              {submitting ? "Grading…" : "Grade Replay Session"}
            </button>
            <button
              type="button"
              className="tr-btn-ghost"
              onClick={() => selectScenario(scenario.id)}
            >
              Reset Replay
            </button>
          </div>

          {trades.length > 0 && (
            <div className="tr-replay-log">
              {trades.map((t, i) => (
                <div key={i} className="tr-replay-trade-row">
                  <span>
                    #{i + 1} <strong>{t.side.toUpperCase()}</strong> @ {t.entryPrice.toFixed(2)} (SL{" "}
                    {t.sl.toFixed(2)} / TP {t.tp.toFixed(2)}) · Risk {t.riskPct.toFixed(2)}%
                  </span>
                  <span>
                    MFE {t.mfeR.toFixed(2)}R / MAE {t.maeR.toFixed(2)}R ·{" "}
                    <strong>
                      {t.outcomeR !== undefined
                        ? `${t.outcomeR >= 0 ? "+" : ""}${t.outcomeR.toFixed(2)}R (${t.reason})`
                        : "OPEN"}
                    </strong>
                  </span>
                </div>
              ))}
            </div>
          )}

          {replayGrade && (
            <div className={replayGrade.passed ? "tr-result tr-result-pass" : "tr-result tr-result-warn"}>
              <strong>{replayGrade.passed ? `Replay Passed (${replayGrade.scorePct}/100)` : `Replay Needs Work (${replayGrade.scorePct}/100)`}</strong>
              <p>{replayGrade.summary}</p>
            </div>
          )}
        </div>
      )}

      {submitNote && <p className="tr-note">{submitNote}</p>}
      {!canSubmit && (
        <p className="tr-muted">
          Sign in and clear Step 0 (&ldquo;Should You Be Trading?&rdquo;) to save drill scores and unlock your Readiness Certificate.
        </p>
      )}
    </section>
  );
}
