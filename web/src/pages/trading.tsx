import { keptWarning, sizeAgreed, useStopWarning } from "../chart/priceRange";
import { displayPrice, displayVolume, formatMoney } from "../trading/format";
import { siteOf } from "../api/types";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type FormEvent,
} from "react";
import { useApp } from "../app/context";
import {Link} from "../app/router";
import {
  Trading,
  accountMatches,
  resultDecoder,
  reviewedTrade,
  dealDecoder,
  barDecoder,
  jsonObjectDecoder,
  type CoreState,
  type Position,
  type PendingOrder,
  type Json,
} from "../api/trading";
import { array, unknownValue } from "../api/decode";
import { friendlyError } from "../api/http";
import {
  refusalSettles,
  intentKey,
  pendingIntent,
  rememberIntent,
  settleIntent,
  sizedVolume,
  wireText,
} from "../trading/intent";
import { mergedTrades } from "../trading/groups";
import { MergedTrades } from "../trading/MergedTrades";
import { BalanceWarning, UnfinishedOrders } from "../trading/UnfinishedOrders";
import { ConnectCard } from "../components/ConnectCard";
import { ModularGuardianPanel } from "../trading/ModularDeskPanels";
import { PageTitle } from "../app/PageTitle";
import { useDesk, useDeskLive } from "../trading/desk";
import { automates } from "../trading/desk-store";
import {
  TradingSettings,
  TradingSignals,
} from "../trading/panels";
import { StoredSettings } from "../trading/StoredSettings";
import { LowAccountOverrides, TradingCalendar } from "../trading/advanced";
import { AlertWatcher, PriceAlerts } from "../trading/alerts";
import { NewsReleaseNotices, useNewsNotices } from '../trading/news-notices';
import { TradeReviewPanel, type ReviewBarLoader } from "../trading/TradeReview";
import { closedTrades, historyWords, reviewFromDeals, signalTimeFor, type TradeReview } from "../trading/trade-replay";
import "../trading/trading.css";
import { DEFAULT_MARKETS } from "../trading/markets";

/**
 * The parts of the connected account, each opened from its own place in the
 * site's navigation: Trades is a tab, History and Signals sit inside those
 * pages, and the rest are menu entries. The chart is the Chart page.
 */
export type TradingSection =
  | "Trades"
  | "New order"
  | "History"
  | "Signals"
  | "Trade management"
  | "Guardian"
  | "Strategies"
  | "Calendar"
  | "Alerts";

/** What the page is called, as in the navigation. New order is an action on Trades. */
const SECTION_TITLE: Record<TradingSection, string> = {
  Trades: "Trades",
  "New order": "Trades",
  History: "Account history",
  Signals: "Channel settings",
  "Trade management": "Trade management",
  Guardian: "Account Guardian",
  Strategies: "Strategies",
  Calendar: "Calendar and news",
  Alerts: "Price alerts",
};

/** An order opened with a market and price already chosen, before the user adds a stop and target. */
interface OrderPrefill {
  symbol: string;
  kind: "buy_limit" | "sell_limit";
  price: number;
  words: string;
  nonce: number;
}

export function TradingPage(props: Parameters<typeof TradingWorkspace>[0] = {}) {
  const {hub} = useApp();
  const subscribe = useCallback((changed: () => void) => hub.session.subscribe(() => changed()), [hub]);
  const context = useSyncExternalStore(subscribe, () => hub.session.reviewContext);
  const lifetime = useRef({context, generation: 0});
  if (lifetime.current.context !== context) lifetime.current = {context, generation: lifetime.current.generation + 1};
  return <TradingWorkspace key={lifetime.current.generation} {...props}/>;
}

/** Whether an order was sent and never answered on this account. */
function useUnanswered(identityKey: string): [boolean, (pending: boolean) => void] {
  const [pending, setPending] = useState(() => !!pendingIntent(identityKey));
  useEffect(() => setPending(!!pendingIntent(identityKey)), [identityKey]);
  return [pending, setPending];
}

function TradingWorkspace({
  initialTab = "Trades",
  embedded = false,
}: {
  initialTab?: TradingSection;
  /** Shown inside another page (Signals, History), which already has the page's heading. */
  embedded?: boolean;
} = {}) {
  const { hub, user, brand } = useApp();
  const { desk, account, link, trading: api } = useDesk();
  const { state, execution, streaming, problem } = useDeskLive();
  const [busy, setBusy] = useState(false),
    [message, setMessage] = useState(""),
    [tab, setTab] = useState<TradingSection>(initialTab);
  const title = SECTION_TITLE[tab];
  const book = initialTab === "Trades" || initialTab === "New order";
  useEffect(() => {
    if (!embedded) document.title = `${title} · ${hub.brand}`;
  }, [hub.brand, title, embedded]);
  const identityKey = intentKey(hub.brand, user?.id ?? 0, account?.id ?? 0);
  const [pendingRequest, setPendingRequest] = useUnanswered(identityKey);
  useEffect(() => {
    const warn = (event: BeforeUnloadEvent) => {
      if (pendingRequest) event.preventDefault();
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [pendingRequest]);
  const mine = !!state && !!account && accountMatches(state, account);
  const noticeMode = mine ? state.account_mode : account?.mode;
  const news = useNewsNotices(hub.session.reviewContext, user && account ? JSON.stringify([hub.brand, user.id, account.id, account.login, account.server, noticeMode]) : null);
  useEffect(() => desk.listen((name, value) => {
    if (name === "news_released") news.receive(value);
  }), [desk, news.receive]);
  // An order with no answer is what the Trades page opens on. Other pages only point to it.
  useEffect(() => {
    const intent = book ? pendingIntent(identityKey) : undefined;
    setTab(intent ? (intent.kind === "trade" ? "Trades" : "New order") : initialTab);
  }, [identityKey, initialTab, book]);
  const report = useCallback((e: unknown) => {
    if (!(e instanceof DOMException && e.name === "AbortError")) setMessage(friendlyError(e));
  }, []);
  const refresh = desk.refresh;
  const ready = link.state === "on" && streaming && mine && state.engine.transport_up;
  // A market picked in Market watch opens the order ticket with it; the
  // ticket still shows the order before it is sent.
  const [ladderPrefill, setLadderPrefill] = useState<OrderPrefill | null>(null);
  const control = async (path: "/execution/pause" | "/execution/resume", body: unknown, done: string) => {
    setBusy(true);
    try {
      await desk.control(path, body);
      setMessage(done);
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  };
  const floatingPnl = state?.positions.reduce((sum, p) => sum + p.profit + p.swap + p.commission, 0) ?? 0;
  const watchlistSymbols = useMemo(() => {
    if (!state) return [];
    const ordered = new Set([...state.positions, ...state.orders].map((t) => t.symbol));
    for (const s of [...DEFAULT_MARKETS, ...Object.keys(state.specs)]) ordered.add(s);
    return [...ordered].filter((s) => s in state.specs).slice(0, 10);
  }, [state]);
  const stopped = execution?.account.hard_stop ?? null;
  const paused = execution?.account.paused === true || stopped !== null;
  if (!user)
    return (
      <section className="trading">
        <div className="trading-heading"><PageTitle>{title}</PageTitle></div>
        <p className="trading-subtitle">Sign in to connect your MT5 account.</p>
      </section>
    );
  return (
    <section className="trading">
      {/* Inside another page, that page already says what this is. */}
      {!embedded && <PageTitle>{title}</PageTitle>}
      {message && (
        <p role="status" className="trading-note">
          {message}
        </p>
      )}
      {automates(link) && <NewsReleaseNotices store={news.store} snapshot={news.snapshot} choices={tab === "Calendar"} />}
      {pendingRequest && !book && (
        <p role="alert" className="trading-alert-banner">
          An order has had no answer yet. <Link to="/trade">Check it in Trades</Link>.
        </p>
      )}
      {!account && tab === "Trade management" && <StoredSettings />}
      {!account && tab === "Calendar" ? (
        <TradingCalendar />
      ) : !account ? (
        <ConnectCard words={SECTION_NEEDS[tab]} />
      ) : (
        <>
          {state && <BalanceWarning api={api} words={state.warning} refresh={refresh} />}
          {state && <UnfinishedOrders api={api} orders={state.unfinished} refresh={refresh} />}
          {book && state && (
            <dl className="trading-metrics">
              <div>
                <dt>Balance</dt>
                <dd>{formatMoney(Number(state.balance), state.currency)}</dd>
              </div>
              <div>
                <dt>Equity</dt>
                <dd>{formatMoney(Number(state.equity), state.currency)}</dd>
              </div>
              <div>
                <dt>Open profit or loss</dt>
                <dd className={Math.abs(floatingPnl) < 0.005 ? "" : floatingPnl > 0 ? "is-pos" : "is-neg"}>
                  {signedResult(floatingPnl)} {state.currency}
                </dd>
              </div>
              <div>
                <dt>Free margin</dt>
                <dd>{formatMoney(Number(state.margin_free), state.currency)}</dd>
              </div>
            </dl>
          )}
          {!ready && (
            <p role="status" className="trading-alert-banner">
              {link.state === "reconnecting" ? "Reconnecting to your broker… " : problem ? `The account could not be read: ${problem} ` : "Reading the account… "}
              Nothing can be sent until it is back.
            </p>
          )}
          {stopped !== null && (
            <p role="alert" className="trading-alert-banner">New trades are stopped: {stopped}</p>
          )}
          {book && (
            <div className="trading-actions">
              {tab === "Trades" ? (
                <button
                  type="button"
                  className="btn-primary"
                  disabled={pendingRequest}
                  onClick={() => { setLadderPrefill(null); setTab("New order"); }}
                >
                  New order
                </button>
              ) : (
                <button type="button" disabled={pendingRequest} onClick={() => { setLadderPrefill(null); setTab("Trades"); }}>
                  Back to trades
                </button>
              )}
              <Link to={chartLink(state)} className="button">
                Open the chart
              </Link>
              <Link to="/rules" className="button">
                Your rules
              </Link>
              {automates(link) && execution && (
                <button
                  type="button"
                  disabled={!ready || busy}
                  onClick={() => void (paused
                    ? control("/execution/resume", { acknowledge: true }, "New trades are on again.")
                    : control("/execution/pause", { reason: "Paused from website" }, "New trades are paused. Open ones are still managed."))}
                >
                  {paused ? "Resume new trades" : "Pause new trades"}
                </button>
              )}
            </div>
          )}
          <div
            className={`trading-workspace ${tab === "New order" ? "trading-workspace-order" : ""} ${book ? "" : "is-single"}`}
          >
            <div className="trading-main-panel">
              <AlertWatcher api={api} state={state} report={report} />
              {state && tab === "Trades" && (
                <TradeBook
                  key={identityKey}
                  identityKey={identityKey}
                  api={api}
                  state={state}
                  ready={ready}
                  refresh={refresh}
                  report={report}
                  onPending={setPendingRequest}
                  trails={automates(link)}
                />
              )}
              {state && tab === "New order" && (
                <OrderForm
                  key={`${identityKey}:${ladderPrefill?.nonce ?? 0}`}
                  identityKey={identityKey}
                  api={api}
                  state={state}
                  ready={ready}
                  refresh={refresh}
                  report={report}
                  onPending={setPendingRequest}
                  prefill={ladderPrefill}
                />
              )}
              {tab === "History" && (
                <History api={api} state={state} report={report} />
              )}
              {tab === "Signals" && (
                <TradingSignals api={api} ready={ready} report={report} />
              )}
              {tab === "Alerts" && <PriceAlerts key={identityKey} api={api} state={state} report={report} brandName={siteOf(brand).name} />}
              {(tab === "Trade management" || tab === "Strategies") && !automates(link) && (
                <p className="notice">
                  {account.paper
                    ? "Set these up here. Paper accounts are traded by hand: nothing below runs on this one."
                    : "Set these up here. The phone and desktop apps run them while they are armed on this account; this browser doesn't."}
                </p>
              )}
              {(tab === "Trade management" || tab === "Strategies") && (
                <TradingSettings
                  key={`${identityKey}:${tab}`}
                  api={api}
                  strategies={tab === "Strategies"}
                  ready={ready}
                  report={report}
                />
              )}
              {tab === "Guardian" && <ModularGuardianPanel api={api} ready={ready} report={report} paper={!!account.paper} />}
              {tab === "Trade management" && (
                <LowAccountOverrides api={api} ready={ready} report={report} />
              )}
              {tab === "Calendar" && (
                <TradingCalendar />
              )}
            </div>
            {book && (
              <aside className="trading-context" aria-label="Market watch">
                {pendingRequest && (
                  <p>Keep this order open until its answer is known. It is saved for this account.</p>
                )}
                {state && watchlistSymbols.length > 0 && (
                  <section className="trading-rail-card">
                    <h2>Live prices</h2>
                    <div className="watchlist-table">
                      {watchlistSymbols.map((sym) => {
                        const q = state.quotes[sym];
                        return (
                          <button
                            key={sym}
                            type="button"
                            className="watchlist-row"
                            disabled={pendingRequest}
                            title={`New order on ${sym}`}
                            onClick={() => {
                              setLadderPrefill({
                                symbol: sym,
                                kind: "buy_limit",
                                price: q?.bid ?? 0,
                                words: `${sym} from Live prices`,
                                nonce: Date.now(),
                              });
                              setTab("New order");
                            }}
                          >
                            <span className="watchlist-sym">{sym}</span>
                            <span className="watchlist-bid">
                              {q ? displayPrice(q.bid, sym, state) : "—"}
                            </span>
                            <span className="watchlist-ask">
                              {q ? displayPrice(q.ask, sym, state) : "—"}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </section>
                )}
              </aside>
            )}
          </div>
        </>
      )}
    </section>
  );
}

/** What each page shows once an account is in use. */
const SECTION_NEEDS: Record<TradingSection, string> = {
  Trades: "Your balance, open trades and waiting orders appear here.",
  "New order": "Your balance, open trades and waiting orders appear here.",
  History: "Your account's closed trades appear here.",
  Signals: "How each channel's signals are traded is set for each account.",
  "Trade management": "Breakeven, trailing and layering are set for each account.",
  Guardian: "The Guardian keeps an account inside a prop firm's limits.",
  Strategies: "Strategies are built, tested and run for each account.",
  Calendar: "",
  Alerts: "Your price alerts and their prices appear here.",
};

/** The chart, on the market of the first open trade or order when there is one. */
function chartLink(state: CoreState | null): string {
  const symbol = state?.positions[0]?.symbol ?? state?.orders[0]?.symbol;
  return symbol ? `/chart?symbol=${encodeURIComponent(symbol)}` : "/chart";
}

export function TradeBook({
  identityKey,
  api,
  state,
  ready,
  refresh,
  report,
  onPending,
  trails = false,
}: {
  identityKey: string;
  api: Trading;
  state: CoreState;
  ready: boolean;
  refresh: () => Promise<CoreState>;
  report: (e: unknown) => void;
  onPending: (pending: boolean) => void;
  /** The engine behind this account can trail one trade by itself. */
  trails?: boolean;
}) {
  const restored = pendingIntent(identityKey);
  const tradeIntent = restored?.kind === "trade" ? restored : null;
  const [selected, setSelected] = useState<Position | PendingOrder | null>(
      tradeIntent?.trade ?? null,
    ),
    [operation, setOperation] = useState(tradeIntent?.operation ?? "close"),
    [sl, setSl] = useState(""),
    [tp, setTp] = useState(""),
    [entry, setEntry] = useState(""),
    [volume, setVolume] = useState(""),
    [request, setRequest] = useState<ReturnType<typeof reviewedTrade> | null>(
      tradeIntent?.request ?? null,
    ),
    [busy, setBusy] = useState(false),
    [notice, setNotice] = useState("");
  const [breakevenTiming, setBreakevenTiming] = useState("now");
  const reviewRevision = useRef(0);
  const submitting = useRef(false);
  useEffect(() => () => { ++reviewRevision.current; }, []);
  const [defaultBreakeven, setDefaultBreakeven] = useState<{
    [key: string]: Json;
  } | null>(null);
  useEffect(() => {
    onPending(request !== null);
  }, [request, onPending]);
  function review(t: Position | PendingOrder, action: string) {
    if (request || busy) return;
    const revision = ++reviewRevision.current;
    setSelected(t);
    setOperation(action);
    // Blank, not 0: a level the trade does not have is not asked for.
    setSl(t.sl > 0 ? String(t.sl) : "");
    setTp(t.tp > 0 ? String(t.tp) : "");
    setEntry(String("kind" in t ? t.price : t.price_open));
    setVolume(String(t.volume / 2));
    setRequest(null);
    setNotice("");
    setBreakevenTiming("now");
    setDefaultBreakeven(null);
    if (action === "breakeven")
      void api
        .core("/settings", jsonObjectDecoder)
        .then((settings) => {
          if (reviewRevision.current !== revision) return;
          const ruleMap = settings.rules;
          const symbolRule =
            typeof ruleMap === "object" &&
            ruleMap !== null &&
            !Array.isArray(ruleMap)
              ? ruleMap[t.symbol]
              : null;
          const rules = symbolRule ?? settings.default_rules;
          const be =
            typeof rules === "object" && rules !== null && !Array.isArray(rules)
              ? rules.breakeven
              : null;
          if (typeof be === "object" && be !== null && !Array.isArray(be))
            setDefaultBreakeven(be);
        })
        .catch(error => { if (reviewRevision.current === revision) report(error); });
  }
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!selected || !ready || submitting.current) return;
    let askedBefore = false;
    submitting.current = true;
    setBusy(true);
    try {
      const op: { [key: string]: Json } = { action: operation };
      if (operation === "edit") {
        op.sl = Number(sl);
        op.tp = Number(tp);
        if ("kind" in selected) op.entry = Number(entry);
      }
      if (operation === "partial") op.volume = Number(volume);
      if (operation === "breakeven")
        op.price = "kind" in selected ? selected.price : selected.price_open;
      if (
        operation === "breakeven" &&
        breakevenTiming === "default" &&
        defaultBreakeven
      ) {
        delete op.price;
        op.action = "breakeven_default";
        op.trigger = defaultBreakeven.trigger ?? { unit: "pips", value: 20 };
        op.lock_pips = defaultBreakeven.lock_pips ?? 0;
      }
      const payload =
        request ??
        reviewedTrade(state, selected, op, `mobile:${crypto.randomUUID()}`);
      setRequest(payload);
      askedBefore = pendingIntent(identityKey) !== undefined;
      rememberIntent(identityKey, {
        kind: "trade",
        request: payload,
        trade: selected,
        operation,
      });
      const result = await api.core(
        "/execution/trade-action",
        resultDecoder,
        "POST",
        payload,
      );
      if (!result.ok) {
        settleIntent(identityKey);
        setRequest(null);
        setNotice(`Refused: ${result.error || "the broker gave no reason (see Diagnostics)"}`);
      } else {
        settleIntent(identityKey);
        setNotice(op.action === "breakeven_default" ? "Saved: breakeven scheduled for this trade (no broker order yet)." : "Confirmed by the broker.");
        setRequest(null);
        setSelected(null);
        await refresh();
      }
    } catch (e) {
      if (refusalSettles(e, askedBefore)) {
        settleIntent(identityKey);
        setRequest(null);
        setNotice(
          "The request was refused. Refresh the broker state and review the change again.",
        );
        report(e);
        return;
      }
      setNotice(
        "Not confirmed yet. Check again sends the same request; do not make a new change until it settles.",
      );
      report(e);
    } finally {
      submitting.current = false;
      setBusy(false);
    }
  }
  const merged = new Set(mergedTrades(state).flatMap((g) => g.trades.map((t) => t.ticket)));
  const positionCard = (t: Position) => {
    const net = t.profit + t.swap + t.commission;
    const isBuy = t.side.startsWith("buy");
    const quote = state.quotes[t.symbol];
    const current = quote ? (isBuy ? quote.bid : quote.ask) : null;
    let trackPct: number | null = null;
    let entryPct: number | null = null;
    if (current !== null && t.sl > 0 && t.tp > 0 && t.tp !== t.sl) {
      const minP = Math.min(t.sl, t.tp);
      const span = Math.abs(t.tp - t.sl);
      const rawCur = ((current - minP) / span) * 100;
      const rawEnt = ((t.price_open - minP) / span) * 100;
      trackPct = Math.max(0, Math.min(100, isBuy ? rawCur : 100 - rawCur));
      entryPct = Math.max(0, Math.min(100, isBuy ? rawEnt : 100 - rawEnt));
    }
    return (
      <article key={t.ticket} className={`pos-card ${isBuy ? "is-buy" : "is-sell"}`}>
        <div className="pos-head">
          <div className="pos-identity">
            <span className={`dir-badge ${isBuy ? "is-buy" : "is-sell"}`}>
              {directionWords(t.side)}
            </span>
            <span className="pos-symbol">{t.symbol}</span>
            <span className="pos-meta">
              {displayVolume(t.volume, t.symbol, state)} lots · #{t.ticket}
            </span>
          </div>
          <span
            className={`pos-pnl ${Math.abs(net) < 0.005 ? "" : net > 0 ? "is-pos" : "is-neg"}`}
          >
            {signedResult(net)} {state.currency}
          </span>
        </div>
        <div className="pos-levels">
          <div className="pos-level">
            <span>Entry</span>
            <strong>{displayPrice(t.price_open, t.symbol, state)}</strong>
          </div>
          <div className="pos-level">
            <span>Current</span>
            <strong>
              {current !== null ? displayPrice(current, t.symbol, state) : "—"}
            </strong>
          </div>
          <div className="pos-level">
            <span>Stop loss</span>
            <strong className={t.sl > 0 ? "is-neg" : ""}>
              {t.sl > 0 ? displayPrice(t.sl, t.symbol, state) : "None"}
            </strong>
          </div>
          <div className="pos-level">
            <span>Take profit</span>
            <strong className={t.tp > 0 ? "is-pos" : ""}>
              {t.tp > 0 ? displayPrice(t.tp, t.symbol, state) : "None"}
            </strong>
          </div>
        </div>
        {trackPct !== null && entryPct !== null && (
          <svg
            className="pos-track-svg"
            viewBox="0 0 100 12"
            preserveAspectRatio="none"
            aria-hidden="true"
          >
            <rect x="0" y="4.5" width="100" height="3" rx="1.5" className="pos-track-rail" />
            <rect
              x={Math.min(entryPct, trackPct)}
              y="4.5"
              width={Math.max(0.8, Math.abs(trackPct - entryPct))}
              height="3"
              rx="1.5"
              className={net >= 0 ? "pos-track-fill-pos" : "pos-track-fill-neg"}
            />
            <line
              x1={entryPct}
              x2={entryPct}
              y1="1.5"
              y2="10.5"
              className="pos-track-entry-line"
            />
            {/* Zero-length round lines: a circle would stretch with the track. */}
            <line x1={trackPct} x2={trackPct} y1="6" y2="6" className="pos-track-dot-mark" />
            <line x1={trackPct} x2={trackPct} y1="6" y2="6" className="pos-track-dot-core" />
          </svg>
        )}
        <div className="pos-actions">
          <button className="btn-compact" disabled={!ready} onClick={() => review(t, "edit")}>
            {t.sl > 0 ? "Move stop" : "Set stop"}
          </button>
          <button className="btn-compact" disabled={!ready} onClick={() => review(t, "breakeven")}>
            Breakeven
          </button>
          <button className="btn-compact" disabled={!ready} onClick={() => review(t, "partial")}>
            Partial
          </button>
          {/* Only an engine that manages trades by itself can trail one. */}
          {trails && (
            <>
            <button
              className="btn-compact"
              disabled={!ready}
              onClick={() =>
                void api
                  .core(
                    `/positions/${t.ticket}/trailing`,
                    jsonObjectDecoder,
                    "POST",
                    { enabled: true },
                  )
                  .then(refresh)
                  .catch(report)
              }
            >
              Trail this trade
            </button>
            <button
              className="btn-compact"
              disabled={!ready}
              onClick={() =>
                void api
                  .core(
                    `/positions/${t.ticket}/trailing`,
                    jsonObjectDecoder,
                    "POST",
                    { enabled: false },
                  )
                  .then(refresh)
                  .catch(report)
              }
            >
              Don't trail this trade
            </button>
            </>
          )}
          <span className="pos-actions-spacer" />
          <button
            className="btn-compact btn-danger-outline"
            disabled={!ready}
            onClick={() => review(t, "close")}
          >
            Close…
          </button>
        </div>
      </article>
    );
  };
  const orderCard = (t: PendingOrder) => {
    const isBuy = t.kind.startsWith("buy");
    return (
      <article key={t.ticket} className={`pos-card ${isBuy ? "is-buy" : "is-sell"}`}>
        <div className="pos-head">
          <div className="pos-identity">
            <span className={`dir-badge ${isBuy ? "is-buy" : "is-sell"}`}>
              {directionWords(t.kind)}
            </span>
            <span className="pos-symbol">{t.symbol}</span>
            <span className="pos-meta">
              {displayVolume(t.volume, t.symbol, state)} lots · #{t.ticket}
            </span>
          </div>
          <div className="pos-actions">
            <button
              className="btn-compact"
              disabled={!ready}
              onClick={() => review(t, "edit")}
            >
              Edit order
            </button>
            <button
              className="btn-compact btn-danger-outline"
              disabled={!ready}
              onClick={() => review(t, "cancel")}
            >
              Cancel order
            </button>
          </div>
        </div>
        <div className="pos-levels">
          <div className="pos-level">
            <span>Entry</span>
            <strong>{displayPrice(t.price, t.symbol, state)}</strong>
          </div>
          <div className="pos-level">
            <span>Volume</span>
            <strong>{displayVolume(t.volume, t.symbol, state)} lots</strong>
          </div>
          <div className="pos-level">
            <span>Stop loss</span>
            <strong className={t.sl > 0 ? "is-neg" : ""}>
              {t.sl > 0 ? displayPrice(t.sl, t.symbol, state) : "None"}
            </strong>
          </div>
          <div className="pos-level">
            <span>Take profit</span>
            <strong className={t.tp > 0 ? "is-pos" : ""}>
              {t.tp > 0 ? displayPrice(t.tp, t.symbol, state) : "None"}
            </strong>
          </div>
        </div>
      </article>
    );
  };
  const renderTrade = (t: Position | PendingOrder) => "kind" in t ? orderCard(t) : positionCard(t);
  return (
    <section>
      <div className="trading-section-head">
        <h2>Positions</h2>
        <span className="trading-muted">{state.positions.length} open</span>
      </div>
      {!state.positions.length && (
        <div className="trading-card">
          <p className="trading-muted">
            A trade shows here the moment the broker fills it, from a signal,
            the chart or MT5.
          </p>
        </div>
      )}
      <MergedTrades api={api} state={state} ready={ready} refresh={refresh} report={report} renderTrade={renderTrade} />
      {state.positions.filter((t) => !merged.has(t.ticket)).map(positionCard)}
      <div className="trading-section-head trading-section-spacer">
        <h2>Pending orders</h2>
        <span className="trading-muted">{state.orders.length} active</span>
      </div>
      {!state.orders.length && (
        <div className="trading-card">
          <p className="trading-muted">
            A pending order shows here until it fills or you cancel it.
          </p>
        </div>
      )}
      {state.orders.filter((t) => !merged.has(t.ticket)).map(orderCard)}
      {selected && (
        <form onSubmit={submit} className="trading-card trading-review">
          <h3>
            {sheetTitle(operation, "kind" in selected)} · #{selected.ticket}
          </h3>
          {operation === "breakeven" && (
            <label>
              Move stop
              <select
                disabled={!!request}
                value={breakevenTiming}
                onChange={(e) => setBreakevenTiming(e.target.value)}
              >
                <option value="now">Now</option>
                <option value="default" disabled={!defaultBreakeven}>
                  At the configured default trigger
                </option>
              </select>
            </label>
          )}
          <p>
            Account {state.login} · {state.server}. {selected.symbol}{" "}
            {displayVolume(selected.volume, selected.symbol, state)} lots.
          </p>
          {operation === "edit" && (
            <>
            {"kind" in selected && (selected.kind.endsWith('stop_limit') || selected.expiry !== 0) && <p className="trading-muted">Stop-limit and expiry are preserved. Stop-limit price {displayPrice(selected.stop_limit, selected.symbol, state)}. Expiry {selected.expiry === 0 ? 'Good till cancelled' : `${selected.expiry} (broker timestamp)`}.</p>}
            <div className="trading-grid">
              {"kind" in selected && (
                <label>
                  Entry
                  <input
                    type="number"
                    step="any"
                    required
                    value={entry}
                    disabled={!!request}
                    onChange={(e) => setEntry(e.target.value)}
                  />
                </label>
              )}
              <label>
                {selected.sl > 0 ? "Stop" : "Stop (optional)"}
                <input
                  type="number"
                  step="any"
                  min={"kind" in selected || !(selected.sl > 0) ? 0 : 0.00000001}
                  required={selected.sl > 0}
                  value={sl}
                  disabled={!!request}
                  onChange={(e) => setSl(e.target.value)}
                />
              </label>
              <label>
                {selected.tp > 0 ? "Target" : "Target (optional)"}
                <input
                  type="number"
                  step="any"
                  min={"kind" in selected || !(selected.tp > 0) ? 0 : 0.00000001}
                  required={selected.tp > 0}
                  value={tp}
                  disabled={!!request}
                  onChange={(e) => setTp(e.target.value)}
                />
              </label>
            </div>
            </>
          )}
          {operation === "partial" && (
            <label>
              Lots to close
              <input
                type="number"
                step={state.specs[selected.symbol]?.volume_step ?? 0.01}
                min={state.specs[selected.symbol]?.volume_min ?? 0.01}
                max={displayVolume(selected.volume, selected.symbol, state)}
                required
                value={volume}
                disabled={!!request}
                onChange={(e) => setVolume(e.target.value)}
              />
            </label>
          )}
          {notice && <p role="status">{notice}</p>}
          {request && <p className="trading-muted">Request {request.mutation_id}</p>}
          <button disabled={!ready || busy}>
            {request
              ? "Check again"
              : confirmWords(
                  operation,
                  "kind" in selected,
                  breakevenTiming,
                  displayVolume(selected.volume, selected.symbol, state),
                )}
          </button>{" "}
          <button
            type="button"
            disabled={!!request || busy}
            onClick={() => { ++reviewRevision.current; setSelected(null); }}
          >
            Keep it as it is
          </button>
        </form>
      )}
    </section>
  );
}

/** "▲ Buy" / "▼ Sell limit": direction by arrow and word (docs/DESIGN.md). */
function directionWords(kind: string): string {
  const words = kind.replaceAll("_", " ");
  return `${kind.startsWith("buy") ? "▲" : "▼"} ${words.charAt(0).toUpperCase()}${words.slice(1)}`;
}

/** Money with its sign, an arrow and a true minus; a zero has none (docs/DESIGN.md). */
function signedResult(value: number): string {
  if (Math.abs(value) < 0.005) return "0.00";
  return `${value > 0 ? "▲ +" : "▼ −"}${Math.abs(value).toFixed(2)}`;
}

/** The review panel's title and confirm, in the naming list's words (docs/UX_GUIDE.md). */
function sheetTitle(operation: string, pending: boolean): string {
  switch (operation) {
    case "edit": return pending ? "Edit pending order" : "Stop and target";
    case "partial": return "Close part of this position";
    case "breakeven": return "Move stop to breakeven";
    case "cancel": return "Cancel pending order";
    default: return "Close position";
  }
}
function confirmWords(operation: string, pending: boolean, breakevenTiming: string, lots: number | string): string {
  switch (operation) {
    case "edit": return pending ? "Save order" : "Save stop and target";
    case "partial": return "Confirm partial close";
    case "breakeven": return breakevenTiming === "default" ? "Schedule breakeven" : "Move stop now";
    case "cancel": return "Cancel this order";
    default: return `Close ${lots} lots at market`;
  }
}

function OrderForm({
  identityKey,
  api,
  state,
  ready,
  refresh,
  report,
  onPending,
  prefill = null,
}: {
  identityKey: string;
  api: Trading;
  state: CoreState;
  ready: boolean;
  refresh: () => Promise<CoreState>;
  report: (e: unknown) => void;
  onPending: (pending: boolean) => void;
  /** From the order-flow ladder; ignored while a reviewed order is still open. */
  prefill?: OrderPrefill | null;
}) {
  const restored = pendingIntent(identityKey);
  const orderIntent = restored?.kind === "order" ? restored : null;
  const ladder = !orderIntent && prefill && prefill.symbol in state.specs ? prefill : null;
  const original: { [key: string]: Json } = orderIntent?.request.command ?? (ladder ? { symbol: ladder.symbol, kind: ladder.kind, price: ladder.price } : {});
  const [symbol, setSymbol] = useState(
      wireText(original.symbol, Object.keys(state.specs)[0] ?? ""),
    ),
    [kind, setKind] = useState(
      wireText(original.kind, wireText(original.side, "buy")),
    ),
    [lots, setLots] = useState(wireText(original.volume, "0.01")),
    [sl, setSl] = useState(wireText(original.sl)),
    [tp, setTp] = useState(wireText(original.tp)),
    [price, setPrice] = useState(wireText(original.price)),
    [stopLimit, setStopLimit] = useState(wireText(original.stop_limit)),
    [expiry, setExpiry] = useState(""),
    [review, setReview] = useState<{
      client_mutation_id: string;
      command: { [key: string]: Json };
    } | null>(orderIntent?.request ?? null),
    [busy, setBusy] = useState(false),
    [note, setNote] = useState("");
  useEffect(() => {
    onPending(review !== null);
  }, [review, onPending]);
  const spec = state.specs[symbol],
    quote = state.quotes[symbol];
  const pending = kind !== "buy" && kind !== "sell";
  const [sizeMode, setSizeMode] = useState<"lots" | "cash" | "percent">("lots");
  const [oneClick, setOneClick] = useState(
    orderIntent?.endpoint === "/one-click",
  );
  const [quickAcknowledged, setQuickAcknowledged] = useState(false);
  const entryPrice = pending
    ? Number(price)
    : kind === "buy"
      ? (quote?.ask ?? 0)
      : (quote?.bid ?? 0);
  // A stop is the trader's choice, or their own rule's, and the hub checks those rules.
  const noStop = sl.trim() === "" || Number(sl) === 0;
  const bareLots = noStop && sizeMode === "lots";
  const sizing = sizedVolume({
    mode: sizeMode,
    value: Number(lots),
    equity: state.equity,
    entry: entryPrice,
    // Lots do not depend on the stop: any distance checks them against the broker's limits.
    stop: bareLots ? entryPrice / 2 : Number(sl),
    spec,
  });
  const sizeProblem =
    noStop && kind.endsWith("stop_limit")
      ? "A stop limit order needs a stop."
      : noStop && !bareLots
        ? "Add a stop to size by risk, or choose fixed lots."
        : sizing.error;
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!review) {
      if (sizeProblem) {
        setNote(sizeProblem);
        return;
      }
      const command: { [key: string]: Json } = {
        type: pending ? "pending" : "market",
        symbol,
        volume: sizing.volume,
        sl: Number(sl),
        tp: Number(tp),
        comment: "web",
      };
      if (pending) {
        command.kind = kind;
        command.price = Number(price);
        command.stop_limit = Number(stopLimit) || 0;
        command.expiry = expiry
          ? Math.floor(new Date(expiry).getTime() / 1000)
          : 0;
      } else command.side = kind;
      const intent = {
        client_mutation_id: `web:${crypto.randomUUID()}`,
        command,
      };
      setReview(intent);
      if (oneClick && !pending && quickAcknowledged)
        await send(intent, "/one-click");
      return;
    }
    await send(
      review,
      orderIntent?.endpoint ??
        ((oneClick && !pending) || noStop ? "/one-click" : "/mutate"),
    );
  }
  async function send(
    request: NonNullable<typeof review>,
    endpoint: "/mutate" | "/one-click",
  ) {
    let askedBefore = false;
    setBusy(true);
    try {
      askedBefore = pendingIntent(identityKey) !== undefined;
      if (!askedBefore && !(await sizeAgreed(askEngine, String(request.command.symbol), Number(request.command.volume), endpoint === "/one-click" && oneClick))) {
        setNote("Nothing was sent.");
        setReview(null);
        return;
      }
      rememberIntent(identityKey, { kind: "order", request, endpoint });
      const result = await api.core(endpoint, resultDecoder, "POST", request);
      if (result.ok) {
        settleIntent(identityKey);
        setReview(null);
        setNote("Confirmed by the broker.");
        await refresh();
      } else {
        settleIntent(identityKey);
        setReview(null);
        setNote(`Refused: ${result.error || "the broker gave no reason (see Diagnostics)"}`);
      }
    } catch (e) {
      if (refusalSettles(e, askedBefore)) {
        settleIntent(identityKey);
        setReview(null);
        setNote(
          "The order was refused. Review the latest broker state before trying again.",
        );
        report(e);
        return;
      }
      setNote("Outcome unconfirmed. Check with the same request ID.");
      report(e);
    } finally {
      setBusy(false);
    }
  }
  const isBuyKind = kind.startsWith("buy");
  const askEngine = useCallback((path: string) => api.core(path, unknownValue), [api]);
  const stopWarning = useStopWarning(askEngine, symbol, Number(sl) > 0 && entryPrice > 0 ? Math.abs(entryPrice - Number(sl)) : 0, keptWarning);
  const spreadText = useMemo(() => {
    if (!quote || !spec) return "—";
    const diff = quote.ask - quote.bid;
    if (diff < 0) return "—";
    const pts = spec.point > 0 ? Math.round(diff / spec.point) : null;
    return pts !== null ? `${pts} pts` : diff.toFixed(spec.digits);
  }, [quote, spec]);
  const rrRatio = useMemo(() => {
    const slNum = Number(sl);
    const tpNum = Number(tp);
    if (!entryPrice || !slNum || !tpNum) return null;
    const riskDist = Math.abs(entryPrice - slNum);
    const rewardDist = Math.abs(tpNum - entryPrice);
    if (riskDist <= 0 || rewardDist <= 0) return null;
    return rewardDist / riskDist;
  }, [entryPrice, sl, tp]);
  return (
    <form onSubmit={submit} className="trading-order-ticket">
      <div className="trading-section-head">
        <h2>New order</h2>
        <span className="trading-muted">
          {state.login} · {state.server}
        </span>
      </div>
      {ladder && (
        <p role="status" className="trading-note">
          From the depth ladder: {ladder.words}. Add a stop and target if you want them, then review it. Nothing is sent until you confirm.
        </p>
      )}
      <div className="order-quote-strip" role="group" aria-label="Live market quotes">
        <button
          type="button"
          className={`order-quote-btn is-sell ${!isBuyKind ? "is-active" : ""}`}
          disabled={!!review || busy}
          onClick={() => setKind(pending ? kind.replace(/^buy/, "sell") : "sell")}
        >
          <span>Sell · Bid</span>
          <strong>{quote ? displayPrice(quote.bid, symbol, state) : "—"}</strong>
        </button>
        <div className="order-spread-pill" aria-label="Spread">
          <span>Spread</span>
          <b>{spreadText}</b>
        </div>
        <button
          type="button"
          className={`order-quote-btn is-buy ${isBuyKind ? "is-active" : ""}`}
          disabled={!!review || busy}
          onClick={() => setKind(pending ? kind.replace(/^sell/, "buy") : "buy")}
        >
          <span>Buy · Ask</span>
          <strong>{quote ? displayPrice(quote.ask, symbol, state) : "—"}</strong>
        </button>
      </div>
      {!pending && (
        <div className="order-toggles">
          <label>
            <input
              type="checkbox"
              disabled={!!review || busy}
              checked={oneClick}
              onChange={(e) => setOneClick(e.target.checked)}
            />{" "}
            One-click execution
          </label>
          {oneClick && (
            <label>
              <input
                type="checkbox"
                checked={quickAcknowledged}
                disabled={!!review || busy}
                onChange={(e) => setQuickAcknowledged(e.target.checked)}
              />{" "}
              I understand Buy / Sell sends immediately with the shown protection
              and sizing.
            </label>
          )}
        </div>
      )}
      <fieldset disabled={!!review || busy}>
        <div className="trading-grid">
          <label>
            Market
            <select value={symbol} onChange={(e) => setSymbol(e.target.value)}>
              {Object.keys(state.specs).map((s) => (
                <option key={s}>{s}</option>
              ))}
            </select>
          </label>
          <label>
            Order type
            <select value={kind} onChange={(e) => setKind(e.target.value)}>
              {[
                "buy",
                "sell",
                "buy_limit",
                "sell_limit",
                "buy_stop",
                "sell_stop",
                "buy_stop_limit",
                "sell_stop_limit",
              ].map((k) => (
                <option key={k} value={k}>
                  {k.replaceAll("_", " ")}
                </option>
              ))}
            </select>
          </label>
          <label>
            <span>Sizing mode</span>
            <select
              value={sizeMode}
              onChange={(e) => {
                const mode = e.target.value;
                if (mode === "lots" || mode === "cash" || mode === "percent")
                  setSizeMode(mode);
              }}
            >
              <option value="lots">Fixed lots</option>
              <option value="cash">Cash at risk</option>
              <option value="percent">Percent of equity</option>
            </select>
          </label>
          <label>
            {sizeMode === "lots"
              ? "Lots"
              : sizeMode === "cash"
                ? `Cash at risk (${state.currency})`
                : "Risk percent"}
            <input
              type="number"
              step={sizeMode === "lots" ? (spec?.volume_step ?? 0.01) : 0.01}
              min={sizeMode === "lots" ? (spec?.volume_min ?? 0.01) : 0.01}
              max={
                sizeMode === "lots"
                  ? (spec?.volume_max ?? 100)
                  : sizeMode === "percent"
                    ? 100
                    : undefined
              }
              required
              value={lots}
              onChange={(e) => setLots(e.target.value)}
            />
          </label>
          <label>
            Stop loss (optional)
            <input
              type="number"
              step="any"
              min="0"
              value={sl}
              onChange={(e) => setSl(e.target.value)}
            />
          </label>
          <label>
            Take profit (optional)
            <input
              type="number"
              step="any"
              min="0"
              value={tp}
              onChange={(e) => setTp(e.target.value)}
            />
          </label>
          {pending && (
            <>
              <label>
                Entry price
                <input
                  type="number"
                  step="any"
                  min="0.00000001"
                  required
                  value={price}
                  onChange={(e) => setPrice(e.target.value)}
                />
              </label>
              <label>
                Expiry (optional)
                <input
                  type="datetime-local"
                  value={expiry}
                  onChange={(e) => setExpiry(e.target.value)}
                />
              </label>
            </>
          )}
          {kind.endsWith("stop_limit") && (
            <label>
              Limit price
              <input
                type="number"
                step="any"
                min="0.00000001"
                required
                value={stopLimit}
                onChange={(e) => setStopLimit(e.target.value)}
              />
            </label>
          )}
        </div>
        {(sizeMode === "lots" || sizeMode === "percent") && (
          <div className="order-presets" role="group" aria-label="Quick size presets">
            <span>Quick {sizeMode === "lots" ? "lots" : "risk %"}:</span>
            {(sizeMode === "lots"
              ? ["0.01", "0.05", "0.10", "0.25", "0.50", "1.00"]
              : ["0.25", "0.5", "1", "2"]
            ).map((preset) => (
              <button
                key={preset}
                type="button"
                aria-pressed={lots === preset}
                onClick={() => setLots(preset)}
              >
                {sizeMode === "lots" ? preset : `${preset}%`}
              </button>
            ))}
          </div>
        )}
      </fieldset>
      <div className="order-summary-strip">
        <div>
          <span>Estimated volume</span>
          <strong>{sizing.volume} lots</strong>
        </div>
        <div>
          <span>Cash at risk</span>
          <strong>{noStop ? "No stop set" : formatMoney(sizing.risk, state.currency)}</strong>
        </div>
        <div>
          <span>Reward : Risk</span>
          <strong>{rrRatio !== null ? `1 : ${rrRatio.toFixed(2)}` : "—"}</strong>
        </div>
      </div>
      {sizeProblem && <p className="trading-alert-banner">{sizeProblem}</p>}
      {review && (
        <p className="trading-note">
          Review {kind.replaceAll("_", " ")} {symbol},{" "}
          {wireText(review.command.volume)} lots, {noStop ? "no stop" : `stop ${sl}`}, {Number(tp) > 0 ? `target ${tp}` : "no target"}. Request{" "}
          {review.client_mutation_id}
        </p>
      )}
      {stopWarning && <p role="status" className="trading-note">▲ {stopWarning}</p>}
      {note && <p role="status" className="trading-note">{note}</p>}
      <div className="order-submit-row">
        <button
          className={review ? "btn-primary" : isBuyKind ? "btn-buy" : "btn-sell"}
          disabled={
            !ready ||
            busy ||
            !state.engine.armed ||
            (!review && !!sizeProblem) ||
            (oneClick && !pending && !quickAcknowledged && !review)
          }
        >
          {review
            ? "Confirm / check same order"
            : oneClick && !pending
              ? `Send ${kind} now`
              : "Review order"}
        </button>
        {review && (
          <span className="trading-muted">
            Keep this request open until the broker confirms its outcome.
          </span>
        )}
      </div>
    </form>
  );
}

function History({
  state,
  api,
  report,
}: {
  state: CoreState | null;
  api: Trading;
  report: (e: unknown) => void;
}) {
  const [days, setDays] = useState(30),
    [deals, setDeals] = useState<Awaited<ReturnType<typeof load>>>([]);
  async function load() {
    const to = Math.floor(Date.now() / 1000);
    return api.core(
      // A trade belongs to the period it closed in; its opening deal may be
      // older, so look back 30 more days for it (as the Android History does).
      `/deals?from=${to - (days + 30) * 86400}&to=${to}`,
      array(dealDecoder),
    );
  }
  useEffect(() => {
    void load().then(setDeals).catch(report);
  }, [api, days, report]);
  // Fixed when the deals arrive, so the filter does not move on every render.
  const since = useMemo(() => Math.floor(Date.now() / 1000) - days * 86400, [deals, days]);
  const trades = useMemo(() => closedTrades(deals).filter((t) => t.review.closeTime >= since), [deals, since]);
  const periodDeals = deals.filter((d) => d.time >= since);
  const [reviewing, setReviewing] = useState<{ title: string; review: TradeReview } | null>(null);
  // Bars for a review: the core's own cache, asking the broker if it lacks them.
  const loadBars = useCallback<ReviewBarLoader>(
    (symbol, tf, count, before, signal) =>
      api.core(`/bars?symbol=${encodeURIComponent(symbol)}&tf=${tf}&count=${count}&before=${before}`, array(barDecoder), "GET", undefined, signal),
    [api],
  );
  async function review(trade: ReturnType<typeof closedTrades>[number]) {
    const opening = trade.deals.find((d) => d.entry === "in" && d.comment.trim()) ?? null;
    let signalTime: number | null = null;
    if (opening && /\s\d+$/.test(opening.comment.trim())) {
      // A signal trade: its comment ends with the channel message id. The
      // signal history is bounded, so a miss only leaves the marker out.
      signalTime = await api
        .core("/signals/history", array(jsonObjectDecoder))
        .then((rows) => signalTimeFor(opening.comment, rows))
        .catch(() => null);
    }
    const r = reviewFromDeals(trade.deals, signalTime) ?? trade.review;
    setReviewing({ title: `${r.isBuy ? "▲ Buy" : "▼ Sell"} ${r.symbol} · #${trade.positionId}`, review: r });
  }
  const [market, setMarket] = useState("");
  const [side, setSide] = useState<"" | "buy" | "sell">("");
  const [result, setResult] = useState<"" | "won" | "lost">("");
  // The total is of what is listed, so the two never disagree.
  const shown = trades.filter((t) =>
    (!market || t.review.symbol === market) &&
    (!side || t.review.isBuy === (side === "buy")) &&
    (!result || (result === "won" ? (t.review.net ?? 0) > 0 : (t.review.net ?? 0) < 0)));
  const closedNet = shown.reduce((sum, t) => sum + (t.review.net ?? 0), 0);
  const winners = shown.filter((t) => (t.review.net ?? 0) > 0).length;
  return (
    <section>
      {reviewing && (
        <TradeReviewPanel
          review={reviewing.review}
          title={reviewing.title}
          digits={state?.specs[reviewing.review.symbol]?.digits ?? 2}
          loadBars={loadBars}
          onClose={() => setReviewing(null)}
        />
      )}
      <header className="history-head">
        <div>
          <strong className={`history-net ${Math.abs(closedNet) < 0.005 ? "" : closedNet > 0 ? "is-pos" : "is-neg"}`}>
            {formatMoney(closedNet, state?.currency ?? "", true)}
          </strong>
          <p>{historyWords(shown.length, winners, days)}</p>
        </div>
        <div className="history-period" role="group" aria-label="Period">
          {([[7, "Week"], [30, "Month"], [90, "3 months"], [365, "Year"]] as const).map(([d, label]) => (
            <button key={d} type="button" aria-pressed={days === d} onClick={() => setDays(d)}>{label}</button>
          ))}
        </div>
      </header>
      {trades.length > 0 && (
        <div className="history-filters" role="group" aria-label="Filter closed trades">
          <label>Market
            <select value={market} onChange={(e) => setMarket(e.target.value)}>
              <option value="">All</option>
              {[...new Set(trades.map((t) => t.review.symbol))].sort().map((m) => <option key={m} value={m}>{m}</option>)}
            </select>
          </label>
          <label>Side
            <select value={side} onChange={(e) => setSide(e.target.value as typeof side)}>
              <option value="">Both</option><option value="buy">▲ Buys</option><option value="sell">▼ Sells</option>
            </select>
          </label>
          <label>Result
            <select value={result} onChange={(e) => setResult(e.target.value as typeof result)}>
              <option value="">All</option><option value="won">Won</option><option value="lost">Lost</option>
            </select>
          </label>
          {(market || side || result) && <button type="button" onClick={() => { setMarket(""); setSide(""); setResult(""); }}>Clear</button>}
        </div>
      )}
      {shown.length === 0 ? (
        <p className="muted">{trades.length === 0 ? "No trades closed in this period." : "No trades match. Clear the filter to see all of them."}</p>
      ) : (
        <ul className="history-list" aria-label="Closed trades">
          {shown.map((t) => {
            const net = t.review.net ?? 0;
            const digits = (p: number) => displayPrice(p, t.review.symbol, state);
            return (
              <li key={t.positionId}>
                <button type="button" onClick={() => void review(t)} aria-label={`Replay ${t.review.isBuy ? "buy" : "sell"} ${t.review.symbol}, ${formatMoney(net, state?.currency ?? "", true)}`}>
                  <span className="history-what">
                    <strong>{t.review.symbol}</strong> {t.review.isBuy ? "▲ Buy" : "▼ Sell"} {displayVolume(t.deals.filter((d) => d.entry === "in").reduce((n, d) => n + d.volume, 0), t.review.symbol, state)}
                    <small>{new Date(t.review.closeTime * 1000).toLocaleString(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" })}, {digits(t.review.entry)} to {t.review.exit === null ? "still open" : digits(t.review.exit)}</small>
                  </span>
                  <strong className={Math.abs(net) < 0.005 ? "" : net > 0 ? "is-pos" : "is-neg"}>{t.review.net == null ? "Not known" : formatMoney(net, state?.currency ?? "", true)}</strong>
                  <span className="history-replay">▶ Replay</span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
      <details className="history-deals">
        <summary>Every deal from the broker ({periodDeals.length})</summary>
      <div className="trading-scroll">
        <table>
          <thead>
            <tr>
              <th>Time</th>
              <th>Market</th>
              <th>Side</th>
              <th>Lots</th>
              <th>Price</th>
              <th>Net</th>
            </tr>
          </thead>
          <tbody>
            {periodDeals.map((d) => {
              const dealNet = d.profit + d.swap + d.commission;
              return (
                <tr key={d.ticket}>
                  <td>{new Date(d.time * 1000).toLocaleString()}</td>
                  <td><strong>{d.symbol}</strong></td>
                  <td>
                    {d.side === "buy" ? "▲ Buy" : "▼ Sell"}, {d.entry === "in" ? "opened" : d.entry === "inout" ? "reversed" : "closed"}
                  </td>
                  <td>{displayVolume(d.volume, d.symbol, state)}</td>
                  <td>{displayPrice(d.price, d.symbol, state)}</td>
                  <td className={Math.abs(dealNet) < 0.005 ? "" : dealNet > 0 ? "is-pos" : "is-neg"}>
                    {formatMoney(dealNet, state?.currency ?? "", true)}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      </details>
    </section>
  );
}
