import { useEffect, useState } from "react";
import type { AiCall, AiDeskApi, AiRecord } from "../api/ai";

const signed = (r: number): string => `${r > 0 ? "+" : r < 0 ? "−" : ""}${Math.abs(r).toFixed(1)}R`;

const price = (v: number): string => (v >= 500 ? v.toFixed(2) : v >= 20 ? v.toFixed(3) : v.toFixed(5));

const when = (ms: number): string =>
  new Date(ms).toLocaleString(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

const madeBy = (name: string, withdrawn?: boolean): string =>
  `${name === "rule" ? "A rule" : name}${withdrawn ? ", since withdrawn" : ""}`;

const ENDED: Record<AiCall["state"], string> = {
  open: "Still open",
  target: "Reached its target",
  stop: "Hit its stop",
  time: "Ran out of time",
  unknown: "Not known: the price feed stopped",
};

/** The AI's own calls and how each turned out. A hub from before it kept them shows nothing. */
export function AiRecordCard({ api }: { api: Pick<AiDeskApi, "record"> }) {
  const [record, setRecord] = useState<AiRecord | null>(null);
  const [problem, setProblem] = useState(false);

  useEffect(() => {
    let live = true;
    api.record().then(
      (r) => live && setRecord(r),
      (e: { status?: number }) => live && setProblem(e?.status !== 404),
    );
    return () => {
      live = false;
    };
  }, [api]);

  if (problem) {
    return (
      <section className="ai-card">
        <h3>How its calls turned out</h3>
        <p className="ai-muted">The track record could not be loaded. Open this page again to retry.</p>
      </section>
    );
  }
  if (!record) return null;
  const t = record.total;
  return (
    <section className="ai-card">
      <h3>How its calls turned out</h3>
      <p>
        <strong>{t.verdict}</strong>
      </p>
      <p className="ai-muted">
        The AI is asked about {record.swept_markets.length} markets every {record.sweep_minutes} minutes, and whenever
        somebody asks it. Every buy or sell it gives is followed on live prices to its target, its stop or its time limit; the same call again while it is open counts once.
        The spread is counted; commission and overnight fees are not. 1R is what the call risked.
      </p>
      {t.calls > 0 && (
        <div className="ai-metrics">
          {(
            [
              ["Finished", `${t.finished} of ${t.calls}`],
              ["Won / lost", `${t.won} / ${t.lost}`],
              ["Won", t.win_rate === null ? "—" : `${(t.win_rate * 100).toFixed(0)}%`],
              ["Total", signed(t.net_r)],
              ["Average call", t.average_r === null ? "—" : `${t.average_r < 0 ? "−" : "+"}${Math.abs(t.average_r).toFixed(2)}R`],
              ["Profit factor", t.profit_factor === null ? "—" : t.profit_factor.toFixed(2)],
              ["Deepest fall", `${t.max_drawdown_r.toFixed(1)}R`],
              ["Most losses in a row", String(t.worst_losing_run)],
            ] as const
          ).map(([label, value]) => (
            <div className="ai-metric" key={label}>
              <span className="ai-metric-label">{label}</span>
              <span className="ai-metric-val">{value}</span>
            </div>
          ))}
        </div>
      )}
      {record.groups.length > 0 && (
        <div className="ai-table-wrap">
          <table className="ai-table">
            <caption className="ai-muted">By market</caption>
            <thead>
              <tr>
                <th>Market</th>
                <th>Called by</th>
                <th>Won / lost</th>
                <th>Total</th>
                <th>What it shows</th>
              </tr>
            </thead>
            <tbody>
              {record.groups.map((g) => (
                <tr key={`${g.symbol} ${g.made_by}`}>
                  <td>{g.symbol}</td>
                  <td>{madeBy(g.made_by, g.withdrawn)}</td>
                  <td>
                    {g.won} / {g.lost}
                  </td>
                  <td>{signed(g.net_r)}</td>
                  <td>{g.verdict}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {record.open.length + record.finished.length > 0 && (
        <details>
          <summary>
            The calls themselves ({record.open.length} open, {record.finished.length} latest finished)
          </summary>
          <div className="ai-table-wrap">
            <table className="ai-table">
              <thead>
                <tr>
                  <th>Called</th>
                  <th>Call</th>
                  <th>In / stop / target</th>
                  <th>How it ended</th>
                  <th>Result</th>
                </tr>
              </thead>
              <tbody>
                {[...record.open, ...record.finished].map((c) => (
                  <tr key={`${c.opened_ms} ${c.symbol} ${c.mode} ${c.side} ${c.made_by}`}>
                    <td>{when(c.opened_ms)}</td>
                    <td>
                      {c.side === "buy" ? "▲ Buy" : "▼ Sell"} {c.symbol}
                      {c.withdrawn && <div className="ai-muted">By {madeBy(c.made_by, true).toLowerCase()}</div>}
                    </td>
                    <td>
                      {price(c.entry)} / {price(c.stop)} / {price(c.target)}
                    </td>
                    <td>{ENDED[c.state] ?? c.state}</td>
                    <td>{c.r === null ? "—" : signed(c.r)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </details>
      )}
    </section>
  );
}
