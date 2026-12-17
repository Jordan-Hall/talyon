import { displayPrice, displayVolume, formatMoney } from "../trading/format";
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
  newestState,
  stateDecoder,
  statusDecoder,
  executionDecoder,
  resultDecoder,
  reviewedTrade,
  quoteDecoder,
  dealDecoder,
  barDecoder,
  jsonObjectDecoder,
  type CoreState,
  type Position,
  type PendingOrder,
  type Json,
} from "../api/trading";
import { array } from "../api/decode";
import { friendlyError } from "../api/http";
import {
  definitiveRefusal,
  intentKey,
  pendingIntent,
  rememberIntent,
  settleIntent,
  sizedVolume,
  wireText,
} from "../trading/intent";
import { mergedTrades } from "../trading/groups";
import { MergedTrades } from "../trading/MergedTrades";
import type { Account } from "../api/types";
import {
  TradingSettings,
  TradingSignals,
} from "../trading/panels";
import { StoredSettings } from "../trading/StoredSettings";
import { LowAccountOverrides, TradingCalendar } from "../trading/advanced";
import { AlertWatcher, PriceAlerts } from "../trading/alerts";
import { NewsReleaseNotices, useNewsNotices } from '../trading/news-notices';
import { TradeReviewPanel, type ReviewBarLoader } from "../trading/TradeReview";
import { closedTrades, reviewFromDeals, signalTimeFor, type TradeReview } from "../trading/trade-replay";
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
  Strategies: "Strategy lab",
  Calendar: "Calendar & news",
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

function TradingWorkspace({
  initialTab = "Trades",
  embedded = false,
}: {
  initialTab?: TradingSection;
  /** Shown inside another page (Signals, History), which already has the page's heading. */
  embedded?: boolean;
} = {}) {
  const { hub, user, brand } = useApp(),
    api = useMemo(() => new Trading(hub), [hub]);
  const [accounts, setAccounts] = useState<Account[]>([]),
    [accountId, setAccountId] = useState(0),
    [password, setPassword] = useState(""),
    [transport, setTransport] = useState("native");
  const [state, setState] = useState<CoreState | null>(null),
    [connected, setConnected] = useState(false),
    [serverTradingEnabled, setServerTradingEnabled] = useState(true),
    [busy, setBusy] = useState(false),
    [message, setMessage] = useState(""),
    [tab, setTab] = useState<TradingSection>(initialTab);
  const title = SECTION_TITLE[tab];
  useEffect(() => {
    if (!embedded) document.title = `${title} · ${hub.brand}`;
  }, [hub.brand, title, embedded]);
  const [warningRead, setWarningRead] = useState(false),
    [realAccount, setRealAccount] = useState(false);
  const [pendingRequest, setPendingRequest] = useState(false);
  const [streamReady, setStreamReady] = useState(false);
  const [execution, setExecution] = useState<ReturnType<
    typeof executionDecoder
  > | null>(null);
  useEffect(() => {
    const warn = (event: BeforeUnloadEvent) => {
      if (pendingRequest) event.preventDefault();
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [pendingRequest]);
  const account = accounts.find((x) => x.id === accountId);
  const identityKey = intentKey(hub.brand, user?.id ?? 0, accountId);
  const noticeMode = state && account && accountMatches(state, account) ? state.account_mode : account?.mode;
  const news = useNewsNotices(hub.session.reviewContext, user && account ? JSON.stringify([hub.brand, user.id, account.id, account.login, account.server, noticeMode]) : null);
  useEffect(() => {
    const intent = pendingIntent(identityKey);
    setPendingRequest(!!intent);
    setTab(
      intent ? (intent.kind === "trade" ? "Trades" : "New order") : initialTab,
    );
  }, [identityKey, initialTab]);
  const isRealAccount =
    state?.account_mode === "real" || account?.mode === "real";
  const report = useCallback((e: unknown) => setMessage(friendlyError(e)), []);
  const refresh = useCallback(async () => {
    const s = await api.core("/state", stateDecoder);
    try {
      setExecution(await api.core("/execution", executionDecoder));
    } catch {
      setExecution(null);
    }
    setState((old) => newestState(old, s));
    return s;
  }, [api]);
  useEffect(() => {
    if (!user) return;
    let alive = true;
    Promise.all([hub.accounts(), api.call("/status", statusDecoder)])
      .then(([a, s]) => {
        if (alive) {
          setAccounts(a);
          const owned = a.find((account) => account.id === s.account_id);
          setConnected(s.connected && !!owned);
          setServerTradingEnabled(s.server_trading_enabled !== false);
          const recovering = a.find((account) =>
            pendingIntent(intentKey(hub.brand, user.id, account.id)),
          );
          setAccountId(owned?.id ?? recovering?.id ?? a[0]?.id ?? 0);
        }
      })
      .catch(report);
    return () => {
      alive = false;
    };
  }, [hub, api, user, report]);
  useEffect(() => {
    if (!user || !connected) return;
    const controller = new AbortController();
    const authContext = hub.session.reviewContext;
    let timeout: ReturnType<typeof setTimeout>;
    let failures = 0;
    const loop = async () => {
      try {
        const observed = await refresh();
        await api.events(controller.signal, (name, data) => {
          if (controller.signal.aborted) return;
          if (hub.session.reviewContext !== authContext) { controller.abort(); return; }
          setStreamReady(true);
          failures = 0;
          if (name === "tick") {
            const quote = quoteDecoder(data, "tick");
            setState((old) =>
              old && (old.quotes[quote.symbol]?.time_ms ?? 0) <= quote.time_ms
                ? { ...old, quotes: { ...old.quotes, [quote.symbol]: quote } }
                : old,
            );
          } else if (name === 'news_released') {
            if (account && accountMatches(observed, account)) news.receive(data);
          } else if (
            ["snapshot", "mutation", "lease", "transport"].includes(name)
          ) {
            void refresh().catch(report);
          }
        });
        setStreamReady(false);
      } catch (e) {
        if (!controller.signal.aborted) {
          report(e);
          setStreamReady(false);
          failures++;
          void api
            .call("/status", statusDecoder)
            .then((status) => {
              if (!status.connected && !controller.signal.aborted) {
                setConnected(false);
                setState(null);
                setExecution(null);
                setWarningRead(false);
                setRealAccount(false);
              }
            })
            .catch(report);
        }
      }
      if (!controller.signal.aborted)
        timeout = setTimeout(
          () => void loop(),
          Math.min(15000, 1000 * 2 ** failures),
        );
    };
    void loop();
    const timer = setInterval(() => void refresh().catch(report), 5000);
    return () => {
      controller.abort();
      clearTimeout(timeout);
      clearInterval(timer);
    };
  }, [api, connected, refresh, report, account, news.receive, hub, user?.id]);
  const ready =
    connected &&
    streamReady &&
    !!state &&
    !!account &&
    accountMatches(state, account) &&
    state.engine.transport_up;
  // A market picked in Market watch opens the order ticket with it; the
  // ticket still asks for the stop and target and shows the review.
  const [ladderPrefill, setLadderPrefill] = useState<OrderPrefill | null>(null);
  async function connect(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setMessage("");
    const secret = password;
    setPassword("");
    try {
      await api.call("/connect", jsonObjectDecoder, "POST", {
        account_id: accountId,
        password: secret,
        transport,
      });
      setState(null);
      setExecution(null);
      setConnected(true);
      void api.ensureRecommendedChannels().catch(report);
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }
  async function control(path: string, body: unknown = {}) {
    setBusy(true);
    try {
      if (path === "/arm" && state && hub) {
        try {
          const leaseResp = await hub.call(
            `/v1/me/account-lease?login=${encodeURIComponent(String(state.login))}&server=${encodeURIComponent(state.server)}`,
            jsonObjectDecoder,
          );
          const holder = (leaseResp as Record<string, unknown>).device_name;
          if (typeof holder === "string" && holder.trim().length > 0) {
            const proceed = window.confirm(
              `This account is currently armed on ${holder}. Disarm it there first, or continue to ask the engine to check the lease.`,
            );
            if (!proceed) return;
          }
        } catch {
          setMessage("Could not reach the hub to check other armed devices — proceeding with arming.");
        }
      }
      await api.core(path, jsonObjectDecoder, "POST", body);
      await refresh();
      setMessage("Engine updated.");
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }
  const floatingPnl = useMemo(
    () =>
      state
        ? state.positions.reduce(
            (sum, p) => sum + p.profit + p.swap + p.commission,
            0,
          )
        : 0,
    [state],
  );
  const watchlistSymbols = useMemo(() => {
    if (!state) return [];
    const priority: readonly string[] = DEFAULT_MARKETS;
    const active = [
      ...state.positions.map((p) => p.symbol),
      ...state.orders.map((o) => o.symbol),
    ];
    const all = Object.keys(state.specs);
    const ordered: string[] = [];
    for (const s of [...active, ...priority, ...all]) {
      if (s in state.specs && !ordered.includes(s)) ordered.push(s);
      if (ordered.length >= 10) break;
    }
    return ordered;
  }, [state]);
  if (!user)
    return (
      <section className="trading">
        <div className="trading-heading">
          <div className="trading-heading-left">
            <h1>{title}</h1>
          </div>
        </div>
        <p className="trading-subtitle">Sign in to connect your MT5 account.</p>
      </section>
    );
  return (
    <section className="trading">
      <div className="trading-heading">
        <div className="trading-heading-left">
          {embedded ? <h2>{title}</h2> : <h1>{title}</h1>}
        </div>
        <div className="trading-heading-actions">
          {tab === "Strategies" && (
            <>
              <Link to="/training/pine" className="button">Pine Script Studio</Link>
              <Link to="/scripts" className="button">Chart scripts</Link>
              <Link to="/shared-charts" className="button">Shared charts</Link>
            </>
          )}
          <Link to="/trade/local" className="button trading-local-link">
            Connect an MT5 account
          </Link>
          <span
            className={`trading-mode ${connected ? (isRealAccount ? "is-real" : "is-demo") : ""}`}
          >
            <span
              className={`trading-dot ${connected ? (ready ? "is-live" : "is-warn") : ""}`}
              aria-hidden="true"
            />
            {connected
              ? isRealAccount
                ? "Real money"
                : "Demo account"
              : "Account offline"}
          </span>
        </div>
      </div>
      {message && (
        <p role="status" className="trading-note">
          {message}
        </p>
      )}
      {account && <NewsReleaseNotices store={news.store} snapshot={news.snapshot} />}
      {!connected && tab === "Trade management" && <StoredSettings />}
      {!connected ? (
        <div className="trading-connect-shell">
          <div className="trading-connect">
            <div className="trading-connect-header">
              <h2>Connect your MT5 account</h2>
              <p>
                Log in to your MT5 account in this browser to trade from here, or use the Android and
                desktop apps. Your MT5 password stays in this browser and is never sent to our servers.
              </p>
              <div className="row-actions">
                <Link to="/trade/local" className="button primary">
                  Log in to MT5
                </Link>
                <Link to="/paper" className="button">
                  Paper practice
                </Link>
                <Link to="/app" className="button">
                  Get the app
                </Link>
              </div>
            </div>
          </div>
          {serverTradingEnabled ? (
          <form onSubmit={connect} className="trading-connect">
            <div className="trading-connect-header">
              <h2>Saved MT5 accounts</h2>
              <p>
                Choose a saved MT5 account below to connect, or use Log in to MT5 above for direct
                in-browser execution.
              </p>
            </div>
            <label className="trading-connect-full">
              Account
              <select
                value={accountId}
                onChange={(e) => setAccountId(Number(e.target.value))}
              >
                {accounts.map((a) => (
                  <option key={a.id} value={a.id}>
                    {a.login} · {a.server} · {a.mode}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Trading password
              <input
                type="password"
                autoComplete="off"
                required
                placeholder="Broker trading password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
            </label>
            <label>
              Broker connection
              <select
                value={transport}
                onChange={(e) => setTransport(e.target.value)}
              >
                <option value="native">Native MT5</option>
                <option value="webterm">MT5 web terminal</option>
              </select>
            </label>
            <div className="trading-connect-submit">
              <span className="trading-muted">
                Your password stays in session memory and is never stored on disk.
              </span>
              <button className="btn-primary" disabled={busy || !account}>
                {busy ? "Connecting…" : "Connect account"}
              </button>
            </div>
          </form>
          ) : accounts.length > 0 ? (
          <div className="trading-connect">
            <div className="trading-connect-header">
              <h2>Saved MT5 accounts ({accounts.length})</h2>
              <p>
                Open browser MT5 login to connect directly from this browser — your MT5 password
                never touches our servers.
              </p>
            </div>
            <ul>
              {accounts.map((a) => (
                <li key={a.id}>
                  <strong>{a.login}</strong> · {a.server} ({a.mode})
                </li>
              ))}
            </ul>
            <div className="row-actions">
              <Link to="/trade/local" className="button primary">
                Connect in browser
              </Link>
            </div>
          </div>
          ) : null}
          <aside className="trading-connect-aside">
            <span className="trading-eyebrow">Workspace capabilities</span>
            <h3>One desk for manual and signal execution</h3>
            <ul>
              <li>Direct MT5 native and web-terminal execution with pre-trade risk sizing.</li>
              <li>Live position telemetry with one-click breakeven, partials, and trailing controls.</li>
              <li>Interactive broker charts with automatic structure zones, period highs/lows, and order flow.</li>
              <li>Explicit arm/disarm safety switch and immutable order review before every send.</li>
            </ul>
          </aside>
        </div>
      ) : (
        <>
          <div className="trading-session">
            <div className="trading-session-id">
              <span
                className={`trading-dot ${state?.engine.transport_up ? "is-live" : "is-warn"}`}
                aria-hidden="true"
              />
              <b>
                {state
                  ? `${state.login} · ${state.server}`
                  : "Loading broker account…"}
              </b>
              <span className="trading-session-status">
                {state?.engine.transport_up
                  ? "Broker connected"
                  : "Waiting for broker"}
              </span>
            </div>
            <div className="trading-session-controls">
              <span
                className={`trading-armed-pill ${state?.engine.armed ? "is-armed" : "is-disarmed"}`}
              >
                <span
                  className={`trading-dot ${state?.engine.armed ? "is-live" : "is-warn"}`}
                  aria-hidden="true"
                />
                {state?.engine.armed ? "Engine armed" : "Engine disarmed"}
              </span>
              <button
                className={state?.engine.armed ? "btn-compact" : "btn-compact btn-primary"}
                disabled={
                  !ready ||
                  busy ||
                  state?.engine.find_only ||
                  (!state?.engine.armed &&
                    (!warningRead || (isRealAccount && !realAccount)))
                }
                onClick={() =>
                  void control(state?.engine.armed ? "/disarm" : "/arm", {
                    warning_read: warningRead,
                    real_account: realAccount,
                  })
                }
              >
                {state?.engine.armed ? "Disarm" : "Arm trading"}
              </button>
              <button
                className="btn-compact"
                hidden={execution?.account.paused === true}
                disabled={!ready || busy || !execution}
                onClick={() =>
                  void control("/execution/pause", {
                    reason: "Paused from website",
                  })
                }
              >
                Pause new entries
              </button>
              <button
                className="btn-compact btn-buy-outline"
                hidden={
                  execution?.account.paused === false &&
                  !execution.account.hard_stop
                }
                disabled={!ready || busy || !execution}
                onClick={() =>
                  void control("/execution/resume", { acknowledge: true })
                }
              >
                Resume entries
              </button>
              <button
                className="btn-compact btn-danger-outline"
                disabled={busy || pendingRequest}
                onClick={() => {
                  void api
                    .call("/disconnect", jsonObjectDecoder, "POST")
                    .then(() => {
                      setConnected(false);
                      setState(null);
                      setExecution(null);
                    })
                    .catch(report);
                }}
              >
                Disconnect
              </button>
            </div>
          </div>
          {state && (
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
                <dt>Floating P&amp;L</dt>
                <dd
                  className={
                    Math.abs(floatingPnl) < 0.005
                      ? ""
                      : floatingPnl > 0
                        ? "is-pos"
                        : "is-neg"
                  }
                >
                  {signedResult(floatingPnl)} {state.currency}
                </dd>
              </div>
              <div>
                <dt>Free margin</dt>
                <dd>{formatMoney(Number(state.margin_free), state.currency)}</dd>
              </div>
              <div>
                <dt>Open / Pending</dt>
                <dd>
                  {state.positions.length} / {state.orders.length}
                </dd>
              </div>
            </dl>
          )}
          {!ready && (
            <p role="alert" className="trading-alert-banner">
              Waiting for the selected account identity and broker connection.
              Trading controls are unavailable.
            </p>
          )}
          {!state?.engine.armed && (
            <div className="trading-warning">
              <p>
                Arming allows this engine to send real orders and run enabled
                automatic strategies. Broker losses can exceed your planned
                risk.
              </p>
              <div className="trading-warning-checks">
                <label>
                  <input
                    type="checkbox"
                    checked={warningRead}
                    onChange={(e) => setWarningRead(e.target.checked)}
                  />{" "}
                  I have read and accept the trading warning.
                </label>
                {isRealAccount && (
                  <label>
                    <input
                      type="checkbox"
                      checked={realAccount}
                      onChange={(e) => setRealAccount(e.target.checked)}
                    />{" "}
                    I understand this is a real money account.
                  </label>
                )}
              </div>
            </div>
          )}
          {/* New order is an action on Trades (and on the chart), not a tab of its own. */}
          {(tab === "Trades" || tab === "New order") && (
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
            </div>
          )}
          <div
            className={`trading-workspace ${tab === "New order" ? "trading-workspace-order" : ""}`}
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
              {tab === "Alerts" && <PriceAlerts key={identityKey} api={api} state={state} report={report} brandName={brand.name} />}
              {(tab === "Trade management" || tab === "Strategies") && (
                <TradingSettings
                  key={`${identityKey}:${tab}`}
                  api={api}
                  strategies={tab === "Strategies"}
                  ready={ready}
                  report={report}
                />
              )}
              {tab === "Trade management" && (
                <LowAccountOverrides api={api} ready={ready} report={report} />
              )}
              {tab === "Calendar" && (
                <TradingCalendar api={api} report={report} />
              )}
            </div>
            <aside className="trading-context" aria-label="Desk status">
              {state && watchlistSymbols.length > 0 && (
                <section className="trading-rail-card" aria-label="Market watch">
                  <span className="trading-eyebrow">Market watch</span>
                  <h2>Live quotes</h2>
                  <div className="watchlist-table">
                    {watchlistSymbols.map((sym) => {
                      const q = state.quotes[sym];
                      return (
                        <button
                          key={sym}
                          type="button"
                          className="watchlist-row"
                          disabled={pendingRequest}
                          title={`Open ${sym} order ticket`}
                          onClick={() => {
                            setLadderPrefill({
                              symbol: sym,
                              kind: "buy_limit",
                              price: q?.bid ?? 0,
                              words: `${sym} from Market Watch`,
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
              <section className="trading-rail-card">
                <span className="trading-eyebrow">Account control</span>
                <h2>{pendingRequest ? "Review in progress" : tab}</h2>
                <dl>
                  <div>
                    <dt>Execution</dt>
                    <dd className={state?.engine.armed ? "is-pos" : ""}>
                      {state?.engine.armed ? "Armed" : "Disarmed"}
                    </dd>
                  </div>
                  <div>
                    <dt>New entries</dt>
                    <dd>
                      {!execution
                        ? "Checking"
                        : execution.account.hard_stop
                          ? "Risk stopped"
                          : execution.account.paused
                            ? "Paused"
                            : "Not paused"}
                    </dd>
                  </div>
                  <div>
                    <dt>Live updates</dt>
                    <dd className={streamReady ? "is-pos" : ""}>
                      {streamReady ? "Connected" : "Reconnecting"}
                    </dd>
                  </div>
                  <div>
                    <dt>Open positions</dt>
                    <dd>{state?.positions.length ?? 0}</dd>
                  </div>
                  <div>
                    <dt>Pending orders</dt>
                    <dd>{state?.orders.length ?? 0}</dd>
                  </div>
                </dl>
                {pendingRequest && (
                  <p>
                    Keep this exact request open until its outcome is confirmed. Your reviewed intent is saved for this account.
                  </p>
                )}
              </section>
            </aside>
          </div>
        </>
      )}
    </section>
  );
}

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
}: {
  identityKey: string;
  api: Trading;
  state: CoreState;
  ready: boolean;
  refresh: () => Promise<CoreState>;
  report: (e: unknown) => void;
  onPending: (pending: boolean) => void;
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
    setSl(String(t.sl));
    setTp(String(t.tp));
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
      if (definitiveRefusal(e)) {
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
                Stop
                <input
                  type="number"
                  step="any"
                  min={"kind" in selected ? 0 : 0.00000001}
                  required
                  value={sl}
                  disabled={!!request}
                  onChange={(e) => setSl(e.target.value)}
                />
              </label>
              <label>
                Target
                <input
                  type="number"
                  step="any"
                  min={"kind" in selected ? 0 : 0.00000001}
                  required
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
  const sizing = sizedVolume({
    mode: sizeMode,
    value: Number(lots),
    equity: state.equity,
    entry: entryPrice,
    stop: Number(sl),
    spec,
  });
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!review) {
      if (sizing.error) {
        setNote(sizing.error);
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
        (oneClick && !pending ? "/one-click" : "/mutate"),
    );
  }
  async function send(
    request: NonNullable<typeof review>,
    endpoint: "/mutate" | "/one-click",
  ) {
    setBusy(true);
    try {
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
      if (definitiveRefusal(e)) {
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
          From the depth ladder: {ladder.words}. Add a stop and a target, then review it. Nothing is sent until you confirm.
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
            Stop loss
            <input
              type="number"
              step="any"
              min="0.00000001"
              required
              value={sl}
              onChange={(e) => setSl(e.target.value)}
            />
          </label>
          <label>
            Take profit
            <input
              type="number"
              step="any"
              min="0.00000001"
              required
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
          <strong>{formatMoney(sizing.risk, state.currency)}</strong>
        </div>
        <div>
          <span>Reward : Risk</span>
          <strong>{rrRatio !== null ? `1 : ${rrRatio.toFixed(2)}` : "—"}</strong>
        </div>
      </div>
      {sizing.error && <p className="trading-alert-banner">{sizing.error}</p>}
      {review && (
        <p className="trading-note">
          Review {kind.replaceAll("_", " ")} {symbol},{" "}
          {wireText(review.command.volume)} lots, SL {sl}, TP {tp}. Request{" "}
          {review.client_mutation_id}
        </p>
      )}
      {note && <p role="status" className="trading-note">{note}</p>}
      <div className="order-submit-row">
        <button
          className={review ? "btn-primary" : isBuyKind ? "btn-buy" : "btn-sell"}
          disabled={
            !ready ||
            busy ||
            !state.engine.armed ||
            (!review && !!sizing.error) ||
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
  const closedNet = useMemo(
    () => trades.reduce((sum, t) => sum + (t.review.net ?? 0), 0),
    [trades],
  );
  const winners = useMemo(
    () => trades.filter((t) => (t.review.net ?? 0) > 0).length,
    [trades],
  );
  const winRate = trades.length > 0 ? Math.round((winners / trades.length) * 100) : null;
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
      <div className="trading-section-head">
        <h2>Closed trades</h2>
        <label className="history-period-field">
          <span>Period</span>
          <select value={days} onChange={(e) => setDays(Number(e.target.value))}>
            {[7, 30, 90, 365].map((d) => (
              <option key={d} value={d}>
                {d} days
              </option>
            ))}
          </select>
        </label>
      </div>
      <div className="history-summary">
        <div>
          <span>Window</span>
          <strong>Last {days}d</strong>
        </div>
        <div>
          <span>Closed trades</span>
          <strong>{trades.length}</strong>
        </div>
        <div>
          <span>Win rate</span>
          <strong>{winRate !== null ? `${winRate}%` : "—"}</strong>
        </div>
        <div>
          <span>Net P&amp;L</span>
          <strong className={Math.abs(closedNet) < 0.005 ? "" : closedNet > 0 ? "is-pos" : "is-neg"}>
            {formatMoney(closedNet, state?.currency ?? "", true)}
          </strong>
        </div>
      </div>
      {trades.length === 0 ? (
        <div className="trading-card">
          <p className="muted small">No closed trades in this period.</p>
        </div>
      ) : (
        <div className="trading-scroll">
          <table>
            <thead>
              <tr>
                <th>Closed</th>
                <th>Market</th>
                <th>Side</th>
                <th>Entry → exit</th>
                <th>Net</th>
                <th>Chart</th>
              </tr>
            </thead>
            <tbody>
              {trades.map((t) => {
                const netVal = t.review.net ?? 0;
                return (
                  <tr key={t.positionId}>
                    <td>{new Date(t.review.closeTime * 1000).toLocaleString()}</td>
                    <td><strong>{t.review.symbol}</strong></td>
                    <td>
                      <span className={`dir-badge ${t.review.isBuy ? "is-buy" : "is-sell"}`}>
                        {t.review.isBuy ? "▲ buy" : "▼ sell"}
                      </span>
                    </td>
                    <td>
                      {displayPrice(t.review.entry, t.review.symbol, state)} → {t.review.exit === null ? "—" : displayPrice(t.review.exit, t.review.symbol, state)}
                    </td>
                    <td className={Math.abs(netVal) < 0.005 ? "" : netVal > 0 ? "is-pos" : "is-neg"}>
                      {t.review.net === null || t.review.net === undefined ? "—" : formatMoney(t.review.net, state?.currency ?? "", true)}
                    </td>
                    <td>
                      <button type="button" className="btn-compact" onClick={() => void review(t)}>Review on chart</button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <div className="trading-section-head trading-section-spacer">
        <h2>Broker history</h2>
        <span className="trading-muted">{periodDeals.length} deals</span>
      </div>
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
                    {d.side} {d.entry}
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
    </section>
  );
}
