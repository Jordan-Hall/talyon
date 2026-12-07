// A strategy's replay on recent candles, as the engine returns it
// (rules::strategy::Backtest): the totals, then the trades split by when they
// opened in UK time, and "Trade only these hours".
import { useState } from "react";
import type { Json } from "../api/trading";
import { formatMoney } from "./format";

type Doc = { [key: string]: Json };
function obj(value: Json | undefined): Doc {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value : {};
}
function num(value: Json | undefined) { return typeof value === "number" && Number.isFinite(value) ? value : 0; }
function str(value: Json | undefined) { return typeof value === "string" ? value : ""; }
function rows(value: Json | undefined): Doc[] { return Array.isArray(value) ? value.map(obj) : []; }

/** "▲ +2.40R" / "▼ −1.10R" / "0.00R": sign and arrow, never colour alone. */
export function signedR(v: number): string {
  const body = Math.abs(v).toFixed(2);
  if (v >= 0.005) return `▲ +${body}R`;
  if (v <= -0.005) return `▼ −${body}R`;
  return "0.00R";
}

/**
 * The money results in one line: "From £10,000 at 0.5% a trade: £10,420 (▲ +4.20%), largest drop ▼ −3.10%. Sharpe 1.20 · SQN 1.40."
 * The engine says which currency the money is in (the account's, or USD from its own prices); without one the figures are bare.
 */
export function moneyLine(result: Doc): string {
  const m = obj(result.money);
  if (num(m.trades_sized) === 0) return "";
  const currency = str(m.currency);
  const whole = (v: number) => formatMoney(Math.round(v), currency, false, 0);
  const pct = (v: number) => (v >= 0.005 ? `▲ +${v.toFixed(2)}%` : v <= -0.005 ? `▼ −${Math.abs(v).toFixed(2)}%` : "0.00%");
  const risk = Number(num(m.risk_pct).toFixed(2)).toString();
  const head = `From ${whole(num(m.start_balance))} at ${risk}% a trade${m.compounding === true ? ", compounding" : ""}: ${whole(num(m.end_balance))} (${pct(num(m.return_pct))})`;
  const days = Math.round(num(m.max_drawdown_days));
  const drop = num(m.max_drawdown_pct) >= 0.005 ? `, largest drop ▼ −${num(m.max_drawdown_pct).toFixed(2)}%${days >= 1 ? ` (up to ${days} ${days === 1 ? "day" : "days"} below a high)` : ""}` : "";
  const ratio = (v: number) => (v < 0 ? `−${Math.abs(v).toFixed(2)}` : v.toFixed(2));
  const ratios = num(m.trades_sized) >= 2 ? ` Sharpe ${ratio(num(m.sharpe))} · Sortino ${ratio(num(m.sortino))} · Calmar ${ratio(num(m.calmar))} · SQN ${ratio(num(m.sqn))}.` : "";
  return `${head}${drop}.${ratios}`;
}

/** The sessions and days that lost over the run, by name. */
export function losers(result: Doc): string[] {
  const split = obj(result.by_session);
  return [...rows(split.sessions), ...rows(split.days)]
    .filter((r) => num(r.trades) > 0 && num(r.total_r) < 0)
    .map((r) => str(r.label).split(" (")[0] ?? "");
}

/** The data the replay ran on, in words. */
export function qualityLabel(result: Doc): string {
  switch (str(result.data_quality)) {
    case "ticks": return "Real ticks";
    case "m1": return "M1 path";
    default: return "Bars only";
  }
}

/** What the replay charged beyond the candles, in words. */
export function costsLine(result: Doc): string {
  const costs = obj(result.costs);
  if (result.costs === undefined || result.costs === null) return "After an assumed spread and slippage.";
  const parts = ["an assumed spread", "slippage", "swap"];
  if (num(costs.commission_per_lot_side) > 0) parts.push("commission");
  const list = `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}`;
  const charged = num(result.swap_r) - num(result.commission_r);
  return `After ${list}${Math.abs(charged) >= 0.005 ? ` (${signedR(charged)})` : ""}. Swap and commission are rough figures for the market, not your broker's.`;
}

/** The suggested UK-hours mask, or null. */
export function suggestedHours(result: Doc): number[] | null {
  const m = obj(result.by_session).suggested_uk_hours;
  return Array.isArray(m) && m.length === 7 && m.every((v) => typeof v === "number") ? (m as number[]) : null;
}

/** A switched-off, untested copy of [strategy] that trades only [mask] (UK hours). */
export function hoursCopy(strategy: Doc, mask: number[], id: string): Doc {
  const { evidence: _dropped, ...rest } = strategy;
  void _dropped;
  return {
    ...rest,
    id,
    // Its own strategy, not one of a split's session copies.
    split_from: "",
    name: `${str(strategy.name) || "Strategy"}, best hours`.slice(0, 60),
    enabled: false,
    alert: false,
    session: { ...obj(strategy.session), start_minute: 0, end_minute: 0, days: mask.map((m) => (m & 31) !== 0), uk_hours: mask.map((m) => m & 31) },
  };
}

/** The balance after each closed trade, from the money start balance, and how far each sits below the running peak (0 or less). Empty when the money pass sized no trade. */
export function moneySeries(result: Doc): { balance: number[]; drawdown: number[] } {
  const m = obj(result.money);
  if (num(m.trades_sized) === 0) return { balance: [], drawdown: [] };
  let balance = num(m.start_balance);
  let peak = balance;
  const out = { balance: [balance], drawdown: [0] };
  for (const t of rows(result.sample)) {
    if (str(t.outcome) === "open") continue;
    balance += num(t.profit);
    peak = Math.max(peak, balance);
    out.balance.push(balance);
    out.drawdown.push(balance - peak);
  }
  return out;
}

/** "How far to trust it": the engine's findings, then the quality check's verdict. Empty when the result carries none. */
export function trustLines(result: Doc): string[] {
  if (result.robustness === undefined || result.robustness === null) return [];
  const r = obj(result.robustness);
  const words = Array.isArray(r.words) ? r.words.filter((w): w is string => typeof w === "string" && w !== "") : [];
  const gate = r.passes_gate === true ? "Would pass the quality check." : str(r.gate_reason) || "Would not pass the quality check.";
  return [...words, gate];
}

/** One trade's numbers in a line: "Buy · entry 2,350.1 · stop 2,345 · target 2,360.3 · exit 2,360.3 · ▲ +2.00R". */
export function tradeDetail(t: Doc, names?: Names): string {
  const price = (v: number) => v.toLocaleString("en-GB", { maximumFractionDigits: 5 });
  const who = str(t.strategy) ? `${names?.(str(t.strategy)) || str(t.strategy)} · ` : "";
  return `${who}${sideWord(t)} · entry ${price(num(t.entry))} · stop ${price(num(t.stop))} · target ${price(num(t.target))} · exit ${price(num(t.exit))} · ${signedR(num(t.r))}`;
}
/** Turns a strategy id into its name (a group's trades carry the copy's id). */
type Names = ((id: string) => string) | undefined;
function sideWord(t: Doc) { return str(t.side).toLowerCase() === "sell" ? "Sell" : "Buy"; }

/** A small line through [values], scaled to fit. */
function Line({ values, label, colour }: { values: number[]; label: string; colour: string }) {
  const w = 300, h = 60, pad = 2;
  const lo = Math.min(...values), hi = Math.max(...values);
  const span = hi - lo || 1;
  const x = (i: number) => pad + (i * (w - pad * 2)) / Math.max(1, values.length - 1);
  const y = (v: number) => pad + ((hi - v) * (h - pad * 2)) / span;
  const d = values.map((v, i) => `${i === 0 ? "M" : "L"}${x(i).toFixed(1)},${y(v).toFixed(1)}`).join(" ");
  return (
    <svg viewBox={`0 0 ${w} ${h}`} className="backtest-curve" role="img" aria-label={label} preserveAspectRatio="none">
      <path d={d} fill="none" stroke={colour} strokeWidth="1.5" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

/** The balance and drawdown curves, from the trade list. */
export function MoneyCurves({ result }: { result: Doc }) {
  const { balance, drawdown } = moneySeries(result);
  if (balance.length < 2) return null;
  const currency = str(obj(result.money).currency);
  const whole = (v: number) => formatMoney(Math.round(v), currency, false, 0);
  const first = balance[0] ?? 0, last = balance[balance.length - 1] ?? 0;
  const partial = result.trades_listed_all !== true;
  const deepest = Math.min(...drawdown);
  const drop = deepest <= -0.5 ? `▼ −${whole(-deepest)}` : "0";
  return (
    <div className="backtest-curves">
      <p className="trading-muted">Balance, trade by trade: {whole(first)} to {whole(last)}</p>
      <Line values={balance} label={`Balance from ${whole(first)} to ${whole(last)}`} colour="var(--accent, #e4bc70)" />
      <p className="trading-muted">Drop below the highest balance: deepest {drop}</p>
      <Line values={drawdown} label={`Drop below the highest balance, deepest ${drop}`} colour="var(--bad, #e06c6c)" />
      {partial && <p className="trading-muted">Drawn from the listed trades only, so it may stop before the end of the test.</p>}
    </div>
  );
}

/** "Show all 42 trades"; an older engine listed only some, so then "Show the 200 listed trades". */
export function tradesButton(result: Doc, listed: number): string {
  const word = listed === 1 ? "trade" : "trades";
  return result.trades_listed_all === true ? `Show all ${listed} ${word}` : `Show the ${listed} listed ${word}`;
}

/** Visual price ladder for one selected backtest trade (entry, stop, target, exit). */
function TradeChartPreview({ trade, onOpen }: { trade: Doc; onOpen?: ((trade: Doc) => void) | undefined }) {
  const entry = num(trade.entry), stop = num(trade.stop), target = num(trade.target), exit = num(trade.exit);
  const pts = [entry, stop, target, exit].filter((v) => v > 0);
  if (pts.length < 2) return null;
  const lo = Math.min(...pts), hi = Math.max(...pts), span = hi - lo || 1;
  const yOf = (v: number) => 12 + ((hi - v) * 76) / span;
  const fmt = (v: number) => v.toLocaleString("en-GB", { maximumFractionDigits: 5 });
  return (
    <div className="backtest-trade-preview">
      <svg viewBox="0 0 320 100" className="backtest-curve" role="img" aria-label={`Trade levels: entry ${fmt(entry)}, exit ${fmt(exit)}`}>
        <line x1="20" y1={yOf(stop)} x2="300" y2={yOf(stop)} stroke="var(--bad, #e06c6c)" strokeDasharray="3 3" strokeWidth="1.2" />
        <line x1="20" y1={yOf(target)} x2="300" y2={yOf(target)} stroke="var(--good, #4caf80)" strokeDasharray="3 3" strokeWidth="1.2" />
        <line x1="20" y1={yOf(entry)} x2="300" y2={yOf(entry)} stroke="var(--accent, #e4bc70)" strokeWidth="1.2" />
        <line x1="60" y1={yOf(entry)} x2="260" y2={yOf(exit)} stroke={num(trade.r) >= 0 ? "var(--good, #4caf80)" : "var(--bad, #e06c6c)"} strokeWidth="2" />
        <circle cx="60" cy={yOf(entry)} r="4" fill="var(--accent, #e4bc70)" />
        <circle cx="260" cy={yOf(exit)} r="4" fill={num(trade.r) >= 0 ? "var(--good, #4caf80)" : "var(--bad, #e06c6c)"} />
      </svg>
      {onOpen && (
        <button type="button" onClick={() => onOpen(trade)}>Open on chart</button>
      )}
    </div>
  );
}

/** Every trade the replay took, oldest first; a row opens its numbers and chart preview. */
function TradeList({ result, names, onOpenTrade }: { result: Doc; names?: Names; onOpenTrade?: ((trade: Doc) => void) | undefined }) {
  const [open, setOpen] = useState(false);
  const [picked, setPicked] = useState<number | null>(null);
  const list = rows(result.sample);
  if (list.length === 0) return null;
  const named = list.some((t) => str(t.strategy) !== "");
  const when = (t: Doc) => {
    const s = num(t.entry_time) || num(t.time);
    return s > 0 ? new Date(s * 1000).toISOString().slice(0, 16).replace("T", " ") : "—";
  };
  const pick = (i: number) => setPicked(picked === i ? null : i);
  const chosen = picked === null ? undefined : list[picked];
  return <>
    <button type="button" onClick={() => { setOpen(!open); setPicked(null); }}>{open ? "Hide the trades" : tradesButton(result, list.length)}</button>
    {open && <>
      {chosen ? (
        <div role="status">
          <p>{tradeDetail(chosen, names)}</p>
          <TradeChartPreview trade={chosen} onOpen={onOpenTrade} />
        </div>
      ) : <p className="trading-muted">Pick a trade to see its entry, stop, target and exit.</p>}
      <table className="trading-table backtest-trades">
        <caption>Trades, UTC</caption>
        <thead><tr><th scope="col">Opened</th>{named && <th scope="col">Copy</th>}<th scope="col">Side</th><th scope="col">Result</th><th scope="col">Money</th></tr></thead>
        <tbody>{list.map((t, i) => (
          <tr key={i} className={num(t.r) < 0 ? "trading-loss" : undefined} aria-selected={picked === i} tabIndex={0}
            onClick={() => pick(i)}
            onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); pick(i); } }}>
            <td>{when(t)}</td>
            {named && <td>{names?.(str(t.strategy)) || str(t.strategy)}</td>}
            <td>{sideWord(t)}</td>
            <td>{str(t.outcome) === "open" ? `${signedR(num(t.r))} · still open` : signedR(num(t.r))}</td>
            <td>{Math.abs(num(t.profit)) < 0.005 ? "—" : formatMoney(num(t.profit), str(obj(result.money).currency), true)}</td>
          </tr>
        ))}</tbody>
      </table>
    </>}
  </>;
}

/** "How far to trust it": the findings in words, then the quality check. */
function Trust({ result }: { result: Doc }) {
  const lines = trustLines(result);
  if (lines.length === 0) return null;
  const passes = obj(result.robustness).passes_gate === true;
  return (
    <section className="backtest-trust" aria-label="How far to trust it">
      <h4>How far to trust it</h4>
      <ul>{lines.map((line, i) => <li key={i}>{i === lines.length - 1 ? `${passes ? "● " : "▲ "}${line}` : line}</li>)}</ul>
    </section>
  );
}

/** The parts of a group test, one line each: "Gold · London: 12 trades · ▲ +3.40R". [names] turns an id into the copy's name. */
export function groupLines(group: Doc, names?: ((id: string) => string) | undefined): string[] {
  return rows(group.parts).map((p) => {
    const name = names?.(str(p.id)) || str(p.id);
    const trades = num(p.trades);
    return `${name}: ${trades} ${trades === 1 ? "trade" : "trades"} · ${signedR(num(p.total_r))}`;
  });
}

/** A split strategy's copies replayed together on one account (POST /strategies/{id}/group_backtest). */
export function GroupResult({ group, names }: { group: Doc; names?: ((id: string) => string) | undefined }) {
  const peak = num(group.peak_open);
  return (
    <div className="backtest-group">
      <BacktestResult result={obj(group.combined)} names={names} />
      <ul className="backtest-parts">{groupLines(group, names).map((line, i) => <li key={i}>{line}</li>)}</ul>
      <p className="trading-muted">At most {peak} {peak === 1 ? "trade" : "trades"} open at once across the copies (limit {num(group.max_positions)}).</p>
    </div>
  );
}

function Row({ r }: { r: Doc }) {
  const trades = num(r.trades);
  const decided = num(r.wins) + num(r.losses);
  const total = num(r.total_r);
  return (
    <tr className={total < 0 ? "trading-loss" : undefined}>
      <th scope="row">{str(r.label)}</th>
      <td>{trades}</td>
      <td>{decided > 0 ? `${Math.round((num(r.wins) * 100) / decided)}%` : "—"}</td>
      <td>{trades > 0 ? signedR(num(r.average_r)) : "—"}</td>
      <td>{trades > 0 ? signedR(total) : "—"}</td>
    </tr>
  );
}

function Table({ caption, list }: { caption: string; list: Doc[] }) {
  return (
    <table className="trading-table">
      <caption>{caption}</caption>
      <thead><tr><th scope="col">When</th><th scope="col">Trades</th><th scope="col">Won</th><th scope="col">Average</th><th scope="col">Total</th></tr></thead>
      <tbody>{list.map((r) => <Row key={str(r.key)} r={r} />)}</tbody>
    </table>
  );
}

export function BacktestResult({ result, onTradeHours, names, onOpenTrade }: { result: Doc; onTradeHours?: ((mask: number[]) => void) | undefined; names?: Names; onOpenTrade?: ((trade: Doc) => void) | undefined }) {
  const [more, setMore] = useState(false);
  const trades = num(result.trades);
  const decided = num(result.wins) + num(result.losses);
  const split = obj(result.by_session);
  const lost = losers(result);
  const mask = suggestedHours(result);
  return (
    <div role="status" className="backtest-result">
      <p>
        <span className="trading-badge">{qualityLabel(result)}</span>{" "}
        Replay complete: {trades} trades · {signedR(num(result.total_r))} · Won {decided > 0 ? `${Math.round((num(result.wins) * 100) / decided)}%` : "—"}
      </p>
      <p className="trading-muted">{costsLine(result)}</p>
      {str(result.data_note) && <p className="trading-muted">{str(result.data_note)}</p>}
      {str(result.flow_note) && <p className="trading-muted">{str(result.flow_note)}</p>}
      {moneyLine(result) && <p>{moneyLine(result)}</p>}
      <MoneyCurves result={result} />
      <Trust result={result} />
      {trades > 0 && rows(split.sessions).length > 0 && <>
        <Table caption="By session, UK time" list={rows(split.sessions)} />
        {lost.length > 0
          ? <p>▲ Lost in {lost.length === 1 ? lost[0] : `${lost.slice(0, -1).join(", ")} and ${lost[lost.length - 1]}`}.</p>
          : <p className="trading-muted">● Every session made money or broke even.</p>}
        <p className="trading-muted">London and New York overlap, so the sessions do not add up to the total.</p>
        <button type="button" onClick={() => setMore(!more)}>{more ? "Hide hours and days" : "Show hours and days"}</button>
        {more && <>
          <Table caption="Hours, UK time" list={rows(split.blocks)} />
          <Table caption="Days" list={rows(split.days).filter((r) => num(r.trades) > 0)} />
        </>}
        {onTradeHours && (mask
          ? <button type="button" onClick={() => onTradeHours(mask)}>Trade only these hours</button>
          : <p className="trading-muted">No hours made money on 5 or more trades, so there is nothing to keep yet.</p>)}
      </>}
      <TradeList result={result} names={names} onOpenTrade={onOpenTrade} />
    </div>
  );
}
