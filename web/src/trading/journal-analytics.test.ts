import { describe, expect, it } from "vitest";
import {
  groupByCalendarDay,
  groupBySession,
  groupBySymbol,
  summarizeJournal,
  type ClosedTradeInput,
} from "./journal-analytics";

describe("journal-analytics", () => {
  const sample: ClosedTradeInput[] = [
    { id: "1", symbol: "XAUUSD", side: "buy", lots: 0.2, openMs: Date.UTC(2026, 10, 2, 3, 0), closeMs: Date.UTC(2026, 10, 2, 4, 0), net: 220 },
    { id: "2", symbol: "XAUUSD", side: "buy", lots: 0.2, openMs: Date.UTC(2026, 10, 2, 14, 0), closeMs: Date.UTC(2026, 10, 2, 15, 0), net: 180 },
    { id: "3", symbol: "EURUSD", side: "sell", lots: 0.5, openMs: Date.UTC(2026, 10, 3, 18, 0), closeMs: Date.UTC(2026, 10, 3, 19, 0), net: -100 },
  ];

  it("summarizes profit factor, expectancy and drawdown", () => {
    const s = summarizeJournal(sample);
    expect(s.trades).toBe(3);
    expect(s.wins).toBe(2);
    expect(s.losses).toBe(1);
    expect(s.netPnl).toBeCloseTo(300, 6);
    expect(s.profitFactor).toBeCloseTo(4.0, 6);
    expect(s.maxDrawdown).toBeCloseTo(100, 6);
    expect(s.maxWinStreak).toBe(2);
  });

  it("attributes sessions, symbols and calendar days accurately", () => {
    const sessions = Object.fromEntries(groupBySession(sample).map((b) => [b.key, b]));
    expect(sessions.asia?.trades).toBe(1);
    expect(sessions.overlap?.trades).toBe(1);
    expect(sessions.ny?.trades).toBe(1);
    expect(groupBySymbol(sample)[0]?.label).toBe("XAUUSD");
    const days = groupByCalendarDay(sample);
    expect(days.get("2026-11-02")?.netPnl).toBeCloseTo(400, 6);
  });
});
