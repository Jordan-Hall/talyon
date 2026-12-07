export interface ClosedTradeInput {
  id: string;
  symbol: string;
  side: string;
  lots: number;
  openMs: number;
  closeMs: number;
  net: number;
}

export interface JournalSummary {
  trades: number;
  wins: number;
  losses: number;
  breakeven: number;
  netPnl: number;
  grossWin: number;
  grossLoss: number;
  profitFactor: number;
  winRatePct: number;
  avgWin: number;
  avgLoss: number;
  payoffRatio: number;
  expectancy: number;
  maxDrawdown: number;
  maxWinStreak: number;
  maxLossStreak: number;
  currentStreak: number;
}

export interface BucketStats {
  key: string;
  label: string;
  trades: number;
  wins: number;
  winRatePct: number;
  netPnl: number;
}

export interface CalendarDayBucket {
  dateKey: string; // YYYY-MM-DD
  year: number;
  month: number; // 0..11
  day: number;
  trades: number;
  wins: number;
  netPnl: number;
  rows: ClosedTradeInput[];
}

export function summarizeJournal(rows: ClosedTradeInput[]): JournalSummary {
  if (rows.length === 0) {
    return {
      trades: 0, wins: 0, losses: 0, breakeven: 0, netPnl: 0, grossWin: 0, grossLoss: 0,
      profitFactor: 0, winRatePct: 0, avgWin: 0, avgLoss: 0, payoffRatio: 0, expectancy: 0,
      maxDrawdown: 0, maxWinStreak: 0, maxLossStreak: 0, currentStreak: 0,
    };
  }
  const chrono = [...rows].sort((a, b) => a.closeMs - b.closeMs);
  let wins = 0;
  let losses = 0;
  let breakeven = 0;
  let grossWin = 0;
  let grossLoss = 0;
  let equity = 0;
  let peak = 0;
  let maxDrawdown = 0;
  let winStreak = 0;
  let lossStreak = 0;
  let maxWinStreak = 0;
  let maxLossStreak = 0;

  for (const r of chrono) {
    if (r.net > 1e-6) {
      wins++;
      grossWin += r.net;
      winStreak++;
      lossStreak = 0;
      if (winStreak > maxWinStreak) maxWinStreak = winStreak;
    } else if (r.net < -1e-6) {
      losses++;
      grossLoss += -r.net;
      lossStreak++;
      winStreak = 0;
      if (lossStreak > maxLossStreak) maxLossStreak = lossStreak;
    } else {
      breakeven++;
      winStreak = 0;
      lossStreak = 0;
    }
    equity += r.net;
    if (equity > peak) peak = equity;
    const dd = peak - equity;
    if (dd > maxDrawdown) maxDrawdown = dd;
  }

  const trades = chrono.length;
  const netPnl = grossWin - grossLoss;
  const profitFactor = grossLoss > 0 ? grossWin / grossLoss : grossWin > 0 ? 99.9 : 0;
  const winRatePct = (wins / trades) * 100;
  const avgWin = wins > 0 ? grossWin / wins : 0;
  const avgLoss = losses > 0 ? grossLoss / losses : 0;
  const payoffRatio = avgLoss > 0 ? avgWin / avgLoss : avgWin > 0 ? 99.9 : 0;
  const expectancy = netPnl / trades;
  const currentStreak = winStreak > 0 ? winStreak : -lossStreak;

  return {
    trades, wins, losses, breakeven, netPnl, grossWin, grossLoss,
    profitFactor, winRatePct, avgWin, avgLoss, payoffRatio, expectancy,
    maxDrawdown, maxWinStreak, maxLossStreak, currentStreak,
  };
}

export function groupBySession(rows: ClosedTradeInput[]): BucketStats[] {
  const defs: Array<{ key: string; label: string; test: (mins: number) => boolean }> = [
    // Each trade lands in exactly one session, so the rows add up to net P&L.
    { key: "asia", label: "Asia (00:00–07:00 UTC)", test: (m) => m >= 0 && m < 420 },
    { key: "london", label: "London (07:00–13:00 UTC)", test: (m) => m >= 420 && m < 780 },
    { key: "overlap", label: "LDN/NY overlap (13:00–16:30)", test: (m) => m >= 780 && m < 990 },
    { key: "ny", label: "New York (16:30–21:00 UTC)", test: (m) => m >= 990 && m < 1260 },
    { key: "after", label: "Late / rollover (21:00–00:00)", test: (m) => m >= 1260 },
  ];
  return defs
    .map((d) => {
      const list = rows.filter((r) => {
        const dt = new Date(r.openMs > 0 ? r.openMs : r.closeMs);
        const mins = dt.getUTCHours() * 60 + dt.getUTCMinutes();
        return d.test(mins);
      });
      const wins = list.filter((x) => x.net > 1e-6).length;
      return {
        key: d.key,
        label: d.label,
        trades: list.length,
        wins,
        winRatePct: list.length > 0 ? (wins / list.length) * 100 : 0,
        netPnl: list.reduce((acc, x) => acc + x.net, 0),
      };
    })
    .filter((b) => b.trades > 0);
}

export function groupByWeekday(rows: ClosedTradeInput[]): BucketStats[] {
  const order = [
    { dow: 1, key: "mon", label: "Mon" },
    { dow: 2, key: "tue", label: "Tue" },
    { dow: 3, key: "wed", label: "Wed" },
    { dow: 4, key: "thu", label: "Thu" },
    { dow: 5, key: "fri", label: "Fri" },
    { dow: 6, key: "sat", label: "Sat" },
    { dow: 0, key: "sun", label: "Sun" },
  ];
  return order
    .map(({ dow, key, label }) => {
      const list = rows.filter((r) => new Date(r.closeMs).getUTCDay() === dow);
      const wins = list.filter((x) => x.net > 1e-6).length;
      return {
        key,
        label,
        trades: list.length,
        wins,
        winRatePct: list.length > 0 ? (wins / list.length) * 100 : 0,
        netPnl: list.reduce((acc, x) => acc + x.net, 0),
      };
    })
    .filter((b) => b.trades > 0 || (b.key !== "sat" && b.key !== "sun"));
}

export function groupBySymbol(rows: ClosedTradeInput[]): BucketStats[] {
  const map = new Map<string, ClosedTradeInput[]>();
  for (const r of rows) {
    const k = r.symbol || "Other";
    const arr = map.get(k);
    if (arr) arr.push(r);
    else map.set(k, [r]);
  }
  return Array.from(map.entries())
    .map(([sym, list]) => {
      const wins = list.filter((x) => x.net > 1e-6).length;
      return {
        key: sym,
        label: sym,
        trades: list.length,
        wins,
        winRatePct: list.length > 0 ? (wins / list.length) * 100 : 0,
        netPnl: list.reduce((acc, x) => acc + x.net, 0),
      };
    })
    .sort((a, b) => b.netPnl - a.netPnl);
}

export function groupByCalendarDay(rows: ClosedTradeInput[]): Map<string, CalendarDayBucket> {
  const out = new Map<string, CalendarDayBucket>();
  for (const r of rows) {
    const dt = new Date(r.closeMs);
    const year = dt.getUTCFullYear();
    const month = dt.getUTCMonth();
    const day = dt.getUTCDate();
    const key = `${year}-${String(month + 1).padStart(2, "0")}-${String(day).padStart(2, "0")}`;
    const existing = out.get(key);
    if (existing) {
      existing.trades++;
      if (r.net > 1e-6) existing.wins++;
      existing.netPnl += r.net;
      existing.rows.push(r);
    } else {
      out.set(key, {
        dateKey: key,
        year,
        month,
        day,
        trades: 1,
        wins: r.net > 1e-6 ? 1 : 0,
        netPnl: r.net,
        rows: [r],
      });
    }
  }
  return out;
}
