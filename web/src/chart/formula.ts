/**
 * Multi-symbol Formula / Ratio / Spread chart parser & evaluator.
 *
 * Parity with `crates/talyon-studies/src/formula.rs`:
 * supports expressions like `XAUUSD/EURUSD`, `BTCUSD-ETHUSD`, `(US30+NAS100)/2`,
 * and `100*XAGUSD/XAUUSD` aligned by bar timestamp.
 */

import type { CandleBar } from "./chart-math";

export type BinaryOp = "+" | "-" | "*" | "/";

export type FormulaExpr =
  | { kind: "number"; value: number }
  | { kind: "symbol"; name: string }
  | { kind: "neg"; expr: FormulaExpr }
  | { kind: "binary"; op: BinaryOp; lhs: FormulaExpr; rhs: FormulaExpr };

type Tok =
  | { kind: "num"; value: number }
  | { kind: "sym"; name: string }
  | { kind: "op"; op: BinaryOp }
  | { kind: "lparen" }
  | { kind: "rparen" };

function tokenize(input: string): Tok[] {
  const toks: Tok[] = [];
  let i = 0;
  while (i < input.length) {
    const c = input[i]!;
    if (/\s/.test(c)) {
      i++;
      continue;
    }
    if (c === "+" || c === "-" || c === "*" || c === "/") {
      toks.push({ kind: "op", op: c });
      i++;
      continue;
    }
    if (c === "(") {
      toks.push({ kind: "lparen" });
      i++;
      continue;
    }
    if (c === ")") {
      toks.push({ kind: "rparen" });
      i++;
      continue;
    }
    if ((c >= "0" && c <= "9") || c === ".") {
      const start = i;
      while (i < input.length && ((input[i]! >= "0" && input[i]! <= "9") || input[i] === ".")) {
        i++;
      }
      const n = Number(input.slice(start, i));
      if (!Number.isFinite(n)) throw new Error(`Invalid number '${input.slice(start, i)}'`);
      toks.push({ kind: "num", value: n });
      continue;
    }
    if ((c >= "A" && c <= "Z") || (c >= "a" && c <= "z") || c === "_") {
      const start = i;
      while (i < input.length && /[A-Za-z0-9_.:]/.test(input[i]!)) {
        i++;
      }
      toks.push({ kind: "sym", name: input.slice(start, i).toUpperCase() });
      continue;
    }
    throw new Error(`Unexpected character '${c}' in formula`);
  }
  return toks;
}

class Parser {
  private pos = 0;
  constructor(private readonly toks: Tok[]) {}

  private peek(): Tok | undefined {
    return this.toks[this.pos];
  }

  parseExpr(): FormulaExpr {
    let lhs = this.parseTerm();
    while (true) {
      const t = this.peek();
      if (t?.kind === "op" && (t.op === "+" || t.op === "-")) {
        this.pos++;
        const rhs = this.parseTerm();
        lhs = { kind: "binary", op: t.op, lhs, rhs };
      } else {
        break;
      }
    }
    return lhs;
  }

  private parseTerm(): FormulaExpr {
    let lhs = this.parseUnary();
    while (true) {
      const t = this.peek();
      if (t?.kind === "op" && (t.op === "*" || t.op === "/")) {
        this.pos++;
        const rhs = this.parseUnary();
        lhs = { kind: "binary", op: t.op, lhs, rhs };
      } else {
        break;
      }
    }
    return lhs;
  }

  private parseUnary(): FormulaExpr {
    const t = this.peek();
    if (t?.kind === "op" && t.op === "-") {
      this.pos++;
      return { kind: "neg", expr: this.parseUnary() };
    }
    if (t?.kind === "op" && t.op === "+") {
      this.pos++;
      return this.parseUnary();
    }
    return this.parsePrimary();
  }

  private parsePrimary(): FormulaExpr {
    const t = this.peek();
    if (!t) throw new Error("Unexpected end of formula");
    if (t.kind === "num") {
      this.pos++;
      return { kind: "number", value: t.value };
    }
    if (t.kind === "sym") {
      this.pos++;
      return { kind: "symbol", name: t.name };
    }
    if (t.kind === "lparen") {
      this.pos++;
      const expr = this.parseExpr();
      if (this.peek()?.kind !== "rparen") throw new Error("Missing closing ')'");
      this.pos++;
      return expr;
    }
    throw new Error("Unexpected token in formula");
  }

  get done(): boolean {
    return this.pos >= this.toks.length;
  }
}

export function parseFormula(input: string): FormulaExpr {
  const toks = tokenize(input);
  if (toks.length === 0) throw new Error("Empty formula");
  const parser = new Parser(toks);
  const expr = parser.parseExpr();
  if (!parser.done) throw new Error("Unexpected trailing tokens in formula");
  return expr;
}

export function formulaSymbols(expr: FormulaExpr): string[] {
  const out: string[] = [];
  const walk = (node: FormulaExpr) => {
    if (node.kind === "symbol") {
      if (!out.includes(node.name)) out.push(node.name);
    } else if (node.kind === "neg") {
      walk(node.expr);
    } else if (node.kind === "binary") {
      walk(node.lhs);
      walk(node.rhs);
    }
  };
  walk(expr);
  return out;
}

/**
 * True if `input` is a valid multi-symbol / arithmetic formula rather than a plain broker symbol
 * (note: trailing broker suffixes like `XAUUSD+` are NOT formulas!).
 */
export function isFormulaExpression(input: string): boolean {
  const trimmed = input.trim();
  if (!/[+\-*/()]/.test(trimmed)) return false;
  // Single broker suffix like "XAUUSD+" is a plain symbol, not a formula.
  if (/^[A-Za-z0-9_.:]+[+]$/.test(trimmed)) return false;
  try {
    const expr = parseFormula(trimmed);
    return expr.kind !== "symbol" && formulaSymbols(expr).length > 0;
  } catch {
    return false;
  }
}

export function evalFormulaScalar(expr: FormulaExpr, values: Record<string, number>): number | null {
  switch (expr.kind) {
    case "number":
      return expr.value;
    case "symbol": {
      const v = values[expr.name];
      return typeof v === "number" && Number.isFinite(v) ? v : null;
    }
    case "neg": {
      const v = evalFormulaScalar(expr.expr, values);
      return v === null ? null : -v;
    }
    case "binary": {
      const a = evalFormulaScalar(expr.lhs, values);
      const b = evalFormulaScalar(expr.rhs, values);
      if (a === null || b === null) return null;
      let r: number;
      if (expr.op === "+") r = a + b;
      else if (expr.op === "-") r = a - b;
      else if (expr.op === "*") r = a * b;
      else {
        if (Math.abs(b) < 1e-12) return null;
        r = a / b;
      }
      return Number.isFinite(r) ? r : null;
    }
  }
}

/**
 * Evaluate a parsed formula across timestamp-aligned OHLCV series.
 * Only timestamps present in every referenced symbol are emitted.
 */
export function evalFormulaBars(
  expr: FormulaExpr,
  series: Record<string, readonly CandleBar[]>,
): CandleBar[] {
  const syms = formulaSymbols(expr);
  if (syms.length === 0) return [];

  const maps = syms.map((s) => {
    const map = new Map<number, CandleBar>();
    for (const b of series[s] ?? []) map.set(b.time, b);
    return { sym: s, map };
  });

  const primary = maps[0]!;
  const times = [...primary.map.keys()].sort((a, b) => a - b);
  const out: CandleBar[] = [];

  for (const ts of times) {
    if (!maps.every((m) => m.map.has(ts))) continue;
    const opens: Record<string, number> = {};
    const highs: Record<string, number> = {};
    const lows: Record<string, number> = {};
    const closes: Record<string, number> = {};
    let volume = 0;

    for (const { sym, map } of maps) {
      const b = map.get(ts)!;
      opens[sym] = b.open;
      highs[sym] = b.high;
      lows[sym] = b.low;
      closes[sym] = b.close;
      volume += b.volume ?? 0;
    }

    const o = evalFormulaScalar(expr, opens);
    const hRaw = evalFormulaScalar(expr, highs);
    const lRaw = evalFormulaScalar(expr, lows);
    const c = evalFormulaScalar(expr, closes);
    if (o === null || hRaw === null || lRaw === null || c === null) continue;

    out.push({
      time: ts,
      open: o,
      high: Math.max(o, c, hRaw, lRaw),
      low: Math.min(o, c, hRaw, lRaw),
      close: c,
      volume,
    });
  }

  return out;
}
