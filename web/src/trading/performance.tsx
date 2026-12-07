import { useEffect, useState } from "react";
import { Trading, jsonObjectDecoder } from "../api/trading";
import { list, record, text, type Document } from "./advanced";
export function TradingPerformance({
  api,
  ready,
  report,
}: {
  api: Trading;
  ready: boolean;
  report: (e: unknown) => void;
}) {
  const [performance, setPerformance] = useState<Document>({}),
    [standings, setStandings] = useState<Document>({});
  async function load() {
    const [p, s] = await Promise.all([
      api.core("/performance?days=30", jsonObjectDecoder),
      api.core("/standings", jsonObjectDecoder),
    ]);
    setPerformance(p);
    setStandings(s);
  }
  useEffect(() => {
    void load().catch(report);
    const timer = setInterval(() => void load().catch(report), 60000);
    return () => clearInterval(timer);
  }, [api, report]);
  async function hold(id: unknown, value: boolean) {
    try {
      setStandings(
        await api.core("/standings/hold", jsonObjectDecoder, "POST", {
          channel_id: id,
          hold: value,
        }),
      );
    } catch (e) {
      report(e);
    }
  }
  return (
    <details>
      <summary>Net performance and channel quality</summary>
      <h3>Net performance · 30 days</h3>
      {list(performance.scores).map((s, i) => (
        <article key={i} className="trading-card">
          <b>
            {text(s.label)} · {text(s.symbol)}
          </b>
          <p>
            Net {text(s.net)} · {text(s.closed)} completed baskets ·{" "}
            {text(s.wins)} wins · {text(s.losses)} losses · {text(s.open)} open
          </p>
          <p>
            Expectancy {text(s.expectancy) || "—"} · Drawdown{" "}
            {text(s.cash_drawdown)} · Incomplete {text(s.incomplete)}
          </p>
        </article>
      ))}
      <p>{text(performance.coverage)}</p>
      <h3>Channel quality gate</h3>
      {list(standings.channels).map((s) => (
        <article key={text(s.id)} className="trading-card">
          <b>{text(s.name)}</b>
          <p>
            Configured {text(s.configured_mode)} · Effective{" "}
            {text(s.effective_mode)} · {text(s.reason)}
          </p>
          {(s.hold_suggested === true || s.held === true) && (
            <>
              <button disabled={!ready} onClick={() => void hold(s.id, true)}>
                Ask before placing
              </button>{" "}
              <button disabled={!ready} onClick={() => void hold(s.id, false)}>
                Keep on auto
              </button>
            </>
          )}
        </article>
      ))}
      <p>
        Invalid fills: {text(performance.invalid_deals)} · Unattributed fills:{" "}
        {text(performance.unmatched_deals)}
      </p>
      <p>{text(record(performance.diagnostics).note)}</p>
    </details>
  );
}
