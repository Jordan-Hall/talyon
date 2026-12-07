import { describe, expect, it } from "vitest";
import { jsonObjectDecoder } from "../api/trading";
import { hasCopies, strategiesPayload, strategyOrder, sweepBody, sweepCell, sweepCellText, sweepChoices, withCopies } from "./strategy-sessions";

const gold = { id: "g", name: "Gold" };
const asia = { id: "g-asia", name: "Gold · Asia", split_from: "g" };
const london = { id: "g-london", name: "Gold · London", split_from: "g" };
const btc = { id: "b", name: "Bitcoin", split_from: "" };
const orphan = { id: "x-asia", name: "Gone · Asia", split_from: "x" };

describe("session copies", () => {
  it("keeps split_from and unknown fields through the settings decoder and a save", () => {
    const live = jsonObjectDecoder(JSON.parse(JSON.stringify({
      strategies: [gold, { ...london, future_field: { a: 1 } }], symbols: ["XAUUSD"], tick_store: "D:/ticks", record_ticks: true,
    })), "$");
    const form = { ...live, strategies: [{ ...gold, risk_pct: 0.5 }, { ...london, future_field: { a: 1 } }] };
    const sent = strategiesPayload(live, form);
    expect(sent.tick_store).toBe("D:/ticks");
    expect(sent.record_ticks).toBe(true);
    expect(sent.strategies).toEqual([{ ...gold, risk_pct: 0.5 }, { ...london, future_field: { a: 1 } }]);
  });

  it("lists each copy indented under its original, keeping the saved indexes", () => {
    expect(strategyOrder([london, gold, btc, asia, orphan])).toEqual([
      { index: 1, copy: false }, { index: 0, copy: true }, { index: 3, copy: true },
      { index: 2, copy: false },
      { index: 4, copy: false },
    ]);
    expect(strategyOrder([])).toEqual([]);
  });

  it("knows which strategies have copies", () => {
    expect(hasCopies(gold, [gold, asia])).toBe(true);
    expect(hasCopies(btc, [gold, asia, btc])).toBe(false);
    expect(hasCopies(asia, [gold, asia])).toBe(false);
  });

  it("adds a split's copies once", () => {
    expect(withCopies([gold, asia], [{ ...asia, name: "new" }, london]).map((s) => s.name)).toEqual(["Gold", "new", "Gold · London"]);
  });
});

describe("try a range of settings", () => {
  const grid = {
    x: { key: "stop_atr", values: [1, 2, 3] },
    y: { key: "target_r", values: [1, 2] },
    cells: [
      { x: 1, y: 1, total_r: 1 }, { x: 2, y: 1, total_r: 2 }, { x: 3, y: 1, total_r: 3 },
      { x: 1, y: 2, total_r: -4 }, { x: 2, y: 2, total_r: 0, invalid: "The target is inside the stop." }, { x: 3, y: 2, total_r: 6 },
    ],
  };

  it("finds a cell row by row: y going down, x going across", () => {
    expect(sweepCell(grid, 0, 2)?.total_r).toBe(3);
    expect(sweepCell(grid, 1, 0)?.total_r).toBe(-4);
    expect(sweepCell(grid, 1, 2)).toEqual({ x: 3, y: 2, total_r: 6 });
    expect(sweepCell(grid, 0, 3)).toBeNull();
    expect(sweepCell(grid, 2, 0)).toBeNull();
  });

  it("shows total R with a sign, and a dash where a pair could not be tried", () => {
    expect(sweepCellText(sweepCell(grid, 1, 2))).toBe("▲ +6.0");
    expect(sweepCellText(sweepCell(grid, 1, 0))).toBe("▼ −4.0");
    expect(sweepCellText(sweepCell(grid, 1, 1))).toBe("—");
    expect(sweepCellText(null)).toBe("—");
  });

  it("reads the choices and sends at most six values a side", () => {
    const choices = sweepChoices([{ key: "cooldown", label: "Candles to wait after a trade", values: [0, 1, 2, 3, 4, 5, 6, 7] }, { key: "", values: [1] }, { key: "fast", values: [] }]);
    expect(choices).toEqual([{ key: "cooldown", label: "Candles to wait after a trade", values: [0, 1, 2, 3, 4, 5] }]);
    const body = sweepBody({ id: "g" }, "XAUUSD", choices[0]!, { key: "target_r", label: "Target (R)", values: [1, 2] }, { start_balance: 5000, compounding: false });
    expect(body).toEqual({ start_balance: 5000, compounding: false, strategy: { id: "g" }, symbol: "XAUUSD", bars: 1500,
      x: { key: "cooldown", values: [0, 1, 2, 3, 4, 5] }, y: { key: "target_r", values: [1, 2] } });
  });
});
