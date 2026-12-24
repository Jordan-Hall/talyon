import { expect, it } from "vitest";

import { KINDS, PACKS, canAddStep, draft, draftFrom, nextStep, problemWith, ruleFrom, sameRule, withKind, words, type RuleJson } from "./rule-draft";

const value = (k: (typeof KINDS)[number]) => (k.unit ? String(k.key === "with_trend" ? 4 : (k.quick?.[0] ?? 1)) : "");

it("writes every kind so that opening it again changes nothing", () => {
  for (const k of KINDS) {
    const d = draft(k.key, { value: value(k), ...(k.key === "outside_hours" ? { days: [1, 2] } : {}) });
    expect(problemWith(d), k.key).toBeNull();
    const rule = { ...ruleFrom(d), id: "r1", free_until_ms: 5 };
    const again = draftFrom(rule);
    expect(again, k.key).not.toBeNull();
    expect(ruleFrom(again!), k.key).toEqual(rule);
  }
});

it("has packs that can be saved as they are", () => {
  for (const p of PACKS) for (const d of p.rules) {
    expect(problemWith(d), `${p.name}: ${d.kind}`).toBeNull();
    expect(words(d).join(" ")).not.toContain("…");
  }
});

it("sends a loss as a result below zero, and its later steps deeper", () => {
  const ladder = PACKS.find((p) => p.name === "Daily drawdown ladder")!.rules[0]!;
  const rule = ruleFrom(ladder);
  expect(rule).toMatchObject({
    limit: { metric: "day_pnl_pct", value: -2 }, action: { pause_minutes: 60 },
    then: [{ after: { metric: "day_pnl_pct", op: "min", value: -3 }, action: "stop_for_day" }],
  });
  expect(problemWith({ ...ladder, steps: [{ ...ladder.steps[0]!, value: "2" }] })).toMatch(/more than 2%/);
});

it("says what is missing in words", () => {
  expect(problemWith(draft("risk_pct"))).toBe("Type a number above 0.");
  expect(problemWith(draft("risk_pct", { value: "99" }))).toBe("Type a number up to 20.");
  expect(problemWith(draft("outside_hours"))).toMatch(/Pick the days/);
  expect(problemWith(draft("risk_pct", { value: "1", from: "08:00" }))).toMatch(/both a from and a to/);
  expect(problemWith(draft("loss_streak", { value: "2", does: "pause_minutes", minutes: "0" }))).toMatch(/A pause is/);
});

it("takes a decimal comma, and markets typed any way", () => {
  const rule = ruleFrom(draft("risk_pct", { value: "0,5", markets: "xauusd, btcusd" }));
  expect(rule).toMatchObject({ limit: { value: 0.5 }, when: { symbols: ["XAUUSD", "BTCUSD"] } });
});

it("knows a rule it already has, and one that only looks like it", () => {
  const one = ruleFrom(draft("risk_pct", { value: "1" }));
  expect(sameRule({ ...one, id: "r1", created_ms: 5 }, one)).toBe(true);
  expect(sameRule(one, ruleFrom(draft("risk_pct", { value: "1", markets: "XAUUSD" })))).toBe(false);
  expect(sameRule(one, ruleFrom(draft("risk_pct", { value: "2" })))).toBe(false);
});

it("offers a later step only where one can follow", () => {
  const d = draft("loss_streak", { value: "2" });
  expect(canAddStep(d)).toBe(true);
  const two = { ...d, steps: [nextStep(d)] };
  expect(problemWith(two)).toBeNull();
  expect(canAddStep({ ...d, does: "stop_for_day", steps: [{ on: "at_once", value: "", does: "close_trades", minutes: "30", sameDay: false }] })).toBe(false);
});

it("keeps what still fits when it watches something else", () => {
  const d = withKind(draft("loss_streak", { value: "2", markets: "XAUUSD", who: "own", steps: [{ on: "losses", value: "1", does: "stop_for_day", minutes: "30", sameDay: true }] }), "risk_pct");
  expect(d).toMatchObject({ kind: "risk_pct", value: "", markets: "XAUUSD", who: "own", steps: [] });
});

it("leaves alone a rule it cannot show in full", () => {
  const rule: RuleJson = ruleFrom(draft("risk_pct", { value: "1" }));
  expect(draftFrom({ ...rule, limit: { metric: "something_new", op: "max", value: 1, window: "day" } })).toBeNull();
  expect(draftFrom({ ...rule, action: "something_new" })).toBeNull();
  expect(draftFrom({ ...rule, when: { ...(rule.when as RuleJson), hours: { from_min: 0, to_min: 60, zone: "tokyo" } } })).toBeNull();
});
