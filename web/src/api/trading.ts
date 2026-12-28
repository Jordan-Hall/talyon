import {
  array,
  bool,
  num,
  object,
  str,
  withDefault,
  nullable,
  DecodeError,
  type Decoder,
  type Infer,
} from "./decode";
import { HubError, Problem, request } from "./http";
import type { Hub } from "./hub";
import {watchHubMarkups} from './markup-stream';
import type { TradingRuntime } from './trading-worker';
import {hubPath} from './hub-origin';

const coreIdentifier: Decoder<number> = (value, path) => {
  const identifier = num(value, path);
  if (!Number.isSafeInteger(identifier) || identifier < 0)
    throw new DecodeError(path, 'exact nonnegative broker identifier');
  return identifier;
};

export const positionDecoder = object({
  ticket: coreIdentifier,
  symbol: str,
  side: str,
  volume: num,
  price_open: num,
  sl: num,
  tp: num,
  profit: withDefault(num, 0),
  swap: withDefault(num, 0),
  commission: withDefault(num, 0),
  comment: withDefault(str, ""),
});
export const orderDecoder = object({
  ticket: coreIdentifier,
  symbol: str,
  kind: str,
  volume: num,
  price: num,
  sl: num,
  tp: num,
  stop_limit: withDefault(num, 0),
  expiry: withDefault(num, 0),
  comment: withDefault(str, ""),
});
export const specDecoder = object({
  digits: num,
  tick_size: num,
  tick_value: num,
  volume_min: num,
  volume_step: num,
  volume_max: num,
  point: num,
});
export function dictionary<T>(decoder: Decoder<T>): Decoder<Record<string, T>> {
  return (v, p) => {
    if (typeof v !== "object" || v === null || Array.isArray(v))
      throw new DecodeError(p, "object");
    return Object.fromEntries(
      Object.entries(v).map(([k, x]) => [k, decoder(x, `${p}.${k}`)]),
    );
  };
}
export const quoteDecoder = object({
  symbol: str,
  bid: num,
  ask: num,
  time_ms: num,
});
export const engineDecoder = object({
  armed: withDefault(bool, false),
  transport_up: withDefault(bool, false),
  lease_mine: withDefault(bool, false),
  uncertain: withDefault(array(str), []),
  find_only: withDefault(bool, false),
});
/** An order that stopped half-way (gd-core order_plan.rs): what is in place, what is not, and the two buttons. */
const unfinishedDecoder = object({
  id: str,
  title: str,
  in_place: withDefault(array(str), []),
  missing: withDefault(array(str), []),
  finish: withDefault(nullable(str), null),
  finish_note: withDefault(str, ""),
  cancel: withDefault(nullable(str), null),
  cancel_note: withDefault(str, ""),
});
export type UnfinishedOrder = Infer<typeof unfinishedDecoder>;
/** What came of sending an order in parts. */
export const planAnswerDecoder = object({
  ok: bool,
  placed: withDefault(num, 0),
  stopped: withDefault(nullable(str), null),
  unknown: withDefault(bool, false),
  missing: withDefault(array(str), []),
});
export const stateDecoder = object({
  login: coreIdentifier,
  account_mode: withDefault(str, "unknown"),
  server: str,
  currency: str,
  balance: num,
  equity: num,
  margin: withDefault(num, 0),
  margin_free: withDefault(num, 0),
  timestamp_ms: num,
  positions: array(positionDecoder),
  orders: array(orderDecoder),
  /** Trades the owner merged into one, as lists of tickets. */
  trade_groups: withDefault(array(array(coreIdentifier)), []),
  unfinished: withDefault(array(unfinishedDecoder), []),
  /** The browser's own engine: a change in the balance taken on the safe side. The phone and desktop engines send theirs as a notice. */
  warning: withDefault(str, ""),
  specs: dictionary(specDecoder),
  quotes: dictionary(quoteDecoder),
  engine: withDefault(engineDecoder, {
    armed: false,
    transport_up: false,
    lease_mine: false,
    uncertain: [],
    find_only: false,
  }),
});
export const resultDecoder = object({ ok: bool, error: withDefault(str, "") });
/** Paper accounts are numbered below zero, so they never meet a real one. */
const accountNumber: Decoder<number> = (value, path) => {
  const id = num(value, path);
  if (!Number.isSafeInteger(id) || id === 0) throw new DecodeError(path, 'exact account number');
  return id;
};
const baseStatusDecoder = object({
  connected: bool,
  account_id: nullable(accountNumber),
  transport: nullable(str),
});
export const statusDecoder: Decoder<
  Infer<typeof baseStatusDecoder> & { server_trading_enabled?: boolean }
> = (value, path) => {
  const base = baseStatusDecoder(value, path);
  if (
    typeof value === "object" &&
    value !== null &&
    "server_trading_enabled" in value &&
    typeof (value as { server_trading_enabled?: unknown }).server_trading_enabled === "boolean"
  ) {
    return {
      ...base,
      server_trading_enabled: (value as { server_trading_enabled: boolean }).server_trading_enabled,
    };
  }
  return base;
};
const barShape = object({
  time: num,
  open: num,
  high: num,
  low: num,
  close: num,
  volume: num,
});
export const barDecoder: Decoder<Infer<typeof barShape>> = (value, path) => {
  const bar = barShape(value, path);
  if (!Number.isSafeInteger(bar.time) || bar.time < 0 || bar.time > 253_402_300_799 ||
      [bar.open, bar.high, bar.low, bar.close].some(price => Math.abs(price) > 1e100) ||
      bar.high < Math.max(bar.open, bar.close) || bar.low > Math.min(bar.open, bar.close) ||
      bar.volume < 0 || bar.volume > 1e100) {
    throw new DecodeError(path, 'bounded broker candle with exact timestamp, consistent prices and reported volume');
  }
  return bar;
};
export const dealDecoder = object({
  ticket: coreIdentifier,
  /** The position the deal belongs to; 0 when an older core leaves it out. */
  position_id: withDefault(coreIdentifier, 0),
  symbol: str,
  side: str,
  entry: str,
  volume: num,
  price: num,
  profit: num,
  swap: withDefault(num, 0),
  commission: withDefault(num, 0),
  time: num,
  comment: withDefault(str, ""),
});
export type CoreState = Infer<typeof stateDecoder>;
export type Position = Infer<typeof positionDecoder>;
export type PendingOrder = Infer<typeof orderDecoder>;
export type Json =
  null | boolean | number | string | Json[] | { [key: string]: Json };
export const jsonDecoder: Decoder<Json> = (v, p) => {
  if (v === null || typeof v === "string" || typeof v === "boolean") return v;
  if (typeof v === "number" && Number.isFinite(v)) return v;
  if (Array.isArray(v)) return v.map((x, i) => jsonDecoder(x, `${p}[${i}]`));
  if (typeof v === "object" && v !== null)
    return Object.fromEntries(
      Object.entries(v).map(([k, x]) => [k, jsonDecoder(x, `${p}.${k}`)]),
    );
  throw new DecodeError(p, "JSON");
};
export const jsonObjectDecoder: Decoder<{ [key: string]: Json }> = (v, p) => {
  const j = jsonDecoder(v, p);
  if (typeof j !== "object" || j === null || Array.isArray(j))
    throw new DecodeError(p, "object");
  return j;
};
export function accountMatches(
  state: CoreState,
  account: { login: number; server: string },
) {
  return (
    state.login === account.login &&
    state.server === account.server &&
    state.login > 0
  );
}
export function newestState(
  previous: CoreState | null,
  next: CoreState,
): CoreState {
  return previous &&
    previous.login === next.login &&
    previous.server === next.server &&
    previous.timestamp_ms > next.timestamp_ms
    ? previous
    : next;
}
export function reviewedTrade(
  state: CoreState,
  trade: Position | PendingOrder,
  operation: { [key: string]: Json },
  id: string,
) {
  const pending = "kind" in trade;
  return {
    mutation_id: id,
    account: {
      login: state.login,
      server: state.server,
      currency: state.currency,
    },
    ticket: trade.ticket,
    expected: {
      symbol: trade.symbol,
      direction: pending ? trade.kind : trade.side,
      volume: trade.volume,
      entry: pending ? trade.price : trade.price_open,
      sl: trade.sl,
      tp: trade.tp,
      stop_limit: pending ? trade.stop_limit : 0,
      expiry: pending ? trade.expiry : 0,
    },
    operation,
  };
}
export class Trading {
  private readonly coreMemberContext: object;
  constructor(private readonly hub: Hub, private readonly runtime?: TradingRuntime) {
    this.coreMemberContext = hub.session.reviewContext;
  }
  get memberContext(): object { return this.hub.session.reviewContext; }
  watchMemberContext(changed: () => void): () => void { return this.hub.session.subscribe(changed); }
  watchMarkups(changed: () => void): () => void {
    return watchHubMarkups(this.hub, changed);
  }
  async member<T>(
    path: string,
    decoder: Decoder<T>,
    method: "GET" | "POST" | "PUT" | "DELETE" = "GET",
    body?: unknown,
    signal?: AbortSignal,
  ): Promise<T> {
    const context = this.memberContext;
    const capturedBody = body === undefined ? undefined : structuredClone(body);
    const token = await this.hub.session.accessToken();
    if (this.memberContext !== context) throw new Problem('Your sign-in changed. Reopen this workspace.');
    const result = await request(path, decoder, {
      method,
      body: capturedBody,
      token,
      ...(signal ? {signal} : {}),
    });
    if (this.memberContext !== context) throw new Problem('Your sign-in changed. Reopen this workspace.');
    return result;
  }
  async recommendedChannels() {
    return request(
      "/v1/channels",
      object({ channels: array(jsonObjectDecoder) }),
      { token: await this.hub.session.accessToken() },
    );
  }
  async ensureRecommendedChannels() {
    const [recommended, settings] = await Promise.all([
      this.recommendedChannels(),
      this.core("/settings", jsonObjectDecoder),
    ]);
    const current = Array.isArray(settings.signal_channels)
      ? settings.signal_channels
      : [];
    const ids = new Set(
      current.map((value) =>
        typeof value === "object" && value !== null && !Array.isArray(value)
          ? value.id
          : null,
      ),
    );
    const additions = recommended.channels
      .filter((channel) => !ids.has(channel.id ?? null))
      .map((channel) => {
        const setup =
          typeof channel.setup === "object" &&
          channel.setup !== null &&
          !Array.isArray(channel.setup)
            ? channel.setup
            : {};
        return {
          ...setup,
          id: channel.id ?? 0,
          name: channel.name ?? "",
          mode: "off",
        };
      });
    if (additions.length)
      await this.core("/settings", jsonObjectDecoder, "PUT", {
        ...settings,
        signal_channels: [...current, ...additions],
      });
  }
  async call<T>(
    path: string,
    decoder: Decoder<T>,
    method: "GET" | "POST" | "PUT" | "DELETE" = "GET",
    body?: unknown,
    signal?: AbortSignal,
  ): Promise<T> {
    if (this.runtime) return this.runtime.request(path, decoder, method, body, signal);
    if(this.memberContext !== this.coreMemberContext) throw new Problem('Your sign-in changed. Reopen this workspace.');
    return this.member(`/v1/trading${path}`, decoder, method, body, signal);
  }
  core<T>(
    path: string,
    decoder: Decoder<T>,
    method: "GET" | "POST" | "PUT" | "DELETE" = "GET",
    body?: unknown,
    signal?: AbortSignal,
  ) {
    return this.call(`/core${path}`, decoder, method, body, signal);
  }
  async events(
    signal: AbortSignal,
    onEvent: (event: string, value: unknown) => void,
  ) {
    if (this.runtime) return this.runtime.events(signal, onEvent);
    if(this.memberContext !== this.coreMemberContext) throw new Problem('Your sign-in changed. Reopen this workspace.');
    const token = await this.hub.session.accessToken();
    if(this.memberContext !== this.coreMemberContext) throw new Problem('Your sign-in changed. Reopen this workspace.');
    const response = await fetch(hubPath("/v1/trading/core/events"), {
      headers: {
        Authorization: `Bearer ${token}`,
        Accept: "text/event-stream",
      },
      credentials: "same-origin",
      cache: "no-store",
      signal,
    });
    if(this.memberContext !== this.coreMemberContext) {
      await response.body?.cancel();
      throw new Problem('Your sign-in changed. Reopen this workspace.');
    }
    if (!response.ok)
      throw new HubError(response.status, await response.text());
    if (!response.body)
      throw new Error("The live account stream is unavailable");
    const reader = response.body.getReader(),
      decoder = new TextDecoder();
    let buffer = "";
    try {
      while (!signal.aborted) {
        const part = await reader.read();
        if(this.memberContext !== this.coreMemberContext) throw new Problem('Your sign-in changed. Reopen this workspace.');
        if (part.done) break;
        buffer += decoder.decode(part.value, { stream: true });
        buffer = buffer.replace(/\r\n/g, "\n");
        let end;
        while ((end = buffer.indexOf("\n\n")) >= 0) {
          const frame = buffer.slice(0, end);
          buffer = buffer.slice(end + 2);
          const lines = frame.split("\n");
          const event =
            lines
              .find((x) => x.startsWith("event:"))
              ?.slice(6)
              .trim() ?? "";
          const data = lines
            .filter((x) => x.startsWith("data:"))
            .map((x) => x.slice(5).trimStart())
            .join("\n");
          if (data) {
            if(this.memberContext !== this.coreMemberContext) throw new Problem('Your sign-in changed. Reopen this workspace.');
            onEvent(event, JSON.parse(data));
          }
        }
      }
    } finally {
      try {
        if(this.memberContext !== this.coreMemberContext) await reader.cancel();
      } finally {reader.releaseLock();}
    }
  }
}

export const executionDecoder = object({
  account: object({
    paused: bool,
    pause_reason: str,
    hard_stop: nullable(str),
  }),
});
