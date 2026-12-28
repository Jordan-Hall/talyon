// Built-In Anonymous Paper Practice Engine (100% local, zero sign-up, zero broker required).
// Mirrors gd-hub `paper.rs` math (Bid/Ask execution, risk-based lot sizing, 1:1-1:2000 leverage
// & margin checks, PropGuard DD limits, and live tick-by-tick SL/TP auto-execution).

import { riskOverMost, sizeProblem } from "../chart/chartOrder";
import type { PaperAccount, PaperPosition, PaperSymbolQuote, PaperTrade } from "../api/paper";

// v2: practice before 30 Nov 2026 could fill at made-up prices, so it starts again from real ones.
const STORAGE_KEY = "gd_anon_paper_v2";

/** A practice account on this device also keeps the day its daily drawdown counts from. */
type Account = PaperAccount & { day_key?: string | undefined };

interface StoredState {
  nextId: number;
  accounts: Account[];
}

/** How long a quote counts as live, as on the hub. */
const LIVE_FOR_MS = 5 * 60_000;

const QUOTED_IN: Record<string, string> = { USDJPY: "JPY", GBPJPY: "JPY", USDCAD: "CAD", GER40: "EUR" };

/** The market's live quote. There is no price without one. */
export function liveQuote(symbol: string, quotes: PaperSymbolQuote[], now = Date.now()): PaperSymbolQuote | undefined {
  const clean = symbol.trim().toUpperCase();
  return quotes.find((q) => q.symbol === clean && q.bid > 0 && q.ask >= q.bid && now - q.updated_ms <= LIVE_FOR_MS);
}

/** What one unit of `from` is worth in `to` at live rates, or null without them. */
function rate(from: string, to: string, quotes: PaperSymbolQuote[]): number | null {
  if (from === to) return 1;
  const mid = (s: string) => liveQuote(s, quotes)?.price ?? 0;
  const usd = (c: string) =>
    c === "USD" ? 1 : c === "EUR" ? mid("EURUSD") : c === "GBP" ? mid("GBPUSD")
      : c === "JPY" ? 1 / mid("USDJPY") : c === "CAD" ? 1 / mid("USDCAD") : 0;
  const r = usd(from) / usd(to);
  return Number.isFinite(r) && r > 0 ? r : null;
}

/** Account money one lot makes or loses per 1.0 of price, or null without live rates. */
export function moneyPerUnit(symbol: string, currency: string, quotes: PaperSymbolQuote[]): number | null {
  const q = liveQuote(symbol, quotes);
  const r = rate(QUOTED_IN[symbol.trim().toUpperCase()] ?? "USD", currency, quotes);
  return q && r !== null ? q.contract_size * r : null;
}

const cents = (v: number) => Math.round(v * 100) / 100;

export function pnlFor(perUnit: number, side: string, volume: number, entry: number, exit: number): number {
  return cents((side === "buy" ? exit - entry : entry - exit) * perUnit * volume);
}

export function marginFor(perUnit: number, volume: number, entry: number, leverage: number): number {
  return cents((volume * perUnit * entry) / Math.max(1, Math.min(2000, leverage)));
}

export function lotsForRisk(perUnit: number, equity: number, riskPct: number, entry: number, sl: number): number {
  const lossPerLot = Math.abs(entry - sl) * perUnit;
  if (equity <= 0 || riskPct <= 0 || !(lossPerLot > 0)) return 0;
  return Math.floor(((equity * riskPct) / 100 / lossPerLot) * 100) / 100;
}

/** The live quote and money per unit, or the plain reason there is none. */
function priced(symbol: string, currency: string, quotes: PaperSymbolQuote[]): { q: PaperSymbolQuote; perUnit: number } {
  const q = liveQuote(symbol, quotes);
  if (!q) throw new Error(`${symbol} has no live price right now. Try again when its market is open.`);
  const perUnit = moneyPerUnit(symbol, currency, quotes);
  if (perUnit === null) throw new Error(`No live rate into ${currency} right now, so ${symbol} can't be valued.`);
  return { q, perUnit };
}

function defaultAccount(id: number): PaperAccount {
  const now = Date.now();
  return {
    id,
    name: "$10k practice",
    currency: "USD",
    starting_balance: 10_000,
    balance: 10_000,
    equity: 10_000,
    floating_pnl: 0,
    margin_used: 0,
    free_margin: 10_000,
    margin_level_pct: 0,
    peak_equity: 10_000,
    day_start_equity: 10_000,
    daily_dd_pct: 0,
    max_dd_pct: 0,
    profit_pct: 0,
    leverage: 100,
    daily_dd_limit_pct: 0,
    max_dd_limit_pct: 0,
    profit_target_pct: 0,
    status: "active",
    unpriced: 0,
    positions: [],
    orders: [],
    markets: [],
    recent_trades: [],
    created_ms: now,
    updated_ms: now,
  };
}

function loadState(): StoredState {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as StoredState;
      if (Array.isArray(parsed.accounts) && parsed.accounts.length > 0) {
        return { nextId: Number(parsed.nextId) || 100, accounts: parsed.accounts };
      }
    }
  } catch {
    // fall through to seed
  }
  const seeded: StoredState = { nextId: 2, accounts: [defaultAccount(1)] };
  saveState(seeded);
  return seeded;
}

function saveState(state: StoredState): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
  } catch {
    // ignore quota errors in private mode
  }
}

/** Re-marks every account against live Bid/Ask quotes AND executes live SL/TP + PropGuard DD rules. */
export function markAndEvaluateAccounts(
  accounts: Account[],
  quotes: PaperSymbolQuote[],
  autoExecuteSlTp: boolean,
  nextIdRef?: { value: number },
): { accounts: Account[]; changed: boolean; events: string[] } {
  let changed = false;
  const events: string[] = [];
  const now = Date.now();

  const updated = accounts.map((acct) => {
    let balance = acct.balance;
    let peakEquity = acct.peak_equity;
    let dayStartEquity = acct.day_start_equity;
    let status = acct.status;
    let positions: PaperPosition[] = [];
    let recentTrades: PaperTrade[] = [...acct.recent_trades];

    for (const p of acct.positions) {
      const q = liveQuote(p.symbol, quotes);
      const perUnit = moneyPerUnit(p.symbol, acct.currency, quotes);
      if (!q || perUnit === null) {
        positions.push({ ...p, mark_price: null, floating_pnl: null, margin_used: 0 });
        continue;
      }
      const mark = p.side === "buy" ? q.bid : q.ask;
      // A stop is filled at the price there is, a take profit at its own.
      let trigger: { reason: string; exit: number } | null = null;
      if (autoExecuteSlTp && acct.status !== "breached") {
        const past = (level: number) => level > 0 && (p.side === "buy" ? mark <= level : mark >= level);
        const reached = p.tp > 0 && (p.side === "buy" ? mark >= p.tp : mark <= p.tp);
        if (past(p.sl)) trigger = { reason: "Stop Loss hit (live)", exit: mark };
        else if (reached) trigger = { reason: "Take Profit hit (live)", exit: p.tp };
      }

      if (trigger) {
        changed = true;
        const pnl = pnlFor(perUnit, p.side, p.volume, p.entry_price, trigger.exit);
        const riskDist = p.sl > 0 ? Math.abs(p.entry_price - p.sl) : 0;
        const rMult =
          riskDist > 0
            ? Math.round(((p.side === "buy" ? trigger.exit - p.entry_price : p.entry_price - trigger.exit) / riskDist) * 100) / 100
            : 0;
        balance = Math.round((balance + pnl) * 100) / 100;
        const tid = nextIdRef ? nextIdRef.value++ : Date.now() + Math.floor(Math.random() * 1000);
        recentTrades = [
          {
            id: tid,
            account_id: acct.id,
            symbol: p.symbol,
            side: p.side,
            volume: p.volume,
            entry_price: p.entry_price,
            exit_price: trigger.exit,
            sl: p.sl,
            tp: p.tp,
            pnl,
            r_multiple: rMult,
            reason: trigger.reason,
            opened_ms: p.opened_ms,
            closed_ms: now,
          },
          ...recentTrades,
        ].slice(0, 40);
        events.push(`${p.symbol} ${trigger.reason} (${pnl >= 0 ? "+" : ""}${pnl.toFixed(2)})`);
      } else {
        const floating = pnlFor(perUnit, p.side, p.volume, p.entry_price, mark);
        const marginUsed = marginFor(perUnit, p.volume, p.entry_price, acct.leverage || 100);
        positions.push({ ...p, mark_price: mark, floating_pnl: floating, margin_used: marginUsed });
      }
    }

    let floatingPnl = Math.round(positions.reduce((acc, p) => acc + (p.floating_pnl ?? 0), 0) * 100) / 100;
    let equity = Math.round((balance + floatingPnl) * 100) / 100;
    const unpriced = positions.filter((p) => p.floating_pnl === null).length;
    if (unpriced === 0 && equity > peakEquity) peakEquity = equity;
    const today = new Date(now).toISOString().slice(0, 10);
    let dayKey = acct.day_key;
    if (autoExecuteSlTp && unpriced === 0 && dayKey !== today) {
      dayStartEquity = equity;
      dayKey = today;
      changed = true;
    }

    const dailyDdPct = dayStartEquity > 0 ? Math.max(0, Math.round(((dayStartEquity - equity) / dayStartEquity) * 10_000) / 100) : 0;
    const maxDdPct = peakEquity > 0 ? Math.max(0, Math.round(((peakEquity - equity) / peakEquity) * 10_000) / 100) : 0;
    const profitPct = acct.starting_balance > 0 ? Math.round(((equity - acct.starting_balance) / acct.starting_balance) * 10_000) / 100 : 0;

    if (autoExecuteSlTp && status === "active" && unpriced === 0) {
      if (
        (acct.daily_dd_limit_pct > 0 && dailyDdPct >= acct.daily_dd_limit_pct) ||
        (acct.max_dd_limit_pct > 0 && maxDdPct >= acct.max_dd_limit_pct)
      ) {
        status = "breached";
        changed = true;
        // Flatten all open positions on PropGuard breach
        for (const p of positions) {
          const pnl = p.floating_pnl ?? 0;
          balance = Math.round((balance + pnl) * 100) / 100;
          const tid = nextIdRef ? nextIdRef.value++ : Date.now();
          recentTrades = [
            {
              id: tid,
              account_id: acct.id,
              symbol: p.symbol,
              side: p.side,
              volume: p.volume,
              entry_price: p.entry_price,
              exit_price: p.mark_price ?? p.entry_price,
              sl: p.sl,
              tp: p.tp,
              pnl,
              r_multiple: 0,
              reason: "PropGuard DD Auto-Flatten",
              opened_ms: p.opened_ms,
              closed_ms: now,
            },
            ...recentTrades,
          ].slice(0, 40);
        }
        positions = [];
        floatingPnl = 0;
        equity = balance;
        events.push(`PropGuard drawdown limit breached on "${acct.name}" — positions flattened.`);
      } else if (acct.profit_target_pct > 0 && profitPct >= acct.profit_target_pct) {
        status = "passed";
        changed = true;
        events.push(`Profit target reached on "${acct.name}"!`);
      }
    }

    const marginUsed = Math.round(positions.reduce((acc, p) => acc + p.margin_used, 0) * 100) / 100;
    const freeMargin = Math.round((equity - marginUsed) * 100) / 100;
    const marginLevelPct = marginUsed > 0 ? Math.round((equity / marginUsed) * 10_000) / 100 : 0;

    return {
      ...acct,
      balance,
      equity,
      floating_pnl: floatingPnl,
      margin_used: marginUsed,
      free_margin: freeMargin,
      margin_level_pct: marginLevelPct,
      peak_equity: Math.round(peakEquity * 100) / 100,
      day_start_equity: Math.round(dayStartEquity * 100) / 100,
      daily_dd_pct: dailyDdPct,
      max_dd_pct: maxDdPct,
      profit_pct: profitPct,
      status,
      unpriced,
      day_key: dayKey,
      positions,
      recent_trades: recentTrades,
      updated_ms: changed ? now : acct.updated_ms,
    };
  });

  return { accounts: updated, changed, events };
}

export const AnonPaperStore = {
  list(quotes: PaperSymbolQuote[]): PaperAccount[] {
    const st = loadState();
    const idRef = { value: st.nextId };
    const res = markAndEvaluateAccounts(st.accounts, quotes, true, idRef);
    if (res.changed) {
      saveState({ nextId: idRef.value, accounts: res.accounts });
    }
    return res.accounts;
  },

  tick(quotes: PaperSymbolQuote[]): { accounts: PaperAccount[]; events: string[] } {
    const st = loadState();
    const idRef = { value: st.nextId };
    const res = markAndEvaluateAccounts(st.accounts, quotes, true, idRef);
    if (res.changed) {
      saveState({ nextId: idRef.value, accounts: res.accounts });
    }
    return { accounts: res.accounts, events: res.events };
  },

  create(
    input: {
      name: string;
      currency: "USD" | "GBP" | "EUR";
      starting_balance: number;
      leverage: number;
      daily_dd_limit_pct: number;
      max_dd_limit_pct: number;
      profit_target_pct: number;
    },
    quotes: PaperSymbolQuote[],
  ): PaperAccount[] {
    const st = loadState();
    if (st.accounts.length >= 10) {
      throw new Error("You may keep up to 10 anonymous demo accounts at once.");
    }
    const bal = Math.max(100, Math.min(10_000_000, Math.round(input.starting_balance * 100) / 100));
    const lev = Math.max(1, Math.min(2000, Math.round(input.leverage || 100)));
    const now = Date.now();
    const acct: PaperAccount = {
      id: st.nextId++,
      name: input.name.trim() || "Anonymous Practice",
      currency: input.currency,
      starting_balance: bal,
      balance: bal,
      equity: bal,
      floating_pnl: 0,
      margin_used: 0,
      free_margin: bal,
      margin_level_pct: 0,
      peak_equity: bal,
      day_start_equity: bal,
      daily_dd_pct: 0,
      max_dd_pct: 0,
      profit_pct: 0,
      leverage: lev,
      daily_dd_limit_pct: Math.max(0, Math.min(50, input.daily_dd_limit_pct || 0)),
      max_dd_limit_pct: Math.max(0, Math.min(90, input.max_dd_limit_pct || 0)),
      profit_target_pct: Math.max(0, Math.min(500, input.profit_target_pct || 0)),
      status: "active",
      unpriced: 0,
      positions: [],
      orders: [],
      markets: [],
      recent_trades: [],
      created_ms: now,
      updated_ms: now,
    };
    st.accounts.push(acct);
    saveState(st);
    return this.list(quotes);
  },

  update(
    id: number,
    input: {
      balance?: number;
      leverage?: number;
      daily_dd_limit_pct?: number;
      max_dd_limit_pct?: number;
      profit_target_pct?: number;
    },
    quotes: PaperSymbolQuote[],
  ): PaperAccount[] {
    const st = loadState();
    const idx = st.accounts.findIndex((a) => a.id === id);
    if (idx < 0) throw new Error("Account not found.");
    const cur = st.accounts[idx]!;
    const lev = input.leverage != null ? Math.max(1, Math.min(2000, Math.round(input.leverage))) : cur.leverage;
    const bal = input.balance != null ? Math.max(100, Math.min(10_000_000, Math.round(input.balance * 100) / 100)) : cur.balance;
    if (input.balance != null && this.list(quotes).find((a) => a.id === id)?.unpriced) {
      throw new Error("A position has no live price right now, so the balance can't be changed yet.");
    }
    const updated: Account = {
      ...cur,
      leverage: lev,
      starting_balance: input.balance != null ? bal : cur.starting_balance,
      balance: bal,
      peak_equity: input.balance != null ? bal : cur.peak_equity,
      day_start_equity: input.balance != null ? bal : cur.day_start_equity,
      status: input.balance != null ? "active" : cur.status,
      daily_dd_limit_pct: input.daily_dd_limit_pct ?? cur.daily_dd_limit_pct,
      max_dd_limit_pct: input.max_dd_limit_pct ?? cur.max_dd_limit_pct,
      profit_target_pct: input.profit_target_pct ?? cur.profit_target_pct,
      updated_ms: Date.now(),
    };
    st.accounts[idx] = updated;
    saveState(st);
    return this.list(quotes);
  },

  reset(id: number, quotes: PaperSymbolQuote[]): PaperAccount[] {
    const st = loadState();
    const idx = st.accounts.findIndex((a) => a.id === id);
    if (idx < 0) throw new Error("Account not found.");
    const cur = st.accounts[idx]!;
    st.accounts[idx] = {
      ...cur,
      balance: cur.starting_balance,
      equity: cur.starting_balance,
      floating_pnl: 0,
      margin_used: 0,
      free_margin: cur.starting_balance,
      margin_level_pct: 0,
      peak_equity: cur.starting_balance,
      day_start_equity: cur.starting_balance,
      daily_dd_pct: 0,
      max_dd_pct: 0,
      profit_pct: 0,
      status: "active",
      positions: [],
      updated_ms: Date.now(),
    };
    saveState(st);
    return this.list(quotes);
  },

  placeOrder(
    accountId: number,
    input: { symbol: string; side: "buy" | "sell"; volume?: number; risk_pct?: number; sl?: number; tp?: number; comment?: string },
    quotes: PaperSymbolQuote[],
  ): PaperAccount[] {
    const accounts = this.list(quotes);
    const st = loadState();
    const idx = accounts.findIndex((a) => a.id === accountId);
    if (idx < 0) throw new Error("Paper account not found.");
    const acct = accounts[idx]!;
    if (acct.status === "breached") {
      throw new Error("PropGuard drawdown limit breached — reset the account to continue practising.");
    }
    const { q, perUnit } = priced(input.symbol, acct.currency, quotes);
    if (acct.unpriced > 0) {
      throw new Error("An open position has no live price right now, so free margin isn't known. Try again when its market is open.");
    }
    const { bid, ask } = q;
    const fill = input.side === "buy" ? ask : bid;
    // Neither is demanded; one that is given must be on its own side of the price.
    const sl = input.sl ?? 0, tp = input.tp ?? 0, up = input.side === "buy" ? 1 : -1;
    if ((sl > 0 && (fill - sl) * up <= 0) || (tp > 0 && (tp - fill) * up <= 0)) {
      throw new Error(
        input.side === "buy"
          ? "For a buy, the stop goes below the price and the target above it."
          : "For a sell, the stop goes above the price and the target below it.",
      );
    }
    // As it was sent, or refused: never moved into the range.
    let volume = input.volume ?? 0;
    const wrong = input.volume ? sizeProblem(volume, { volumeMin: 0.01, volumeStep: 0.01, volumeMax: 100 }) : null;
    if (wrong) throw new Error(wrong);
    if (!input.volume) {
      if (!(sl > 0)) throw new Error("Sizing by risk needs a stop. Add one, or choose a size in lots.");
      volume = lotsForRisk(perUnit, acct.equity, input.risk_pct ?? 0, fill, sl);
      if (volume < 0.01) {
        throw new Error("Stop distance is too wide for that risk % on this balance (minimum 0.01 lots).");
      }
      if (volume > 100) throw new Error(riskOverMost(volume, 100));
    }
    const marginRequired = marginFor(perUnit, volume, fill, acct.leverage || 100);
    if (marginRequired > acct.free_margin) {
      throw new Error(
        `Insufficient free margin: ${volume.toFixed(2)} lots of ${q.symbol} requires ${acct.currency} ${marginRequired.toFixed(2)} at 1:${acct.leverage}, but only ${acct.currency} ${acct.free_margin.toFixed(2)} is free.`,
      );
    }
    const pos: PaperPosition = {
      id: st.nextId++,
      account_id: acct.id,
      symbol: q.symbol,
      side: input.side,
      volume,
      entry_price: fill,
      mark_price: input.side === "buy" ? bid : ask,
      sl,
      tp,
      floating_pnl: pnlFor(perUnit, input.side, volume, fill, input.side === "buy" ? bid : ask),
      margin_used: marginRequired,
      opened_ms: Date.now(),
      comment: (input.comment ?? "").trim().slice(0, 120),
    };
    accounts[idx] = { ...acct, positions: [pos, ...acct.positions], updated_ms: Date.now() };
    saveState({ nextId: st.nextId, accounts });
    return this.list(quotes);
  },

  moveToBreakeven(accountId: number, posId: number, quotes: PaperSymbolQuote[]): PaperAccount[] {
    const st = loadState();
    const idx = st.accounts.findIndex((a) => a.id === accountId);
    if (idx < 0) throw new Error("Account not found.");
    const acct = st.accounts[idx]!;
    const pos = acct.positions.find((p) => p.id === posId);
    if (!pos) throw new Error("Position not found.");
    const { q } = priced(pos.symbol, acct.currency, quotes);
    if (pos.side === "buy" ? q.bid <= pos.entry_price : q.ask >= pos.entry_price) {
      throw new Error("This trade is not in profit, so its stop can't go to breakeven yet.");
    }
    st.accounts[idx] = {
      ...acct,
      positions: acct.positions.map((p) => (p.id === posId ? { ...p, sl: p.entry_price } : p)),
      updated_ms: Date.now(),
    };
    saveState(st);
    return this.list(quotes);
  },

  closePosition(accountId: number, posId: number, closePct: number, reason: string, quotes: PaperSymbolQuote[]): PaperAccount[] {
    const st = loadState();
    const idx = st.accounts.findIndex((a) => a.id === accountId);
    if (idx < 0) throw new Error("Account not found.");
    const acct = st.accounts[idx]!;
    const pos = acct.positions.find((p) => p.id === posId);
    if (!pos) throw new Error("Position not found.");
    const { q, perUnit } = priced(pos.symbol, acct.currency, quotes);
    const { bid, ask } = q;
    const exit = pos.side === "buy" ? bid : ask;
    const frac = Math.max(10, Math.min(100, closePct)) / 100;
    const closeVol = frac >= 0.99 ? pos.volume : Math.max(0.01, Math.floor(pos.volume * frac * 100) / 100);
    const remVol = Math.round((pos.volume - closeVol) * 100) / 100;
    const pnl = pnlFor(perUnit, pos.side, closeVol, pos.entry_price, exit);
    const riskDist = pos.sl > 0 ? Math.abs(pos.entry_price - pos.sl) : 0;
    const rMult =
      riskDist > 0
        ? Math.round(((pos.side === "buy" ? exit - pos.entry_price : pos.entry_price - exit) / riskDist) * 100) / 100
        : 0;
    const trade: PaperTrade = {
      id: st.nextId++,
      account_id: acct.id,
      symbol: pos.symbol,
      side: pos.side,
      volume: closeVol,
      entry_price: pos.entry_price,
      exit_price: exit,
      sl: pos.sl,
      tp: pos.tp,
      pnl,
      r_multiple: rMult,
      reason,
      opened_ms: pos.opened_ms,
      closed_ms: Date.now(),
    };
    const nextPositions =
      remVol >= 0.01
        ? acct.positions.map((p) => (p.id === posId ? { ...p, volume: remVol } : p))
        : acct.positions.filter((p) => p.id !== posId);
    st.accounts[idx] = {
      ...acct,
      balance: Math.round((acct.balance + pnl) * 100) / 100,
      positions: nextPositions,
      recent_trades: [trade, ...acct.recent_trades].slice(0, 40),
      updated_ms: Date.now(),
    };
    saveState(st);
    return this.list(quotes);
  },
};
