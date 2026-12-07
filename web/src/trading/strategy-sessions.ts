// "Split by session" (B2) and "Try a range of settings" (B7) on the web: the
// pure parts, kept apart from the screens so they can be tested.
import type { Json } from "../api/trading";

type Doc = { [key: string]: Json };
function str(value: Json | undefined) { return typeof value === "string" ? value : ""; }
function num(value: Json | undefined) { return typeof value === "number" && Number.isFinite(value) ? value : 0; }
function obj(value: Json | undefined): Doc {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value : {};
}

/** The original's id for a session copy; "" for anything else. */
export function splitFrom(strategy: Doc): string { return str(strategy.split_from); }

/** Whether any strategy in [list] is a session copy of [strategy]. */
export function hasCopies(strategy: Doc, list: readonly Doc[]): boolean {
  const id = str(strategy.id);
  return id !== "" && list.some((s) => splitFrom(s) === id);
}

/** One row of the strategy list: where it sits in settings.strategies, and whether it is indented under its original. */
export type ListedStrategy = { index: number; copy: boolean };

/**
 * The order the strategy list shows: each strategy in its saved order, with its
 * session copies straight after it, indented. A copy whose original is gone
 * stands on its own. Indexes point into [list], which is never reordered.
 */
export function strategyOrder(list: readonly Doc[]): ListedStrategy[] {
  const ids = new Set(list.map((s) => str(s.id)).filter((id) => id !== ""));
  const out: ListedStrategy[] = [];
  list.forEach((s, index) => {
    const from = splitFrom(s);
    if (from !== "" && ids.has(from) && from !== str(s.id)) return;
    out.push({ index, copy: false });
    const id = str(s.id);
    if (id === "") return;
    list.forEach((c, j) => { if (j !== index && splitFrom(c) === id) out.push({ index: j, copy: true }); });
  });
  return out;
}

/** The strategies a "Save strategies" sends: the live settings with the form's strategies and markets, every other field (tick_store, record_ticks…) kept. */
export function strategiesPayload(live: Doc, local: Doc): Doc {
  return { ...live, strategies: local.strategies ?? live.strategies ?? [], symbols: local.symbols ?? live.symbols ?? [] };
}

/** Adds the copies a split returned to the form's list (a copy already there is replaced, not doubled). */
export function withCopies(list: readonly Doc[], copies: readonly Doc[]): Doc[] {
  const fresh = new Map(copies.map((c) => [str(c.id), c]));
  const kept = list.filter((s) => !fresh.has(str(s.id)));
  return [...kept, ...copies];
}

// ---- Try a range of settings ----------------------------------------------------

/** A setting the grid can vary, as POST /strategies/sweep/choices returns it. */
export type SweepChoice = { key: string; label: string; values: number[] };
/** The engine accepts at most this many values on each side. */
export const MAX_SWEEP_VALUES = 6;

export function sweepChoices(value: Json): SweepChoice[] {
  return (Array.isArray(value) ? value : []).map(obj)
    .map((c) => ({ key: str(c.key), label: str(c.label) || str(c.key), values: (Array.isArray(c.values) ? c.values : []).filter((v): v is number => typeof v === "number").slice(0, MAX_SWEEP_VALUES) }))
    .filter((c) => c.key !== "" && c.values.length > 0);
}

/** The body of POST /strategies/sweep. */
export function sweepBody(strategy: Doc, symbol: string, x: SweepChoice, y: SweepChoice, money: Doc): Doc {
  return { ...money, strategy, symbol, bars: 1500, x: { key: x.key, values: x.values.slice(0, MAX_SWEEP_VALUES) }, y: { key: y.key, values: y.values.slice(0, MAX_SWEEP_VALUES) } };
}

/** The cell at [row] (y, going down) and [col] (x, going across): cells are row by row. */
export function sweepCell(grid: Doc, row: number, col: number): Doc | null {
  const across = Array.isArray(obj(grid.x).values) ? (obj(grid.x).values as Json[]).length : 0;
  const cells = Array.isArray(grid.cells) ? grid.cells : [];
  if (row < 0 || col < 0 || col >= across) return null;
  const cell = cells[row * across + col];
  return cell === undefined ? null : obj(cell);
}

/** Total R in a grid cell's words: "▲ +4.2", "▼ −1.0", or "—" when the pair could not be tried. */
export function sweepCellText(cell: Doc | null): string {
  if (cell === null || str(cell.invalid) !== "" || cell.invalid === true) return "—";
  const v = num(cell.total_r);
  if (v >= 0.05) return `▲ +${v.toFixed(1)}`;
  if (v <= -0.05) return `▼ −${Math.abs(v).toFixed(1)}`;
  return "0.0";
}
