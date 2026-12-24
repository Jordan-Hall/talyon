import { describe, expect, it } from "vitest";

import { stopRuleFor, stopRules } from "./rules";

const rule = (metric: string, value: number, when = {}) => ({ text: `${metric} rule`, rule: { when: { event: "entry", who: "all", symbols: [], ...when }, limit: { metric, op: "is", value } } });

describe("the trader's own stop rules", () => {
  it("asks for nothing when no rule was set up", () => {
    expect(stopRuleFor(stopRules({ rules: [] }), "XAUUSD")).toBeNull();
    for (const odd of [null, "x", {}, { rules: 4 }, { rules: [null, {}] }]) expect(stopRules(odd)).toEqual([]);
    expect(stopRules({ rules: [rule("risk_pct", 1), rule("has_stop", 1), rule("has_stop", 0, { who: "auto" }), rule("stop_removed", 0, { event: "stop_change" })] })).toEqual([]);
  });

  it("asks for a stop where the rule covers the market", () => {
    const all = stopRules({ rules: [rule("has_stop", 0, { who: "own" })] });
    expect(stopRuleFor(all, "EURUSD")).toBe("has_stop rule");
    const gold = stopRules({ rules: [rule("has_stop", 0, { symbols: ["xau"] })] });
    expect(stopRuleFor(gold, "XAUUSD+")).toBe("has_stop rule");
    expect(stopRuleFor(gold, "EURUSD")).toBeNull();
  });
});
