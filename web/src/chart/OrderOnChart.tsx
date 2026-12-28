import { useRef, useState } from "react";

import {
  addLine, brokerLots, draftMoney, draftProblem, entryOf, moveLine, orderWords,
  type OrderDraft, type OrderLine, type OrderTerms, type Quote, type Side,
} from "./chartOrder";
import type { OrderOutcome } from "../trading/deliver";
import { formatLots, formatMoney } from "./tradeTags";
import { keptWarning, useStopWarning } from "./priceRange";

/** What the page lets the chart do with orders. */
export interface ChartOrders {
  terms: OrderTerms;
  /** The broker's own live price. Never another feed's: orders are priced from it. */
  quote: Quote | null;
  currency: string;
  /** The trader's own rule that asks for a stop on this market, in words. Null: they have none. */
  stopRule: string | null;
  /** "Account 123456, real money". */
  account: string;
  /** Why no order can be sent now, or null. */
  blocked: string | null;
  /** What puts that right, when one press can. */
  fix?: { label: string; run: () => void } | null;
  /** An order that was sent and has had no answer. */
  waiting: string | null;
  /** `atOnce`: sent by 1-click, with nobody having looked it over. */
  send: (command: Record<string, string | number>, atOnce?: boolean) => Promise<OrderOutcome>;
  /** Asks again with the same request, which the hub never places twice. */
  check: () => Promise<OrderOutcome>;
  /** Asks the account's own engine something. It only reads. */
  ask?: (path: string) => Promise<unknown>;
}

const arrow = (side: Side) => (side === "buy" ? "▲" : "▼");

/** Buy, size and Sell. Press a side for an order now, or drag it onto the chart for one at a price. */
export function TradeBar({ place, bottom, orders, lots, price, oneClick, onOneClick, onLots, onPress, onDrag, onDrop }: {
  readonly place: "top" | "bottom" | "chart";
  /** On the chart: how far up it sits, clear of the panes and times below the candles. */
  readonly bottom: number;
  readonly orders: ChartOrders;
  readonly lots: number;
  readonly price: (value: number) => string;
  readonly oneClick: boolean;
  readonly onOneClick: () => void;
  readonly onLots: (lots: number) => void;
  readonly onPress: (side: Side) => void;
  /** The pointer is here, in page pixels. */
  readonly onDrag: (side: Side, x: number, y: number) => void;
  readonly onDrop: (kept: boolean) => void;
}) {
  const held = useRef<{ id: number; x: number; y: number; moved: boolean } | null>(null);
  const dragged = useRef(false);
  const { quote } = orders;
  const off = orders.blocked !== null || orders.waiting !== null || !quote;
  const why = orders.blocked ?? orders.waiting ?? (quote ? null : "Waiting for a live price.");
  const step = orders.terms.volumeStep > 0 ? orders.terms.volumeStep : 0.01;
  const side = (s: Side) => (
    <button
      type="button"
      className={`uc-ob-side ${s === "buy" ? "uc-btn-buy" : "uc-btn-sell"}`}
      disabled={off}
      title={`Press to ${s} now, or drag onto the chart to set a price. ${oneClick ? "It is sent at once." : "You confirm before it is sent."}`}
      onPointerDown={(e) => {
        if (held.current || e.button > 0) return;
        dragged.current = false;
        held.current = { id: e.pointerId, x: e.clientX, y: e.clientY, moved: false };
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => {
        const h = held.current;
        if (!h || h.id !== e.pointerId) return;
        if (!h.moved && Math.hypot(e.clientX - h.x, e.clientY - h.y) < 12) return;
        h.moved = dragged.current = true;
        onDrag(s, e.clientX, e.clientY);
      }}
      onPointerUp={(e) => {
        const h = held.current;
        if (!h || h.id !== e.pointerId) return;
        held.current = null;
        if (h.moved) onDrop(true);
      }}
      onPointerCancel={() => {
        const moved = held.current?.moved;
        held.current = null;
        if (moved) onDrop(false);
      }}
      onClick={() => {
        // The press that ends a drag is not a press.
        if (dragged.current) dragged.current = false;
        else onPress(s);
      }}
    >
      <span>{arrow(s)} {s === "buy" ? "Buy" : "Sell"}</span>
      <small>{quote ? price(s === "buy" ? quote.ask : quote.bid) : "—"}</small>
    </button>
  );
  return (
    <div className={`uc-ob at-${place}`} style={place === "chart" ? { bottom } : undefined} role="group" aria-label="Buy and sell">
      {side("sell")}
      <div className="uc-ob-size">
        <button type="button" aria-label="Smaller size" disabled={off || lots <= orders.terms.volumeMin} onClick={() => onLots(brokerLots(lots - step, orders.terms))}>−</button>
        <span aria-live="polite">{formatLots(lots)}<small>lots</small></span>
        <button type="button" aria-label="Bigger size" disabled={off || lots >= orders.terms.volumeMax} onClick={() => onLots(brokerLots(lots + step, orders.terms))}>+</button>
      </div>
      {side("buy")}
      <button type="button" className="uc-ob-one" aria-pressed={oneClick} disabled={off && !oneClick} onClick={onOneClick}>1-click<small>{oneClick ? "on" : "off"}</small></button>
      {why && !orders.waiting ? <p className="uc-ob-why" role="status">{why}{orders.fix && <> <button type="button" onClick={orders.fix.run}>{orders.fix.label}</button></>}</p> : null}
    </div>
  );
}

/** The entry, stop and target of an order not yet sent, as lines to drag. */
export function DraftLines({ draft, quote, terms, currency, plotW, plotH, yOf, priceAt, onChange }: {
  readonly draft: OrderDraft;
  readonly quote: Quote;
  readonly terms: OrderTerms;
  readonly currency: string;
  readonly plotW: number;
  readonly plotH: number;
  readonly yOf: (price: number) => number;
  readonly priceAt: (y: number) => number;
  readonly onChange: (draft: OrderDraft) => void;
}) {
  const held = useRef<{ id: number; line: OrderLine; y: number; from: OrderDraft; fromY: number } | null>(null);
  const money = (line: "sl" | "tp") => {
    const m = draftMoney(draft, line, quote, terms);
    return m === null ? "" : ` ${formatMoney(m, currency)}`;
  };
  const lines: { line: OrderLine; price: number; words: string }[] = [
    ...(draft.tp > 0 ? [{ line: "tp" as const, price: draft.tp, words: `Target${money("tp")}` }] : []),
    { line: "entry", price: entryOf(draft, quote), words: `${arrow(draft.side)} ${orderWords(draft)} ${formatLots(draft.lots)}` },
    ...(draft.sl > 0 ? [{ line: "sl" as const, price: draft.sl, words: `Stop${money("sl")}` }] : []),
  ];
  const entryY = yOf(entryOf(draft, quote));
  return (
    <>
      {lines.filter((l) => l.price > 0).map(({ line, price, words }) => {
        const y = yOf(price);
        const fixed = line === "entry" && draft.kind === "market";
        return (
          <div key={line} className={`uc-draft is-${line}`} style={{ top: Math.max(0, Math.min(plotH, y)), width: plotW }}>
            <button
              type="button"
              className="uc-draft-tag"
              // Beside the entry's name when it would sit on top of it.
              style={line !== "entry" && Math.abs(y - entryY) < 42 ? { left: 170 } : undefined}
              disabled={fixed}
              aria-label={`${words} at ${price.toFixed(terms.digits)}${fixed ? "" : ". Drag, or use the up and down arrows"}`}
              onPointerDown={(e) => {
                if (held.current || e.button > 0) return;
                e.stopPropagation();
                held.current = { id: e.pointerId, line, y: e.clientY, from: draft, fromY: y };
                e.currentTarget.setPointerCapture(e.pointerId);
              }}
              onPointerMove={(e) => {
                const h = held.current;
                if (!h || h.id !== e.pointerId || Math.abs(e.clientY - h.y) < 3) return;
                onChange(moveLine(h.from, h.line, priceAt(Math.max(2, Math.min(plotH - 2, h.fromY + e.clientY - h.y))), terms.digits, quote));
              }}
              onPointerUp={() => { held.current = null; }}
              onPointerCancel={() => {
                if (held.current) onChange(held.current.from);
                held.current = null;
              }}
              onKeyDown={(e) => {
                const by = e.key === "ArrowUp" ? -1 : e.key === "ArrowDown" ? 1 : 0;
                if (!by) return;
                e.preventDefault();
                e.stopPropagation();
                onChange(moveLine(draft, line, priceAt(y + by * (e.shiftKey ? 10 : 1)), terms.digits, quote));
              }}
            >
              {fixed ? "" : "↕ "}{words}
            </button>
          </div>
        );
      })}
    </>
  );
}

/** A number being typed. Emptied, it is "not entered yet", never zero: zero would mean no stop. */
function Figure({ label, value, step, disabled, onValue }: {
  readonly label: string;
  readonly value: number;
  readonly step: number;
  readonly disabled: boolean;
  readonly onValue: (value: number) => void;
}) {
  const [typed, setTyped] = useState<{ text: string; value: number } | null>(null);
  // What was typed stays as typed until the number changes from elsewhere, such as a dragged line.
  const text = typed && Object.is(typed.value, value) ? typed.text : Number.isFinite(value) ? String(value) : "";
  return (
    <label>
      {label}
      <input
        type="number"
        inputMode="decimal"
        step={step}
        min={0}
        value={text}
        disabled={disabled}
        onChange={(e) => {
          const n = Number(e.target.value);
          const next = e.target.value.trim() === "" || n <= 0 ? NaN : n;
          setTyped({ text: e.target.value, value: next });
          onValue(next);
        }}
      />
    </label>
  );
}

/** Asked once, before Buy and Sell stop asking. */
export function OneClickCard({ orders, onYes, onNo }: { readonly orders: ChartOrders; readonly onYes: () => void; readonly onNo: () => void }) {
  return (
    <div className="uc-order-card" role="alertdialog" aria-label="Turn on 1-click trading">
      <strong>Turn on 1-click trading?</strong>
      <p>
        {orders.account}. Buy, Sell and orders you drop on the chart are sent at once, with no stop or target.{" "}
        {orders.stopRule ? `Your rule still counts: ${orders.stopRule}. So here it will ask you for the stop first.` : "Your own rules still apply."}
      </p>
      <div className="uc-order-actions">
        <button type="button" onClick={onNo}>Keep asking me</button>
        <button type="button" onClick={onYes}>Turn on 1-click</button>
      </div>
    </div>
  );
}

/** Says exactly what will be sent and where, and waits for a yes. */
export function OrderCard({ draft, quote, orders, range, high, shows = keptWarning, onChange, onSend, onCancel }: {
  readonly draft: OrderDraft;
  readonly quote: Quote;
  readonly orders: ChartOrders;
  /** How much price the chart shows, so a new line lands in view. */
  readonly range: number;
  /** At the top, because the order's lines are low on the chart. */
  readonly high: boolean;
  /** Which warnings about a stop are wanted. */
  readonly shows?: (kind: string) => boolean;
  readonly onChange: (draft: OrderDraft) => void;
  readonly onSend: () => Promise<OrderOutcome>;
  readonly onCancel: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState("");
  const { terms } = orders;
  const problem = orders.blocked ?? draftProblem(draft, quote, terms, orders.stopRule);
  const words = orderWords(draft);
  const risk = draftMoney(draft, "sl", quote, terms);
  const warning = useStopWarning(orders.ask, draft.symbol, draft.sl > 0 ? Math.abs(entryOf(draft, quote) - draft.sl) : 0, shows);
  const field = (label: string, value: number, step: number, set: (v: number) => void) => (
    <Figure label={label} value={value} step={step} disabled={busy} onValue={set} />
  );
  const protect = (line: "sl" | "tp", label: string) =>
    draft[line] === 0 ? (
      <button type="button" className="uc-order-add" disabled={busy} onClick={() => onChange(addLine(draft, line, quote, range, terms.digits))}>+ {label}</button>
    ) : (
      <div className="uc-order-line">
        {field(label, draft[line], tick, (v) => onChange({ ...draft, [line]: v }))}
        <button type="button" disabled={busy} aria-label={`Remove ${label.toLowerCase()}`} onClick={() => onChange({ ...draft, [line]: 0 })}>×</button>
      </div>
    );
  const tick = 10 ** -terms.digits;
  return (
    <form
      className={`uc-order-card${high ? " is-high" : ""}`}
      aria-label="Confirm order"
      onSubmit={(e) => {
        e.preventDefault();
        if (busy || problem) return;
        setBusy(true);
        setRefused("");
        void onSend().then((o) => {
          setBusy(false);
          if (o.state === "refused") setRefused(o.words);
        });
      }}
    >
      <strong>
        {arrow(draft.side)} {words} {draft.lots > 0 ? `${formatLots(draft.lots)} lots, ` : ""}{draft.symbol}
        {draft.kind === "market" ? ` at about ${entryOf(draft, quote).toFixed(terms.digits)}` : draft.entry > 0 ? ` at ${draft.entry.toFixed(terms.digits)}` : ""}
      </strong>
      <div className="uc-order-fields">
        {field("Lots", draft.lots, terms.volumeStep || 0.01, (lots) => onChange({ ...draft, lots }))}
        {draft.kind === "market" ? null : field("Price", draft.entry, tick, (v) => onChange(Number.isFinite(v) ? moveLine(draft, "entry", v, terms.digits, quote) : { ...draft, entry: v }))}
        {protect("sl", "Stop")}
        {protect("tp", "Target")}
      </div>
      <p>
        {draft.sl === 0 ? "No stop set, so there is no set limit on the loss." : risk === null ? "The money at risk can’t be worked out for this market." : `At the stop: ${formatMoney(risk, orders.currency)}.`} {orders.account}.
      </p>
      {warning ? <p role="status" className="uc-order-warning">▲ {warning}</p> : null}
      {problem || refused ? <p role="alert" className="uc-order-problem">{problem ?? refused}</p> : null}
      <div className="uc-order-actions">
        <button type="button" disabled={busy} onClick={onCancel}>Cancel</button>
        <button type="submit" className={draft.side === "buy" ? "uc-btn-buy" : "uc-btn-sell"} disabled={busy || problem !== null}>
          {busy ? "Sending…" : `${arrow(draft.side)} Place ${words.toLowerCase().replace(" now", "")}`}
        </button>
      </div>
    </form>
  );
}

/** An order was sent and nothing came back. The only safe thing is to ask about that same one. */
export function WaitingCard({ orders }: { readonly orders: ChartOrders }) {
  const [busy, setBusy] = useState(false);
  return (
    <div className="uc-order-card" role="alert">
      <strong>No answer from your broker yet</strong>
      <p>{orders.waiting} It may have been placed. Checking asks about this same order, so it can’t be placed twice.</p>
      <div className="uc-order-actions">
        <button type="button" disabled={busy} onClick={() => { setBusy(true); void orders.check().finally(() => setBusy(false)); }}>
          {busy ? "Checking…" : "Check again"}
        </button>
      </div>
    </div>
  );
}
