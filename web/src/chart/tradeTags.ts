/**
 * Pure parts of the on-chart trade tags: the words on each tag, the money at a
 * level, and keeping tags apart when their lines are close. Nothing here makes
 * up a number: when the broker's terms are missing the money is null and the
 * tag shows only its label.
 */

/** "Buy limit", "Sell stop", "Buy stop limit" from the broker's order kind. */
export function pendingKindLabel(kind: string | undefined, side: "buy" | "sell"): string {
  const k = (kind ?? "").toLowerCase().replace(/[^a-z]+/g, " ").trim();
  const sideWord = side === "sell" ? "Sell" : "Buy";
  if (k.includes("stop limit")) return `${sideWord} stop limit`;
  if (k.includes("limit")) return `${sideWord} limit`;
  if (k.includes("stop")) return `${sideWord} stop`;
  return `${sideWord} order`;
}

/** Lots without float noise: 0.1 + 0.2 shows as 0.3. */
export function formatLots(volume: number): string {
  return String(Number(volume.toFixed(8)));
}

/** Signed money in the account currency: "+12.50 GBP", "−3.20 GBP", "0.00 GBP". */
export function formatMoney(amount: number, currency: string | undefined): string {
  const cur = currency ? ` ${currency}` : "";
  if (!Number.isFinite(amount)) return "";
  if (Math.abs(amount) < 0.005) return `0.00${cur}`;
  return `${amount > 0 ? "+" : "−"}${Math.abs(amount).toFixed(2)}${cur}`;
}

/**
 * Profit or loss at `level` for `volume` lots from `entry`, from the broker's
 * tick size and tick value. Null when those terms are missing or unusable.
 * Swap and commission are not included.
 */
export function moneyAtLevel(
  side: "buy" | "sell",
  entry: number,
  level: number,
  volume: number,
  tickSize: number | undefined,
  tickValue: number | undefined,
): number | null {
  if (!(tickSize && tickSize > 0 && tickValue && tickValue > 0)) return null;
  if (!(entry > 0 && level > 0 && volume > 0)) return null;
  const dir = side === "buy" ? 1 : -1;
  return ((level - entry) * dir * volume * tickValue) / tickSize;
}

/** "BUY 0.02 · +12.50 GBP" for an open position. */
export function positionTagText(side: "buy" | "sell", volume: number, pnl: number, currency: string | undefined): string {
  return `${side.toUpperCase()} ${formatLots(volume)} · ${formatMoney(pnl, currency)}`;
}

/** "Buy limit 0.01" for a pending order. */
export function pendingTagText(kind: string | undefined, side: "buy" | "sell", volume: number): string {
  return `${pendingKindLabel(kind, side)} ${formatLots(volume)}`;
}

/** "SL −20.00 GBP", or just "SL" when the money cannot be worked out. */
export function levelTagText(label: string, money: number | null, currency: string | undefined): string {
  return money === null ? label : `${label} ${formatMoney(money, currency)}`;
}

export interface TargetTrade {
  ticket: number;
  isPending: boolean;
  side: "buy" | "sell";
  entry: number;
  tp: number;
}

/**
 * Labels for each trade's take profit. When open positions on one side hold
 * different targets (partial targets), they read TP1, TP2, TP3 from nearest to
 * furthest; otherwise every target reads "TP".
 */
export function targetLabels(trades: TargetTrade[]): Map<number, string> {
  const out = new Map<number, string>();
  for (const side of ["buy", "sell"] as const) {
    const legs = trades.filter((t) => !t.isPending && t.side === side && t.tp > 0);
    const levels = [...new Set(legs.map((t) => t.tp))].sort((a, b) => (side === "buy" ? a - b : b - a));
    for (const t of legs) out.set(t.ticket, levels.length > 1 ? `TP${levels.indexOf(t.tp) + 1}` : "TP");
  }
  for (const t of trades) if (t.tp > 0 && !out.has(t.ticket)) out.set(t.ticket, "TP");
  return out;
}

/**
 * Where to draw each tag so none overlap. `y` is the tag's wanted centre (its
 * line); the result keeps input order and gives each tag's centre after
 * stacking, `gap` pixels apart at least, kept inside [0, height].
 */
export function stackTags(tags: { y: number; h: number }[], height: number, gap = 2): number[] {
  const order = tags.map((t, i) => ({ ...t, i })).sort((a, b) => a.y - b.y || a.i - b.i);
  const top: number[] = new Array(tags.length);
  let floor = -Infinity;
  for (const t of order) {
    const want = Math.max(0, t.y - t.h / 2);
    const at = Math.max(want, floor);
    top[t.i] = at;
    floor = at + t.h + gap;
  }
  // Pushed past the bottom: walk back up so the last tag fits.
  let ceiling = height;
  for (let k = order.length - 1; k >= 0; k--) {
    const t = order[k]!;
    if (top[t.i]! + t.h > ceiling) top[t.i] = ceiling - t.h;
    ceiling = top[t.i]! - gap;
  }
  return tags.map((t, i) => top[i]! + t.h / 2);
}
