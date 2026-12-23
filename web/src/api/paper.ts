// Typed Hub API client for Hub-Backed Multi-Account Paper Practice Accounts (`/v1/paper/*`).

import { array, decodeJson, nullable, num, object, str, withDefault, type Infer } from "./decode";
import { seg } from "./http";
import type { Hub } from "./hub";

const text = withDefault(str, "");

export const paperPositionDecoder = object({
  id: num,
  account_id: num,
  symbol: str,
  side: str,
  volume: num,
  entry_price: num,
  // Missing while the market, or the rate into the account's currency, has no live price.
  mark_price: withDefault(nullable(num), null),
  sl: num,
  tp: num,
  floating_pnl: withDefault(nullable(num), null),
  margin_used: withDefault(num, 0),
  opened_ms: num,
  comment: text,
});

export const paperOrderDecoder = object({
  id: num,
  account_id: num,
  symbol: str,
  kind: str,
  volume: num,
  price: num,
  sl: num,
  tp: num,
  created_ms: num,
  comment: text,
});

/** A market that can be valued in the account's currency now. */
export const paperMarketDecoder = object({ symbol: str, digits: num, contract_size: num, per_unit: num });

export const paperTradeDecoder = object({
  id: num,
  account_id: num,
  symbol: str,
  side: str,
  volume: num,
  entry_price: num,
  exit_price: num,
  sl: num,
  tp: num,
  pnl: num,
  r_multiple: num,
  reason: text,
  opened_ms: num,
  closed_ms: num,
});

export const paperAccountDecoder = object({
  id: num,
  name: str,
  currency: text,
  starting_balance: num,
  balance: num,
  equity: num,
  floating_pnl: num,
  margin_used: withDefault(num, 0),
  free_margin: withDefault(num, 0),
  margin_level_pct: withDefault(num, 0),
  peak_equity: num,
  day_start_equity: num,
  daily_dd_pct: num,
  max_dd_pct: num,
  profit_pct: num,
  leverage: num,
  daily_dd_limit_pct: num,
  max_dd_limit_pct: num,
  profit_target_pct: num,
  status: text,
  /** Open positions with no live price: equity leaves them out and no limit is judged. */
  unpriced: withDefault(num, 0),
  positions: withDefault(array(paperPositionDecoder), []),
  orders: withDefault(array(paperOrderDecoder), []),
  markets: withDefault(array(paperMarketDecoder), []),
  recent_trades: withDefault(array(paperTradeDecoder), []),
  created_ms: num,
  updated_ms: num,
});

export const paperSymbolDecoder = object({
  symbol: str,
  contract_size: num,
  bid: withDefault(num, 0),
  ask: withDefault(num, 0),
  price: num,
  spread: num,
  source: text,
  /** What the quote really is when it is not the market's own bid and ask. */
  note: text,
  updated_ms: withDefault(num, 0),
});

export const paperListDecoder = object({
  accounts: withDefault(array(paperAccountDecoder), []),
  symbols: withDefault(array(paperSymbolDecoder), []),
});

export type PaperPosition = Infer<typeof paperPositionDecoder>;
export type PaperOrder = Infer<typeof paperOrderDecoder>;
export type PaperTrade = Infer<typeof paperTradeDecoder>;
export type PaperAccount = Infer<typeof paperAccountDecoder>;
export type PaperSymbolQuote = Infer<typeof paperSymbolDecoder>;

export interface LiveTickFrame {
  symbol: string;
  bid: number;
  ask: number;
  price: number;
  spread: number;
  source: string;
  note?: string;
  updated_ms: number;
}

function decodeQuotes(json: string): PaperSymbolQuote[] {
  return decodeJson(object({ symbols: withDefault(array(paperSymbolDecoder), []) }), json).symbols;
}

/** Public zero-auth snapshot of the quotes of every market with a live price. */
export async function fetchPublicQuotes(): Promise<PaperSymbolQuote[]> {
  const r = await fetch("/v1/public/market/quotes", { cache: "no-store" });
  if (!r.ok) throw new Error(`Quotes HTTP ${r.status}`);
  return decodeQuotes(await r.text());
}

/** Public zero-auth real-time tick-by-tick SSE stream (`/v1/public/market/ticks`). */
export function subscribePublicTicks(handlers: {
  onSnapshot: (symbols: PaperSymbolQuote[]) => void;
  onTick: (tick: LiveTickFrame) => void;
  onStatus?: (connected: boolean) => void;
}): () => void {
  if (typeof window === "undefined" || typeof EventSource === "undefined") {
    return () => {};
  }
  const es = new EventSource("/v1/public/market/ticks");
  es.onopen = () => handlers.onStatus?.(true);
  es.onerror = () => handlers.onStatus?.(false);
  es.addEventListener("snapshot", (ev) => {
    try {
      handlers.onSnapshot(decodeQuotes((ev as MessageEvent).data));
      handlers.onStatus?.(true);
    } catch {
      // ignore malformed frame
    }
  });
  es.addEventListener("tick", (ev) => {
    try {
      const tick = JSON.parse((ev as MessageEvent).data) as LiveTickFrame;
      if (tick && typeof tick.symbol === "string" && tick.bid > 0 && tick.ask > 0) {
        handlers.onTick(tick);
        handlers.onStatus?.(true);
      }
    } catch {
      // ignore malformed frame
    }
  });
  return () => {
    es.close();
    handlers.onStatus?.(false);
  };
}

export class PaperApi {
  constructor(private readonly hub: Hub) {}

  list() {
    return this.hub.call("/v1/paper/accounts", paperListDecoder);
  }

  create(body: {
    name: string;
    currency: "USD" | "GBP" | "EUR";
    starting_balance: number;
    leverage: number;
    daily_dd_limit_pct: number;
    max_dd_limit_pct: number;
    profit_target_pct: number;
  }) {
    return this.hub.call(
      "/v1/paper/accounts",
      object({ accounts: withDefault(array(paperAccountDecoder), []) }),
      { method: "POST", body },
    );
  }

  update(
    id: number,
    body: {
      name?: string;
      currency?: "USD" | "GBP" | "EUR";
      balance?: number;
      starting_balance?: number;
      leverage?: number;
      daily_dd_limit_pct?: number;
      max_dd_limit_pct?: number;
      profit_target_pct?: number;
    },
  ) {
    return this.hub.call(
      `/v1/paper/accounts/${seg(id)}`,
      object({ accounts: withDefault(array(paperAccountDecoder), []) }),
      { method: "PATCH", body },
    );
  }

  delete(id: number) {
    return this.hub.call(`/v1/paper/accounts/${seg(id)}`, object({}), {
      method: "DELETE",
    });
  }

  reset(id: number) {
    return this.hub.call(
      `/v1/paper/accounts/${seg(id)}/reset`,
      object({ accounts: withDefault(array(paperAccountDecoder), []) }),
      { method: "POST", body: {} },
    );
  }

  placeOrder(
    accountId: number,
    body: {
      symbol: string;
      side: "buy" | "sell";
      volume?: number;
      risk_pct?: number;
      /** Left out, there is none. */
      sl?: number;
      tp?: number;
      /** The price to wait for; without one it fills at once. */
      price?: number;
      mark_price?: number;
      comment?: string;
      /** Sent again with the same one, the order is not placed twice. */
      client_mutation_id?: string;
    },
  ) {
    return this.hub.call(
      `/v1/paper/accounts/${seg(accountId)}/orders`,
      object({ accounts: withDefault(array(paperAccountDecoder), []) }),
      { method: "POST", body },
    );
  }

  modifyOrder(accountId: number, orderId: number, body: { price?: number; sl?: number; tp?: number }) {
    return this.hub.call(
      `/v1/paper/accounts/${seg(accountId)}/orders/${seg(orderId)}`,
      object({ accounts: withDefault(array(paperAccountDecoder), []) }),
      { method: "PATCH", body },
    );
  }

  cancelOrder(accountId: number, orderId: number) {
    return this.hub.call(
      `/v1/paper/accounts/${seg(accountId)}/orders/${seg(orderId)}`,
      object({ accounts: withDefault(array(paperAccountDecoder), []) }),
      { method: "DELETE" },
    );
  }

  modifyPosition(
    accountId: number,
    posId: number,
    body: { sl?: number; tp?: number; move_to_be?: boolean },
  ) {
    return this.hub.call(
      `/v1/paper/accounts/${seg(accountId)}/positions/${seg(posId)}`,
      object({ accounts: withDefault(array(paperAccountDecoder), []) }),
      { method: "PATCH", body },
    );
  }

  closePosition(
    accountId: number,
    posId: number,
    body: { close_pct: number; exit_price?: number; reason?: string },
  ) {
    return this.hub.call(
      `/v1/paper/accounts/${seg(accountId)}/positions/${seg(posId)}/close`,
      object({ accounts: withDefault(array(paperAccountDecoder), []) }),
      { method: "POST", body },
    );
  }
}
