// The order-flow side panels: the depth ladder, the smart tape, the status
// chip and the settings. Plain HTML: they change a few times a second, not
// every frame.

import { useEffect, useState } from "react";

import type { DirectionColours } from "./colour";
import type { MetaFrame, Print, StatusFrame } from "./frames";
import { gateReason, ladderOrder, ladderRows, type LadderOrder, type LadderOrderContext, type TradeGate } from "./ladder";
import type { OrderflowSettings } from "./settings";
import { MARK_GLYPH, MARK_LABEL, formatPrice, formatSize, lotsToSize, sizeToLots, unitName, venueStatusWords } from "./words";
import type { OrderflowStore } from "./store";
import { MARK_KINDS } from "./frames";

/** Re-render at most every `ms` while the store changes. */
export function useThrottledTick(onChange: (fn: () => void) => () => void, ms: number): number {
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | null = null;
    const off = onChange(() => {
      if (timer === null) timer = setTimeout(() => { timer = null; setTick((t) => t + 1); }, ms);
    });
    return () => { off(); if (timer !== null) clearTimeout(timer); };
  }, [onChange, ms]);
  return tick;
}

// ---- status ---------------------------------------------------------------

export function StatusChip({ meta, status, venues, live, alignment }: { meta: MetaFrame | null; status: StatusFrame | null; venues: readonly number[]; live: boolean; alignment: string }) {
  const words = venueStatusWords(status, meta, venues);
  return (
    <div className="of-status" role="status" aria-live="polite">
      <span className="of-source">{meta?.source ?? "Order flow"}</span>
      {!live && <span className="of-pill">↻ Loading the last hour…</span>}
      {words.map((w) => (
        <span key={w.id} className={`of-pill of-state-${w.state}`}>{w.text}</span>
      ))}
      <span className="of-align">{alignment}</span>
    </div>
  );
}

// ---- ladder ---------------------------------------------------------------

export interface LadderProps {
  store: OrderflowStore;
  meta: MetaFrame;
  offset: number;
  decimals: number;
  settings: OrderflowSettings;
  gate: TradeGate;
  /** Missing when no trading account is connected on this page. */
  order: (Omit<LadderOrderContext, "meta" | "offset" | "decimals"> & { account: string; send: (o: LadderOrder) => void }) | null;
}

export function Ladder({ store, meta, offset, decimals, settings, gate, order }: LadderProps) {
  const [note, setNote] = useState("");
  const dom = store.dom;
  const unit = unitName(meta.sym);
  // Large size: the setting, or the heat scale's top when that is smaller.
  const hi = store.heat.at(-1)?.hi ?? 0;
  const largeLots = Math.min(sizeToLots(settings.largeLot, meta), hi > 0 ? hi : Infinity);
  const rows = dom ? ladderRows(dom, meta, offset, largeLots) : [];
  const blocked = gateReason(gate);
  const size = (lots: number) => (lots > 0 ? formatSize(lots, meta) : "");
  const click = (price: number, side: "buy" | "sell") => {
    if (!order || blocked) return;
    const r = ladderOrder({ price }, side, { ...order, meta, offset, decimals });
    if (!r.ok) { setNote(r.reason); return; }
    setNote("");
    order.send(r.order);
  };
  return (
    <section className="of-ladder" aria-labelledby="of-ladder-title">
      <h3 id="of-ladder-title">Depth ladder</h3>
      <p className="of-muted">
        {order
          ? `Trading here uses your MT5 account ${order.account}. Click a bid to buy below the market or an ask to sell above it: the order ticket opens with that price for you to add a stop and target and review. Nothing is sent until you confirm.`
          : "Order flow is shown in your chart's prices. Connect your MT5 account to place orders from the ladder."}
      </p>
      {blocked && order && <p className="of-caution" role="status">▲ {blocked}</p>}
      {note && <p className="of-caution" role="alert">▲ {note}</p>}
      {!rows.length ? (
        <p className="of-muted">The ladder fills in when the first order book arrives.</p>
      ) : (
        <div className="of-ladder-scroll">
          <table className="of-ladder-table">
            <caption className="of-sr">Sizes in {unit}. Prices on your chart.</caption>
            <thead>
              <tr>
                <th scope="col">Bid size</th>
                <th scope="col">Price</th>
                <th scope="col">Ask size</th>
                <th scope="col">Traded</th>
                <th scope="col">Bought 1 min</th>
                <th scope="col">Sold 1 min</th>
                <th scope="col">Delta</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => {
                const price = formatPrice(r.chart, decimals);
                const can = !!order && !blocked;
                return (
                  <tr key={r.price} className={r.bestBid ? "of-best-bid" : r.bestAsk ? "of-best-ask" : undefined}>
                    <td className={`of-num of-bid${r.largeBid ? " of-large" : ""}`}>
                      {r.bid > 0 || can ? (
                        <button type="button" className="of-cell" disabled={!can} onClick={() => click(r.price, "buy")} aria-label={`Buy limit at ${price}${r.bid > 0 ? `, ${size(r.bid)} ${unit} bid` : ""}`}>
                          {r.largeBid && "◆ "}{size(r.bid)}
                        </button>
                      ) : null}
                    </td>
                    <th scope="row" className="of-num of-price">
                      {price}
                      {r.bestBid && <span className="of-tag"> best bid</span>}
                      {r.bestAsk && <span className="of-tag"> best ask</span>}
                    </th>
                    <td className={`of-num of-ask${r.largeAsk ? " of-large" : ""}`}>
                      {r.ask > 0 || can ? (
                        <button type="button" className="of-cell" disabled={!can} onClick={() => click(r.price, "sell")} aria-label={`Sell limit at ${price}${r.ask > 0 ? `, ${size(r.ask)} ${unit} offered` : ""}`}>
                          {r.largeAsk && "◆ "}{size(r.ask)}
                        </button>
                      ) : null}
                    </td>
                    <td className="of-num">{size(r.traded)}</td>
                    <td className="of-num">{r.recentBuy > 0 ? `▲ ${size(r.recentBuy)}` : ""}</td>
                    <td className="of-num">{r.recentSell > 0 ? `▼ ${size(r.recentSell)}` : ""}</td>
                    <td className="of-num">{r.delta === 0 ? "" : `${r.delta > 0 ? "▲ +" : "▼ −"}${size(Math.abs(r.delta))}`}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <p className="of-muted">◆ marks size at or above {settings.largeLot} {unit}. Traded is this session's volume at the price.</p>
    </section>
  );
}

// ---- tape -------------------------------------------------------------------

export function filterTape(prints: readonly Print[], meta: MetaFrame, s: Pick<OrderflowSettings, "tapeMin" | "tapeSide" | "tapeVenue">, limit = 200): Print[] {
  const min = sizeToLots(s.tapeMin, meta);
  const out: Print[] = [];
  for (let i = prints.length - 1; i >= 0 && out.length < limit; i--) {
    const p = prints[i]!;
    if (p.lots < min) continue;
    if (s.tapeSide === "buy" && p.side !== 1) continue;
    if (s.tapeSide === "sell" && p.side !== -1) continue;
    if (s.tapeVenue >= 0 && p.venue !== s.tapeVenue) continue;
    out.push(p);
  }
  return out;
}

function clock(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}:${String(d.getSeconds()).padStart(2, "0")}.${String(d.getMilliseconds()).padStart(3, "0")}`;
}

export function Tape({ store, meta, offset, decimals, settings, onSettings }: { store: OrderflowStore; meta: MetaFrame; offset: number; decimals: number; settings: OrderflowSettings; onSettings: (s: OrderflowSettings) => void }) {
  const prints = filterTape(store.prints, meta, settings);
  const unit = unitName(meta.sym);
  const large = settings.largeLot;
  const pd = 10 ** meta.pd;
  const label = (v: number) => meta.venues.find((x) => x.id === v)?.label ?? `Exchange ${v + 1}`;
  return (
    <section className="of-tape" aria-labelledby="of-tape-title">
      <h3 id="of-tape-title">Smart tape</h3>
      <div className="of-controls">
        <label>At least ({unit})
          <input type="number" min="0" step="0.01" value={settings.tapeMin} onChange={(e) => onSettings({ ...settings, tapeMin: Math.max(0, Number(e.target.value) || 0) })} />
        </label>
        <div className="segmented" role="group" aria-label="Side">
          {(["all", "buy", "sell"] as const).map((x) => (
            <button key={x} type="button" aria-pressed={settings.tapeSide === x} onClick={() => onSettings({ ...settings, tapeSide: x })}>
              {settings.tapeSide === x ? "✓ " : ""}{x === "all" ? "Both" : x === "buy" ? "▲ Buys" : "▼ Sells"}
            </button>
          ))}
        </div>
        <label>Exchange
          <select value={settings.tapeVenue} onChange={(e) => onSettings({ ...settings, tapeVenue: Number(e.target.value) })}>
            <option value={-1}>All</option>
            {meta.venues.map((v) => <option key={v.id} value={v.id}>{v.label}</option>)}
          </select>
        </label>
      </div>
      {!prints.length ? (
        <p className="of-muted">Trades at or above {settings.tapeMin} {unit} show here as they print.</p>
      ) : (
        <ol className="of-tape-list">
          {prints.map((p, i) => {
            const coins = lotsToSize(p.lots, meta);
            const big = coins >= large;
            const sweep = p.levels >= 2;
            return (
              <li key={`${p.ms}:${p.venue}:${p.price}:${i}`} className={`${p.side === 1 ? "of-buy" : "of-sell"}${big ? " of-large" : ""}`}>
                <span className="of-time">{clock(p.ms)}</span>
                <span className="of-side">{p.side === 1 ? "▲ Buy" : "▼ Sell"}</span>
                <span className="of-num">{formatSize(p.lots, meta)} {unit}</span>
                <span className="of-num">{formatPrice(p.price / pd + offset, decimals)}</span>
                <span className="of-venue">{label(p.venue)}</span>
                {big && <span className="of-tag">◆ Large</span>}
                {sweep && <span className="of-tag">» swept {p.levels} levels, {formatPrice(p.low / pd + offset, decimals)}–{formatPrice(p.high / pd + offset, decimals)}</span>}
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}

// ---- marks list ------------------------------------------------------------

export function MarksLegend({ settings, onSettings }: { settings: OrderflowSettings; onSettings: (s: OrderflowSettings) => void }) {
  return (
    <fieldset className="of-marks">
      <legend>Marks on the chart</legend>
      {MARK_KINDS.map((k) => (
        <label key={k}>
          <input type="checkbox" checked={settings.marks[k]} onChange={(e) => onSettings({ ...settings, marks: { ...settings.marks, [k]: e.target.checked } })} />
          {" "}{MARK_GLYPH[k]} {MARK_LABEL[k]}
        </label>
      ))}
      <p className="of-muted">Marks say what the order book showed, not what anyone intended.</p>
    </fieldset>
  );
}

// ---- settings ----------------------------------------------------------------

export function SettingsPanel({ settings, onSettings, meta, colours }: { settings: OrderflowSettings; onSettings: (s: OrderflowSettings) => void; meta: MetaFrame | null; colours: DirectionColours }) {
  const unit = meta ? unitName(meta.sym) : "lots";
  const set = <K extends keyof OrderflowSettings>(k: K, v: OrderflowSettings[K]) => onSettings({ ...settings, [k]: v });
  const num = (v: string, fallback: number) => (Number.isFinite(Number(v)) && v.trim() !== "" ? Number(v) : fallback);
  const venues = meta?.venues ?? [0, 1, 2].map((id) => ({ id, label: `Exchange ${id + 1}` }));
  return (
    <section className="of-settings" aria-labelledby="of-settings-title">
      <h3 id="of-settings-title">Order-flow settings</h3>
      <p className="of-muted">Kept in this browser for your sign-in.</p>
      <fieldset>
        <legend>Exchanges</legend>
        {venues.map((v) => (
          <label key={v.id}>
            <input
              type="checkbox"
              checked={settings.venues.includes(v.id)}
              onChange={(e) => {
                const next = e.target.checked ? [...settings.venues, v.id] : settings.venues.filter((x) => x !== v.id);
                if (next.length) set("venues", [...new Set(next)].sort());
              }}
            />{" "}{v.label}
          </label>
        ))}
      </fieldset>
      <div className="of-grid">
        <label>Heat detail for history and replay
          <select value={settings.heatRes} onChange={(e) => set("heatRes", Number(e.target.value) as OrderflowSettings["heatRes"])}>
            <option value={1000}>Every second</option>
            <option value={5000}>Every 5 seconds</option>
            <option value={15000}>Every 15 seconds</option>
          </select>
        </label>
        <label>Heat colour scale
          <select value={settings.scale} onChange={(e) => set("scale", e.target.value === "fixed" ? "fixed" : "auto")}>
            <option value="auto">Automatic</option>
            <option value="fixed">Fixed</option>
          </select>
        </label>
        {settings.scale === "fixed" && (
          <>
            <label>Faintest at ({unit})<input type="number" min="0.0001" step="any" value={settings.fixedLo} onChange={(e) => set("fixedLo", num(e.target.value, settings.fixedLo))} /></label>
            <label>Brightest at ({unit})<input type="number" min="0.0001" step="any" value={settings.fixedHi} onChange={(e) => set("fixedHi", num(e.target.value, settings.fixedHi))} /></label>
          </>
        )}
        <label>Smallest bubble ({unit})<input type="number" min="0" step="any" value={settings.bubbleMin} onChange={(e) => set("bubbleMin", Math.max(0, num(e.target.value, settings.bubbleMin)))} /></label>
        <label>Large lot ({unit})<input type="number" min="0.0001" step="any" value={settings.largeLot} onChange={(e) => set("largeLot", Math.max(0.0001, num(e.target.value, settings.largeLot)))} /></label>
        <label>Tape minimum ({unit})<input type="number" min="0" step="any" value={settings.tapeMin} onChange={(e) => set("tapeMin", Math.max(0, num(e.target.value, settings.tapeMin)))} /></label>
        <label>Imbalance ratio (×)<input type="number" min="1" max="100" step="0.5" value={settings.ratioPct / 100} onChange={(e) => set("ratioPct", Math.min(10_000, Math.max(100, Math.round(num(e.target.value, 3) * 100))))} /></label>
        <label>Imbalances in a row for a stack<input type="number" min="1" max="50" step="1" value={settings.stack} onChange={(e) => set("stack", Math.min(50, Math.max(1, Math.round(num(e.target.value, 3)))))} /></label>
        <label>Most frames a second
          <select value={settings.fpsCap} onChange={(e) => set("fpsCap", e.target.value === "30" ? 30 : 60)}>
            <option value={60}>60 (smoothest)</option>
            <option value={30}>30 (lighter on battery)</option>
          </select>
        </label>
      </div>
      <label>
        <input type="checkbox" checked={settings.colourBlind} onChange={(e) => set("colourBlind", e.target.checked)} />{" "}
        Colour-blind palette for buys and sells (<span style={{ color: colours.up }}>▲ buy</span> / <span style={{ color: colours.down }}>▼ sell</span>)
      </label>
      <MarksLegend settings={settings} onSettings={onSettings} />
    </section>
  );
}
