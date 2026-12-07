// The depth ladder's rows and its one-click orders. A click never sends
// anything by itself: it becomes a limit order prefilled on the existing
// order ticket, which still asks for the stop and target, shows the review and
// sends through the same guarded path as any other order.

import { ladderToBroker, toChartPrice } from "./align";
import type { DomFrame, MetaFrame } from "./frames";
import { GOLD, marketFor } from "./gold/markets";
import { formatPrice } from "./words";

export interface LadderRow {
  /** Order-flow price integer. */
  price: number;
  /** The same price on the user's chart. */
  chart: number;
  bid: number; ask: number;
  sessionBuy: number; sessionSell: number; traded: number;
  recentBuy: number; recentSell: number;
  /** Session buys minus sells at this price. */
  delta: number;
  bestBid: boolean; bestAsk: boolean;
  largeBid: boolean; largeAsk: boolean;
}

/** `large` is in lots: a row at or above it is highlighted. */
export function ladderRows(dom: DomFrame, meta: Pick<MetaFrame, "pd">, offset: number, large: number): LadderRow[] {
  return dom.r.map(([price, bid, ask, sb, ss, rb, rs]) => ({
    price, chart: toChartPrice(price, meta, offset),
    bid, ask, sessionBuy: sb, sessionSell: ss, traded: sb + ss, recentBuy: rb, recentSell: rs, delta: sb - ss,
    bestBid: dom.bb > 0 && price === Math.floor(dom.bb / dom.tick) * dom.tick,
    bestAsk: dom.ba > 0 && price === Math.floor(dom.ba / dom.tick) * dom.tick,
    largeBid: large > 0 && bid >= large, largeAsk: large > 0 && ask >= large,
  }));
}

export interface TradeGate {
  /** A trading account is connected on this page. */
  connected: boolean;
  /** The alignment offset has enough recent samples. */
  aligned: boolean;
  /** Age of the broker's quote for this market, ms; null with no quote. */
  quoteAgeMs: number | null;
  /** At least one chosen venue is live. */
  venuesLive: boolean;
  /** Replay is on: the ladder shows the past. */
  replaying: boolean;
}

export const QUOTE_MAX_AGE_MS = 10_000;

/** Why the ladder cannot trade now, in words; null when it can. */
export function gateReason(g: TradeGate): string | null {
  if (g.replaying) return "Replay is on: the ladder shows the past and cannot trade.";
  if (!g.connected) return "Connect your MT5 account to trade from the ladder.";
  if (g.quoteAgeMs === null) return "No price from your broker for this market yet.";
  if (g.quoteAgeMs > QUOTE_MAX_AGE_MS) return `Your broker's price is ${Math.round(g.quoteAgeMs / 1000)} s old. The ladder trades again when it is live.`;
  if (!g.venuesLive) return "Order flow is not live. The ladder trades again when an exchange is live.";
  if (!g.aligned) return "Still lining up order-flow prices with your chart. A few seconds more.";
  return null;
}

export interface LadderOrder {
  symbol: string;
  kind: "buy_limit" | "sell_limit";
  /** Broker price, rounded to the broker's tick. */
  price: number;
  /** The order-flow price the user clicked. */
  orderflowPrice: number;
  /** "Buy limit at 84,817.60 on your chart (order flow 84,830)". */
  words: string;
}

export interface LadderOrderContext {
  meta: Pick<MetaFrame, "pd">;
  offset: number;
  symbol: string;
  spec: { tick_size: number; digits: number };
  quote: { bid: number; ask: number };
  /** Decimals for order-flow prices. */
  decimals: number;
}

export function ladderOrder(row: Pick<LadderRow, "price">, side: "buy" | "sell", x: LadderOrderContext): { ok: true; order: LadderOrder } | { ok: false; reason: string } {
  const price = ladderToBroker(row.price, x.meta, x.offset, x.spec);
  const broker = (p: number) => formatPrice(p, x.spec.digits);
  if (!(price > 0)) return { ok: false, reason: "That price cannot be traded." };
  if (side === "buy" && price >= x.quote.ask) {
    return { ok: false, reason: `A buy limit must be below the ask (${broker(x.quote.ask)}). Use the order ticket for a market order.` };
  }
  if (side === "sell" && price <= x.quote.bid) {
    return { ok: false, reason: `A sell limit must be above the bid (${broker(x.quote.bid)}). Use the order ticket for a market order.` };
  }
  const of = formatPrice(row.price / 10 ** x.meta.pd, x.decimals);
  return {
    ok: true,
    order: {
      symbol: x.symbol,
      kind: side === "buy" ? "buy_limit" : "sell_limit",
      price,
      orderflowPrice: row.price,
      words: `${side === "buy" ? "▲ Buy" : "▼ Sell"} limit at ${broker(price)} on your chart (order flow ${of})`,
    },
  };
}

/**
 * The broker symbol for an order-flow symbol: an exact match, else one that
 * starts with it (brokers add suffixes like "BTCUSD.r"), else for gold the
 * broker's gold.
 */
export function brokerSymbolFor(sym: string, brokerSymbols: readonly string[]): string | null {
  const want = sym.toUpperCase();
  const up = brokerSymbols.map((s) => [s, s.toUpperCase().replace(/[^A-Z0-9]/g, "")] as const);
  const exact = up.find(([, u]) => u === want);
  if (exact) return exact[0];
  const market = marketFor(sym);
  if (market) {
    const own = brokerSymbols.find((s) => marketFor(s)?.sym === market.sym);
    if (own) return own;
    // A longer name is another market: "US300" is not "US30".
    if (market.sym !== GOLD.sym) return null;
  }
  const prefix = up.find(([, u]) => u.startsWith(want));
  if (prefix) return prefix[0];
  if (/^(GC|MGC|XAU)/.test(want)) return up.find(([, u]) => u.startsWith("XAUUSD") || u === "GOLD")?.[0] ?? null;
  return null;
}
