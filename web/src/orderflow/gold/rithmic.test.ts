import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

import { provider } from "./providers";
import {
  computeFuturesBasis,
  DEFAULT_FEED_TOGGLES,
  evaluateStrategyFeedGuard,
  RithmicNormalizer,
  scrubRithmicSecrets,
  type RithmicEvent,
} from "./rithmic";

function loadFixturePath(): string {
  const candidates = [
    path.resolve(__dirname, "../../../../fixtures/rithmic_conformance.json"),
    "/fixtures/rithmic_conformance.json",
  ];
  const found = candidates.find((p) => fs.existsSync(p));
  if (!found) throw new Error(`Could not find fixtures/rithmic_conformance.json from ${__dirname}`);
  return found;
}

describe("Rithmic normalized market-data adapter (cross-client parity)", () => {
  it("matches every case in shared fixtures/rithmic_conformance.json identically to Android", () => {
    const raw = JSON.parse(fs.readFileSync(loadFixturePath(), "utf8")) as {
      cases: Array<{
        name: string;
        market: string;
        decimals: number;
        events: RithmicEvent[];
        expected: Array<{
          resnapshot: boolean;
          rejected: string | null;
          unknown_aggressor?: number;
          corrections_or_cancels?: number;
          messages: unknown[];
        }>;
      }>;
    };

    expect(raw.cases.length).toBeGreaterThan(0);

    for (const c of raw.cases) {
      const normalizer = new RithmicNormalizer(c.decimals);
      expect(c.events.length).toBe(c.expected.length);
      c.events.forEach((ev, i) => {
        const exp = c.expected[i]!;
        const res = normalizer.process(ev);
        expect(res.resnapshot, `${c.name}[${i}] resnapshot`).toBe(exp.resnapshot);
        expect(res.rejected, `${c.name}[${i}] rejected`).toBe(exp.rejected);
        if (exp.unknown_aggressor !== undefined) {
          expect(res.unknownAggressorTrades, `${c.name}[${i}] unknown_aggressor`).toBe(exp.unknown_aggressor);
        }
        if (exp.corrections_or_cancels !== undefined) {
          expect(res.correctionsOrCancels, `${c.name}[${i}] corrections_or_cancels`).toBe(exp.corrections_or_cancels);
        }
        expect(res.messages, `${c.name}[${i}] messages`).toEqual(exp.messages);
      });
    }
  });

  it("computes futures-to-CFD basis separately without substituting CFD price", () => {
    const b = computeFuturesBasis(2662.0, 2662.4, 2650.0, 2650.4);
    expect(b).toEqual({ futuresMid: 2662.2, cfdMid: 2650.2, basis: 12.0 });
    expect(computeFuturesBasis(2663.0, 2662.0, 2650.0, 2650.4)).toBeNull();
  });

  it("fails closed for strategies when disabled, disconnected, stale, missing snapshot, or mismatched", () => {
    expect(DEFAULT_FEED_TOGGLES.chartDataEnabled).toBe(true);
    expect(DEFAULT_FEED_TOGGLES.strategySignalsEnabled).toBe(false);

    const enabled = { chartDataEnabled: true, strategySignalsEnabled: true };

    expect(
      evaluateStrategyFeedGuard({
        toggles: DEFAULT_FEED_TOGGLES,
        live: true,
        hasLiveSnapshot: true,
        declaredSymbol: "XAUUSD",
        feedRoot: "GC",
        quote: { bid: 2650.0, ask: 2650.2 },
        lastReceiveMs: 10_000,
        nowMs: 11_000,
      }).allow,
    ).toBe(false);

    expect(
      evaluateStrategyFeedGuard({
        toggles: enabled,
        live: true,
        hasLiveSnapshot: true,
        declaredSymbol: "XAUUSD",
        feedRoot: "GC",
        quote: { bid: 2650.0, ask: 2650.2 },
        lastReceiveMs: 10_000,
        nowMs: 15_000,
      }),
    ).toEqual({ allow: true, feedMarket: "XAUUSD" });

    expect(
      evaluateStrategyFeedGuard({
        toggles: enabled,
        live: true,
        hasLiveSnapshot: true,
        declaredSymbol: "XAUUSD",
        feedRoot: "GC",
        quote: { bid: 2650.0, ask: 2650.2 },
        lastReceiveMs: 10_000,
        nowMs: 25_001,
      }).allow,
    ).toBe(false);

    expect(
      evaluateStrategyFeedGuard({
        toggles: enabled,
        live: true,
        hasLiveSnapshot: false,
        declaredSymbol: "XAUUSD",
        feedRoot: "GC",
        quote: { bid: 2650.0, ask: 2650.2 },
        lastReceiveMs: 10_000,
        nowMs: 11_000,
      }).allow,
    ).toBe(false);

    expect(
      evaluateStrategyFeedGuard({
        toggles: enabled,
        live: true,
        hasLiveSnapshot: true,
        declaredSymbol: "NAS100",
        feedRoot: "GC",
        quote: { bid: 2650.0, ask: 2650.2 },
        lastReceiveMs: 10_000,
        nowMs: 11_000,
      }).allow,
    ).toBe(false);
  });

  it("keeps Rithmic visibly unavailable pending approval and redacts secrets", () => {
    expect(provider("rithmic").unavailable).toMatch(/approve this platform/);
    expect(scrubRithmicSecrets("auth failed for user=alice pass=s3cr3t-pass", ["s3cr3t-pass"])).toBe(
      "auth failed for user=alice pass=[redacted]",
    );
  });
});
