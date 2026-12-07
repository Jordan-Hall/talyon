// Pure Execution Quality & Session Analytics (mirrors Rust `gd-analytics`).
// Computes MAE/MFE Capture %, Left-on-table R/pips, and UTC Hour x Session heatmap
// with automatic losing-hour detection.

export interface ClosedTradeMetricInput {
  id: number | string;
  symbol: string;
  side: "buy" | "sell";
  openedMs: number;
  closedMs: number;
  profit: number;
  lots: number;
  openPrice?: number | null;
  closePrice?: number | null;
  stopLoss?: number | null;
  takeProfit?: number | null;
}

export interface HourHeatBucket {
  utcHour: number;
  session: "Asia" | "London" | "NY Overlap" | "New York";
  trades: number;
  wins: number;
  netPnl: number;
  winRatePct: number;
  isLosingHour: boolean;
}

export interface ExecutionQualityReport {
  trades: number;
  winRatePct: number;
  profitFactor: number;
  expectancy: number;
  avgR: number;
  avgTargetCapturePct: number;
  losingUtcHours: number[];
  hourlyHeatmap: HourHeatBucket[];
}

function sessionOfHour(h: number): HourHeatBucket["session"] {
  if (h < 7) return "Asia";
  if (h < 12) return "London";
  if (h < 16) return "NY Overlap";
  return "New York";
}

export function computeExecutionQuality(trades: ClosedTradeMetricInput[]): ExecutionQualityReport {
  const buckets: HourHeatBucket[] = Array.from({ length: 24 }, (_, h) => ({
    utcHour: h,
    session: sessionOfHour(h),
    trades: 0,
    wins: 0,
    netPnl: 0,
    winRatePct: 0,
    isLosingHour: false,
  }));

  let wins = 0;
  let grossWin = 0;
  let grossLoss = 0;
  let rCount = 0;
  let rSum = 0;
  let capCount = 0;
  let capSum = 0;

  for (const t of trades) {
    if (!Number.isFinite(t.profit)) continue;
    const h = new Date(t.openedMs).getUTCHours();
    const b = buckets[h]!;
    b.trades++;
    b.netPnl += t.profit;
    if (t.profit > 0) {
      wins++;
      grossWin += t.profit;
      b.wins++;
    } else if (t.profit < 0) {
      grossLoss += Math.abs(t.profit);
    }

    if (t.openPrice && t.closePrice && t.stopLoss) {
      const risk = Math.abs(t.openPrice - t.stopLoss);
      if (risk > 1e-9) {
        const sign = t.side === "sell" ? -1 : 1;
        const r = ((t.closePrice - t.openPrice) * sign) / risk;
        if (Number.isFinite(r) && Math.abs(r) <= 50) {
          rCount++;
          rSum += r;
        }
      }
    }

    if (t.openPrice && t.closePrice && t.takeProfit && t.profit > 0) {
      const sign = t.side === "sell" ? -1 : 1;
      const planned = (t.takeProfit - t.openPrice) * sign;
      const realized = (t.closePrice - t.openPrice) * sign;
      if (planned > 1e-9 && realized > 0) {
        capCount++;
        capSum += Math.min(100, (realized / planned) * 100);
      }
    }
  }

  const losingUtcHours: number[] = [];
  for (const b of buckets) {
    b.winRatePct = b.trades > 0 ? Math.round((b.wins / b.trades) * 1000) / 10 : 0;
    b.isLosingHour = b.trades >= 3 && b.netPnl < 0 && b.winRatePct < 40;
    if (b.isLosingHour) losingUtcHours.push(b.utcHour);
  }

  const n = trades.length;
  const net = grossWin - grossLoss;
  return {
    trades: n,
    winRatePct: n > 0 ? Math.round((wins / n) * 1000) / 10 : 0,
    profitFactor: grossLoss > 1e-6 ? Math.round((grossWin / grossLoss) * 100) / 100 : grossWin > 0 ? 99.99 : 0,
    expectancy: n > 0 ? Math.round((net / n) * 100) / 100 : 0,
    avgR: rCount > 0 ? Math.round((rSum / rCount) * 100) / 100 : 0,
    avgTargetCapturePct: capCount > 0 ? Math.round((capSum / capCount) * 10) / 10 : 0,
    losingUtcHours,
    hourlyHeatmap: buckets,
  };
}
