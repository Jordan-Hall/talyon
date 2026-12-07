// Execution Quality & Session Heatmap Dock (Phase 5 — mirrors Rust `gd-analytics`).
// Visualises Win Rate, Profit Factor, Expectancy, Avg R, Target Capture %, and
// 24-hour UTC Session Performance Heatmap highlighting losing hours. Zero inline styles.

import { useMemo } from "react";
import { computeExecutionQuality, type ClosedTradeMetricInput } from "./analytics-calc";

interface ExecutionAnalyticsProps {
  trades: ClosedTradeMetricInput[];
  onClose?: () => void;
}

export function ExecutionAnalytics({ trades, onClose }: ExecutionAnalyticsProps) {
  const report = useMemo(() => computeExecutionQuality(trades), [trades]);

  return (
    <aside className="uc-analytics-dock" aria-label="Execution quality and session analytics">
      <div className="uc-dom-head">
        <strong>Execution Quality &amp; Session Heatmap</strong>
        {onClose && (
          <button type="button" className="uc-btn" onClick={onClose} aria-label="Close analytics">
            ✕
          </button>
        )}
      </div>

      {report.trades === 0 ? (
        <div className="uc-palette-empty">
          No closed trades synced yet. Close trades in your connected account or journal to see MAE/MFE Capture % and UTC Session Heatmaps.
        </div>
      ) : (
        <div className="uc-analytics-body">
          <div className="uc-analytics-kpis">
            <div className="uc-analytics-kpi">
              <span>Win rate</span>
              <strong>{report.winRatePct.toFixed(1)}%</strong>
            </div>
            <div className="uc-analytics-kpi">
              <span>Profit factor</span>
              <strong>{report.profitFactor.toFixed(2)}</strong>
            </div>
            <div className="uc-analytics-kpi">
              <span>Avg R</span>
              <strong>{report.avgR >= 0 ? `+${report.avgR.toFixed(2)}R` : `${report.avgR.toFixed(2)}R`}</strong>
            </div>
            <div className="uc-analytics-kpi">
              <span>Target capture</span>
              <strong>{report.avgTargetCapturePct.toFixed(1)}%</strong>
            </div>
          </div>

          {report.losingUtcHours.length > 0 && (
            <div className="uc-analytics-warn">
              Losing UTC hours detected ({report.losingUtcHours.map((h) => `${String(h).padStart(2, "0")}:00`).join(", ")}) — consider locking these hours in Account Guardian.
            </div>
          )}

          <div className="uc-heat-grid" role="list" aria-label="UTC hour performance heatmap">
            {report.hourlyHeatmap.map((b) => {
              const cls =
                b.trades === 0
                  ? "is-empty"
                  : b.netPnl > 0
                    ? "is-win"
                    : b.isLosingHour
                      ? "is-lose-alert"
                      : "is-loss";
              return (
                <div
                  key={b.utcHour}
                  role="listitem"
                  className={`uc-heat-cell ${cls}`}
                  title={`${String(b.utcHour).padStart(2, "0")}:00 UTC (${b.session}) · ${b.trades} trades · ${b.winRatePct}% win · net ${b.netPnl.toFixed(2)}`}
                >
                  <span>{String(b.utcHour).padStart(2, "0")}</span>
                  <strong>{b.trades > 0 ? `${b.netPnl >= 0 ? "+" : ""}${Math.round(b.netPnl)}` : "·"}</strong>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </aside>
  );
}
