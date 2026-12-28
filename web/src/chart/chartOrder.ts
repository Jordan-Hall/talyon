// An order being drawn on the chart. Nothing here sends anything: it works out
// what an order would be, and whether it makes sense, from where its lines are.

import { moneyAtLevel } from "./tradeTags";

export type Side = "buy" | "sell";
export type OrderLine = "entry" | "sl" | "tp";

export type OrderKind = "market" | "limit" | "stop";

export interface OrderDraft {
  symbol: string;
  side: Side;
  /** At the market, or waiting at `entry`. Set when it is drawn, so a moving price never changes what is being agreed to. */
  kind: OrderKind;
  entry: number;
  /** 0: none. Nothing is added unless the trader or one of their rules asks. */
  sl: number;
  tp: number;
  lots: number;
}

export interface Quote { bid: number; ask: number }

export interface OrderTerms {
  digits: number;
  tickSize: number;
  tickValue: number;
  volumeMin: number;
  volumeStep: number;
  volumeMax: number;
}

const at = (price: number, digits: number) => Number(price.toFixed(digits));

/** The price the order opens at: the live one for a market order. */
export function entryOf(d: OrderDraft, q: Quote): number {
  return d.kind === "market" ? (d.side === "buy" ? q.ask : q.bid) : d.entry;
}

/** Below the price to buy is a limit, above it is a stop. Selling is the reverse. */
export function kindAt(side: Side, price: number, q: Quote): OrderKind {
  return side === "buy" ? (price < q.ask ? "limit" : "stop") : price > q.bid ? "limit" : "stop";
}

/** A new order at `price`, or at the market when it is null, with no stop or target. */
export function newDraft(symbol: string, side: Side, price: number | null, q: Quote, lots: number, digits: number): OrderDraft {
  const entry = at(price ?? (side === "buy" ? q.ask : q.bid), digits);
  return { symbol, side, kind: price === null ? "market" : kindAt(side, entry, q), entry, sl: 0, tp: 0, lots };
}

/** `d` with a stop or target where there is room for it on a chart showing `range`, ready to be dragged. */
export function addLine(d: OrderDraft, line: "sl" | "tp", q: Quote, range: number, digits: number): OrderDraft {
  const entry = entryOf(d, q);
  const dir = (d.side === "buy" ? 1 : -1) * (line === "sl" ? -1 : 1);
  // A target starts at twice the stop's distance.
  const gap = line === "sl" ? range * 0.1 : d.sl > 0 ? Math.abs(entry - d.sl) * 2 : range * 0.2;
  return { ...d, [line]: at(entry + dir * gap, digits) };
}

/** `d` with a line at a new price. Moving the entry takes any stop and target with it. */
export function moveLine(d: OrderDraft, line: OrderLine, price: number, digits: number, q: Quote): OrderDraft {
  const p = at(price, digits);
  if (line !== "entry") return { ...d, [line]: p };
  const by = Number.isFinite(d.entry) ? p - d.entry : 0;
  return { ...d, kind: kindAt(d.side, p, q), entry: p, sl: d.sl === 0 ? 0 : at(d.sl + by, digits), tp: d.tp === 0 ? 0 : at(d.tp + by, digits) };
}

/** A size the broker takes, nearest to `lots`. */
export function brokerLots(lots: number, t: OrderTerms): number {
  const step = t.volumeStep > 0 ? t.volumeStep : 0.01;
  const steps = Math.round((Number.isFinite(lots) ? lots : 0) / step);
  return Number(Math.max(t.volumeMin, Math.min(t.volumeMax, steps * step)).toFixed(8));
}

/** Why a size someone set cannot be sent, or null. It is never moved into the broker's range: a price typed as lots would become the largest order there is. */
export function sizeProblem(lots: number, t: Pick<OrderTerms, "volumeMin" | "volumeStep" | "volumeMax">): string | null {
  if (!(Number.isFinite(lots) && lots > 0)) return "Enter a size in lots.";
  if (lots > t.volumeMax + 1e-9) return `The most you can enter is ${t.volumeMax} lots.`;
  if (lots < t.volumeMin - 1e-9) return `The least you can enter is ${t.volumeMin} lots.`;
  const steps = lots / (t.volumeStep > 0 ? t.volumeStep : 0.01);
  return Math.abs(steps - Math.round(steps)) > 1e-6 ? `The size must go up in steps of ${t.volumeStep} lots.` : null;
}

/** What a risk that is over the broker's largest size says. */
export const riskOverMost = (lots: number, most: number) => `That risk works out at ${Number(lots.toFixed(2))} lots. The most you can enter is ${most} lots.`;

/** Why this order cannot be sent as it is drawn, in words, or null when it can. */
export function draftProblem(d: OrderDraft, q: Quote, t: OrderTerms, stopRule: string | null = null): string | null {
  const entry = entryOf(d, q);
  if (!(entry > 0)) return d.kind === "market" ? "Waiting for a live price." : "Enter the price.";
  if (d.kind !== "market" && kindAt(d.side, d.entry, q) !== d.kind) return `The price has passed your entry, so this can’t be a ${d.kind} there now. Move the entry, or cancel.`;
  if (d.sl === 0 && stopRule) return `Your rule: ${stopRule}. Add a stop.`;
  if (!(d.sl >= 0)) return "Enter the stop, or remove it.";
  if (!(d.tp >= 0)) return "Enter the target, or remove it.";
  const buy = d.side === "buy";
  if (d.sl > 0 && (buy ? d.sl >= entry : d.sl <= entry)) return `The stop must be ${buy ? "below" : "above"} the entry.`;
  if (d.tp > 0 && (buy ? d.tp <= entry : d.tp >= entry)) return `The target must be ${buy ? "above" : "below"} the entry.`;
  return sizeProblem(d.lots, t);
}

/** What the order is, in words: "Buy limit". */
export function orderWords({ side, kind }: OrderDraft): string {
  return `${side === "buy" ? "Buy" : "Sell"}${kind === "market" ? " now" : ` ${kind}`}`;
}

/** Money at the stop or target. Null when there is none, or when the broker has not said what a tick is worth. */
export function draftMoney(d: OrderDraft, line: "sl" | "tp", q: Quote, t: OrderTerms): number | null {
  return moneyAtLevel(d.side, entryOf(d, q), d[line], d.lots, t.tickSize, t.tickValue);
}

/** The order as the hub takes it. */
export function orderCommand(d: OrderDraft): Record<string, string | number> {
  const { kind } = d;
  const shared = { symbol: d.symbol, volume: d.lots, sl: d.sl, tp: d.tp, comment: "chart" };
  return kind === "market"
    ? { type: "market", side: d.side, ...shared }
    : { type: "pending", kind: `${d.side}_${kind}`, price: d.entry, ...shared };
}

export const TRADE_BAR_PLACES = ["top", "bottom", "chart", "hidden"] as const;
export type TradeBarPlace = (typeof TRADE_BAR_PLACES)[number];
