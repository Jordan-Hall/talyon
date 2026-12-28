import { describe, expect, it } from "vitest";

import { addLine, brokerLots, draftMoney, draftProblem, kindAt, moveLine, newDraft, orderCommand, orderWords, type OrderTerms } from "./chartOrder";

const q = { bid: 2700, ask: 2700.4 };
const t: OrderTerms = { digits: 2, tickSize: 0.01, tickValue: 1, volumeMin: 0.01, volumeStep: 0.01, volumeMax: 50 };
const draft = (side: "buy" | "sell", price: number | null) => addLine(addLine(newDraft("XAUUSD", side, price, q, 0.1, 2), "sl", q, 40, 2), "tp", q, 40, 2);
const bare = (side: "buy" | "sell", price: number | null) => newDraft("XAUUSD", side, price, q, 0.1, 2);

describe("an order drawn on the chart", () => {
  it("is a limit or a stop by which side of the price it is on", () => {
    expect([draft("buy", 2690).kind, draft("buy", 2710).kind]).toEqual(["limit", "stop"]);
    expect([draft("sell", 2710).kind, kindAt("sell", 2690, q)]).toEqual(["limit", "stop"]);
    expect(orderWords(draft("buy", null))).toBe("Buy now");
    expect(orderWords(draft("sell", 2710))).toBe("Sell limit");
  });

  it("has no stop or target until one is asked for", () => {
    for (const price of [null, 2690]) {
      expect(bare("buy", price)).toMatchObject({ sl: 0, tp: 0 });
      expect(draftProblem(bare("buy", price), q, t)).toBeNull();
      expect(orderCommand(bare("buy", price))).toMatchObject({ sl: 0, tp: 0 });
    }
    expect(moveLine(bare("buy", 2690), "entry", 2680, 2, q)).toMatchObject({ sl: 0, tp: 0 });
    expect(draftMoney(bare("buy", 2690), "sl", q, t)).toBeNull();
  });

  it("needs a stop when the trader's own rule says so", () => {
    expect(draftProblem(bare("buy", null), q, t, "Every trade carries a stop")).toBe("Your rule: Every trade carries a stop. Add a stop.");
    expect(draftProblem(draft("buy", null), q, t, "Every trade carries a stop")).toBeNull();
  });

  it("adds a stop and target on the right sides", () => {
    for (const side of ["buy", "sell"] as const) for (const at of [null, 2690]) expect(draftProblem(draft(side, at), q, t)).toBeNull();
    expect(draft("sell", 2710)).toMatchObject({ sl: 2714, tp: 2702 });
  });

  it("moves the stop and target with the entry, and each alone", () => {
    const d = moveLine(draft("buy", 2690), "entry", 2680.123, 2, q);
    expect(d).toMatchObject({ entry: 2680.12, sl: 2676.12, tp: 2688.12 });
    expect(moveLine(d, "sl", 2670, 2, q)).toMatchObject({ entry: 2680.12, sl: 2670, tp: 2688.12 });
  });

  it("says what is wrong rather than sending it", () => {
    const d = draft("buy", 2690);
    expect(draftProblem({ ...d, sl: 2695 }, q, t)).toBe("The stop must be below the entry.");
    expect(draftProblem({ ...draft("sell", 2710), tp: 2720 }, q, t)).toBe("The target must be below the entry.");
    expect(draftProblem({ ...d, sl: NaN }, q, t)).toBe("Enter the stop, or remove it.");
    expect(draftProblem({ ...d, tp: NaN }, q, t)).toBe("Enter the target, or remove it.");
    expect(draftProblem({ ...d, entry: NaN }, q, t)).toBe("Enter the price.");
    const size = (lots: number) => draftProblem({ ...d, lots }, q, t);
    expect([59990.29, 51, 0.005, 0.015, 0, NaN].map(size)).toEqual([
      "The most you can enter is 50 lots.", "The most you can enter is 50 lots.", "The least you can enter is 0.01 lots.",
      "The size must go up in steps of 0.01 lots.", "Enter a size in lots.", "Enter a size in lots."]);
    expect([0.01, 0.07, 0.1, 0.29, 50].map(size)).toEqual([null, null, null, null, null]);
    expect(draftProblem(draft("buy", null), { bid: 0, ask: 0 }, t)).toBe("Waiting for a live price.");
  });

  it("never turns a limit into a stop because the price moved", () => {
    const d = draft("buy", 2690);
    const fallen = { bid: 2685, ask: 2685.4 };
    expect(draftProblem(d, fallen, t)).toMatch(/passed your entry/);
    expect(orderCommand(d)).toMatchObject({ kind: "buy_limit" });
    expect(moveLine(d, "entry", 2688, 2, fallen).kind).toBe("stop");
  });

  it("sends what is on the lines", () => {
    expect(orderCommand(draft("buy", 2690))).toEqual({ type: "pending", kind: "buy_limit", symbol: "XAUUSD", price: 2690, volume: 0.1, sl: 2686, tp: 2698, comment: "chart" });
    expect(orderCommand(draft("sell", null))).toMatchObject({ type: "market", side: "sell", volume: 0.1, sl: 2704, tp: 2692 });
  });

  it("works out money from the broker's terms, or not at all", () => {
    expect(draftMoney(draft("buy", 2690), "sl", q, t)).toBeCloseTo(-40);
    expect(draftMoney(draft("buy", 2690), "sl", q, { ...t, tickValue: 0 })).toBeNull();
    expect([brokerLots(0.014, t), brokerLots(0, t), brokerLots(99, t), brokerLots(0.3, { ...t, volumeStep: 0.1, volumeMin: 0.1 })]).toEqual([0.01, 0.01, 50, 0.3]);
  });
});
