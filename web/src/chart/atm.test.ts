import { describe, expect, it } from "vitest";
import { DEFAULT_ATM_TEMPLATES, parseAtmTemplates, planAtmOrder } from "./atm";

const GOLD_TERMS = {
  digits: 2,
  point: 0.01,
  tickSize: 0.01,
  tickValue: 1.0,
  volumeMin: 0.01,
  volumeStep: 0.01,
  volumeMax: 50,
};

describe("cross-platform ATM Strategy templates", () => {
  it("ships the 3 approved default presets and computes exact multi-target scale-out legs", () => {
    expect(DEFAULT_ATM_TEMPLATES).toHaveLength(3);
    const intraday = DEFAULT_ATM_TEMPLATES[1]!;
    const plan = planAtmOrder(intraday, "buy", 3650, 3640, 10_000, GOLD_TERMS);
    if (plan === null || typeof plan === "string") throw new Error("no plan");
    expect(plan.totalVolume).toBeCloseTo(0.1, 4);
    expect(plan.legs).toHaveLength(2);
    expect(plan.legs[0]!.volume).toBeCloseTo(0.05, 4);
    expect(plan.legs[0]!.tpPrice).toBeCloseTo(3665, 2);
    expect(plan.legs[1]!.volume).toBeCloseTo(0.05, 4);
    expect(plan.legs[1]!.tpPrice).toBeCloseTo(3680, 2);
    expect(plan.blendedRr).toBeCloseTo(2.25, 2);
  });

  it("refuses a size the broker does not take, and never moves it into the range", () => {
    const lots = (sizingValue: number) => planAtmOrder({ ...DEFAULT_ATM_TEMPLATES[0]!, sizingMode: "fixed_lots", sizingValue }, "buy", 3650, 3640, 10_000, GOLD_TERMS);
    expect(lots(59990.29)).toBe("The most you can enter is 50 lots.");
    expect(lots(0.015)).toBe("The size must go up in steps of 0.01 lots.");
    const cash = (sizingValue: number) => planAtmOrder({ ...DEFAULT_ATM_TEMPLATES[0]!, sizingMode: "fixed_cash", sizingValue }, "buy", 3650, 3640, 10_000, GOLD_TERMS);
    expect(cash(100_000)).toBe("That risk works out at 100 lots. The most you can enter is 50 lots.");
    // One smallest order would lose 10 here.
    expect(cash(9)).toBe("That risk is too small for the smallest size, 0.01 lots.");
  });

  it("falls back to defaults on empty cloud payload and preserves valid custom templates", () => {
    expect(parseAtmTemplates(undefined)).toEqual(DEFAULT_ATM_TEMPLATES);
    const custom = parseAtmTemplates([
      {
        id: "atm-custom",
        name: "My 0.75% Gold",
        sizingMode: "risk_pct",
        sizingValue: 0.75,
        breakevenTriggerR: 1.2,
        legs: [{ label: "TP1", sharePct: 100, rrMultiple: 2.5 }],
      },
    ]);
    expect(custom).toHaveLength(1);
    expect(custom[0]!.name).toBe("My 0.75% Gold");
    expect(custom[0]!.breakevenTriggerR).toBe(1.2);
  });
});
