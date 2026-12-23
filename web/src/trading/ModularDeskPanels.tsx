import { useEffect, useState } from "react";
import {
  batchWords,
  createModularClient,
  type BrokerScorecard,
  type ExcursionSummary,
  type PerformanceHeatmap,
  type PropGuardStatus,
  type PropRuleSet,
  type ScannerMatrix,
} from "../api/modular";
import { friendlyError } from "../api/http";
import type { Trading } from "../api/trading";
import { Sheet } from "../ui/Sheet";
import {DEFAULT_MARKET} from "./markets";

export function ModularGuardianPanel({
  api,
  ready,
  report,
  paper = false,
}: {
  api: Trading;
  ready: boolean;
  report: (e: unknown) => void;
  /** Pretend money is never armed, so nothing is disarmed. */
  paper?: boolean;
}) {
  const client = createModularClient(api);
  const [rules, setRules] = useState<PropRuleSet | null>(null);
  const [status, setStatus] = useState<PropGuardStatus | null>(null);
  const [presets, setPresets] = useState<PropRuleSet[]>([]);
  const [failed, setFailed] = useState("");
  const [busy, setBusy] = useState(false);
  const [closing, setClosing] = useState(false);
  const [note, setNote] = useState("");
  const [start, setStart] = useState("");

  async function refresh() {
    try {
      const [g, p] = await Promise.all([client.getPropGuard(), client.getPropGuardPresets()]);
      setRules(g.rules ?? null);
      setStatus(g.status ?? null);
      setPresets(Array.isArray(p.presets) ? p.presets : []);
      setFailed("");
    } catch (e) {
      setFailed(friendlyError(e));
    }
  }
  useEffect(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), 15_000);
    return () => clearInterval(timer);
  }, [api]);

  async function applyPreset(p: PropRuleSet) {
    setBusy(true);
    setNote("");
    try {
      const res = await client.savePropGuard(p);
      setRules(p);
      setStatus(res.status);
      setNote(p.enabled ? `${p.preset_name} limits are on. Orders that would break them are refused.` : "The Guardian is off.");
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }

  async function closeEverything() {
    setBusy(true);
    setNote("");
    try {
      await client.runBatch("emergency_flatten_and_disarm");
      setNote(paper ? "Every trade is closed and waiting orders are cancelled." : "Every trade is closed, waiting orders are cancelled and trading is disarmed.");
    } catch (e) {
      report(e);
    } finally {
      setClosing(false);
      setBusy(false);
      void refresh();
    }
  }

  const on = rules?.enabled === true;
  const startBalance = Number(start.replace(/,/g, ""));
  const current = on ? rules.preset_name : presets.find((p) => !p.enabled)?.preset_name;
  return (
    <>
      <section className="trading-card guardian" aria-labelledby="guardian-title">
        <h2 id="guardian-title">Prop firm limits</h2>
        {failed ? <p role="alert">The Guardian could not be read: {failed}</p> : !status ? <p role="status">Reading the Guardian…</p> : (
          <p><strong>{on ? GUARD_WORDS[status.level] : "Off"}</strong>{on ? `, using ${rules.preset_name} limits` : ". Pick your firm to turn it on."}</p>
        )}
        {on && status && (
          <>
            <Gauge label="Daily loss used" used={status.daily_loss_used_pct} left={status.daily_buffer_cash} />
            <Gauge label="Total drawdown used" used={status.total_dd_used_pct} left={status.total_buffer_cash} />
            {status.blocked_reasons.map((r) => <p key={r} role="alert">▲ {r}</p>)}
          </>
        )}
        <div className="quick" role="group" aria-label="Firm limits">
          {presets.map((p) => (
            <button key={p.preset_name} type="button" disabled={!ready || busy} aria-pressed={p.preset_name === current} onClick={() => void applyPreset(p)}>
              {p.enabled ? p.preset_name : "Off"}
            </button>
          ))}
        </div>
        {on && (
          <form onSubmit={(e) => {
            e.preventDefault();
            if (startBalance > 0) void applyPreset({ ...rules, initial_balance: startBalance }).then(() => setStart(""));
          }}>
            <label>Starting balance of the account
              <input inputMode="decimal" placeholder={rules.initial_balance > 0 ? rules.initial_balance.toFixed(2) : "Not set"} value={start} onChange={(e) => setStart(e.target.value)} />
            </label>
            <button type="submit" disabled={!ready || busy || !(startBalance > 0)}>Save starting balance</button>
            <p className="trading-muted">The balance the firm gave you, not today's. The limits are worked out from it.</p>
          </form>
        )}
        {on && <p className="trading-muted">Loses at most {rules.max_daily_loss_pct}% in a day and {rules.max_total_drawdown_pct}% in total, and risks at most {rules.max_trade_risk_pct}% on a trade. Check these against your firm's current rules.</p>}
        {note && <p role="status">{note}</p>}
      </section>
      <section className="trading-card">
        <h2>Close everything</h2>
        <p>{paper ? "Closes every trade at the market and cancels every waiting order." : "Closes every trade at the market, cancels every waiting order and disarms."} For when you need out now.</p>
        <button type="button" className="danger" disabled={!ready || busy} onClick={() => setClosing(true)}>Close everything…</button>
      </section>
      {closing && (
        <Sheet title="Close everything?" onClose={() => setClosing(false)}>
          <p>Every open trade closes at the market price now, whatever its profit or loss. Waiting orders are cancelled{paper ? "" : " and trading is disarmed"}. This cannot be undone.</p>
          <div className="sheet-actions">
            <button type="button" data-first onClick={() => setClosing(false)}>Keep them open</button>
            <button type="button" className="danger" disabled={busy} onClick={() => void closeEverything()}>{busy ? "Closing…" : "Close everything"}</button>
          </div>
        </Sheet>
      )}
    </>
  );
}

const GUARD_WORDS: Record<PropGuardStatus["level"], string> = { off: "Off", clear: "✓ Within limits", caution: "▲ Close to a limit", blocked: "■ New trades are blocked" };
function Gauge({ label, used, left }: { label: string; used: number; left: number | null }) {
  if (left === null) return <p className="trading-muted">{label}: no limit set</p>;
  return (
    <div className="loss-meter">
      <div className="sheet-split"><span>{label}</span><strong>{used.toFixed(1)}%, {left.toFixed(2)} left</strong></div>
      <meter min={0} max={100} value={Math.min(100, Math.max(0, used))} aria-label={label} />
    </div>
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
      setNote("Enter the ticket numbers of two waiting orders.");
      return;
    }
    setBusy(true);
    setNote(null);
    try {
      await client.createOco(ocoSymbol.trim().toUpperCase(), a, b);
      setNote(`Linked #${a} and #${b} on ${ocoSymbol.toUpperCase()}: when one fills, the other is cancelled.`);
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
      setNote(batchWords(label, await client.runBatch(kind)));
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div style={{ display: "grid", gap: 12, borderTop: "1px solid var(--border, #2b323d)", paddingTop: 12 }}>
      <div>
        <h3>All trades at once</h3>
        <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
          <button type="button" disabled={busy} onClick={() => void batchAction("move_winners_to_be", "Stops moved to entry")}>
            Move winners to breakeven
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => {
              if (!window.confirm("Close every trade that is in profit?")) return;
              void batchAction("close_winners", "Close all in profit");
            }}
          >
            Close all in profit
          </button>
          <button type="button" disabled={busy} onClick={() => {
              if (!window.confirm("Cancel every waiting order?")) return;
              void batchAction("cancel_all_pending", "Waiting orders cancelled");
            }}>
            Cancel all waiting orders
          </button>
        </div>
      </div>

      <div>
        <h3>Link two waiting orders (one fills, the other is cancelled)</h3>
        <div style={{ display: "flex", flexWrap: "wrap", gap: 6, alignItems: "center" }}>
          <input value={ocoSymbol} onChange={(e) => setOcoSymbol(e.target.value)} placeholder="Symbol" style={{ width: 90 }} />
          <input value={legA} onChange={(e) => setLegA(e.target.value)} placeholder="Order ticket A" style={{ width: 120 }} />
          <input value={legB} onChange={(e) => setLegB(e.target.value)} placeholder="Order ticket B" style={{ width: 120 }} />
          <button type="button" disabled={busy} onClick={() => void linkOco()}>
            Link orders
          </button>
        </div>
      </div>

      <div>
        <h3>Trade copier</h3>
        <p>Copying is not switched on in Talyon yet. These rules are saved for when it is, and no trade is copied until then.</p>
        {copierRules.length === 0 ? (
          <p style={{ opacity: 0.75 }}>No accounts added. Add them in the Talyon app on your phone.</p>
        ) : (
          <ul>
            {copierRules.map((r, i) => (
              <li key={i}>
                <strong>{String(r.follower_account_id ?? `Follower ${i + 1}`)}</strong> · {r.enabled ? "ready" : "switched off"}
              </li>
            ))}
          </ul>
        )}
      </div>

      {note && <p style={{ color: "var(--accent, #e0b25c)" }}>{note}</p>}
    </div>
  );
}
