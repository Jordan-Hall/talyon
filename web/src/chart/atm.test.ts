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
    expect(plan).not.toBeNull();
    expect(plan!.totalVolume).toBeCloseTo(0.1, 4);
    expect(plan!.legs).toHaveLength(2);
    expect(plan!.legs[0]!.volume).toBeCloseTo(0.05, 4);
    expect(plan!.legs[0]!.tpPrice).toBeCloseTo(3665, 2);
    expect(plan!.legs[1]!.volume).toBeCloseTo(0.05, 4);
    expect(plan!.legs[1]!.tpPrice).toBeCloseTo(3680, 2);
    expect(plan!.blendedRr).toBeCloseTo(2.25, 2);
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
