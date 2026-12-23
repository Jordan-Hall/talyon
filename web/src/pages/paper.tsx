import { useEffect, useMemo, useRef, useState } from "react";
import { useApp } from "../app/context";
import { navigate } from "../app/router";
import {
  fetchPublicQuotes,
  PaperApi,
  subscribePublicTicks,
  type PaperAccount,
  type PaperSymbolQuote,
} from "../api/paper";
import { AnonPaperStore, liveQuote, lotsForRisk, marginFor, markAndEvaluateAccounts, moneyPerUnit } from "../api/anonPaper";
import { ErrorNote, Loading, Page } from "../ui/ui";
import "./training.css";
import "./paper.css";
import { DEFAULT_MARKET } from "../trading/markets";

const ATM_RISK_PRESETS = [
  { id: "prop", label: "Prop Safe 0.25%", pct: 0.25 },
  { id: "scalp", label: "Scalp 0.50%", pct: 0.5 },
  { id: "intraday", label: "Intraday 1.00%", pct: 1.0 },
] as const;

const LEVERAGE_PRESETS = [10, 30, 50, 100, 200, 500, 1000] as const;

function estimateOrderPreview(
  quote: PaperSymbolQuote | undefined,
  perUnit: number | null,
  equity: number,
  leverage: number,
  riskPct: number | null,
  lotsTyped: number,
  slDistRaw: number,
): { lots: number; margin: number; riskCash: number | null } | null {
  const stop = slDistRaw > 0;
  if (!quote || perUnit === null || equity <= 0 || leverage <= 0 || (riskPct !== null && !stop)) return null;
  const lots = riskPct !== null ? lotsForRisk(perUnit, equity, riskPct, quote.ask, quote.ask - slDistRaw) : lotsTyped;
  if (!(lots > 0)) return null;
  return { lots, margin: marginFor(perUnit, lots, quote.ask, leverage), riskCash: stop ? lots * slDistRaw * perUnit : null };
}

/** A price as its market writes it. */
const px = (v: number) => v.toFixed(v < 10 ? 5 : v < 1000 ? 3 : 2);

const ACCOUNT_PRESETS = [
  {
    label: "10k Personal Practice",
    name: "10k Personal Practice",
    balance: 10_000,
    dailyDd: 0,
    maxDd: 0,
    target: 0,
  },
  {
    label: "100k Prop Challenge (5% / 10%)",
    name: "100k Prop Challenge",
    balance: 100_000,
    dailyDd: 5,
    maxDd: 10,
    target: 8,
  },
  {
    label: "50k Prop Evaluation (4% / 8%)",
    name: "50k Prop Evaluation",
    balance: 50_000,
    dailyDd: 4,
    maxDd: 8,
    target: 8,
  },
] as const;

export function PaperPage() {
  const { hub, user } = useApp();
  const isAnon = !user;
  const api = useMemo(() => new PaperApi(hub), [hub]);

  const [accounts, setAccounts] = useState<PaperAccount[]>([]);
  const [symbols, setSymbols] = useState<PaperSymbolQuote[]>([]);
  const [streamLive, setStreamLive] = useState(false);
  const [tickCount, setTickCount] = useState(0);
  const symbolsRef = useRef<PaperSymbolQuote[]>([]);
  const [selectedId, setSelectedId] = useState<number>(0);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  // Create account form
  const [showCreate, setShowCreate] = useState(false);
  const [newName, setNewName] = useState("100k Prop Challenge");
  const [newCurrency, setNewCurrency] = useState<"USD" | "GBP" | "EUR">("USD");
  const [newBalance, setNewBalance] = useState("100000");
  const [newLeverage, setNewLeverage] = useState("100");
  const [newDailyDd, setNewDailyDd] = useState("5");
  const [newMaxDd, setNewMaxDd] = useState("10");
  const [newTarget, setNewTarget] = useState("8");

  // Edit active account balance & leverage
  const [showEdit, setShowEdit] = useState(false);
  const [editBalance, setEditBalance] = useState("");
  const [editLeverage, setEditLeverage] = useState("100");
  const [editDailyDd, setEditDailyDd] = useState("0");
  const [editMaxDd, setEditMaxDd] = useState("0");
  const [editTarget, setEditTarget] = useState("0");

  // Order ticket state
  const [orderSymbol, setOrderSymbol] = useState(DEFAULT_MARKET);
  const [riskPct, setRiskPct] = useState(0.5);
  const [byRisk, setByRisk] = useState(false);
  const [lots, setLots] = useState("0.10");
  // Empty is none: a stop and target are the trader's own choice.
  const [slDist, setSlDist] = useState("");
  const [tpDist, setTpDist] = useState("");
  const [comment, setComment] = useState("");

  const applyQuotes = (nextQuotes: PaperSymbolQuote[]) => {
    symbolsRef.current = nextQuotes;
    setSymbols(nextQuotes);
    if (isAnon) {
      const res = AnonPaperStore.tick(nextQuotes);
      setAccounts(res.accounts);
      if (res.events.length > 0) setNotice(res.events[0]!);
    } else {
      // Smoothly re-mark signed-in open positions on every incoming tick while gd-hub handles 24/7 SL/TP.
      setAccounts((prev) =>
        prev.length > 0 ? markAndEvaluateAccounts(prev, nextQuotes, false).accounts : prev,
      );
    }
  };

  const reload = async () => {
    setLoading(true);
    setError(null);
    try {
      if (isAnon) {
        let quotes = symbolsRef.current;
        try {
          const fetched = await fetchPublicQuotes();
          quotes = fetched;
          symbolsRef.current = fetched;
          setSymbols(fetched);
        } catch {
          // the stream sends them when it connects
        }
        const localAccts = AnonPaperStore.list(quotes);
        setAccounts(localAccts);
        if (localAccts.length > 0 && !localAccts.some((a) => a.id === selectedId)) {
          setSelectedId(localAccts[0]!.id);
        }
      } else {
        const res = await api.list();
        setAccounts(res.accounts);
        symbolsRef.current = res.symbols;
        setSymbols(res.symbols);
        if (res.accounts.length > 0 && !res.accounts.some((a) => a.id === selectedId)) {
          setSelectedId(res.accounts[0]!.id);
        }
        if (res.accounts.length === 0) {
          setShowCreate(true);
        }
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not load paper practice accounts.");
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void reload();
    // Free real-time tick-by-tick SSE stream (works anonymously AND when signed in).
    const unsub = subscribePublicTicks({
      onStatus: (ok) => setStreamLive(ok),
      onSnapshot: (snap) => {
        applyQuotes(snap);
      },
      onTick: (tick) => {
        setTickCount((c) => c + 1);
        const known = symbolsRef.current.find((s) => s.symbol === tick.symbol);
        // A market that has just opened comes with the next refresh, with its contract size.
        if (!known) return;
        const merged = symbolsRef.current.map((s) =>
          s === known ? { ...s, ...tick, note: tick.note ?? "" } : s,
        );
        applyQuotes(merged);
      },
    });

    // Cloud sync heartbeat for signed-in accounts (picks up 24/7 server-side SL/TP fills)
    // and the quotes, so a market that closed stops showing its last one.
    const timer = window.setInterval(() => {
      if (document.visibilityState !== "visible") return;
      if (!isAnon) {
        void api
          .list()
          .then((res) => {
            setAccounts(res.accounts);
            symbolsRef.current = res.symbols;
            setSymbols(res.symbols);
          })
          .catch(() => {});
      } else {
        // A failed refresh still drops the quotes that have gone old.
        void fetchPublicQuotes().catch(() => symbolsRef.current).then(applyQuotes);
      }
    }, 8_000);
    return () => {
      unsub();
      window.clearInterval(timer);
    };
  }, [api, isAnon]);

  const active = accounts.find((a) => a.id === selectedId) ?? accounts[0] ?? null;
  const quote = liveQuote(orderSymbol, symbols);
  const sourceLabel = !quote
    ? "No live price"
    : quote.note ||
      (quote.source === "live_broker_feed"
        ? "Live broker price (MT5)"
        : quote.source.startsWith("commercial")
          ? "Licensed live price"
          : "Live market price");
  const orderPreview = active
    ? estimateOrderPreview(quote, moneyPerUnit(orderSymbol, active.currency, symbols), active.equity, active.leverage || 100, byRisk ? riskPct : null, Number(lots), Number(slDist))
    : null;

  const openEditFor = (acct: PaperAccount) => {
    setEditBalance(String(acct.balance));
    setEditLeverage(String(acct.leverage || 100));
    setEditDailyDd(String(acct.daily_dd_limit_pct));
    setEditMaxDd(String(acct.max_dd_limit_pct));
    setEditTarget(String(acct.profit_target_pct));
    setShowCreate(false);
    setShowEdit((v) => !v);
  };

  const handleUpdateAccount = async () => {
    if (!active) return;
    const bal = Number(editBalance);
    const lev = Math.round(Number(editLeverage));
    if (!Number.isFinite(bal) || bal < 100 || bal > 10_000_000) {
      setError("Account balance must be between 100 and 10,000,000.");
      return;
    }
    if (!Number.isFinite(lev) || lev < 1 || lev > 2000) {
      setError("Leverage must be between 1:1 and 1:2000.");
      return;
    }
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const payload = {
        balance: bal,
        leverage: lev,
        daily_dd_limit_pct: Math.max(0, Number(editDailyDd) || 0),
        max_dd_limit_pct: Math.max(0, Number(editMaxDd) || 0),
        profit_target_pct: Math.max(0, Number(editTarget) || 0),
      };
      const nextAccts = isAnon
        ? AnonPaperStore.update(active.id, payload, symbolsRef.current)
        : (await api.update(active.id, payload)).accounts;
      setAccounts(nextAccts);
      setShowEdit(false);
      setNotice(`Updated "${active.name}" to ${active.currency} ${bal.toLocaleString()} at 1:${lev} leverage.`);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not update account settings.");
    } finally {
      setBusy(false);
    }
  };

  const handleCreate = async () => {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const lev = Math.max(1, Math.min(2000, Math.round(Number(newLeverage) || 100)));
      const payload = {
        name: newName.trim() || "Paper Practice",
        currency: newCurrency,
        starting_balance: Number(newBalance) || 10_000,
        leverage: lev,
        daily_dd_limit_pct: Number(newDailyDd) || 0,
        max_dd_limit_pct: Number(newMaxDd) || 0,
        profit_target_pct: Number(newTarget) || 0,
      };
      const nextAccts = isAnon
        ? AnonPaperStore.create(payload, symbolsRef.current)
        : (await api.create(payload)).accounts;
      setAccounts(nextAccts);
      const newest = nextAccts[nextAccts.length - 1];
      if (newest) setSelectedId(newest.id);
      setShowCreate(false);
      setNotice(`Paper practice account created (1:${lev} leverage).`);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not create account.");
    } finally {
      setBusy(false);
    }
  };

  const handleOrder = async (side: "buy" | "sell") => {
    if (!active || !quote) return;
    const sDist = Number(slDist || 0);
    const tDist = Number(tpDist || 0);
    if (!(sDist >= 0) || !(tDist >= 0)) {
      setError("The stop and target distances must be numbers.");
      return;
    }
    if (byRisk && !sDist) {
      setError("Sizing by risk needs a stop distance. Add one, or choose a size in lots.");
      return;
    }
    const entry = side === "buy" ? quote.ask : quote.bid;
    const up = side === "buy" ? 1 : -1;
    const sl = sDist ? Number((entry - up * sDist).toFixed(5)) : 0;
    const tp = tDist ? Number((entry + up * tDist).toFixed(5)) : 0;
    const order = { symbol: quote.symbol, side, ...(byRisk ? { risk_pct: riskPct } : { volume: Number(lots) }), ...(sl ? { sl } : {}), ...(tp ? { tp } : {}), comment };

    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const nextAccts = isAnon
        ? AnonPaperStore.placeOrder(active.id, order, symbolsRef.current)
        : (await api.placeOrder(active.id, order)).accounts;
      setAccounts(nextAccts);
      setNotice(`${side === "buy" ? "▲ Bought" : "▼ Sold"} ${quote.symbol}, ${sl ? `stop ${px(sl)}` : "no stop"}, ${tp ? `target ${px(tp)}` : "no target"}.`);
      setComment("");
    } catch (e) {
      setError(e instanceof Error ? e.message : "Order refused.");
    } finally {
      setBusy(false);
    }
  };

  const handleBe = async (posId: number) => {
    if (!active) return;
    setBusy(true);
    setError(null);
    try {
      const nextAccts = isAnon
        ? AnonPaperStore.moveToBreakeven(active.id, posId, symbolsRef.current)
        : (await api.modifyPosition(active.id, posId, { move_to_be: true })).accounts;
      setAccounts(nextAccts);
      setNotice(`Moved position #${posId} Stop Loss to Breakeven.`);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not move to breakeven.");
    } finally {
      setBusy(false);
    }
  };

  const handleClose = async (posId: number, closePct: number) => {
    if (!active) return;
    setBusy(true);
    setError(null);
    try {
      const reason = closePct < 100 ? `Partial ${closePct}%` : "Manual close";
      const nextAccts = isAnon
        ? AnonPaperStore.closePosition(active.id, posId, closePct, reason, symbolsRef.current)
        : (await api.closePosition(active.id, posId, { close_pct: closePct, reason })).accounts;
      setAccounts(nextAccts);
      setNotice(`Closed ${closePct}% of position #${posId}.`);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not close position.");
    } finally {
      setBusy(false);
    }
  };

  const handleReset = async () => {
    if (!active) return;
    setBusy(true);
    setError(null);
    try {
      const nextAccts = isAnon
        ? AnonPaperStore.reset(active.id, symbolsRef.current)
        : (await api.reset(active.id)).accounts;
      setAccounts(nextAccts);
      setNotice(`Reset "${active.name}" back to starting balance.`);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not reset account.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <Page
      title="Paper accounts"
      intro="Practise on real live prices with pretend money. No broker needed."
    >
      <div className="pp-shell">
        <div className="pp-card">
          <div className="pp-bar">
            <div className="pp-tabs">
              <span className="tr-pill tr-pill-active">
                {streamLive ? `Live prices (${tickCount} updates)` : "Connecting to live prices…"}
              </span>
              <span className="tr-pill">
                {isAnon ? "Anonymous Mode · Saved on This Device" : "Cloud Synced · 24/7 Server SL/TP"}
              </span>
              <span className="tr-pill">{symbols.length} markets priced now</span>
            </div>
            {isAnon && (
              <div className="pp-actions">
                <button
                  type="button"
                  className="tr-btn-secondary"
                  onClick={() => navigate("/sign-in")}
                >
                  Sign in to Sync 24/7 Cloud (Optional)
                </button>
              </div>
            )}
          </div>
          {isAnon && (
            <p className="tr-note">
              You are trading completely anonymously — no email, no broker KYC, no demo expiry. Your balance, custom leverage, open positions, and trade log stay privately in this browser until you choose to sign in or connect a broker demo.
            </p>
          )}
        </div>
        <div className="pp-bar">
          <div className="pp-tabs">
            {accounts.map((a) => (
              <button
                key={a.id}
                type="button"
                className={active?.id === a.id ? "tr-pill tr-pill-active" : "tr-pill"}
                onClick={() => setSelectedId(a.id)}
              >
                {a.name} ({a.currency} {a.equity.toLocaleString()})
              </button>
            ))}
          </div>
          <div className="pp-actions">
            <button
              type="button"
              className="tr-btn-primary"
              onClick={() => {
                setShowEdit(false);
                setShowCreate((v) => !v);
              }}
            >
              {showCreate ? "Hide New Account" : "+ New Paper Account"}
            </button>
            {active && (
              <>
                <button
                  type="button"
                  className="tr-btn-secondary"
                  disabled={busy}
                  onClick={() => openEditFor(active)}
                >
                  {showEdit ? "Close Settings" : "Edit Balance & Leverage"}
                </button>
                <button
                  type="button"
                  className="tr-btn-secondary"
                  disabled={busy}
                  onClick={handleReset}
                >
                  Reset Account
                </button>
              </>
            )}
          </div>
        </div>

        <ErrorNote message={error} />
        {notice && <p className="tr-note">{notice}</p>}
        {loading && <Loading what="paper practice accounts" />}

        {showCreate && (
          <section className="pp-card">
            <h3>Create Paper Practice or Prop Challenge Account</h3>
            <div className="pp-tabs">
              {ACCOUNT_PRESETS.map((p) => (
                <button
                  key={p.label}
                  type="button"
                  className="tr-pill"
                  onClick={() => {
                    setNewName(p.name);
                    setNewBalance(String(p.balance));
                    setNewDailyDd(String(p.dailyDd));
                    setNewMaxDd(String(p.maxDd));
                    setNewTarget(String(p.target));
                  }}
                >
                  {p.label}
                </button>
              ))}
            </div>
            <div className="tr-form-grid">
              <label className="tr-field">
                <span>Account Name</span>
                <input value={newName} onChange={(e) => setNewName(e.target.value)} />
              </label>
              <label className="tr-field">
                <span>Currency</span>
                <select
                  value={newCurrency}
                  onChange={(e) => setNewCurrency(e.target.value as "USD" | "GBP" | "EUR")}
                >
                  <option value="USD">USD</option>
                  <option value="GBP">GBP</option>
                  <option value="EUR">EUR</option>
                </select>
              </label>
              <label className="tr-field">
                <span>Starting Balance</span>
                <input type="number" min="100" max="10000000" step="any" value={newBalance} onChange={(e) => setNewBalance(e.target.value)} />
              </label>
              <label className="tr-field">
                <span>Leverage (1 : N)</span>
                <input type="number" min="1" max="2000" step="1" value={newLeverage} onChange={(e) => setNewLeverage(e.target.value)} />
              </label>
              <label className="tr-field">
                <span>Daily DD Limit (%)</span>
                <input type="number" step="0.5" value={newDailyDd} onChange={(e) => setNewDailyDd(e.target.value)} />
              </label>
              <label className="tr-field">
                <span>Max DD Limit (%)</span>
                <input type="number" step="0.5" value={newMaxDd} onChange={(e) => setNewMaxDd(e.target.value)} />
              </label>
              <label className="tr-field">
                <span>Profit Target (%)</span>
                <input type="number" step="0.5" value={newTarget} onChange={(e) => setNewTarget(e.target.value)} />
              </label>
            </div>
            <div className="pp-tabs">
              {LEVERAGE_PRESETS.map((lev) => (
                <button
                  key={lev}
                  type="button"
                  className={Number(newLeverage) === lev ? "tr-pill tr-pill-active" : "tr-pill"}
                  onClick={() => setNewLeverage(String(lev))}
                >
                  1:{lev}
                </button>
              ))}
            </div>
            <button
              type="button"
              className="tr-btn-primary"
              disabled={busy}
              onClick={handleCreate}
            >
              {busy ? "Creating…" : "Create Account"}
            </button>
          </section>
        )}

        {showEdit && active && (
          <section className="pp-card">
            <h3>Edit Balance &amp; Leverage — {active.name}</h3>
            <div className="pp-tabs">
              {LEVERAGE_PRESETS.map((lev) => (
                <button
                  key={lev}
                  type="button"
                  className={Number(editLeverage) === lev ? "tr-pill tr-pill-active" : "tr-pill"}
                  onClick={() => setEditLeverage(String(lev))}
                >
                  1:{lev}
                </button>
              ))}
            </div>
            <div className="tr-form-grid">
              <label className="tr-field">
                <span>Account Balance ({active.currency})</span>
                <input
                  type="number"
                  min="100"
                  max="10000000"
                  step="any"
                  value={editBalance}
                  onChange={(e) => setEditBalance(e.target.value)}
                />
              </label>
              <label className="tr-field">
                <span>Leverage (1 : N)</span>
                <input
                  type="number"
                  min="1"
                  max="2000"
                  step="1"
                  value={editLeverage}
                  onChange={(e) => setEditLeverage(e.target.value)}
                />
              </label>
              <label className="tr-field">
                <span>Daily DD Limit (%)</span>
                <input type="number" step="0.5" value={editDailyDd} onChange={(e) => setEditDailyDd(e.target.value)} />
              </label>
              <label className="tr-field">
                <span>Max DD Limit (%)</span>
                <input type="number" step="0.5" value={editMaxDd} onChange={(e) => setEditMaxDd(e.target.value)} />
              </label>
              <label className="tr-field">
                <span>Profit Target (%)</span>
                <input type="number" step="0.5" value={editTarget} onChange={(e) => setEditTarget(e.target.value)} />
              </label>
            </div>
            <div className="pp-actions">
              <button
                type="button"
                className="tr-btn-primary"
                disabled={busy}
                onClick={handleUpdateAccount}
              >
                {busy ? "Saving…" : "Save Balance & Leverage"}
              </button>
              <button
                type="button"
                className="tr-btn-ghost"
                disabled={busy}
                onClick={() => setShowEdit(false)}
              >
                Cancel
              </button>
            </div>
          </section>
        )}

        {active && active.unpriced > 0 && (
          <p className="tr-note">
            {active.unpriced === 1 ? "One open position has" : `${active.unpriced} open positions have`} no live price right
            now. Equity leaves {active.unpriced === 1 ? "it" : "them"} out and no limit is judged until the market is open.
          </p>
        )}
        {active && (
          <>
            <section className="pp-metrics">
              <div className="pp-metric">
                <strong>
                  {active.currency} {active.equity.toLocaleString(undefined, { minimumFractionDigits: 2 })}
                </strong>
                <span>Equity (Balance {active.balance.toLocaleString()})</span>
              </div>
              <div className="pp-metric">
                <strong className={active.floating_pnl >= 0 ? "pp-pos-good" : "pp-pos-bad"}>
                  {active.floating_pnl >= 0 ? "+" : ""}
                  {active.floating_pnl.toFixed(2)}
                </strong>
                <span>Floating P&amp;L</span>
              </div>
              <div className="pp-metric">
                <strong className={active.profit_pct >= 0 ? "pp-pos-good" : "pp-pos-bad"}>
                  {active.profit_pct >= 0 ? "+" : ""}
                  {active.profit_pct.toFixed(2)}%
                </strong>
                <span>
                  Return {active.profit_target_pct > 0 ? `(Target ${active.profit_target_pct}%)` : ""}
                </span>
              </div>
              <div className="pp-metric">
                <strong>{active.daily_dd_pct.toFixed(2)}%</strong>
                <span>
                  Daily DD {active.daily_dd_limit_pct > 0 ? `/ ${active.daily_dd_limit_pct}%` : "(No limit)"}
                </span>
              </div>
              <div className="pp-metric">
                <strong>{active.max_dd_pct.toFixed(2)}%</strong>
                <span>
                  Max DD {active.max_dd_limit_pct > 0 ? `/ ${active.max_dd_limit_pct}%` : "(No limit)"}
                </span>
              </div>
              <div className="pp-metric">
                <strong>1:{active.leverage}</strong>
                <span>Leverage</span>
              </div>
              <div className="pp-metric">
                <strong>
                  {active.currency} {active.margin_used.toLocaleString(undefined, { minimumFractionDigits: 2 })}
                </strong>
                <span>
                  Used Margin {active.margin_level_pct > 0 ? `(${active.margin_level_pct.toFixed(0)}% lvl)` : ""}
                </span>
              </div>
              <div className="pp-metric">
                <strong>
                  {active.currency} {active.free_margin.toLocaleString(undefined, { minimumFractionDigits: 2 })}
                </strong>
                <span>Free Margin</span>
              </div>
              <div className="pp-metric">
                <strong>{active.status.toUpperCase()}</strong>
                <span>PropGuard Status</span>
              </div>
            </section>

            <div className="pp-grid">
              <section className="pp-card">
                <div className="pp-bar">
                  <h3>New order</h3>
                  <span className="tr-badge">{sourceLabel}</span>
                </div>
                {quote && (
                  <p className="tr-muted">
                    {quote.symbol} · Bid <strong>{px(quote.bid)}</strong> / Ask <strong>{px(quote.ask)}</strong> ·{" "}
                    {isAnon ? "Stops and targets run while this page is open" : "The server runs stops and targets 24/7"}
                  </p>
                )}
                {!quote && <p className="tr-muted">{orderSymbol} has no live price right now.</p>}
                <div className="tr-form-grid">
                  <label className="tr-field">
                    <span>Symbol</span>
                    <select
                      value={orderSymbol}
                      onChange={(e) => {
                        setOrderSymbol(e.target.value);
                        // A distance in one market means nothing in the next.
                        setSlDist("");
                        setTpDist("");
                      }}
                    >
                      {!symbols.some((s) => s.symbol === orderSymbol) && (
                        <option value={orderSymbol}>{orderSymbol} (no live price)</option>
                      )}
                      {symbols.map((s) => (
                        <option key={s.symbol} value={s.symbol}>
                          {s.symbol} ({px(s.price)})
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="tr-field">
                    <span>Stop distance (optional)</span>
                    <input type="number" step="any" value={slDist} onChange={(e) => setSlDist(e.target.value)} />
                  </label>
                  <label className="tr-field">
                    <span>Target distance (optional)</span>
                    <input type="number" step="any" value={tpDist} onChange={(e) => setTpDist(e.target.value)} />
                  </label>
                  {!byRisk && (
                    <label className="tr-field">
                      <span>Size in lots</span>
                      <input type="number" step="0.01" min="0.01" value={lots} onChange={(e) => setLots(e.target.value)} />
                    </label>
                  )}
                </div>
                <div className="pp-tabs">
                  <button type="button" className={byRisk ? "tr-pill" : "tr-pill tr-pill-active"} aria-pressed={!byRisk} onClick={() => setByRisk(false)}>
                    Size in lots
                  </button>
                  {ATM_RISK_PRESETS.map((p) => (
                    <button
                      key={p.id}
                      type="button"
                      className={byRisk && riskPct === p.pct ? "tr-pill tr-pill-active" : "tr-pill"}
                      aria-pressed={byRisk && riskPct === p.pct}
                      onClick={() => {
                        setByRisk(true);
                        setRiskPct(p.pct);
                      }}
                    >
                      {p.label}
                    </button>
                  ))}
                </div>
                <label className="tr-field">
                  <span>Setup Note (optional)</span>
                  <input
                    placeholder="e.g. London sweep + H1 BOS retest"
                    value={comment}
                    onChange={(e) => setComment(e.target.value)}
                  />
                </label>
                {orderPreview && (
                  <p className="tr-muted">
                    Est. size: <strong>{orderPreview.lots.toFixed(2)} lots</strong> · Risk:{" "}
                    <strong>
                      {orderPreview.riskCash === null ? "no stop set" : `${active.currency} ${orderPreview.riskCash.toFixed(2)}`}
                    </strong>{" "}
                    · Req. margin @ 1:{active.leverage}:{" "}
                    <strong className={orderPreview.margin > active.free_margin ? "pp-pos-bad" : ""}>
                      {active.currency} {orderPreview.margin.toFixed(2)}
                    </strong>{" "}
                    (Free: {active.currency} {active.free_margin.toFixed(2)})
                  </p>
                )}
                <div className="pp-actions">
                  <button
                    type="button"
                    className="tr-btn-buy"
                    disabled={busy || !quote || active.status === "breached"}
                    onClick={() => handleOrder("buy")}
                  >
                    ▲ Buy {orderSymbol} {quote ? `@ ${px(quote.ask)}` : "—"}
                  </button>
                  <button
                    type="button"
                    className="tr-btn-sell"
                    disabled={busy || !quote || active.status === "breached"}
                    onClick={() => handleOrder("sell")}
                  >
                    ▼ Sell {orderSymbol} {quote ? `@ ${px(quote.bid)}` : "—"}
                  </button>
                </div>
              </section>

              <section className="pp-card">
                <h3>Open Paper Positions ({active.positions.length})</h3>
                {active.positions.length === 0 ? (
                  <p className="tr-muted">No trades are open.</p>
                ) : (
                  <div className="pp-table-wrap">
                    <table className="pp-table">
                      <thead>
                        <tr>
                          <th>Symbol</th>
                          <th>Side</th>
                          <th>Lots</th>
                          <th>Entry</th>
                          <th>Margin</th>
                          <th>SL / TP</th>
                          <th>P&amp;L</th>
                          <th>Actions</th>
                        </tr>
                      </thead>
                      <tbody>
                        {active.positions.map((pos) => (
                          <tr key={pos.id}>
                            <td><strong>{pos.symbol}</strong></td>
                            <td>{pos.side.toUpperCase()}</td>
                            <td>{pos.volume.toFixed(2)}</td>
                            <td>{px(pos.entry_price)}</td>
                            <td>{pos.margin_used.toFixed(2)}</td>
                            <td>
                              {pos.sl ? px(pos.sl) : "none"} / {pos.tp ? px(pos.tp) : "none"}
                            </td>
                            <td className={pos.floating_pnl === null ? "" : pos.floating_pnl >= 0 ? "pp-pos-good" : "pp-pos-bad"}>
                              {pos.floating_pnl === null
                                ? "—"
                                : `${pos.floating_pnl >= 0 ? "+" : ""}${pos.floating_pnl.toFixed(2)}`}
                            </td>
                            <td>
                              <div className="pp-actions">
                                <button type="button" className="tr-btn-secondary" disabled={busy} onClick={() => handleBe(pos.id)}>
                                  BE
                                </button>
                                <button type="button" className="tr-btn-secondary" disabled={busy} onClick={() => handleClose(pos.id, 50)}>
                                  50%
                                </button>
                                <button type="button" className="tr-btn-ghost" disabled={busy} onClick={() => handleClose(pos.id, 100)}>
                                  Close
                                </button>
                              </div>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </section>
            </div>

            <section className="pp-card">
              <h3>Recent Closed Paper Trades ({active.recent_trades.length})</h3>
              {active.recent_trades.length === 0 ? (
                <p className="tr-muted">No closed trades yet on this account.</p>
              ) : (
                <div className="pp-table-wrap">
                  <table className="pp-table">
                    <thead>
                      <tr>
                        <th>Symbol</th>
                        <th>Side</th>
                        <th>Lots</th>
                        <th>Entry → Exit</th>
                        <th>R-Multiple</th>
                        <th>P&amp;L</th>
                        <th>Reason</th>
                      </tr>
                    </thead>
                    <tbody>
                      {active.recent_trades.map((tr) => (
                        <tr key={tr.id}>
                          <td><strong>{tr.symbol}</strong></td>
                          <td>{tr.side.toUpperCase()}</td>
                          <td>{tr.volume.toFixed(2)}</td>
                          <td>
                            {px(tr.entry_price)} → {px(tr.exit_price)}
                          </td>
                          <td>
                            {tr.r_multiple >= 0 ? "+" : ""}
                            {tr.r_multiple.toFixed(2)}R
                          </td>
                          <td className={tr.pnl >= 0 ? "pp-pos-good" : "pp-pos-bad"}>
                            {tr.pnl >= 0 ? "+" : ""}
                            {tr.pnl.toFixed(2)}
                          </td>
                          <td>{tr.reason}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </section>
          </>
        )}
      </div>
    </Page>
  );
}
