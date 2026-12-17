import { useEffect, useState } from "react";
import {
  createModularClient,
  type BrokerScorecard,
  type ExcursionSummary,
  type PerformanceHeatmap,
  type PropGuardStatus,
  type PropRuleSet,
  type ScannerMatrix,
} from "../api/modular";
import type { Trading } from "../api/trading";
import {DEFAULT_MARKET} from "./markets";

export function ModularGuardianPanel({
  api,
  ready,
  report,
}: {
  api: Trading;
  ready: boolean;
  report: (e: unknown) => void;
}) {
  const client = createModularClient(api);
  const [rules, setRules] = useState<PropRuleSet | null>(null);
  const [status, setStatus] = useState<PropGuardStatus | null>(null);
  const [presets, setPresets] = useState<PropRuleSet[]>([]);
  const [busy, setBusy] = useState(false);

  async function refresh() {
    try {
      const [g, p] = await Promise.all([
        client.getPropGuard().catch(() => null),
        client.getPropGuardPresets().catch(() => null),
      ]);
      if (g && typeof g === "object") {
        setRules(g.rules ?? null);
        setStatus(g.status ?? null);
      }
      setPresets(Array.isArray(p?.presets) ? p.presets : []);
    } catch (e) {
      report(e);
    }
  }

  useEffect(() => {
    void refresh();
  }, [api]);

  async function applyPreset(p: PropRuleSet) {
    setBusy(true);
    try {
      const res = await client.savePropGuard(p);
      setRules(p);
      setStatus(res.status);
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }

  async function emergencyFlatten() {
    if (!window.confirm("Close all open positions, cancel all pending orders, and disarm the engine?")) return;
    setBusy(true);
    try {
      await client.runBatch("emergency_flatten_and_disarm");
      await refresh();
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="trading-card">
      <h3>Account Guardian &amp; Kill-Switch</h3>
      <p>
        Status: <strong>{status ? status.level.toUpperCase() : "LOADING"}</strong>
        {rules?.enabled ? ` · ${rules.preset_name}` : " · Off"}
      </p>
      {rules?.enabled && status && (
        <div style={{ display: "grid", gap: 6, marginBottom: 10 }}>
          <div>
            Daily loss used: {status.daily_loss_used_pct.toFixed(1)}% ({status.daily_buffer_cash.toFixed(2)} left)
          </div>
          <div>
            Max drawdown used: {status.total_dd_used_pct.toFixed(1)}% ({status.total_buffer_cash.toFixed(2)} left)
          </div>
          {status.blocked_reasons.length > 0 && (
            <p style={{ color: "var(--loss, #e0524f)" }}>{status.blocked_reasons.join(" ")}</p>
          )}
        </div>
      )}
      <div style={{ display: "flex", flexWrap: "wrap", gap: 6, marginBottom: 10 }}>
        {presets.map((p) => (
          <button
            key={p.preset_name}
            type="button"
            disabled={!ready || busy}
            onClick={() => void applyPreset(p)}
          >
            {p.preset_name}
          </button>
        ))}
      </div>
      <button
        type="button"
        disabled={!ready || busy}
        style={{ background: "#e0524f", color: "#fff" }}
        onClick={() => void emergencyFlatten()}
      >
        Close everything and disarm
      </button>
    </section>
  );
}

export function ModularAnalyticsAndScannerPanel({
  api,
  report,
}: {
  api: Trading;
  report: (e: unknown) => void;
}) {
  const client = createModularClient(api);
  const [matrix, setMatrix] = useState<ScannerMatrix | null>(null);
  const [excursion, setExcursion] = useState<ExcursionSummary | null>(null);
  const [heatmap, setHeatmap] = useState<PerformanceHeatmap | null>(null);
  const [scorecards, setScorecards] = useState<BrokerScorecard[]>([]);

  useEffect(() => {
    void Promise.all([
      client.getScannerMatrix().then((m) => setMatrix(m && Array.isArray(m.cells) ? m : null)).catch(() => null),
      client.getExcursion(30).then((r) => setExcursion(r?.excursion ?? null)).catch(() => null),
      client.getHeatmap(30).then((r) => setHeatmap(r?.heatmap ?? null)).catch(() => null),
      client.getExecutionQuality().then((r) => setScorecards(Array.isArray(r?.scorecards) ? r.scorecards : [])).catch(() => null),
    ]).catch(report);
  }, [api]);

  return (
    <section className="trading-card" style={{ display: "grid", gap: 14 }}>
      <div>
        <h3>Multi-Timeframe Confluence Scanner</h3>
        {!matrix || matrix.cells.length === 0 ? (
          <p>Open charts on your watched symbols to populate the multi-timeframe scanner matrix.</p>
        ) : (
          <table>
            <thead>
              <tr>
                <th>Market</th>
                {matrix.timeframes.map((tf) => (
                  <th key={tf}>{tf}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {matrix.symbols.map((sym) => (
                <tr key={sym}>
                  <td>
                    <strong>{sym}</strong>
                  </td>
                  {matrix.timeframes.map((tf) => {
                    const cell = matrix.cells.find((c) => c.symbol === sym && c.timeframe === tf);
                    return (
                      <td key={tf}>
                        {cell ? `${cell.bias === "bullish" ? "▲" : cell.bias === "bearish" ? "▼" : "•"} ${cell.score}` : "—"}
                      </td>
                    );
                  })}
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>

      {excursion && excursion.rows.length > 0 && (
        <div>
          <h3>Excursion &amp; Exit Efficiency (MAE / MFE)</h3>
          <p>
            Avg peak capture: <strong>{excursion.avg_capture_pct.toFixed(0)}%</strong> · Winners left on table:{" "}
            <strong>{excursion.winners_avg_left_pips.toFixed(1)} pips</strong> ({excursion.rows.length} trades)
          </p>
        </div>
      )}

      {heatmap && heatmap.losing_utc_hours.length > 0 && (
        <div>
          <h3>Weakest UTC Hours Detected</h3>
          <p>{heatmap.losing_utc_hours.map((h) => `${String(h).padStart(2, "0")}:00 UTC`).join(", ")}</p>
        </div>
      )}

      {scorecards.length > 0 && (
        <div>
          <h3>Broker Fill Speed &amp; Slippage Scorecard</h3>
          <ul>
            {scorecards.map((s) => (
              <li key={`${s.broker}-${s.symbol}`}>
                <strong>{s.symbol}</strong> ({s.broker || "Broker"}): {s.filled_orders}/{s.total_orders} filled ·
                Median {s.median_fill_ms.toFixed(0)}ms · Avg slippage {s.avg_slippage_pips >= 0 ? "+" : ""}
                {s.avg_slippage_pips.toFixed(2)} pips
              </li>
            ))}
          </ul>
        </div>
      )}

      <ModularCopierAndOcoPanel api={api} report={report} />
    </section>
  );
}

/**
 * Web parity panel for Multi-Account Copier Rules (`gd-copier`), OCO Bracket Linking (`gd-orders`),
 * and 1-click DOM / Batch Scalp actions directly over the Rust `gd-core` routes.
 */
export function ModularCopierAndOcoPanel({
  api,
  report,
}: {
  api: Trading;
  report: (e: unknown) => void;
}) {
  const client = createModularClient(api);
  const [copierRules, setCopierRules] = useState<Array<Record<string, unknown>>>([]);
  const [ocoSymbol, setOcoSymbol] = useState(DEFAULT_MARKET);
  const [legA, setLegA] = useState("");
  const [legB, setLegB] = useState("");
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  useEffect(() => {
    void client
      .getCopierRules()
      .then((r) => setCopierRules(Array.isArray(r?.rules) ? r.rules : []))
      .catch(() => null);
  }, [api]);

  async function linkOco() {
    const a = Number(legA);
    const b = Number(legB);
    if (!Number.isFinite(a) || !Number.isFinite(b) || a <= 0 || b <= 0) {
      setNote("Enter two valid pending order ticket numbers.");
      return;
    }
    setBusy(true);
    setNote(null);
    try {
      await client.createOco(ocoSymbol.trim().toUpperCase(), a, b);
      setNote(`Linked OCO pair #${a} ↔ #${b} on ${ocoSymbol.toUpperCase()}.`);
      setLegA("");
      setLegB("");
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }

  async function batchAction(kind: string, label: string) {
    setBusy(true);
    setNote(null);
    try {
      await client.runBatch(kind);
      setNote(`${label} sent to broker.`);
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div style={{ display: "grid", gap: 12, borderTop: "1px solid var(--border, #2b323d)", paddingTop: 12 }}>
      <div>
        <h3>Quick Desk Actions (DOM / Batch)</h3>
        <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
          <button type="button" disabled={busy} onClick={() => void batchAction("move_winners_to_be", "Move winners to BE")}>
            Winners → BE
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => {
              if (!window.confirm("Close all in profit?")) return;
              void batchAction("close_winners", "Close all in profit");
            }}
          >
            Close all in profit
          </button>
          <button type="button" disabled={busy} onClick={() => void batchAction("cancel_all_pending", "Cancel pending")}>
            Cancel all pending
          </button>
        </div>
      </div>

      <div>
        <h3>OCO Pending Pair Link</h3>
        <div style={{ display: "flex", flexWrap: "wrap", gap: 6, alignItems: "center" }}>
          <input value={ocoSymbol} onChange={(e) => setOcoSymbol(e.target.value)} placeholder="Symbol" style={{ width: 90 }} />
          <input value={legA} onChange={(e) => setLegA(e.target.value)} placeholder="Order ticket A" style={{ width: 120 }} />
          <input value={legB} onChange={(e) => setLegB(e.target.value)} placeholder="Order ticket B" style={{ width: 120 }} />
          <button type="button" disabled={busy} onClick={() => void linkOco()}>
            Link OCO
          </button>
        </div>
      </div>

      <div>
        <h3>Multi-Account Copier Rules ({copierRules.length})</h3>
        {copierRules.length === 0 ? (
          <p style={{ opacity: 0.75 }}>No follower accounts configured yet. Add rules via /copier/rules or the desktop/mobile copier panel.</p>
        ) : (
          <ul>
            {copierRules.map((r, i) => (
              <li key={i}>
                <strong>{String(r.follower_account_id ?? `Follower ${i + 1}`)}</strong> · {String(r.enabled ? "Active" : "Paused")}
              </li>
            ))}
          </ul>
        )}
      </div>

      {note && <p style={{ color: "var(--accent, #e0b25c)" }}>{note}</p>}
    </div>
  );
}
