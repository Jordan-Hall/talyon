import { expect, it } from "vitest";
import { executionDecoder, stateDecoder } from "../api/trading";
import { displayPrice, displayVolume, formatMoney } from "./format";
it("formats broker precision without changing raw values", () => {
  const price = 2345.1299999999997;
  const state = stateDecoder({
    login: 1,
    server: "Demo",
    currency: "USD",
    balance: 100,
    equity: 100,
    margin: 0,
    margin_free: 100,
    timestamp_ms: 1,
    positions: [],
    orders: [],
    quotes: {},
    specs: {
      GOLD: {
        digits: 2,
        tick_size: 0.01,
        tick_value: 1,
        volume_min: 0.25,
        volume_step: 0.25,
        volume_max: 10,
        point: 0.01,
      },
    },
  }, "state");
  expect(displayPrice(price, "GOLD", state)).toBe(
    price.toLocaleString(undefined, {
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
    }),
  );
  expect(displayVolume(0.25, "GOLD", state)).toBe(
    (0.25).toLocaleString(undefined, {
      minimumFractionDigits: 2,
      maximumFractionDigits: 4,
    }),
  );
  expect(price).toBe(2345.1299999999997);
});
it("requires an observed execution pause state", () => {
  expect(
    executionDecoder({
      account: { paused: true, pause_reason: "Owner paused", hard_stop: null },
    }, "execution").account.paused,
  ).toBe(true);
  expect(() => executionDecoder({ account: {} }, "execution")).toThrow();
});

it("writes money in the account's currency, never assuming dollars", () => {
  expect(formatMoney(1234.5, "GBP")).toBe("£1,234.50");
  expect(formatMoney(4.1, "eur")).toBe("€4.10");
  expect(formatMoney(4.1, "USD")).toBe("$4.10");
  expect(formatMoney(4.1, "CHF")).toBe("4.10 CHF");
  expect(formatMoney(4.1)).toBe("4.10");
  expect(formatMoney(-2.13, "GBP")).toBe("−£2.13");
  expect(formatMoney(5, "GBP", true)).toBe("+£5.00");
  expect(formatMoney(0.001, "GBP", true)).toBe("£0.00");
  expect(formatMoney(-2.13, "CHF", true)).toBe("−2.13 CHF");
  expect(formatMoney(420, "GBP", true, 0)).toBe("+£420");
  expect(formatMoney(Number.NaN, "GBP")).toBe("—");
});
