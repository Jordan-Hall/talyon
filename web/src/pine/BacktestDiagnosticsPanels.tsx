import type React from "react";

const MINUS = "\u2212";

export interface ExcursionSummary {
  avg_mae_pct: number;
  avg_mfe_pct: number;
  avg_win_mae_pct: number;
  avg_loss_mfe_pct: number;
  edge_ratio: number;
  avg_exit_efficiency: number;
  suggested_stop_mae_p90_pct: number;
  suggested_tp_mfe_p50_pct: number;
}

export interface WalkForwardWindow {
  fold: number;
  is_bars: number;
  oos_bars: number;
  is_return_pct: number;
  oos_return_pct: number;
  is_sharpe: number;
  oos_sharpe: number;
  oos_profit_factor: number;
  oos_trades: number;
  passed: boolean;
}

export interface RollingWalkForwardReport {
  windows: WalkForwardWindow[];
  passed_windows: number;
  total_windows: number;
  stability_score_pct: number;
  avg_oos_sharpe: number;
  avg_oos_profit_factor: number;
  oos_degradation_ratio: number;
  verdict: string;
}

export interface PortfolioSymbolResult {
  symbol: string;
  net_profit: number;
  net_profit_pct: number;
  trades: number;
  win_rate_pct: number;
  profit_factor: number;
  max_drawdown_pct: number;
  sharpe: number;
}

export interface PortfolioCorrelation {
  symbol_a: string;
  symbol_b: string;
  correlation: number;
}

export interface PortfolioReport {
  symbols: PortfolioSymbolResult[];
  correlations: PortfolioCorrelation[];
  total_net_profit: number;
  total_net_profit_pct: number;
  portfolio_max_dd_pct: number;
  portfolio_sharpe: number;
  diversification_ratio: number;
}

function signedPct(v: number): string {
  if (v > 1e-6) return `+${v.toFixed(1)}%`;
  if (v < -1e-6) return `${MINUS}${Math.abs(v).toFixed(1)}%`;
  return "0.0%";
}

function signedCorr(v: number): string {
  if (v > 1e-6) return `+${v.toFixed(2)}`;
  if (v < -1e-6) return `${MINUS}${Math.abs(v).toFixed(2)}`;
  return "0.00";
}

export function ExcursionDiagnosticsPanel({ summary }: { summary: ExcursionSummary }) {
  const strong = summary.edge_ratio >= 1.5;
  const mae = Math.max(0.01, Math.abs(summary.avg_mae_pct));
  const mfe = Math.max(0.01, Math.abs(summary.avg_mfe_pct));
  const zeroPct = Math.max(15, Math.min(85, (mae / (mae + mfe)) * 100));
  const capturePct = Math.max(0, Math.min(1, summary.avg_exit_efficiency));
  const exitPct = zeroPct + (100 - zeroPct) * capturePct;

  return (
    <section style={panelStyle}>
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
        <div>
          <div style={{ fontWeight: 600, fontSize: 14 }}>Drawdown heat &amp; target capture</div>
          <div style={{ fontSize: 12, color: "var(--gd-muted, #8a97a8)" }}>
            How far trades move against you vs in your favour before closing
          </div>
        </div>
        <span
          style={{
            padding: "3px 9px",
            borderRadius: 6,
            fontSize: 12,
            fontWeight: 600,
            background: strong ? "rgba(63,191,127,0.16)" : "rgba(224,161,6,0.16)",
            color: strong ? "var(--gd-up, #3fbf7f)" : "var(--gd-caution, #e0a106)",
          }}
        >
          {strong ? "▲ " : "● "}Ratio {summary.edge_ratio.toFixed(2)}x
        </span>
      </div>

      {/* Visual excursion range bar */}
      <div style={{ display: "grid", gap: 6 }}>
        <svg viewBox="0 0 400 28" style={{ width: "100%", height: 28, display: "block" }} role="img" aria-label="Drawdown heat versus peak gain range">
          <rect x="0" y="9" width="400" height="10" rx="5" fill="rgba(255,255,255,0.08)" />
          <rect x="0" y="9" width={zeroPct * 4} height="10" rx="5" fill="var(--gd-down, #e0524f)" opacity="0.72" />
          <rect x={zeroPct * 4} y="9" width={(100 - zeroPct) * 4} height="10" rx="5" fill="var(--gd-up, #3fbf7f)" opacity="0.28" />
          <rect x={zeroPct * 4} y="9" width={Math.max(2, (exitPct - zeroPct) * 4)} height="10" rx="5" fill="var(--gd-up, #3fbf7f)" opacity="0.88" />
          <line x1={zeroPct * 4} y1="2" x2={zeroPct * 4} y2="26" stroke="#e8ecf1" strokeWidth="2.5" />
          <circle cx={exitPct * 4} cy="14" r="6" fill="var(--gd-accent, #d9a441)" />
        </svg>
        <div style={{ display: "flex", justifyContent: "space-between", fontSize: 11, fontVariantNumeric: "tabular-nums" }}>
          <span style={{ color: "var(--gd-down, #e0524f)" }}>▼ {MINUS}{Math.abs(summary.avg_mae_pct).toFixed(2)}% avg heat</span>
          <span style={{ color: "var(--gd-accent, #d9a441)", fontWeight: 600 }}>Captured {(capturePct * 100).toFixed(1)}%</span>
          <span style={{ color: "var(--gd-up, #3fbf7f)" }}>▲ +{Math.abs(summary.avg_mfe_pct).toFixed(2)}% peak</span>
        </div>
      </div>

      <div style={{ display: "grid", gridTemplateColumns: "repeat(2, minmax(0, 1fr))", gap: 8 }}>
        <DiagBox label="Stop guide (clears 90% of winners)" value={`${MINUS}${Math.abs(summary.suggested_stop_mae_p90_pct).toFixed(2)}%`} color="var(--gd-down, #e0524f)" />
        <DiagBox label="Target guide (median peak run)" value={`+${Math.abs(summary.suggested_tp_mfe_p50_pct).toFixed(2)}%`} color="var(--gd-up, #3fbf7f)" />
      </div>
    </section>
  );
}

export function WalkForwardConsistencyPanel({ report }: { report: RollingWalkForwardReport }) {
  const strong = report.stability_score_pct >= 60;
  const passColor = strong ? "var(--gd-up, #3fbf7f)" : report.stability_score_pct >= 40 ? "var(--gd-caution, #e0a106)" : "var(--gd-down, #e0524f)";
  return (
    <section style={panelStyle}>
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
        <div>
          <div style={{ fontWeight: 600, fontSize: 14 }}>Walk-forward consistency</div>
          <div style={{ fontSize: 12, color: "var(--gd-muted, #8a97a8)" }}>
            {report.passed_windows} of {report.total_windows} unseen windows passed · {report.verdict}
          </div>
        </div>
        <span
          style={{
            padding: "3px 9px",
            borderRadius: 6,
            fontSize: 12,
            fontWeight: 600,
            background: "rgba(255,255,255,0.06)",
            color: passColor,
          }}
        >
          {strong ? "✓ " : "▲ "}{report.stability_score_pct.toFixed(0)}%
        </span>
      </div>

      {report.windows.length > 0 && (
        <div style={{ display: "grid", gridTemplateColumns: `repeat(${report.windows.length}, minmax(0, 1fr))`, gap: 6 }}>
          {report.windows.map((w) => {
            const c = w.passed ? "var(--gd-up, #3fbf7f)" : "var(--gd-down, #e0524f)";
            return (
              <div
                key={w.fold}
                style={{
                  borderRadius: 6,
                  padding: "8px 6px",
                  textAlign: "center",
                  background: w.passed ? "rgba(63,191,127,0.12)" : "rgba(224,82,79,0.12)",
                  border: "1px solid rgba(255,255,255,0.06)",
                  fontVariantNumeric: "tabular-nums",
                }}
              >
                <div style={{ fontSize: 12, fontWeight: 700, color: c }}>{w.passed ? "✓" : "✕"}</div>
                <div style={{ fontSize: 10, color: "var(--gd-muted, #8a97a8)" }}>W{w.fold}</div>
                <div style={{ fontSize: 12, fontWeight: 600, color: c }}>{signedPct(w.oos_return_pct)}</div>
              </div>
            );
          })}
        </div>
      )}

      <div style={{ display: "grid", gridTemplateColumns: "repeat(3, minmax(0, 1fr))", gap: 8 }}>
        <DiagBox label="Avg unseen Sharpe" value={report.avg_oos_sharpe.toFixed(2)} color={report.avg_oos_sharpe > 0 ? "var(--gd-up, #3fbf7f)" : "var(--gd-down, #e0524f)"} />
        <DiagBox label="Avg unseen PF" value={report.avg_oos_profit_factor.toFixed(2)} />
        <DiagBox label="Unseen / train" value={`${report.oos_degradation_ratio.toFixed(2)}x`} />
      </div>
    </section>
  );
}

export function MultiMarketCorrelationPanel({ report }: { report: PortfolioReport }) {
  const syms = report.symbols.map((s) => s.symbol);
  const corrMap = new Map<string, number>();
  for (const c of report.correlations) {
    corrMap.set(`${c.symbol_a}|${c.symbol_b}`, c.correlation);
    corrMap.set(`${c.symbol_b}|${c.symbol_a}`, c.correlation);
  }

  return (
    <section style={panelStyle}>
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
        <div>
          <div style={{ fontWeight: 600, fontSize: 14 }}>Multi-market test</div>
          <div style={{ fontSize: 12, color: "var(--gd-muted, #8a97a8)" }}>
            {syms.length} markets · diversification {report.diversification_ratio.toFixed(2)}x
          </div>
        </div>
        <strong style={{ color: report.total_net_profit_pct >= 0 ? "var(--gd-up, #3fbf7f)" : "var(--gd-down, #e0524f)", fontSize: 15, fontVariantNumeric: "tabular-nums" }}>
          {report.total_net_profit_pct >= 0 ? "▲ " : "▼ "}{signedPct(report.total_net_profit_pct)}
        </strong>
      </div>

      <div style={{ display: "grid", gridTemplateColumns: "repeat(3, minmax(0, 1fr))", gap: 8 }}>
        <DiagBox label="Portfolio Sharpe" value={report.portfolio_sharpe.toFixed(2)} />
        <DiagBox label="Portfolio max DD" value={`${MINUS}${Math.abs(report.portfolio_max_dd_pct).toFixed(1)}%`} color="var(--gd-down, #e0524f)" />
        <DiagBox label="Diversification" value={`${report.diversification_ratio.toFixed(2)}x`} color={report.diversification_ratio >= 1.2 ? "var(--gd-up, #3fbf7f)" : "var(--gd-caution, #e0a106)"} />
      </div>

      {syms.length >= 2 && syms.length <= 6 && (
        <div style={{ display: "grid", gap: 4 }}>
          <div style={{ fontSize: 11, color: "var(--gd-muted, #8a97a8)" }}>Return correlation matrix (lower spreads risk better)</div>
          <div style={{ display: "grid", gridTemplateColumns: `72px repeat(${syms.length}, minmax(0, 1fr))`, gap: 4, fontSize: 11, fontVariantNumeric: "tabular-nums" }}>
            <div />
            {syms.map((s) => (
              <div key={`h-${s}`} style={{ textAlign: "center", color: "var(--gd-muted, #8a97a8)" }}>{s.slice(0, 6)}</div>
            ))}
            {syms.map((r) => (
              <>
                <div key={`r-${r}`} style={{ alignSelf: "center", fontWeight: 500 }}>{r.slice(0, 6)}</div>
                {syms.map((c) => {
                  const v = r === c ? 1 : (corrMap.get(`${r}|${c}`) ?? 0);
                  const bg = r === c
                    ? "rgba(255,255,255,0.06)"
                    : Math.abs(v) >= 0.7
                      ? "rgba(224,82,79,0.24)"
                      : Math.abs(v) >= 0.4
                        ? "rgba(224,161,6,0.18)"
                        : "rgba(63,191,127,0.18)";
                  return (
                    <div key={`${r}-${c}`} style={{ textAlign: "center", padding: "6px 2px", borderRadius: 6, background: bg, fontWeight: 600 }}>
                      {r === c ? "1.0" : signedCorr(v)}
                    </div>
                  );
                })}
              </>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}

function DiagBox({ label, value, color }: { label: string; value: string; color?: string | undefined }) {
  return (
    <div style={{ background: "var(--gd-surface-raised, #1a222c)", borderRadius: 10, padding: "8px 10px" }}>
      <div style={{ fontSize: 11, color: "var(--gd-muted, #8a97a8)" }}>{label}</div>
      <div style={{ fontSize: 14, fontWeight: 600, color: color ?? "inherit", marginTop: 2, fontVariantNumeric: "tabular-nums" }}>
        {value}
      </div>
    </div>
  );
}

const panelStyle: React.CSSProperties = {
  background: "var(--gd-panel, #121820)",
  border: "1px solid var(--gd-line, #22303d)",
  borderRadius: 14,
  padding: 14,
  display: "grid",
  gap: 12,
};
