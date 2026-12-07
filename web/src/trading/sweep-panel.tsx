// "Try a range of settings" (B7): two settings, a few values each, every pair
// replayed on the same candles, shown as a grid of total R.
import { useState } from "react";
import type { Json } from "../api/trading";
import { qualityLabel } from "./backtest-result";
import { MAX_SWEEP_VALUES, sweepCell, sweepCellText, sweepChoices, type SweepChoice } from "./strategy-sessions";

type Doc = { [key: string]: Json };
function obj(value: Json | undefined): Doc {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value : {};
}
function str(value: Json | undefined) { return typeof value === "string" ? value : ""; }
function numbers(value: Json | undefined): number[] {
  return Array.isArray(value) ? value.filter((v): v is number => typeof v === "number") : [];
}
const short = (v: number) => Number(v.toFixed(2)).toString();

export function SweepPanel({ loadChoices, run }: {
  /** POST /strategies/sweep/choices for this strategy. */
  loadChoices: () => Promise<Json>;
  /** POST /strategies/sweep with these two settings. */
  run: (x: SweepChoice, y: SweepChoice) => Promise<Doc>;
}) {
  const [open, setOpen] = useState(false);
  const [choices, setChoices] = useState<SweepChoice[] | null>(null);
  const [xKey, setXKey] = useState("");
  const [yKey, setYKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [grid, setGrid] = useState<Doc | string>("");

  function show() {
    setOpen(true);
    if (choices !== null) return;
    void loadChoices().then((value) => {
      const list = sweepChoices(value);
      setChoices(list);
      setXKey(list[0]?.key ?? "");
      setYKey(list[1]?.key ?? "");
    }, (error: unknown) => { setChoices([]); setGrid(error instanceof Error ? error.message : "The settings to try could not be loaded."); });
  }

  if (!open) return <button type="button" onClick={show}>Try a range of settings</button>;
  const x = choices?.find((c) => c.key === xKey);
  const y = choices?.find((c) => c.key === yKey);
  const same = xKey !== "" && xKey === yKey;
  const options = (choices ?? []).map((c) => <option key={c.key} value={c.key}>{c.label}</option>);
  return (
    <section className="sweep-panel" aria-label="Try a range of settings">
      <h4>Try a range of settings</h4>
      <p className="trading-muted">Replays the strategy on the same candles once for each pair of values, up to {MAX_SWEEP_VALUES} of each.</p>
      {choices === null ? <p className="trading-muted">Loading…</p> : choices.length < 2 ? null : <>
        <div className="trading-grid">
          <label>Across<select value={xKey} onChange={(e) => { setXKey(e.target.value); setGrid(""); }}>{options}</select></label>
          <label>Down<select value={yKey} onChange={(e) => { setYKey(e.target.value); setGrid(""); }}>{options}</select></label>
        </div>
        {same && <p role="alert">Pick two different settings.</p>}
        <button type="button" disabled={busy || same || !x || !y} onClick={() => {
          if (!x || !y) return;
          setBusy(true);
          void run(x, y).then((g) => setGrid(g), (error: unknown) => setGrid(error instanceof Error ? error.message : "The settings could not be tried."))
            .finally(() => setBusy(false));
        }}>{busy ? "Trying…" : "Try these settings"}</button>
      </>}
      <button type="button" onClick={() => setOpen(false)}>Hide</button>
      {typeof grid === "string" ? grid && <p role="status">{grid}</p> : <SweepGrid grid={grid} />}
    </section>
  );
}

/** The results grid: total R per pair, the best marked, a dash where a pair could not be tried. */
export function SweepGrid({ grid }: { grid: Doc }) {
  const across = numbers(obj(grid.x).values);
  const down = numbers(obj(grid.y).values);
  const best = typeof grid.best === "number" ? grid.best : -1;
  const words = Array.isArray(grid.words) ? grid.words.filter((w): w is string => typeof w === "string") : [];
  return (
    <div role="status" className="sweep-result">
      <p><span className="trading-badge">{qualityLabel(grid)}</span> {str(grid.symbol)} {str(grid.timeframe)}: total R for each pair. ★ marks the best.</p>
      <table className="trading-table sweep-grid">
        <caption>{str(grid.y_label)} going down, {str(grid.x_label)} going across</caption>
        <thead><tr><th scope="col">{str(grid.y_label)} ↓ · {str(grid.x_label)} →</th>{across.map((v, c) => <th key={c} scope="col">{short(v)}</th>)}</tr></thead>
        <tbody>{down.map((v, r) => (
          <tr key={r}>
            <th scope="row">{short(v)}</th>
            {across.map((_, c) => {
              const cell = sweepCell(grid, r, c);
              const text = sweepCellText(cell);
              const total = cell && text !== "—" && typeof cell.total_r === "number" ? cell.total_r : 0;
              const isBest = r * across.length + c === best;
              return (
                <td key={c} className={total < -0.05 ? "sweep-loss" : total > 0.05 ? "sweep-gain" : undefined} title={cell && str(cell.invalid) ? str(cell.invalid) : undefined}>
                  {isBest ? `★ ${text}` : text}
                </td>
              );
            })}
          </tr>
        ))}</tbody>
      </table>
      {words.map((w, i) => <p key={i}>{w}</p>)}
    </div>
  );
}
