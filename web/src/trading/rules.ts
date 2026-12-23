// The trader's own rules that shape a new order. The hub checks every rule when
// the order is sent; this only lets the chart ask for a stop before that.

export interface StopRule {
  /** The rule in the hub's own words: "Every trade carries a stop". */
  text: string;
  symbols: string[];
}

const obj = (v: unknown): Record<string, unknown> => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {});

/** The rules in `/rulebook` that say trades placed by hand must have a stop. */
export function stopRules(book: unknown): StopRule[] {
  const rules = obj(book).rules;
  if (!Array.isArray(rules)) return [];
  return rules.flatMap((entry) => {
    const { rule, text } = obj(entry);
    const { when, limit } = obj(rule);
    const w = obj(when);
    const l = obj(limit);
    if (w.event !== "entry" || w.who === "auto" || l.metric !== "has_stop" || l.value !== 0) return [];
    return [{
      text: typeof text === "string" && text ? text : "Every trade carries a stop",
      symbols: Array.isArray(w.symbols) ? w.symbols.filter((s): s is string => typeof s === "string") : [],
    }];
  });
}

/** The rule that asks for a stop on this market, or null. Markets match by their start, as in the hub. */
export function stopRuleFor(rules: readonly StopRule[], symbol: string): string | null {
  const name = symbol.toUpperCase();
  return rules.find((r) => r.symbols.length === 0 || r.symbols.some((s) => name.startsWith(s.toUpperCase())))?.text ?? null;
}
