import { describe, expect, it } from "vitest";
import {
  formatLots, formatMoney, levelTagText, moneyAtLevel, pendingKindLabel, pendingTagText,
  positionTagText, stackTags, targetLabels,
} from "./tradeTags";

describe("trade tag words", () => {
  it("names pending order kinds", () => {
    expect(pendingKindLabel("buy_limit", "buy")).toBe("Buy limit");
    expect(pendingKindLabel("SELL_STOP", "sell")).toBe("Sell stop");
    expect(pendingKindLabel("buy_stop_limit", "buy")).toBe("Buy stop limit");
    expect(pendingKindLabel(undefined, "sell")).toBe("Sell order");
  });

  it("formats money with sign and currency", () => {
    expect(formatMoney(12.5, "GBP")).toBe("+12.50 GBP");
    expect(formatMoney(-3.2, "USD")).toBe("−3.20 USD");
    expect(formatMoney(0.001, "USD")).toBe("0.00 USD");
    expect(formatMoney(4, undefined)).toBe("+4.00");
  });

  it("trims lots", () => {
    expect(formatLots(0.1 + 0.2)).toBe("0.3");
    expect(formatLots(1)).toBe("1");
  });

  it("builds position, pending and level tags", () => {
    expect(positionTagText("buy", 0.02, 12.5, "GBP")).toBe("BUY 0.02 · +12.50 GBP");
    expect(positionTagText("sell", 0.01, -1, "USD")).toBe("SELL 0.01 · −1.00 USD");
    expect(pendingTagText("sell_limit", "sell", 0.01)).toBe("Sell limit 0.01");
    expect(levelTagText("SL", -20, "GBP")).toBe("SL −20.00 GBP");
    expect(levelTagText("TP1", null, "GBP")).toBe("TP1");
  });
});

describe("moneyAtLevel", () => {
  it("works from tick size and value", () => {
    // Gold: tick 0.01 worth 1.00 per lot; 0.02 lots, 10.00 move = 20.00
    expect(moneyAtLevel("buy", 2000, 2010, 0.02, 0.01, 1)).toBeCloseTo(20);
    expect(moneyAtLevel("buy", 2000, 1995, 0.02, 0.01, 1)).toBeCloseTo(-10);
    expect(moneyAtLevel("sell", 2000, 1990, 0.01, 0.01, 1)).toBeCloseTo(10);
  });

  it("is null without the broker's terms", () => {
    expect(moneyAtLevel("buy", 2000, 2010, 0.02, undefined, 1)).toBeNull();
    expect(moneyAtLevel("buy", 2000, 2010, 0.02, 0.01, 0)).toBeNull();
    expect(moneyAtLevel("buy", 0, 2010, 0.02, 0.01, 1)).toBeNull();
  });
});

describe("targetLabels", () => {
  it("numbers partial targets nearest first", () => {
    const m = targetLabels([
      { ticket: 1, isPending: false, side: "buy", entry: 100, tp: 110 },
      { ticket: 2, isPending: false, side: "buy", entry: 100, tp: 105 },
      { ticket: 3, isPending: false, side: "buy", entry: 100, tp: 120 },
      { ticket: 4, isPending: false, side: "sell", entry: 100, tp: 90 },
      { ticket: 5, isPending: true, side: "buy", entry: 95, tp: 130 },
      { ticket: 6, isPending: false, side: "buy", entry: 100, tp: 0 },
    ]);
    expect(m.get(2)).toBe("TP1");
    expect(m.get(1)).toBe("TP2");
    expect(m.get(3)).toBe("TP3");
    expect(m.get(4)).toBe("TP");
    expect(m.get(5)).toBe("TP");
    expect(m.has(6)).toBe(false);
  });

  it("numbers sell targets downward", () => {
    const m = targetLabels([
      { ticket: 1, isPending: false, side: "sell", entry: 100, tp: 80 },
      { ticket: 2, isPending: false, side: "sell", entry: 100, tp: 90 },
    ]);
    expect(m.get(2)).toBe("TP1");
    expect(m.get(1)).toBe("TP2");
  });
});

describe("stackTags", () => {
  it("leaves tags apart alone", () => {
    expect(stackTags([{ y: 50, h: 16 }, { y: 100, h: 16 }], 300)).toEqual([50, 100]);
  });

  it("pushes close tags apart, keeping input order", () => {
    const out = stackTags([{ y: 105, h: 16 }, { y: 100, h: 16 }, { y: 102, h: 16 }], 300, 2);
    const sorted = [...out].sort((a, b) => a - b);
    for (let i = 1; i < sorted.length; i++) expect(sorted[i]! - sorted[i - 1]!).toBeGreaterThanOrEqual(18);
    expect(out[1]).toBe(100);
  });

  it("keeps tags inside the plot", () => {
    const out = stackTags([{ y: 295, h: 16 }, { y: 298, h: 16 }, { y: 2, h: 16 }], 300, 2);
    for (const y of out) {
      expect(y - 8).toBeGreaterThanOrEqual(0);
      expect(y + 8).toBeLessThanOrEqual(300);
    }
    expect(Math.abs(out[0]! - out[1]!)).toBeGreaterThanOrEqual(18);
  });
});
