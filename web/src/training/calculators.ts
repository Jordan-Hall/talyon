// Pure deterministic calculators & simulators for the Public SEO Training Tools
// (`/training/tools`) and interactive risk drills.

export interface PositionSizeInput {
  balance: number;
  riskPct: number;
  entryPrice: number;
  stopPrice: number;
  contractSize: number; // e.g. 100 for XAUUSD, 100_000 for EURUSD, 1 for US30/BTC
  minLot?: number;
  lotStep?: number;
}

export interface PositionSizeResult {
  riskMoney: number;
  stopDistance: number;
  rawLots: number;
  lots: number;
  notionalValue: number;
  effectiveRiskMoney: number;
  effectiveRiskPct: number;
  propSafe: boolean;
  warning: string | null;
}

export interface InstrumentSpec {
  id: string;
  label: string;
  contractSize: number;
  sampleEntry: number;
  sampleStop: number;
  pipSize: number;
  unitLabel: string;
}

export const INSTRUMENT_SPECS: readonly InstrumentSpec[] = [
  {
    id: "XAUUSD",
    label: "Gold (XAU/USD)",
    contractSize: 100,
    sampleEntry: 2650.0,
    sampleStop: 2642.0,
    pipSize: 0.1,
    unitLabel: "oz",
  },
  {
    id: "EURUSD",
    label: "EUR/USD",
    contractSize: 100_000,
    sampleEntry: 1.085,
    sampleStop: 1.0825,
    pipSize: 0.0001,
    unitLabel: "base units",
  },
  {
    id: "GBPUSD",
    label: "GBP/USD",
    contractSize: 100_000,
    sampleEntry: 1.272,
    sampleStop: 1.269,
    pipSize: 0.0001,
    unitLabel: "base units",
  },
  {
    id: "USDJPY",
    label: "USD/JPY",
    contractSize: 100_000,
    sampleEntry: 152.4,
    sampleStop: 152.0,
    pipSize: 0.01,
    unitLabel: "base units",
  },
  {
    id: "US30",
    label: "Dow Jones (US30)",
    contractSize: 1,
    sampleEntry: 43800,
    sampleStop: 43680,
    pipSize: 1,
    unitLabel: "index pts",
  },
  {
    id: "NAS100",
    label: "Nasdaq 100 (NAS100)",
    contractSize: 1,
    sampleEntry: 20500,
    sampleStop: 20420,
    pipSize: 1,
    unitLabel: "index pts",
  },
  {
    id: "BTCUSD",
    label: "Bitcoin (BTC/USD)",
    contractSize: 1,
    sampleEntry: 92000,
    sampleStop: 90800,
    pipSize: 1,
    unitLabel: "BTC",
  },
];

export function calculatePositionSize(input: PositionSizeInput): PositionSizeResult {
  const balance = Math.max(0, Number.isFinite(input.balance) ? input.balance : 0);
  const riskPct = Math.max(0, Math.min(100, Number.isFinite(input.riskPct) ? input.riskPct : 0));
  const stopDistance = Math.abs(input.entryPrice - input.stopPrice);
  const contractSize = Math.max(0.0001, input.contractSize);
  const minLot = input.minLot ?? 0.01;
  const lotStep = input.lotStep ?? 0.01;

  const riskMoney = (balance * riskPct) / 100;
  if (balance <= 0 || stopDistance <= 0 || riskMoney <= 0) {
    return {
      riskMoney: 0,
      stopDistance,
      rawLots: 0,
      lots: 0,
      notionalValue: 0,
      effectiveRiskMoney: 0,
      effectiveRiskPct: 0,
      propSafe: true,
      warning: "Enter a positive balance and distinct entry/stop prices.",
    };
  }

  // Approximate quote currency conversion for JPY pairs when entry > 50 and contractSize == 100_000
  const moneyPerLotPerUnit =
    contractSize === 100_000 && input.entryPrice > 20
      ? contractSize / Math.max(1, input.entryPrice)
      : contractSize;

  const lossPerLot = stopDistance * moneyPerLotPerUnit;
  const rawLots = lossPerLot > 0 ? riskMoney / lossPerLot : 0;
  const floored = Math.floor(rawLots / lotStep) * lotStep;
  const lots = floored >= minLot ? Number(floored.toFixed(4)) : 0;
  const effectiveRiskMoney = lots * lossPerLot;
  const effectiveRiskPct = balance > 0 ? (effectiveRiskMoney / balance) * 100 : 0;
  const notionalValue = lots * contractSize * input.entryPrice;

  let warning: string | null = null;
  if (lots === 0) {
    warning = `Stop is too wide for ${riskPct.toFixed(2)}% risk on this balance (requires less than ${minLot} lot). Reduce stop distance or wait for a cleaner setup.`;
  } else if (riskPct > 2.0) {
    warning = "Risking more than 2% per trade sharply increases drawdown ruin probability. Most disciplined & prop desks stay between 0.25% and 1.0%.";
  } else if (riskPct > 1.0) {
    warning = "Above 1.0% risk per trade — keep daily drawdown limits tight if trading a prop evaluation.";
  }

  return {
    riskMoney,
    stopDistance,
    rawLots,
    lots,
    notionalValue,
    effectiveRiskMoney,
    effectiveRiskPct,
    propSafe: effectiveRiskPct <= 1.0 && lots > 0,
    warning,
  };
}

export interface ExpectancyInput {
  winRatePct: number;
  rewardToRisk: number;
  riskPctPerTrade: number;
  tradesCount: number;
}

export interface ExpectancyResult {
  expectancyR: number;
  breakevenWinRatePct: number;
  projectedReturnPct: number;
  profitFactor: number;
  verdict: string;
}

export function calculateExpectancy(input: ExpectancyInput): ExpectancyResult {
  const p = Math.max(0, Math.min(1, input.winRatePct / 100));
  const q = 1 - p;
  const rr = Math.max(0.05, input.rewardToRisk);
  const risk = Math.max(0.05, input.riskPctPerTrade);
  const trades = Math.max(1, Math.round(input.tradesCount));

  const expectancyR = p * rr - q;
  const breakevenWinRatePct = (1 / (1 + rr)) * 100;
  const projectedReturnPct = expectancyR * risk * trades;
  const profitFactor = q === 0 ? 99 : (p * rr) / q;

  let verdict = "Negative edge — do not trade this profile live.";
  if (expectancyR > 0.35) {
    verdict = "Strong positive expectancy — focus on execution consistency and risk caps.";
  } else if (expectancyR > 0.05) {
    verdict = "Positive expectancy — keep slippage, spreads, and early exits tightly controlled.";
  } else if (expectancyR >= -0.05) {
    verdict = "Near breakeven — commissions and spread will likely drag this negative.";
  }

  return {
    expectancyR,
    breakevenWinRatePct,
    projectedReturnPct,
    profitFactor,
    verdict,
  };
}

export interface MonteCarloInput {
  winRatePct: number;
  rewardToRisk: number;
  riskPctPerTrade: number;
  tradesPerRun: number;
  runs: number;
  ruinDrawdownPct: number; // e.g. 10% prop max drawdown or 50% account ruin
  seed?: number;
}

export interface MonteCarloResult {
  ruinProbabilityPct: number;
  medianEndingEquityPct: number;
  worstMaxDrawdownPct: number;
  p95MaxDrawdownPct: number;
  longestLosingStreak95: number;
  sampleCurves: number[][]; // 5 sample normalized equity curves (start at 100)
}

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function runMonteCarloRiskOfRuin(input: MonteCarloInput): MonteCarloResult {
  const p = Math.max(0.01, Math.min(0.99, input.winRatePct / 100));
  const rr = Math.max(0.1, input.rewardToRisk);
  const riskFrac = Math.max(0.0005, Math.min(0.25, input.riskPctPerTrade / 100));
  const trades = Math.max(10, Math.min(500, Math.round(input.tradesPerRun)));
  const runs = Math.max(50, Math.min(2000, Math.round(input.runs)));
  const ruinThreshold = Math.max(1, Math.min(95, input.ruinDrawdownPct));
  const rng = mulberry32(input.seed ?? 20261128);

  let ruinedCount = 0;
  const endEquities: number[] = [];
  const maxDrawdowns: number[] = [];
  const streaks: number[] = [];
  const sampleCurves: number[][] = [];

  for (let r = 0; r < runs; r++) {
    let equity = 100;
    let peak = 100;
    let maxDd = 0;
    let curLoss = 0;
    let maxLoss = 0;
    let ruined = false;
    const capture = r < 5;
    const curve = capture ? [100] : null;

    for (let t = 0; t < trades; t++) {
      const win = rng() < p;
      const riskAmount = equity * riskFrac;
      if (win) {
        equity += riskAmount * rr;
        curLoss = 0;
      } else {
        equity = Math.max(0, equity - riskAmount);
        curLoss += 1;
        if (curLoss > maxLoss) maxLoss = curLoss;
      }
      if (equity > peak) peak = equity;
      const dd = peak > 0 ? ((peak - equity) / peak) * 100 : 100;
      if (dd > maxDd) maxDd = dd;
      if (dd >= ruinThreshold) ruined = true;
      if (curve && (t % Math.max(1, Math.floor(trades / 40)) === 0 || t === trades - 1)) {
        curve.push(Number(equity.toFixed(2)));
      }
    }
    if (ruined) ruinedCount += 1;
    endEquities.push(equity);
    maxDrawdowns.push(maxDd);
    streaks.push(maxLoss);
    if (curve) sampleCurves.push(curve);
  }

  endEquities.sort((a, b) => a - b);
  maxDrawdowns.sort((a, b) => a - b);
  streaks.sort((a, b) => a - b);
  const p95Idx = Math.min(runs - 1, Math.floor(runs * 0.95));

  return {
    ruinProbabilityPct: Number(((ruinedCount / runs) * 100).toFixed(1)),
    medianEndingEquityPct: Number(((endEquities[Math.floor(runs / 2)] ?? 100) - 100).toFixed(1)),
    worstMaxDrawdownPct: Number((maxDrawdowns[runs - 1] ?? 0).toFixed(1)),
    p95MaxDrawdownPct: Number((maxDrawdowns[p95Idx] ?? 0).toFixed(1)),
    longestLosingStreak95: streaks[p95Idx] ?? 0,
    sampleCurves,
  };
}

export interface MarketSessionStatus {
  id: string;
  name: string;
  utcRange: string;
  open: boolean;
  goldNote: string;
}

export function getMarketSessions(now = new Date()): {
  utcClock: string;
  overlapActive: boolean;
  sessions: MarketSessionStatus[];
} {
  const h = now.getUTCHours();
  const m = now.getUTCMinutes();
  const utcClock = `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")} UTC`;
  const londonOpen = h >= 7 && h < 16;
  const nyOpen = h >= 12 && h < 21;
  const asiaOpen = h >= 0 && h < 9;
  const sydneyOpen = h >= 22 || h < 7;

  return {
    utcClock,
    overlapActive: londonOpen && nyOpen,
    sessions: [
      {
        id: "sydney",
        name: "Sydney / Rollover",
        utcRange: "22:00–07:00 UTC",
        open: sydneyOpen,
        goldNote: "Widest spreads around 21:00–22:15 UTC rollover. Avoid tight stops.",
      },
      {
        id: "tokyo",
        name: "Tokyo / Asia",
        utcRange: "00:00–09:00 UTC",
        open: asiaOpen,
        goldNote: "Range-building session for XAU/USD; marks Asia High/Low liquidity.",
      },
      {
        id: "london",
        name: "London Open",
        utcRange: "07:00–16:00 UTC",
        open: londonOpen,
        goldNote: "Primary sweep & displacement window (07:00–10:30 UTC).",
      },
      {
        id: "newyork",
        name: "New York & Overlap",
        utcRange: "12:00–21:00 UTC",
        open: nyOpen,
        goldNote: "Peak Gold liquidity & US macro releases (12:30–16:00 UTC).",
      },
    ],
  };
}
