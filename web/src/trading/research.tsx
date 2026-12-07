import { useState } from "react";
import { Trading, jsonObjectDecoder, type Json } from "../api/trading";
import { record, list, number, text, type Document } from "./advanced";
import { Problem } from "../api/http";

export function PortfolioResearch({
  api,
  report,
}: {
  api: Trading;
  report: (e: unknown) => void;
}) {
  const [busy, setBusy] = useState(false),
    [result, setResult] = useState<Document | null>(null);
  async function run(file: File) {
    if (file.size > 16 * 1024 * 1024) {
      report(
        new Problem(
          "Use the desktop research CLI for files larger than 16 MB.",
        ),
      );
      return;
    }
    setBusy(true);
    try {
      const input: unknown = JSON.parse(await file.text());
      const body = jsonObjectDecoder(input, "research");
      setResult(
        await api.core("/research/portfolio", jsonObjectDecoder, "POST", body),
      );
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }
  const validation = result?.version === "native-validation-v1",
    replay = validation ? record(result?.holdout) : (result ?? {}),
    curve = list(replay.curve),
    balances = curve.map((p) => number(p.equity)),
    low = Math.min(...balances),
    high = Math.max(...balances),
    range = high - low || 1;
  function exportReport() {
    if (!result) return;
    const url = URL.createObjectURL(
      new Blob([JSON.stringify(result, null, 2)], { type: "application/json" }),
    );
    const a = document.createElement("a");
    a.href = url;
    a.download = "portfolio-research.json";
    a.click();
    URL.revokeObjectURL(url);
  }
  return (
    <section>
      <h2>Portfolio replay</h2>
      <p>
        Compare markets and strategies using imported bid/ask data and shared
        account capital. Research never sends broker orders.
      </p>
      <label>
        Import research file
        <input
          type="file"
          accept="application/json,text/plain,.json"
          disabled={busy}
          onChange={(e) => {
            const file = e.target.files?.[0];
            if (file) void run(file);
            e.target.value = "";
          }}
        />
      </label>
      {busy && <p role="status">Replaying portfolio…</p>}
      {result && (
        <>
          <h3>{validation ? "Reserved holdout" : "Exploratory replay"}</h3>
          {validation && (
            <p>
              Selected:{" "}
              {text(result.selected) || "Cash — no qualifying candidate"}
            </p>
          )}
          <p>
            Net {text(replay.net)} {text(replay.currency)} · Drawdown{" "}
            {text(replay.max_drawdown_pct)}% · {list(replay.trades).length}{" "}
            closed trades
          </p>
          {curve.length > 1 && (
            <svg
              className="trading-chart"
              viewBox="0 0 1000 200"
              role="img"
              aria-label="Research equity curve"
            >
              <polyline
                fill="none"
                stroke="#70bddb"
                strokeWidth="2"
                points={curve
                  .map(
                    (p, i) =>
                      `${(i / (curve.length - 1)) * 1000},${180 - ((number(p.equity) - low) / range) * 160}`,
                  )
                  .join(" ")}
              />
            </svg>
          )}
          <p>
            Cost-stressed net {text(record(result.stressed_holdout).net) || "—"}
          </p>
          <details>
            <summary>Markets, costs and methodology</summary>
            {list(record(replay.diagnostics).by_strategy_symbol).map(
              (group, i) => (
                <article key={i}>
                  <b>
                    {text(group.symbol)} · {text(group.strategy)}
                  </b>
                  <p>
                    Net {text(record(group.summary).net)} · Gross{" "}
                    {text(record(group.summary).gross)} · Commission{" "}
                    {text(record(group.summary).commission)} · Financing{" "}
                    {text(record(group.summary).financing)}
                  </p>
                </article>
              ),
            )}
            {Array.isArray(replay.limitations) &&
              replay.limitations.map((l: Json, i) => <p key={i}>{text(l)}</p>)}
            <p>Input SHA-256: {text(result.input_sha256)}</p>
          </details>
          <button type="button" onClick={exportReport}>
            Export full report
          </button>
        </>
      )}
    </section>
  );
}
