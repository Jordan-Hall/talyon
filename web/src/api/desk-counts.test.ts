import { expect, it } from "vitest";
import { countDeals, DAY, moneyKind, weekStart, type DeskDeal } from "./desk-counts";

const NOW = 1_766_400_000, TODAY = Math.floor(NOW / DAY) * DAY; // Monday 22 December 2025.
let next = 1;
const deal = (position_id: number, entry: DeskDeal["entry"], time: number, profit = 0, extra: Partial<DeskDeal> = {}): DeskDeal => ({ ticket: next++, order: 1, position_id, symbol: "XAUUSD", side: "buy", entry, volume: 0.1, price: 1, profit, swap: 0, commission: 0, time, comment: "", ...extra });
const count = (deals: DeskDeal[], open: number[] = []) => countDeals(deals, new Set(open), "XAUUSD", NOW * 1000, { day_start: 10_040, week_start: 10_000, peak: 11_000 });

it("starts the week on Monday", () => {
  expect(weekStart(NOW)).toBe(TODAY);
  expect(weekStart(TODAY - 1)).toBe(TODAY - 7 * DAY);
});

it("counts entries, losses and runs, one for each trade", () => {
  const c = count([
    deal(1, "in", TODAY + 10), deal(1, "out", TODAY + 20, -50),
    deal(2, "in", TODAY + 30, 0, { symbol: "GER40" }), deal(2, "out", TODAY + 40, -5), deal(2, "out", TODAY + 50, -5),
    deal(3, "in", TODAY + 60, 0, { comment: "st:orb" }), deal(3, "out", TODAY + 70, 20),
  ]);
  expect(c).toMatchObject({ trades_day: 2, trades_day_symbol: 1, losses_day: 2, loss_streak: 0, win_streak: 1, day_start: 10_040, peak: 11_000, last_loss_ms: (TODAY + 50) * 1000, last_loss_symbol_ms: (TODAY + 20) * 1000 });
});

it("knows a deposit, credit and a fee from a trade", () => {
  expect(([[0, 5], [1, 5], [2, 5], [2, -5], [3, 5], [6, 5], [4, -5], [12, 5], [5, 5], [5, -5], [2, 0]] as [number, number][]).map(([kind, amount]) => moneyKind(kind, amount)))
    .toEqual([null, null, "deposit", "deposit", "credit", "credit", "cost", "cost", "deposit", "cost", null]);
});

it("does not call a part-closed trade finished, and counts its costs", () => {
  expect(count([deal(1, "in", TODAY + 1), deal(1, "out", TODAY + 2, -10)], [1])).toMatchObject({ losses_day: 0, last_loss_ms: null });
  expect(count([deal(1, "in", TODAY + 1, 0, { commission: -3 }), deal(1, "out", TODAY + 2, 1)])).toMatchObject({ losses_day: 1 });
});
