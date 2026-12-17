import { describe, expect, it } from "vitest";
import { evalFormulaBars, formulaSymbols, isFormulaExpression, parseFormula } from "./formula";
import type { CandleBar } from "./chart-math";

const mkBar = (time: number, p: number): CandleBar => ({
  time,
  open: p,
  high: p + 1,
  low: p - 1,
  close: p,
  volume: 10,
});

describe("formula charts", () => {
  it("recognizes multi-symbol formulas without confusing broker suffixes like XAUUSD+", () => {
    expect(isFormulaExpression("XAUUSD/EURUSD")).toBe(true);
    expect(isFormulaExpression("(US30 + NAS100) / 2")).toBe(true);
    expect(isFormulaExpression("1 / USDJPY")).toBe(true);
    expect(isFormulaExpression("XAUUSD")).toBe(false);
    expect(isFormulaExpression("XAUUSD+")).toBe(false);
    expect(isFormulaExpression("123 + 456")).toBe(false);
  });

  it("evaluates ratio and spread expressions across aligned bar timestamps", () => {
    const series = {
      SPY: [mkBar(100, 500), mkBar(200, 510), mkBar(300, 520)],
      GLD: [mkBar(100, 250), mkBar(200, 255)],
    };
    const ratioExpr = parseFormula("SPY / GLD");
    expect(formulaSymbols(ratioExpr)).toEqual(["SPY", "GLD"]);
    const ratio = evalFormulaBars(ratioExpr, series);
    expect(ratio).toHaveLength(2);
    expect(ratio[0]!.close).toBeCloseTo(2, 9);
    expect(ratio[1]!.close).toBeCloseTo(2, 9);
    expect(ratio[0]!.volume).toBe(20);

    const spreadExpr = parseFormula("(SPY - 2 * GLD) + 10");
    const spread = evalFormulaBars(spreadExpr, series);
    expect(spread[0]!.close).toBeCloseTo(10, 9);
  });
});
