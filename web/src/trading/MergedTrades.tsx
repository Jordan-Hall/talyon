import { useRef, useState, type ReactNode } from "react";
import { jsonObjectDecoder, type CoreState, type Trading } from "../api/trading";
import {
  groupReach, groupResultWords, isPending, mergedTrades, mergeProblem, runGroup, tradeBuy,
  type GroupAction, type GroupTrade, type MergedTrade,
} from "./groups";

const net = (t: GroupTrade) => (isPending(t) ? 0 : t.profit + t.swap + t.commission);
const entryOf = (t: GroupTrade) => (isPending(t) ? t.price : t.price_open);
const trim = (n: number) => String(Number(n.toFixed(8)));

/** One level when every trade has it, else that they differ: never one leg's price for all. */
function shared(trades: GroupTrade[], pick: (t: GroupTrade) => number, digits: number): string {
  const all = trades.map(pick);
  if (all.every((v) => v === all[0])) return all[0]! > 0 ? all[0]!.toFixed(digits) : "None";
  return "Differ";
}

function actionWords(a: GroupAction, n: number): string {
  const trades = `${n} trade${n === 1 ? "" : "s"}`;
  switch (a.action) {
    case "close": return `Close ${trades}`;
    case "breakeven": return `Move ${n} stop${n === 1 ? "" : "s"} to breakeven`;
    case "partial": return `Close ${a.percent}% of ${trades}`;
    default: return `Save on ${trades}`;
  }
}

/**
 * Trades the owner merged, each shown as one, and the way to merge more. Every
 * button sends one request per ticket in its group and to nothing else.
 */
export function MergedTrades({ api, state, ready, refresh, report, symbol, renderTrade }: {
  api: Trading;
  state: CoreState;
  ready: boolean;
  refresh: () => Promise<unknown>;
  report: (e: unknown) => void;
  /** Only this market (the chart); every market when not given. */
  symbol?: string;
  renderTrade?: (t: GroupTrade) => ReactNode;
}) {
  const [picking, setPicking] = useState(false);
  const [picked, setPicked] = useState<number[]>([]);
  const [asking, setAsking] = useState<{ id: string; action: GroupAction; tickets: number[] } | null>(null);
  const [levels, setLevels] = useState<{ id: string; sl: string; tp: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const sending = useRef(false);
  const [note, setNote] = useState("");
  const here = (s: string) => !symbol || s.toUpperCase() === symbol.toUpperCase();
  const groups = mergedTrades(state).filter((g) => here(g.symbol));
  const open: GroupTrade[] = [...state.positions, ...state.orders].filter((t) => here(t.symbol));
  const chosen = open.filter((t) => picked.includes(t.ticket));
  const first = chosen[0];
  const fits = (t: GroupTrade) => !first || (t.symbol === first.symbol && tradeBuy(t) === tradeBuy(first));
  const mergeable = open.some((t) => open.some((o) => o.ticket !== t.ticket && mergeProblem([t, o]) === null));
  const problem = mergeProblem(chosen);

  async function guarded(work: () => Promise<void>) {
    if (sending.current) return;
    sending.current = true;
    setBusy(true);
    setNote("");
    try { await work(); } catch (e) { report(e); } finally { sending.current = false; setBusy(false); }
  }
  const merge = () => guarded(async () => {
    // A trade already merged brings the rest of its group with it.
    const tickets = [...new Set(chosen.flatMap((t) =>
      groups.find((g) => g.trades.some((x) => x.ticket === t.ticket))?.trades.map((x) => x.ticket) ?? [t.ticket]))];
    await api.core("/trade-groups", jsonObjectDecoder, "POST", { tickets });
    setPicking(false);
    setPicked([]);
    setNote(`${tickets.length} trades now act as one. Nothing changed at your broker.`);
    await refresh();
  });
  const split = (g: MergedTrade) => guarded(async () => {
    await api.core("/trade-groups/split", jsonObjectDecoder, "POST", { tickets: g.trades.map((t) => t.ticket) });
    setNote("Split. Each trade is on its own again.");
    await refresh();
  });
  const send = (g: MergedTrade) => guarded(async () => {
    if (!asking) return;
    // Only the tickets on the question that was answered, as they are now.
    const trades = g.trades.filter((t) => asking.tickets.includes(t.ticket));
    const result = await runGroup(api, state, trades, asking.action);
    setAsking(null);
    setLevels(null);
    setNote(groupResultWords(result, trades.length));
    await refresh();
  });
  const ask = (g: MergedTrade, action: GroupAction) => {
    const tickets = g.trades.map((t) => t.ticket);
    setNote("");
    setAsking({ id: g.id, action, tickets });
  };

  if (!groups.length && !mergeable && !note) return null;
  return (
    <div className="merged">
      {groups.map((g) => {
        const filled = g.trades.filter((t) => !isPending(t));
        const lots = filled.reduce((a, t) => a + t.volume, 0);
        const average = lots > 0 ? filled.reduce((a, t) => a + t.volume * entryOf(t), 0) / lots : null;
        const digits = state.specs[g.symbol]?.digits ?? 2;
        const total = filled.reduce((a, t) => a + net(t), 0);
        const mine = asking?.id === g.id ? asking : null;
        const edit = levels?.id === g.id ? levels : null;
        const reach = (a: GroupAction) => groupReach(state, g.trades, a);
        const half: GroupAction = { action: "partial", percent: 50 };
        const level = (text: string) => (text.trim() === "" ? null : Number(text));
        const waiting = g.trades.length - filled.length;
        return (
          <article key={g.id} className={`pos-card ${g.buy ? "is-buy" : "is-sell"}`} aria-label={`Merged ${g.symbol} ${g.buy ? "buy" : "sell"}`}>
            <div className="pos-head">
              <div className="pos-identity">
                <span className={`dir-badge ${g.buy ? "is-buy" : "is-sell"}`}>{g.buy ? "▲ Buy" : "▼ Sell"}</span>
                <span className="pos-symbol">{g.symbol}</span>
                <span className="pos-meta">
                  {trim(lots)} lots in {filled.length} trade{filled.length === 1 ? "" : "s"}
                  {waiting > 0 && `, ${waiting} pending`}
                </span>
              </div>
              <span className={`pos-pnl ${Math.abs(total) < 0.005 ? "" : total > 0 ? "is-pos" : "is-neg"}`}>
                {Math.abs(total) < 0.005 ? "0.00" : `${total > 0 ? "▲ +" : "▼ −"}${Math.abs(total).toFixed(2)}`} {state.currency}
              </span>
            </div>
            <div className="pos-levels">
              <div className="pos-level"><span>Average entry</span><strong>{average === null ? "—" : average.toFixed(digits)}</strong></div>
              <div className="pos-level"><span>Stop loss</span><strong>{shared(g.trades, (t) => t.sl, digits)}</strong></div>
              <div className="pos-level"><span>Take profit</span><strong>{shared(g.trades, (t) => t.tp, digits)}</strong></div>
            </div>
            {mine ? (
              <div className="pos-actions" role="group" aria-label="Confirm">
                <span>
                  {reach(mine.action)} of {mine.tickets.length}: #{mine.tickets.join(", #")}. Nothing else is touched.
                </span>
                <span className="pos-actions-spacer" />
                <button type="button" className="btn-compact" disabled={busy} onClick={() => setAsking(null)}>Cancel</button>
                <button type="button" className="btn-compact btn-danger-outline" disabled={!ready || busy} onClick={() => void send(g)}>
                  {busy ? "Sending…" : actionWords(mine.action, reach(mine.action))}
                </button>
              </div>
            ) : edit ? (
              <form className="pos-actions" onSubmit={(e) => {
                e.preventDefault();
                ask(g, { action: "edit", sl: level(edit.sl), tp: level(edit.tp) });
              }}>
                <label>Stop <input type="number" step="any" min="0" placeholder="Leave as is" value={edit.sl}
                  onChange={(e) => setLevels({ ...edit, sl: e.target.value })} /></label>
                <label>Target <input type="number" step="any" min="0" placeholder="Leave as is" value={edit.tp}
                  onChange={(e) => setLevels({ ...edit, tp: e.target.value })} /></label>
                <button type="submit" className="btn-compact" disabled={!edit.sl.trim() && !edit.tp.trim()}>Review</button>
                <button type="button" className="btn-compact" onClick={() => setLevels(null)}>Cancel</button>
              </form>
            ) : (
              <div className="pos-actions">
                <button type="button" className="btn-compact" disabled={!ready || busy || !reach({ action: "breakeven" })}
                  onClick={() => ask(g, { action: "breakeven" })}>Breakeven</button>
                <button type="button" className="btn-compact" disabled={!ready || busy} onClick={() => setLevels({ id: g.id, sl: "", tp: "" })}>Stop and target</button>
                <button type="button" className="btn-compact" disabled={!ready || busy || !reach(half)} onClick={() => ask(g, half)}>Close half</button>
                <button type="button" className="btn-compact" disabled={busy} onClick={() => void split(g)}>Split</button>
                <span className="pos-actions-spacer" />
                <button type="button" className="btn-compact btn-danger-outline" disabled={!ready || busy}
                  onClick={() => ask(g, { action: "close" })}>Close all {g.trades.length}…</button>
              </div>
            )}
            {renderTrade && (
              <details className="merged-each">
                <summary>Each trade</summary>
                {g.trades.map(renderTrade)}
              </details>
            )}
          </article>
        );
      })}
      {picking ? (
        <fieldset className="trading-card merged-pick">
          <legend>Merge into one trade</legend>
          {open.map((t) => (
            <label key={t.ticket}>
              <input type="checkbox" checked={picked.includes(t.ticket)} disabled={busy || !fits(t)}
                onChange={(e) => setPicked(e.target.checked ? [...picked, t.ticket] : picked.filter((n) => n !== t.ticket))} />
              {tradeBuy(t) ? "▲ Buy" : "▼ Sell"} {t.symbol}, {trim(t.volume)} lots at {entryOf(t).toFixed(state.specs[t.symbol]?.digits ?? 2)}
              {isPending(t) ? " (pending)" : ""} #{t.ticket}
            </label>
          ))}
          <p className="trading-muted">
            {problem && chosen.length ? problem : "Same market, same direction. Your broker keeps them as separate tickets, and each channel still manages its own."}
          </p>
          <button type="button" className="btn-compact" disabled={busy || problem !== null} onClick={() => void merge()}>
            Merge {chosen.length || ""}
          </button>{" "}
          <button type="button" className="btn-compact" disabled={busy} onClick={() => { setPicking(false); setPicked([]); }}>Cancel</button>
        </fieldset>
      ) : mergeable && (
        <button type="button" className="btn-compact" disabled={busy} onClick={() => setPicking(true)}>Merge trades</button>
      )}
      {note && <p role="status">{note}</p>}
    </div>
  );
}
