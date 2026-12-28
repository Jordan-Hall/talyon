import { describe, expect, it, vi } from "vitest";
import { HubError } from "../api/http";
import {
  definitiveRefusal,
  refusalSettles,
  intentKey,
  pendingIntent,
  rememberIntent,
  settleIntent,
  sizedVolume,
} from "./intent";
describe("unconfirmed broker intents across SPA navigation", () => {
  it("restores the exact request from sessionStorage after the module is reloaded", async () => {
    const key = intentKey("reload-brand", 7, 15),
      intent = {
        kind: "order",
        endpoint: "/mutate",
        request: {
          client_mutation_id: "web:reload",
          command: {
            type: "market",
            symbol: "XAUUSD",
            volume: 0.03,
            sl: 2490,
            tp: 2540,
          },
        },
      } satisfies Parameters<typeof rememberIntent>[1];
    rememberIntent(key, intent);
    vi.resetModules();
    const reloaded = await import("./intent");
    expect(reloaded.pendingIntent(key)).toEqual(intent);
    expect(
      JSON.stringify(sessionStorage.getItem(`gd.trading.pending.${key}`)),
    ).not.toContain("password");
    reloaded.settleIntent(key);
    settleIntent(key);
  });
  it("recovers the exact one-click command and ID after its form unmounts", () => {
    const key = intentKey("brand", 7, 12),
      request = {
        client_mutation_id: "web:stable",
        command: {
          type: "market",
          symbol: "XAUUSD",
          side: "buy",
          volume: 0.1,
          sl: 2490,
          tp: 2540,
        },
      };
    rememberIntent(key, { kind: "order", endpoint: "/one-click", request });
    request.command.volume = 9;
    expect(pendingIntent(key)).toEqual({
      kind: "order",
      endpoint: "/one-click",
      request: {
        client_mutation_id: "web:stable",
        command: {
          type: "market",
          symbol: "XAUUSD",
          side: "buy",
          volume: 0.1,
          sl: 2490,
          tp: 2540,
        },
      },
    });
    expect(pendingIntent(intentKey("brand", 8, 12))).toBeUndefined();
    expect(pendingIntent(intentKey("brand", 7, 13))).toBeUndefined();
    settleIntent(key);
    expect(pendingIntent(key)).toBeUndefined();
  });
  it("never treats uncertain IDs, transport failures or storage errors as definite refusal", () => {
    expect(definitiveRefusal(new HubError(409, "uncertain:mobile:123"))).toBe(
      false,
    );
    expect(definitiveRefusal(new HubError(409, "uncertain"))).toBe(false);
    expect(definitiveRefusal(new TypeError("network"))).toBe(false);
    expect(
      definitiveRefusal(new HubError(503, "broker_or_storage_error")),
    ).toBe(false);
    expect(definitiveRefusal(new HubError(422, "review_required"))).toBe(true);
  });
  it.each([
    [401, "unauthorized"],
    [408, "request_timeout"],
    [429, "too_many_requests"],
    [400, "request_send_failed"],
    [409, "broker_account_changed"],
    [422, "unknown_validation"],
    [400, "uncertain:web:123"],
    [409, "unknown:web:123"],
    [502, "transport"],
  ])(
    "preserves dispatched intent for ambiguous status %i and message %s",
    (status, message) => {
      expect(definitiveRefusal(new HubError(status, message))).toBe(false);
    },
  );
  it.each([
    [400, "invalid"],
    [422, "review_required"],
    [409, "not_armed"],
    [409, "lease_held_by"],
    [409, "stale_state"],
    [409, "stale_quote"],
    [409, "risk_cap_exceeded"],
  ])("accepts only a known pre-dispatch refusal %i %s", (status, message) => {
    expect(definitiveRefusal(new HubError(status, message))).toBe(true);
  });
  it("does not let a later refusal settle an order nobody has answered for", () => {
    const off = new HubError(409, "not_armed");
    expect(refusalSettles(off, false)).toBe(true);
    expect(refusalSettles(off, true)).toBe(false);
    expect(refusalSettles(new HubError(400, "invalid"), true)).toBe(true);
  });
});
describe("mobile-compatible cash and equity sizing", () => {
  const spec = {
    tick_size: 0.01,
    tick_value: 1,
    volume_min: 0.01,
    volume_step: 0.01,
    volume_max: 100,
    digits: 2,
    point: 0.01,
  };
  it("floors to the broker lot step without overshooting cash risk", () => {
    const plan = sizedVolume({
      mode: "cash",
      value: 25,
      equity: 1000,
      entry: 2500,
      stop: 2490,
      spec,
    });
    expect(plan).toEqual({ volume: 0.02, risk: 20, error: null });
  });
  it("uses equity rather than balance for percentage sizing", () => {
    expect(
      sizedVolume({
        mode: "percent",
        value: 2,
        equity: 1500,
        entry: 2500,
        stop: 2490,
        spec,
      }),
    ).toEqual({ volume: 0.03, risk: 30, error: null });
  });
  it("refuses a size outside the broker's range rather than moving it in", () => {
    const at = (mode: "lots" | "cash", value: number) => sizedVolume({ mode, value, equity: 1000, entry: 2500, stop: 2490, spec: { ...spec, volume_max: 50 } });
    expect(at("lots", 59990.29)).toEqual({ volume: 0, risk: 0, error: "The most you can enter is 50 lots." });
    expect(at("lots", 0.015).error).toBe("The size must go up in steps of 0.01 lots.");
    expect(at("cash", 100_000)).toEqual({ volume: 0, risk: 0, error: "That risk works out at 100 lots. The most you can enter is 50 lots." });
    expect(at("lots", 50).error).toBeNull();
  });
  it("refuses budgets below minimum rather than rounding risk upward", () => {
    expect(
      sizedVolume({
        mode: "cash",
        value: 5,
        equity: 1000,
        entry: 2500,
        stop: 2490,
        spec,
      }).volume,
    ).toBe(0);
  });
});

describe("pipSize", () => {
  const base = { tick_size: 0.01, tick_value: 1, volume_min: 0.01, volume_max: 100, volume_step: 0.01, digits: 2, point: 0.01 };
  it("is a tenth on gold however the broker quotes it", async () => {
    const { pipSize } = await import("./intent");
    expect(pipSize({ ...base, symbol: "XAUUSD" })).toBeCloseTo(0.1, 12);
    expect(pipSize({ ...base, symbol: "XAUUSD.r", digits: 3, point: 0.001 })).toBeCloseTo(0.1, 12);
    expect((3891.27 - 3869.02) / pipSize({ ...base, symbol: "XAUUSD" })).toBeCloseTo(222.5, 6);
    expect(pipSize({ ...base, symbol: "SP500", reference_price: 6000 })).toBe(1);
    expect(pipSize({ ...base, symbol: "BTCUSD" })).toBe(1);
    expect(pipSize({ ...base, symbol: "EURUSD", digits: 5, point: 0.00001 })).toBeCloseTo(0.0001, 12);
  });
});
