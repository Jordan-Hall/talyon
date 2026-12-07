// A member's price alerts on the website: the same rules as the apps
// (gd-core `alert_rules`), kept by the hub per member (`/v1/me/alerts`), so
// an alert set here is on the phone too and the other way round.
//
// While this page is open it also watches the alerts itself, on the broker
// quotes the page already has, through the shared rule compiled to WASM.
// Before telling the member it asks the hub (`claim`): the hub's backstop or
// a phone may already have.
import { DecodeError, array, bool, nullable, num, object, oneOf, str, withDefault, type Decoder } from "../api/decode";
import type { Trading } from "../api/trading";
import { indexSymbol } from "./markets";
import {DEFAULT_MARKETS} from "./markets";

export type Direction = "up" | "down" | "either";
export type FlowEvent = "large_trade" | "sweep" | "iceberg";
export type Trigger =
  | { type: "above" | "below"; level: number }
  | { type: "cross"; level: number; direction: Direction }
  | { type: "pct_move"; pct: number; window_ms: number; direction: Direction }
  | { type: "orderflow"; event: FlowEvent; min_qty: number | null };
export type AlertStatus = "watching" | "paused" | "fired" | "expired";
export const SOUNDS = ["default", "chime", "bell", "silent"] as const;
export type Sound = (typeof SOUNDS)[number];

export interface AlertRule {
  id: string;
  symbol: string;
  trigger: Trigger;
  side: "bid" | "ask" | "mid";
  repeat: "once" | "every";
  cooldown_ms: number;
  expires_ms: number | null;
  note: string;
  sound: Sound;
  paused: boolean;
  webhook_url?: string;
  version: number;
  created_ms: number;
  updated_ms: number;
}
export interface Alert extends AlertRule {
  status: AlertStatus;
  fired_count: number;
  last_fired_ms: number | null;
  /** Set by the hub while live order flow has stopped: an order-flow alert cannot fire, and starts again by itself. */
  flow_paused?: boolean;
  flow_note?: string | null;
}

const direction = withDefault(oneOf(["up", "down", "either"] as const), "either");
const positive: Decoder<number> = (v, path) => {
  const n = num(v, path);
  if (n <= 0) throw new DecodeError(path, "a positive number");
  return n;
};
export const triggerDecoder: Decoder<Trigger> = (v, path) => {
  const kind = object({ type: oneOf(["above", "below", "cross", "pct_move", "orderflow"] as const) })(v, path).type;
  const r = v as Record<string, unknown>;
  switch (kind) {
    case "above": case "below": return { type: kind, level: positive(r.level, `${path}.level`) };
    case "cross": return { type: kind, level: positive(r.level, `${path}.level`), direction: direction(r.direction, `${path}.direction`) };
    case "pct_move": return { type: kind, pct: positive(r.pct, `${path}.pct`), window_ms: positive(r.window_ms, `${path}.window_ms`), direction: direction(r.direction, `${path}.direction`) };
    case "orderflow": return { type: kind, event: oneOf(["large_trade", "sweep", "iceberg"] as const)(r.event, `${path}.event`), min_qty: nullable(num)(r.min_qty, `${path}.min_qty`) };
  }
};
export const alertDecoder: Decoder<Alert> = object({
  id: str, symbol: str, trigger: triggerDecoder,
  side: withDefault(oneOf(["bid", "ask", "mid"] as const), "mid"),
  repeat: withDefault(oneOf(["once", "every"] as const), "once"),
  cooldown_ms: withDefault(num, 60_000), expires_ms: nullable(num),
  note: withDefault(str, ""), sound: withDefault(oneOf(SOUNDS), "default"), paused: withDefault(bool, false),
  webhook_url: withDefault(str, ""),
  version: num, created_ms: withDefault(num, 0), updated_ms: withDefault(num, 0),
  status: oneOf(["watching", "paused", "fired", "expired"] as const),
  fired_count: withDefault(num, 0), last_fired_ms: nullable(num),
  flow_paused: withDefault(bool, false), flow_note: withDefault(nullable(str), null),
});
const listDecoder = object({ alerts: array(alertDecoder), orderflow: withDefault(bool, false) });
const oneDecoder = object({ alert: alertDecoder });
const claimDecoder = object({ notify: bool, reason: str });

/** What a form or the chart sends: the rule without what the hub sets. */
export type AlertDraft = Omit<AlertRule, "id" | "version" | "created_ms" | "updated_ms"> & { id?: string };

export function draftOf(alert: Alert): AlertDraft {
  const { status: _s, fired_count: _c, last_fired_ms: _l, version: _v, created_ms: _cr, updated_ms: _u, flow_paused: _fp, flow_note: _fn, ...rest } = alert;
  return rest;
}

/** A new "crosses" alert at a chart price: the commonest from a long-press. */
export function draftAt(symbol: string, level: number): AlertDraft {
  return { symbol, trigger: { type: "cross", level, direction: "either" }, side: "mid", repeat: "once",
    cooldown_ms: 60_000, expires_ms: null, note: "", sound: "default", paused: false };
}

/** The same alert at another price (a dragged line). */
export function moved(alert: Alert, level: number): AlertDraft {
  const draft = draftOf(alert);
  const t = draft.trigger;
  if (t.type === "above" || t.type === "below" || t.type === "cross") draft.trigger = { ...t, level };
  return draft;
}

export function levelOf(trigger: Trigger): number | null {
  return trigger.type === "above" || trigger.type === "below" || trigger.type === "cross" ? trigger.level : null;
}

const MARKETS = [...DEFAULT_MARKETS, "XAUUSD", "XAGUSD", "US30", "DXY"];
/** The broker-neutral market (`XAUUSDm` → `XAUUSD`, `US500` → `SP500`), as gd-core `canonical_symbol`. */
export function canonicalSymbol(symbol: string): string {
  const s = symbol.trim().toUpperCase().replace(/[^A-Z0-9]/g, "");
  const index = indexSymbol(s);
  if (index) return index;
  return MARKETS.find(base => s.startsWith(base)) ?? s;
}
/** Whether two broker spellings are the same market. */
export function sameMarket(a: string, b: string): boolean { return canonicalSymbol(a) === canonicalSymbol(b); }

/** The market's name in a sentence: Gold, Bitcoin, else the symbol. */
export function marketName(symbol: string): string {
  const s = symbol.trim().toUpperCase();
  if (s.startsWith("XAU") || s.startsWith("GOLD")) return "Gold";
  if (s.startsWith("BTC")) return "Bitcoin";
  if (s.startsWith("DXY") || s.startsWith("USDX")) return "Dollar index";
  return symbol.trim();
}

function windowWords(ms: number): string {
  const m = Math.round(ms / 60_000);
  const unit = (n: number, w: string) => `${n} ${w}${n === 1 ? "" : "s"}`;
  return m % 1440 === 0 ? unit(m / 1440, "day") : m % 60 === 0 ? unit(m / 60, "hour") : unit(m, "minute");
}

/** One line for a list, the same words as the apps. */
export function describe(rule: Pick<AlertRule, "symbol" | "trigger">, price: (p: number) => string = String): string {
  const market = marketName(rule.symbol);
  const t = rule.trigger;
  const dir = (d: Direction) => d === "either" ? "" : ` ${d}`;
  switch (t.type) {
    case "above": return `${market} at or above ${price(t.level)}`;
    case "below": return `${market} at or below ${price(t.level)}`;
    case "cross": return `${market} crosses${dir(t.direction)} ${price(t.level)}`;
    case "pct_move": return `${market} moves${dir(t.direction)} ${t.pct}% within ${windowWords(t.window_ms)}`;
    case "orderflow": return `${market}: ${t.event === "large_trade" ? "a large trade" : t.event === "sweep" ? "a sweep" : "an iceberg"} in the order flow`;
  }
}

export const STATUS_WORDS: Record<AlertStatus, string> = {
  watching: "● Watching", paused: "○ Paused", fired: "✓ Fired", expired: "– Expired",
};

export const FLOW_PAUSED = "Paused: no live order flow";
/** The status line: a watching order-flow alert is paused while live order flow has stopped. */
export function statusWords(alert: Pick<Alert, "status" | "flow_paused" | "flow_note">): string {
  if (alert.status === "watching" && alert.flow_paused) return `○ ${alert.flow_note || FLOW_PAUSED}`;
  return STATUS_WORDS[alert.status];
}

/** The hub's alert endpoints for the signed-in member. */
export class AlertsApi {
  constructor(private readonly api: Trading) {}
  list(signal?: AbortSignal) { return this.api.member("/v1/me/alerts", listDecoder, "GET", undefined, signal); }
  async create(draft: AlertDraft, signal?: AbortSignal) { return (await this.api.member("/v1/me/alerts", oneDecoder, "POST", draft, signal)).alert; }
  async update(id: string, draft: AlertDraft, signal?: AbortSignal) {
    return (await this.api.member(`/v1/me/alerts/${encodeURIComponent(id)}`, oneDecoder, "PUT", draft, signal)).alert;
  }
  remove(id: string, signal?: AbortSignal) { return this.api.member(`/v1/me/alerts/${encodeURIComponent(id)}`, object({ deleted: str }), "DELETE", undefined, signal); }
  claim(id: string, body: { trigger_id: string; version: number; at_ms: number; price: number }) {
    return this.api.member(`/v1/me/alerts/${encodeURIComponent(id)}/claim`, claimDecoder, "POST", body);
  }
}

/** One page-wide list, shared by the Alerts panel and the chart. */
export class AlertStore {
  private alerts: readonly Alert[] = [];
  private orderflow = false;
  private listeners = new Set<() => void>();
  loaded = false;
  constructor(readonly api: AlertsApi) {}
  snapshot = () => this.alerts;
  orderflowOn = () => this.orderflow;
  subscribe = (listener: () => void) => { this.listeners.add(listener); return () => { this.listeners.delete(listener); }; };
  private set(alerts: readonly Alert[]) { this.alerts = alerts; this.loaded = true; for (const l of this.listeners) l(); }
  async refresh(signal?: AbortSignal) {
    const out = await this.api.list(signal);
    this.orderflow = out.orderflow;
    this.set(out.alerts);
  }
  async save(draft: AlertDraft, id?: string) {
    const alert = id ? await this.api.update(id, draft) : await this.api.create(draft);
    this.set([...this.alerts.filter(a => a.id !== alert.id), alert].sort((a, b) => a.created_ms - b.created_ms || a.id.localeCompare(b.id)));
    return alert;
  }
  async remove(id: string) {
    await this.api.remove(id);
    this.set(this.alerts.filter(a => a.id !== id));
  }
}

const stores = new WeakMap<Trading, AlertStore>();
export function alertStoreFor(api: Trading): AlertStore {
  let store = stores.get(api);
  if (!store) { store = new AlertStore(new AlertsApi(api)); stores.set(api, store); }
  return store;
}
