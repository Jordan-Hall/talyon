// Shared normalized Rithmic market-data adapter, futures-to-CFD basis model,
// independent chart/strategy feed toggles, and fail-closed strategy feed guard
// (twin of Android's RithmicNormalizer.kt, per docs/RITHMIC_INTEGRATION.md).
//
// Official R|Protocol wire frames will map into RithmicEvent only once Rithmic
// approves the application and supplies current protobuf schemas. Until then,
// Rithmic stays marked unavailable in providers.ts.

import { marketFor } from "./markets";

export type RithmicAggressor = "buy" | "sell" | "unknown";

export type RithmicLevel = readonly [price: number, qty: number];
export type TickLevel = readonly [price: number, qty: number];

export type RithmicEvent =
  | {
      kind: "snapshot";
      seq: number;
      recv_ms: number;
      vt_ms: number;
      bids: readonly RithmicLevel[];
      asks: readonly RithmicLevel[];
    }
  | {
      kind: "diff";
      seq: number;
      recv_ms: number;
      vt_ms: number;
      bids: readonly RithmicLevel[];
      asks: readonly RithmicLevel[];
    }
  | {
      kind: "trade";
      seq: number;
      recv_ms: number;
      vt_ms: number;
      price: number;
      qty: number;
      aggressor: RithmicAggressor;
    }
  | {
      kind: "trade_correction";
      seq: number;
      recv_ms: number;
      vt_ms: number;
      price: number;
      qty: number;
    }
  | {
      kind: "trade_cancel";
      seq: number;
      recv_ms: number;
      vt_ms: number;
      price: number;
      qty: number;
    }
  | {
      kind: "quote";
      seq: number;
      recv_ms: number;
      vt_ms: number;
      bid: number;
      ask: number;
    }
  | {
      kind: "reset";
      seq: number;
      recv_ms: number;
      vt_ms: number;
    };

export type NormalizedGoldMsg =
  | { type: "snapshot"; t: number; bids: TickLevel[]; asks: TickLevel[] }
  | { type: "diff"; t: number; bids: TickLevel[]; asks: TickLevel[] }
  | { type: "trade"; t: number; vt: number; price: number; qty: number; buy: boolean }
  | { type: "quote"; t: number; bid: number; ask: number }
  | { type: "reset"; t: number };

export interface RithmicNormalizeResult {
  messages: NormalizedGoldMsg[];
  resnapshot: boolean;
  rejected: string | null;
  unknownAggressorTrades: number;
  correctionsOrCancels: number;
}

export class RithmicNormalizer {
  private readonly scale: number;
  private lastSeq: number | null = null;
  private waitingForSnapshot = true;
  private lastVenue: number | null = null;
  private lastReceive: number | null = null;

  constructor(priceDecimals: number) {
    this.scale = 10 ** priceDecimals;
  }

  get hasLiveSnapshot(): boolean {
    return !this.waitingForSnapshot;
  }

  get lastVenueMs(): number | null {
    return this.lastVenue;
  }

  get lastReceiveMs(): number | null {
    return this.lastReceive;
  }

  process(event: RithmicEvent): RithmicNormalizeResult {
    if (
      !Number.isSafeInteger(event.seq) ||
      event.seq <= 0 ||
      !Number.isFinite(event.recv_ms) ||
      event.recv_ms <= 0 ||
      !Number.isFinite(event.vt_ms) ||
      event.vt_ms <= 0
    ) {
      return emptyResult("invalid_timestamps_or_seq");
    }

    if (event.kind === "reset") {
      this.lastSeq = event.seq;
      this.waitingForSnapshot = true;
      this.lastReceive = event.recv_ms;
      this.lastVenue = event.vt_ms;
      return {
        messages: [{ type: "reset", t: event.recv_ms }],
        resnapshot: true,
        rejected: null,
        unknownAggressorTrades: 0,
        correctionsOrCancels: 0,
      };
    }

    if (event.kind === "snapshot") {
      const bids = this.scaleLevels(event.bids, false);
      const asks = this.scaleLevels(event.asks, false);
      if (!bids || !asks) return emptyResult("invalid_book");
      this.lastSeq = event.seq;
      this.waitingForSnapshot = false;
      this.lastReceive = event.recv_ms;
      this.lastVenue = event.vt_ms;
      return {
        messages: [{ type: "snapshot", t: event.recv_ms, bids, asks }],
        resnapshot: false,
        rejected: null,
        unknownAggressorTrades: 0,
        correctionsOrCancels: 0,
      };
    }

    if (this.lastSeq !== null) {
      if (event.seq <= this.lastSeq) {
        return emptyResult("out_of_order");
      }
      if (event.seq > this.lastSeq + 1) {
        this.lastSeq = event.seq;
        this.waitingForSnapshot = true;
        return {
          messages: [{ type: "reset", t: event.recv_ms }],
          resnapshot: true,
          rejected: "sequence_gap",
          unknownAggressorTrades: 0,
          correctionsOrCancels: 0,
        };
      }
    }

    if (this.waitingForSnapshot && event.kind === "diff") {
      this.lastSeq = event.seq;
      return {
        messages: [],
        resnapshot: true,
        rejected: "awaiting_snapshot",
        unknownAggressorTrades: 0,
        correctionsOrCancels: 0,
      };
    }

    // The sequence number is contiguous on the wire; advance it before payload
    // checks so a single crossed quote or invalid print never triggers a
    // false-positive sequence gap on the next packet.
    this.lastSeq = event.seq;
    this.lastReceive = event.recv_ms;
    this.lastVenue = event.vt_ms;

    switch (event.kind) {
      case "diff": {
        const bids = this.scaleLevels(event.bids, true);
        const asks = this.scaleLevels(event.asks, true);
        if (!bids || !asks) return emptyResult("invalid_book");
        return {
          messages: [{ type: "diff", t: event.recv_ms, bids, asks }],
          resnapshot: false,
          rejected: null,
          unknownAggressorTrades: 0,
          correctionsOrCancels: 0,
        };
      }
      case "trade": {
        if (!Number.isFinite(event.price) || event.price <= 0 || !Number.isSafeInteger(event.qty) || event.qty <= 0) {
          return emptyResult("invalid_trade");
        }
        if (event.aggressor === "unknown") {
          return {
            messages: [],
            resnapshot: false,
            rejected: null,
            unknownAggressorTrades: 1,
            correctionsOrCancels: 0,
          };
        }
        return {
          messages: [
            {
              type: "trade",
              t: event.recv_ms,
              vt: event.vt_ms,
              price: this.toTick(event.price),
              qty: event.qty,
              buy: event.aggressor === "buy",
            },
          ],
          resnapshot: false,
          rejected: null,
          unknownAggressorTrades: 0,
          correctionsOrCancels: 0,
        };
      }
      case "trade_correction":
      case "trade_cancel": {
        if (!Number.isFinite(event.price) || event.price <= 0 || !Number.isSafeInteger(event.qty) || event.qty <= 0) {
          return emptyResult("invalid_trade");
        }
        return {
          messages: [],
          resnapshot: false,
          rejected: null,
          unknownAggressorTrades: 0,
          correctionsOrCancels: 1,
        };
      }
      case "quote": {
        if (!Number.isFinite(event.bid) || !Number.isFinite(event.ask) || event.bid <= 0 || event.ask <= 0) {
          return emptyResult("invalid_quote");
        }
        if (event.bid > event.ask) {
          return emptyResult("crossed_quote");
        }
        return {
          messages: [{ type: "quote", t: event.recv_ms, bid: event.bid, ask: event.ask }],
          resnapshot: false,
          rejected: null,
          unknownAggressorTrades: 0,
          correctionsOrCancels: 0,
        };
      }
    }
  }

  private toTick(price: number): number {
    return Math.round(price * this.scale);
  }

  private scaleLevels(levels: readonly RithmicLevel[], allowZero: boolean): TickLevel[] | null {
    const out: TickLevel[] = [];
    for (const [price, qty] of levels) {
      if (!Number.isFinite(price) || price <= 0) return null;
      if (!Number.isSafeInteger(qty) || qty < 0 || (!allowZero && qty === 0)) return null;
      out.push([this.toTick(price), qty]);
    }
    return out;
  }
}

function emptyResult(rejected: string): RithmicNormalizeResult {
  return {
    messages: [],
    resnapshot: false,
    rejected,
    unknownAggressorTrades: 0,
    correctionsOrCancels: 0,
  };
}

export interface FuturesBasis {
  futuresMid: number;
  cfdMid: number;
  basis: number;
}

/**
 * Explicit futures-to-CFD basis calculation. Keeps futures price and CFD price
 * separate and never substitutes one instrument's price for the other.
 */
export function computeFuturesBasis(
  futuresBid: number,
  futuresAsk: number,
  cfdBid: number,
  cfdAsk: number,
): FuturesBasis | null {
  if (
    !Number.isFinite(futuresBid) ||
    !Number.isFinite(futuresAsk) ||
    !Number.isFinite(cfdBid) ||
    !Number.isFinite(cfdAsk)
  ) {
    return null;
  }
  if (futuresBid <= 0 || futuresAsk <= 0 || cfdBid <= 0 || cfdAsk <= 0) return null;
  if (futuresBid > futuresAsk || cfdBid > cfdAsk) return null;
  const futuresMid = (futuresBid + futuresAsk) / 2;
  const cfdMid = (cfdBid + cfdAsk) / 2;
  return { futuresMid, cfdMid, basis: futuresMid - cfdMid };
}

export interface ExternalFeedToggles {
  chartDataEnabled: boolean;
  strategySignalsEnabled: boolean;
}

export const DEFAULT_FEED_TOGGLES: Readonly<ExternalFeedToggles> = {
  chartDataEnabled: true,
  strategySignalsEnabled: false,
};

export type StrategyFeedDecision =
  | { allow: true; feedMarket: string }
  | { allow: false; reason: string };

export const DEFAULT_MAX_STALE_MS = 10_000;

/**
 * Fail-closed guard for automated strategies consuming an external futures feed.
 */
export function evaluateStrategyFeedGuard(input: {
  toggles: ExternalFeedToggles;
  live: boolean;
  hasLiveSnapshot: boolean;
  declaredSymbol: string;
  feedRoot: string | null;
  quote: { bid: number; ask: number } | null;
  lastReceiveMs: number | null;
  nowMs: number;
  maxStaleMs?: number;
}): StrategyFeedDecision {
  const maxStaleMs = input.maxStaleMs ?? DEFAULT_MAX_STALE_MS;
  if (!input.toggles.strategySignalsEnabled) {
    return { allow: false, reason: "strategy signals from external futures data are disabled" };
  }
  if (!input.live) {
    return { allow: false, reason: "external futures feed is not live" };
  }
  if (!input.hasLiveSnapshot) {
    return { allow: false, reason: "external futures book snapshot is not ready" };
  }
  if (!input.feedRoot) {
    return { allow: false, reason: "no active futures contract selected" };
  }
  const declaredMarket = marketFor(input.declaredSymbol);
  const feedMatches =
    declaredMarket !== null &&
    (declaredMarket.root === input.feedRoot || declaredMarket.micro === input.feedRoot);
  if (!feedMatches) {
    return { allow: false, reason: `declared symbol ${input.declaredSymbol} does not match feed root ${input.feedRoot}` };
  }
  if (
    input.quote === null ||
    !Number.isFinite(input.quote.bid) ||
    !Number.isFinite(input.quote.ask) ||
    input.quote.bid <= 0 ||
    input.quote.bid > input.quote.ask
  ) {
    return { allow: false, reason: "missing or invalid futures quote" };
  }
  if (
    input.lastReceiveMs === null ||
    input.nowMs - input.lastReceiveMs > maxStaleMs ||
    input.nowMs < input.lastReceiveMs - maxStaleMs
  ) {
    return { allow: false, reason: "external futures feed is stale" };
  }
  return { allow: true, feedMarket: declaredMarket.sym };
}

/** Scrub any user secrets from error/log text before display or telemetry. */
export function scrubRithmicSecrets(text: string, secrets: readonly string[]): string {
  let out = text;
  for (const s of secrets) {
    if (s.length >= 4) out = out.split(s).join("[redacted]");
  }
  return out;
}
