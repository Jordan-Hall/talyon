/** The tables a script puts in a corner of the chart (`table.new` in Pine; `TableOutput` in crates/talyon-pine). */

export interface PineTable { position: string; cells: { row: number; col: number; text: string; bg_color?: string | null }[] }
export interface ScriptTableCell { text: string; ground: string | null; ink: string | null }
export interface ScriptTable { across: "left" | "center" | "right"; down: "top" | "middle" | "bottom"; rows: ScriptTableCell[][] }

const MOST_ROWS = 40, MOST_COLUMNS = 12, MOST_LETTERS = 60;

/** Black or white, whichever reads on this ground; null leaves the chart's own. */
function inkOn(ground: string | null): string | null {
  const m = ground && /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})?$/i.exec(ground);
  // Mostly see-through: the chart behind it decides, not this colour.
  if (!m || (m[4] && parseInt(m[4], 16) < 128)) return null;
  const [r, g, b] = [m[1]!, m[2]!, m[3]!].map((h) => parseInt(h, 16)) as [number, number, number];
  return r * 0.299 + g * 0.587 + b * 0.114 > 140 ? "#000000" : "#ffffff";
}

/** What to draw, or null for a table with no words in it. */
export function readTable(t: PineTable): ScriptTable | null {
  const cells = (Array.isArray(t.cells) ? t.cells : []).filter((c) =>
    Number.isInteger(c.row) && Number.isInteger(c.col) && c.row >= 0 && c.row < MOST_ROWS && c.col >= 0 && c.col < MOST_COLUMNS);
  if (!cells.some((c) => String(c.text ?? "").trim())) return null;
  const width = Math.max(...cells.map((c) => c.col)) + 1;
  const rows = Array.from({ length: Math.max(...cells.map((c) => c.row)) + 1 }, () =>
    Array.from({ length: width }, (): ScriptTableCell => ({ text: "", ground: null, ink: null })));
  for (const c of cells) {
    const text = String(c.text ?? "").trim(), ground = c.bg_color || null;
    rows[c.row]![c.col] = { text: text.length > MOST_LETTERS ? `${text.slice(0, MOST_LETTERS - 1)}…` : text, ground, ink: inkOn(ground) };
  }
  const at = String(t.position ?? "").toLowerCase();
  return {
    across: at.includes("left") ? "left" : at.includes("center") ? "center" : "right",
    down: at.includes("bottom") ? "bottom" : at.includes("middle") ? "middle" : "top",
    rows,
  };
}
