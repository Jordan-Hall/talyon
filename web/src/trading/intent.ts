import type {
  Position,
  PendingOrder,
  Json,
  reviewedTrade,
} from "../api/trading";
import { HubError } from "../api/http";
import {
  jsonObjectDecoder,
  positionDecoder,
  orderDecoder,
} from "../api/trading";
import { object, num, str } from "../api/decode";
import { riskOverMost, sizeProblem } from "../chart/chartOrder";
export type OrderIntent = {
  client_mutation_id: string;
  command: { [key: string]: Json };
};
export type PendingIntent =
  | {
      kind: "trade";
      request: ReturnType<typeof reviewedTrade>;
      trade: Position | PendingOrder;
      operation: string;
    }
  | { kind: "order"; request: OrderIntent; endpoint: "/mutate" | "/one-click" };
const intents = new Map<string, PendingIntent>();
const storageKey = (key: string) => `gd.trading.pending.${key}`;
const accountDecoder = object({ login: num, server: str, currency: str });
const versionDecoder = object({
  symbol: str,
  direction: str,
  volume: num,
  entry: num,
  sl: num,
  tp: num,
  stop_limit: num,
  expiry: num,
});
const managedRequestDecoder = object({
  mutation_id: str,
  account: accountDecoder,
  ticket: num,
  expected: versionDecoder,
  operation: jsonObjectDecoder,
});
const orderRequestDecoder = object({
  client_mutation_id: str,
  command: jsonObjectDecoder,
});
export function intentKey(brand: string, userId: number, accountId: number) {
  return `${brand}:${userId}:${accountId}`;
}
export function rememberIntent(key: string, intent: PendingIntent) {
  sessionStorage.setItem(storageKey(key), JSON.stringify(intent));
  intents.set(key, structuredClone(intent));
}
export function pendingIntent(key: string) {
  const held = intents.get(key);
  if (held) return held;
  try {
    const raw = sessionStorage.getItem(storageKey(key));
    if (!raw) return undefined;
    const data = jsonObjectDecoder(JSON.parse(raw), "stored trade request");
    let decoded: PendingIntent;
    if (
      data.kind === "order" &&
      (data.endpoint === "/mutate" || data.endpoint === "/one-click")
    )
      decoded = {
        kind: "order",
        endpoint: data.endpoint,
        request: orderRequestDecoder(data.request, "request"),
      };
    else if (data.kind === "trade" && typeof data.operation === "string") {
      const trade = jsonObjectDecoder(data.trade, "trade");
      decoded = {
        kind: "trade",
        operation: data.operation,
        request: managedRequestDecoder(data.request, "request"),
        trade:
          trade.kind !== undefined
            ? orderDecoder(trade, "trade")
            : positionDecoder(trade, "trade"),
      };
    } else return undefined;
    intents.set(key, decoded);
    return decoded;
  } catch {
    return undefined;
  }
}
export function settleIntent(key: string) {
  sessionStorage.removeItem(storageKey(key));
  intents.delete(key);
}
export function definitiveRefusal(error: unknown) {
  if (!(error instanceof HubError)) return false;
  if (error.status === 400) return error.message === "invalid";
  if (error.status === 422) return error.message === "review_required";
  return (
    error.status === 409 &&
    [
      "not_armed",
      "lease_held_by",
      "stale_state",
      "stale_quote",
      "risk_cap_exceeded",
    ].includes(error.message)
  );
}
/**
 * Whether a refusal settles the request. One asked before with no answer stays open:
 * being turned away now (trading is off, another device is in charge) says nothing
 * about whether the first try went through.
 */
export const refusalSettles = (error: unknown, askedBefore: boolean) =>
  definitiveRefusal(error) && !(askedBefore && error instanceof HubError && error.status === 409);
export function wireText(value: Json | undefined, fallback = "") {
  return typeof value === "number" || typeof value === "string"
    ? String(value)
    : fallback;
}

type Spec = {
  symbol?: string;
  tick_size: number;
  tick_value: number;
  volume_min: number;
  volume_max: number;
  volume_step: number;
  digits: number;
  point: number;
  stops_level_points?: number;
  reference_price?: number;
};
/** The engine's pip_by_name: indices 1, gold 0.1 (also at three decimals), silver 0.01, Bitcoin 1. */
export function pipByName(symbol: string | undefined): number | null {
  const s = (symbol ?? "").trim().toUpperCase().replace(/[^A-Z0-9]/g, "");
  if (["SP500", "US500", "NAS100", "US100", "USTEC", "GER40", "GER30"].some((n) => s.startsWith(n))) return 1;
  if (s.startsWith("XAU") || s.startsWith("GOLD")) return 0.1;
  if (s.startsWith("XAG") || s.startsWith("SILVER")) return 0.01;
  if (s.startsWith("BTC") || s.startsWith("XBT") || s.startsWith("BITCOIN")) return 1;
  return null;
}
export function pipSize(spec: Spec) {
  const named = pipByName(spec.symbol);
  if (named !== null) return named;
  return spec.digits === 3 || spec.digits === 5
    ? spec.point * 10
    : spec.digits === 0 || spec.digits === 1
      ? spec.point
      : (spec.reference_price ?? 1000) >= 10000
        ? 1
        : spec.point * 10;
}
export function sizedVolume({
  mode,
  value,
  equity,
  entry,
  stop,
  spec,
}: {
  mode: "lots" | "cash" | "percent";
  value: number;
  equity: number;
  entry: number;
  stop: number;
  spec: Spec | undefined;
}) {
  if (
    !spec ||
    ![
      spec.tick_size,
      spec.tick_value,
      spec.volume_step,
      spec.volume_min,
      spec.volume_max,
      entry,
      stop,
      value,
    ].every((n) => Number.isFinite(n) && n > 0)
  )
    return {
      volume: 0,
      risk: 0,
      error: "Waiting for valid broker specifications, price, stop and sizing.",
    };
  if (spec.volume_max < spec.volume_min || entry === stop)
    return {
      volume: 0,
      risk: 0,
      error: "Choose a stop away from the entry price.",
    };
  const perLot = (Math.abs(entry - stop) / spec.tick_size) * spec.tick_value;
  const budget = mode === "percent" ? (equity * value) / 100 : value;
  if (
    mode === "percent" &&
    (value > 100 || !Number.isFinite(equity) || equity <= 0)
  )
    return {
      volume: 0,
      risk: 0,
      error: "Use a percent between 0 and 100 with positive equity.",
    };
  const raw = mode === "lots" ? value : budget / perLot;
  // Outside the broker's range is refused, never moved into it.
  const wrong =
    mode === "lots"
      ? sizeProblem(value, { volumeMin: spec.volume_min, volumeStep: spec.volume_step, volumeMax: spec.volume_max })
      : raw > spec.volume_max + 1e-9
        ? riskOverMost(raw, spec.volume_max)
        : null;
  if (wrong) return { volume: 0, risk: 0, error: wrong };
  const volume = Math.floor(raw / spec.volume_step + 1e-9) * spec.volume_step;
  if (volume + 1e-9 < spec.volume_min)
    return {
      volume: 0,
      risk: 0,
      error: "Size is below the broker minimum; adjust lots or risk.",
    };
  return { volume, risk: perLot * volume, error: null };
}
