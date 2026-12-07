import type { CoreState, Json, PendingOrder, Position } from "../api/trading";
import { reviewedTrade, resultDecoder } from "../api/trading";
import type { Trading } from "../api/trading";
import { definitiveRefusal } from "./intent";

export type GroupTrade = Position | PendingOrder;
export interface MergedTrade { id: string; symbol: string; buy: boolean; trades: GroupTrade[] }
export type GroupAction =
  | { action: "close" }
  | { action: "breakeven" }
  | { action: "partial"; percent: number }
  | { action: "edit"; sl: number | null; tp: number | null };

export const isPending = (t: GroupTrade): t is PendingOrder => "kind" in t;
export const tradeBuy = (t: GroupTrade) => (isPending(t) ? t.kind : t.side).startsWith("buy");

/**
 * The trades the owner merged, as they are open now. Only the listed tickets
 * belong: a trade opened later on the same market and side is not pulled in.
 */
export function mergedTrades(state: CoreState): MergedTrade[] {
  const all: GroupTrade[] = [...state.positions, ...state.orders];
  return state.trade_groups.flatMap((tickets) => {
    const found = tickets.flatMap((n) => all.find((t) => t.ticket === n) ?? []);
    const first = found[0];
    if (!first) return [];
    const trades = found.filter((t) => t.symbol === first.symbol && tradeBuy(t) === tradeBuy(first));
    if (trades.length < 2) return [];
    return [{ id: String(Math.min(...trades.map((t) => t.ticket))), symbol: first.symbol, buy: tradeBuy(first), trades }];
  });
}

/** Why these cannot be one trade, or null when they can. */
export function mergeProblem(trades: GroupTrade[]): string | null {
  const first = trades[0];
  if (!first || trades.length < 2) return "Choose at least two trades.";
  if (trades.some((t) => t.symbol !== first.symbol)) return "Choose trades on one market.";
  if (trades.some((t) => tradeBuy(t) !== tradeBuy(first))) return "Choose all buys or all sells.";
  return null;
}

/** The lots of one leg that `percent` closes, on the broker's step; null when the leg is too small to split. */
export function partialVolume(volume: number, percent: number, min: number, step: number): number | null {
  if (!(step > 0)) return null;
  const digits = Math.min(8, Math.max(0, Math.ceil(-Math.log10(step))));
  const cut = Number((Math.floor((volume * percent) / 100 / step + 1e-9) * step).toFixed(digits));
  return cut > 0 && cut >= min - 1e-9 && volume - cut >= min - 1e-9 ? cut : null;
}

function operationFor(state: CoreState, t: GroupTrade, a: GroupAction): { [key: string]: Json } | null {
  if (a.action === "close") return { action: isPending(t) ? "cancel" : "close" };
  if (a.action === "breakeven") return isPending(t) ? null : { action: "breakeven", price: t.price_open };
  if (a.action === "partial") {
    const spec = state.specs[t.symbol];
    const volume = isPending(t) || !spec ? null : partialVolume(t.volume, a.percent, spec.volume_min, spec.volume_step);
    return volume === null ? null : { action: "partial", volume };
  }
  const sl = a.sl ?? t.sl, tp = a.tp ?? t.tp;
  if (isPending(t)) return { action: "edit", sl, tp, entry: t.price };
  return sl > 0 && tp > 0 ? { action: "edit", sl, tp } : null;
}

/** How many of these trades an action would change. */
export const groupReach = (state: CoreState, trades: GroupTrade[], a: GroupAction): number =>
  trades.filter((t) => operationFor(state, t, a)).length;

export interface GroupResult { done: number; skipped: number; refused: string[]; unconfirmed: number | null }

/**
 * One request per ticket in the group, and no other. A clear refusal is noted
 * and the rest carry on; an answer that never came stops it, since sending
 * more without knowing is how a trade is changed twice.
 */
export async function runGroup(
  api: Pick<Trading, "core">,
  state: CoreState,
  trades: GroupTrade[],
  a: GroupAction,
): Promise<GroupResult> {
  const result: GroupResult = { done: 0, skipped: 0, refused: [], unconfirmed: null };
  for (const t of trades) {
    const op = operationFor(state, t, a);
    if (!op) { result.skipped++; continue; }
    try {
      const r = await api.core("/execution/trade-action", resultDecoder, "POST",
        reviewedTrade(state, t, op, `mobile:${crypto.randomUUID()}`));
      if (r.ok) result.done++;
      else result.refused.push(`#${t.ticket}: ${r.error || "the broker gave no reason"}`);
    } catch (e) {
      if (!definitiveRefusal(e)) { result.unconfirmed = t.ticket; break; }
      result.refused.push(`#${t.ticket}: changed since you looked, or no longer open`);
    }
  }
  return result;
}

export function groupResultWords(r: GroupResult, total: number): string {
  const words = [`${r.done} of ${total} confirmed by the broker.`];
  if (r.skipped) words.push(`${r.skipped} left unchanged (not possible there).`);
  if (r.refused.length) words.push(`Refused: ${r.refused.join("; ")}.`);
  if (r.unconfirmed !== null) words.push(`#${r.unconfirmed} is not confirmed yet, so the rest were not sent. Check your trades before trying again.`);
  return words.join(" ");
}
