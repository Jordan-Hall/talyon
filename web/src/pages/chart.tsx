// True full-screen Chart Terminal workspace (mobile-first & desktop parity).
// Uses the exact same full-screen canvas + Pine Script Studio + Cloud Saved Views
// + ATM Strategy Execution + Drag SL/TP whether viewing reference feeds or live MT5.

import { DEFAULT_MARKET, DEFAULT_MARKETS } from "../trading/markets";
import { groupResultWords, runGroup } from "../trading/groups";
import { MergedTrades } from "../trading/MergedTrades";
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";

import {
  dispatchAiChartActions,
  publishActiveChartContext,
  requestOpenFloatingAi,
  subscribeAiChartActions,
} from "../ai/talyon-ai";
import { readDrawings, writeDrawings } from "../chart/liveChart";
import type { Hub } from "../api/hub";
import { liveQuote as livePublicQuote } from "../api/anonPaper";
import { subscribePublicTicks, type PaperSymbolQuote } from "../api/paper";
import { array, unknownValue } from "../api/decode";
import { friendlyError, HubError } from "../api/http";
import { Link, navigate, usePath } from "../app/router";
import { useApp, useSwitch } from "../app/context";
import { useDark } from "../app/theme";
import type { Bar } from "../api/types";
import { cleanBars, type BarSource, type Timeframe } from "../chart/bars";
import { evalFormulaBars, formulaSymbols, isFormulaExpression, parseFormula } from "../chart/formula";
import type { ChartOrders } from "../chart/OrderOnChart";
import { NO_RANGES, readRanges, sizeAgreed, type PriceRanges } from "../chart/priceRange";
import { deliverOrder, type OrderIntentHeld, type OrderOutcome } from "../trading/deliver";
import { stopRuleFor, stopRules, type StopRule } from "../trading/rules";
import { intentKey, pendingIntent } from "../trading/intent";
import { BalanceWarning, UnfinishedOrders } from "../trading/UnfinishedOrders";
import { DEFAULT_ATM_TEMPLATES, planAtmOrder } from "../chart/atm";
import {
  UnifiedChart,
  type LiveChartTrade,
  type PineVisualOverlay,
} from "../chart/UnifiedChart";
import {
  fetchChartWorkspace,
  fetchSharedChartView,
  saveChartWorkspace,
  shareChartView,
  type ChartLayoutId,
  type ChartWorkspaceState,
  type SavedChartView,
  type SavedPineChartScript,
  type SharedChartSnapshot,
} from "../chart/workspace";
import { CommandPalette, type PaletteItem } from "../chart/CommandPalette";
import { SecondaryChartPane } from "../chart/SecondaryChartPane";
import { openChartPopout, symbolFromAddress } from "../chart/popout";
import { currentNavigationPath } from "../app/navigation-path";
import { PriceLadder } from "../chart/PriceLadder";
import { ScannerDock } from "../chart/ScannerDock";
import { ComputerDock } from "../chart/ComputerDock";
import { applyToChart, chartContext, type Suggestion } from "../chart/suggestions";
import { fallbackDigits, formatPrice } from "../chart/priceAxis";
import { alertStoreFor, draftAt, levelOf, moved, sameMarket } from "../trading/alert-rules";
import { hubScriptId, readShelf, shelve, useChartScripts } from "../chart/chartScripts";
import { Markup } from "../api/markup";
import { ExecutionAnalytics } from "../chart/ExecutionAnalytics";
import type { ClosedTradeMetricInput } from "../chart/analytics-calc";
import { PineStudioDock } from "../pine/PineStudio";
import { accountLabel } from "../api/paper-desk";
import { useDesk, useDeskLive } from "../trading/desk";
import { useLoad } from "../ui/ui";
import {
  barDecoder,
  quoteDecoder,
  resultDecoder,
  reviewedTrade,
  statusDecoder,
  planAnswerDecoder,
} from "../api/trading";
import { watchMarkupStream } from "../api/markup-stream";
import { pollChartClose } from "../orderflow/feed";
import { OrderflowSection } from "../orderflow/OrderflowView";

/** The hub as a bar source: `GET /v1/market/bars`. */
export function hubBars(hub: Hub): BarSource {
  return {
    // The brand's own feed first; when it has none, the free one a visitor already gets.
    bars: (symbol, timeframe, count) => hub.bars(symbol, timeframe, count).catch((e: unknown) => hub.publicBars(symbol, timeframe, count).catch(() => { throw e; })),
  };
}

/** Public unauthenticated bar source: `GET /v1/public/market/bars`. */
export function publicHubBars(hub: Hub): BarSource {
  return {
    bars: (symbol, timeframe, count) => hub.publicBars(symbol, timeframe, count),
  };
}

const PUBLIC_SYMBOLS: string[] = [...DEFAULT_MARKETS, "XAUUSD", "XAGUSD", "US30", "USOIL"];

const GUEST_WORKSPACE_KEY = "gd.guest.chart.workspace.v1";

function loadGuestWorkspace(): ChartWorkspaceState | null {
  try {
    const raw = window.localStorage.getItem(GUEST_WORKSPACE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<ChartWorkspaceState>;
    return {
      version: 0,
      activeViewId: typeof parsed.activeViewId === "string" ? parsed.activeViewId : null,
      views: Array.isArray(parsed.views) ? parsed.views : [],
      activeAtmId: typeof parsed.activeAtmId === "string" ? parsed.activeAtmId : DEFAULT_ATM_TEMPLATES[0]!.id,
      atmTemplates: Array.isArray(parsed.atmTemplates) && parsed.atmTemplates.length > 0 ? parsed.atmTemplates : DEFAULT_ATM_TEMPLATES,
      pineScripts: Array.isArray(parsed.pineScripts) ? parsed.pineScripts : [],
      extra: parsed.extra && typeof parsed.extra === "object" && !Array.isArray(parsed.extra) ? parsed.extra : {},
    };
  } catch {
    return null;
  }
}

function saveGuestWorkspace(ws: ChartWorkspaceState) {
  try {
    window.localStorage.setItem(GUEST_WORKSPACE_KEY, JSON.stringify(ws));
  } catch {
    // ignore storage quota errors
  }
}

const DEFAULT_SYMBOLS: string[] = [...DEFAULT_MARKETS];

/** The markets a chart offers before a broker's own list is known. */
export function chartSymbolsFor(signedIn: boolean): string[] {
  return signedIn ? DEFAULT_SYMBOLS : PUBLIC_SYMBOLS;
}

/** Charts side by side inside this window: the fallback where pop-ups are blocked. */
const LAYOUTS: [ChartLayoutId, string][] = [
  ["1", "One chart"],
  ["2h", "Two, side by side"],
  ["2v", "Two, stacked"],
  ["1+2", "One large and two small"],
  ["2x2", "Four (2×2)"],
];

interface ExtraPane { symbol: string; timeframe: Timeframe }
const CHARTS_KEY = "uc.charts";
function keptCharts(): { layout: ChartLayoutId; linked: boolean; panes: ExtraPane[] } | null {
  try {
    const v = JSON.parse(window.localStorage.getItem(CHARTS_KEY) ?? "null") as { layout?: unknown; linked?: unknown; panes?: unknown } | null;
    const layout = LAYOUTS.find(([id]) => id === v?.layout)?.[0];
    const panes = Array.isArray(v?.panes) ? (v.panes as ExtraPane[]) : [];
    if (!layout || panes.length !== 3 || !panes.every((p) => typeof p?.symbol === "string" && p.symbol && Object.hasOwn(TF_SEC, p.timeframe))) return null;
    return { layout, linked: v?.linked !== false, panes };
  } catch {
    return null;
  }
}

const TF_SEC: Record<Timeframe, number> = {
  M1: 60,
  M5: 300,
  M15: 900,
  M30: 1800,
  H1: 3600,
  H4: 14400,
  D1: 86400,
};

export function ChartPage() {
  const { hub, user, brand } = useApp();
  const dark = useDark();
  const source = useMemo(() => (user ? hubBars(hub) : publicHubBars(hub)), [hub, user]);
  const { desk, trading, account } = useDesk();
  const { state: coreState } = useDeskLive();
  const [channels] = useLoad(
    () => (user ? hub.channels() : Promise.resolve([])),
    [hub, user],
  );
  /** An account to trade from. A paper one has no broker of its own: its prices are the hub's. */
  const connectedHere = Boolean(user) && account !== null;
  const brokerPrices = connectedHere && !account?.paper;

  const [publicQuote, setPublicQuote] = useState<PaperSymbolQuote | null>(null);
  const [liveBars, setLiveBars] = useState<Bar[] | null>(null);
  const [tradeNotice, setTradeNotice] = useState("");

  const refreshCore = useCallback(async () => {
    if (!connectedHere) return null;
    return desk.refresh().catch(() => null);
  }, [connectedHere, desk]);

  const brokerSymbols = useMemo(
    () => (coreState ? Object.keys(coreState.specs) : []),
    [coreState],
  );
  const brokerLabel = brokerPrices && coreState ? `MT5 · ${coreState.login}` : brokerPrices ? "MT5" : "";

  const symbols = useMemo(() => {
    if (!user) return PUBLIC_SYMBOLS;
    const fromChannels =
      channels.state === "ready"
        ? channels.value.map((c) => c.default_symbol.toUpperCase()).filter(Boolean)
        : [];
    return [...new Set([...brokerSymbols, ...DEFAULT_SYMBOLS, ...fromChannels])];
  }, [user, brokerSymbols, channels]);

  // A link from Trades names the market to open on (/chart?symbol=XAUUSD).
  const [symbol, setSymbol] = useState(
    () => symbolFromAddress(currentNavigationPath(window.location)) ?? DEFAULT_SYMBOLS[0] ?? DEFAULT_MARKET,
  );
  const [timeframe, setTimeframe] = useState<Timeframe>("M15");
  // A link followed while the chart is already open: the market, or Pine Studio and the marketplace.
  const address = usePath();
  const [askedScripts, setAskedScripts] = useState<{ tab: "editor" | "marketplace" } | null>(null);
  useEffect(() => {
    const asked = symbolFromAddress(address);
    if (asked) setSymbol(asked);
    const scripts = new URLSearchParams(address.split("?")[1] ?? "").get("scripts");
    if (!scripts) return;
    setAskedScripts({ tab: scripts === "marketplace" ? "marketplace" : "editor" });
    // Asked once: the same link works again after the panel is closed.
    navigate("/chart", true);
  }, [address]);
  // A backtest is drawn until something else is.
  const [pinePreview, setPinePreview] = useState<PineVisualOverlay | null>(null);
  const [scriptTab, setScriptTab] = useState<"editor" | "marketplace">("editor");
  const [editingPineScript, setEditingPineScript] = useState<SavedPineChartScript | null>(null);
  const [workspace, setWorkspace] = useState<ChartWorkspaceState>({
    version: 0,
    activeViewId: null,
    views: [],
    activeAtmId: DEFAULT_ATM_TEMPLATES[0]!.id,
    atmTemplates: DEFAULT_ATM_TEMPLATES,
    pineScripts: [],
    extra: {},
  });
  const [viewsSyncing, setViewsSyncing] = useState(false);
  const [workspaceReady, setWorkspaceReady] = useState(false);
  const signedIn = Boolean(user);
  // A read that crosses a save would show the chart as it was before the save.
  const saving = useRef(0);

  // Signed in, the workspace follows every other app: the hub says when it changed.
  useEffect(() => {
    setWorkspaceReady(false);
    if (!signedIn) {
      const local = loadGuestWorkspace();
      if (local) setWorkspace(local);
      setWorkspaceReady(true);
      return;
    }
    let alive = true;
    const load = () =>
      void fetchChartWorkspace(hub)
        .then((ws) => {
          if (!alive || saving.current > 0) return;
          setWorkspace((cur) => (ws.version < cur.version ? cur : ws));
          setWorkspaceReady(true);
        })
        .catch(() => {});
    setWorkspace((cur) => ({ ...cur, version: 0 }));
    load();
    const stop = watchMarkupStream(() => hub.session.accessToken(), load, ["hello", "chart_workspace"]);
    const onFocus = () => document.visibilityState === "visible" && load();
    document.addEventListener("visibilitychange", onFocus);
    return () => {
      alive = false;
      stop();
      document.removeEventListener("visibilitychange", onFocus);
    };
  }, [hub, signedIn]);

  const persistWorkspace = useCallback(
    (optimistic: ChartWorkspaceState, apply: (cur: ChartWorkspaceState) => ChartWorkspaceState) => {
      setWorkspace(optimistic);
      if (!user) {
        saveGuestWorkspace(optimistic);
        return;
      }
      setViewsSyncing(true);
      saving.current += 1;
      void saveChartWorkspace(hub, optimistic, apply)
        .then((saved) => setWorkspace((cur) => (saved.version < cur.version || saving.current > 1 ? cur : saved)))
        .catch(() => {})
        .finally(() => {
          saving.current -= 1;
          setViewsSyncing(saving.current > 0);
        });
    },
    [hub, user],
  );

  const handleShared = useCallback(
    (change: (latest: Record<string, unknown>) => Record<string, unknown>) => {
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => ({ ...cur, extra: change(cur.extra) });
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );

  const handleSavePineScript = useCallback(
    (script: SavedPineChartScript) => {
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => {
        const byId = cur.pineScripts.findIndex((p) => p.id === script.id);
        const idx =
          byId >= 0
            ? byId
            : cur.pineScripts.findIndex((p) => p.title.toLowerCase() === script.title.toLowerCase());
        const nextScripts =
          idx >= 0
            ? cur.pineScripts.map((p, i) => (i === idx ? script : p))
            : [...cur.pineScripts, script];
        const next = nextScripts.slice(0, 24);
        return { ...cur, pineScripts: next, extra: shelve(cur.extra, [], next) };
      };
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );

  const handleApplyPineScripts = useCallback(
    (scripts: SavedPineChartScript[]) => {
      // A view brings its own scripts. The ones it takes off stay in My scripts.
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => {
        const next = scripts.slice(0, 24);
        const kept = new Set(next.map((p) => p.id));
        return { ...cur, pineScripts: next, extra: shelve(cur.extra, cur.pineScripts.filter((p) => !kept.has(p.id)), next) };
      };
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );

  const handleTogglePineScript = useCallback(
    (id: string) => {
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => ({
        ...cur,
        pineScripts: cur.pineScripts.map((p) => (p.id === id ? { ...p, enabled: !p.enabled } : p)),
      });
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );

  /** Off the chart. One of the member's own stays in My scripts; an installed one can be installed again. */
  const handleRemovePineScript = useCallback(
    (id: string) => {
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => ({
        ...cur,
        pineScripts: cur.pineScripts.filter((p) => p.id !== id),
        extra: shelve(cur.extra, cur.pineScripts.filter((p) => p.id === id), []),
      });
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );
  const handleDeletePineScript = useCallback(
    (id: string) => {
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => ({
        ...cur,
        extra: { ...cur.extra, pine_off: readShelf(cur.extra).filter((p) => p.id !== id) },
      });
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );

  const handleClearPineScripts = useCallback(() => {
    setPinePreview(null);
    if (workspace.pineScripts.length === 0) return;
    const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => ({
      ...cur,
      pineScripts: cur.pineScripts.map((p) => ({ ...p, enabled: false })),
    });
    persistWorkspace(apply(workspace), apply);
  }, [persistWorkspace, workspace]);

  const handleSaveView = useCallback(
    (view: SavedChartView, mode: "create" | "update") => {
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => {
        const nextViews =
          mode === "update"
            ? cur.views.map((v) => (v.id === view.id ? view : v))
            : [view, ...cur.views.filter((v) => v.id !== view.id)];
        return { ...cur, activeViewId: view.id, views: nextViews };
      };
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );

  const handleDeleteView = useCallback(
    (id: string) => {
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => ({
        ...cur,
        activeViewId: cur.activeViewId === id ? null : cur.activeViewId,
        views: cur.views.filter((v) => v.id !== id),
      });
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );

  const handleActivateView = useCallback(
    (id: string | null) => {
      if (workspace.activeViewId === id) return;
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => ({
        ...cur,
        activeViewId: id,
      });
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );

  const handleSelectAtm = useCallback(
    (id: string) => {
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => ({
        ...cur,
        activeAtmId: id,
      });
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );

  const fetchSingleBars = useCallback(
    (sym: string) =>
      brokerPrices
        ? trading
            .core(
              `/bars?symbol=${encodeURIComponent(sym)}&tf=${timeframe}&count=500`,
              array(barDecoder),
            )
            .then(cleanBars)
            .catch(() => source.bars(sym, timeframe, 500).then(cleanBars))
        : source.bars(sym, timeframe, 500).then(cleanBars),
    [brokerPrices, trading, source, timeframe],
  );

  const [chartBars, reloadBars] = useLoad(
    async () => {
      if (isFormulaExpression(symbol)) {
        const expr = parseFormula(symbol);
        const syms = formulaSymbols(expr);
        const entries = await Promise.all(
          syms.map(async (s) => [s, await fetchSingleBars(s)] as const),
        );
        const series: Record<string, Bar[]> = {};
        for (const [s, b] of entries) series[s] = b;
        return evalFormulaBars(expr, series);
      }
      return fetchSingleBars(symbol);
    },
    [fetchSingleBars, symbol],
  );

  useEffect(() => {
    setLiveBars(null);
    setPublicQuote(null);
  }, [symbol, timeframe, trading]);

  // Free real-time tick-by-tick SSE stream when not attached to a personal MT5 session:
  // updates Bid/Ask and the forming candlestick instantaneously just like live broker trading.
  useEffect(() => {
    if (brokerPrices || typeof EventSource === "undefined") return;
    const symUp = symbol.toUpperCase();
    const applyTick = (q: PaperSymbolQuote) => {
      setPublicQuote(q);
      const mid = (q.bid + q.ask) * 0.5;
      const tsSec = Math.floor(q.updated_ms / 1000);
      const bucket = Math.floor(tsSec / TF_SEC[timeframe]) * TF_SEC[timeframe];
      setLiveBars((prev) => {
        const base = prev ?? (chartBars.state === "ready" ? chartBars.value : []);
        if (base.length === 0) return prev;
        const last = base[base.length - 1]!;
        if (bucket > last.time) {
          return [
            ...base.slice(-499),
            { time: bucket, open: mid, high: mid, low: mid, close: mid },
          ];
        }
        const nextLast: Bar = {
          ...last,
          high: Math.max(last.high, mid),
          low: Math.min(last.low, mid),
          close: mid,
        };
        return [...base.slice(0, -1), nextLast];
      });
    };

    const apply = (quotes: PaperSymbolQuote[]) => {
      const q = livePublicQuote(symUp, quotes);
      if (q) applyTick(q);
      else setPublicQuote(null);
    };
    const unsub = subscribePublicTicks({
      onSnapshot: apply,
      onTick: (t) => {
        if (t.symbol.toUpperCase() === symUp) apply([{ ...t, contract_size: 0, note: t.note ?? "" }]);
      },
    });
    // A market that closed stops sending: its last quote is not a live one.
    const old = window.setInterval(() => setPublicQuote((q) => (q && Date.now() - q.updated_ms > 5 * 60_000 ? null : q)), 15_000);
    return () => {
      window.clearInterval(old);
      unsub();
    };
  }, [brokerPrices, symbol, timeframe, chartBars]);

  // With a broker connected, its own ticks move the forming candle.
  useEffect(() => {
    if (!brokerPrices) return;
    const stop = desk.listen((name, data) => {
      if (name !== "tick") return;
      const q = quoteDecoder(data, "tick");
      if (q.symbol.toUpperCase() !== symbol.toUpperCase() || !(q.bid > 0)) return;
      const bucket = Math.floor(q.time_ms / 1000 / TF_SEC[timeframe]) * TF_SEC[timeframe];
      setLiveBars((prev) => {
        const base = prev ?? (chartBars.state === "ready" ? chartBars.value : []);
        if (base.length === 0) return prev;
        const last = base[base.length - 1]!;
        if (bucket > last.time) return [...base.slice(-499), { time: bucket, open: q.bid, high: q.bid, low: q.bid, close: q.bid }];
        return [...base.slice(0, -1), { ...last, high: Math.max(last.high, q.bid), low: Math.min(last.low, q.bid), close: q.bid }];
      });
    });

    const syncBars = setInterval(() => {
      void trading
        .core(
          `/bars?symbol=${encodeURIComponent(symbol)}&tf=${timeframe}&count=500`,
          array(barDecoder),
        )
        .then((raw) => setLiveBars(cleanBars(raw)))
        .catch(() => {});
    }, 15_000);

    return () => {
      stop();
      clearInterval(syncBars);
    };
  }, [brokerPrices, desk, trading, symbol, timeframe, chartBars]);

  const liveTrades = useMemo<LiveChartTrade[]>(() => {
    if (!coreState) return [];
    const symUp = symbol.toUpperCase();
    const pos: LiveChartTrade[] = coreState.positions
      .filter((p) => p.symbol.toUpperCase() === symUp)
      .map((p) => ({
        ticket: p.ticket,
        isPending: false,
        side: p.side.toLowerCase().includes("sell") ? "sell" : "buy",
        volume: p.volume,
        entry: p.price_open,
        sl: p.sl,
        tp: p.tp,
        pnl: p.profit + p.swap + p.commission,
        tickSize: coreState.specs[p.symbol]?.tick_size,
        tickValue: coreState.specs[p.symbol]?.tick_value,
      }));
    const ords: LiveChartTrade[] = coreState.orders
      .filter((o) => o.symbol.toUpperCase() === symUp)
      .map((o) => ({
        ticket: o.ticket,
        isPending: true,
        side: o.kind.toLowerCase().includes("sell") ? "sell" : "buy",
        volume: o.volume,
        entry: o.price,
        sl: o.sl,
        tp: o.tp,
        pnl: 0,
        kind: o.kind,
        tickSize: coreState.specs[o.symbol]?.tick_size,
        tickValue: coreState.specs[o.symbol]?.tick_value,
      }));
    return [...pos, ...ords];
  }, [coreState, symbol]);

  const liveQuote = useMemo(() => {
    const q = coreState?.quotes[symbol];
    if (q && q.bid > 0 && q.ask > 0) return { bid: q.bid, ask: q.ask };
    if (publicQuote && publicQuote.bid > 0 && publicQuote.ask > 0) {
      return { bid: publicQuote.bid, ask: publicQuote.ask };
    }
    return null;
  }, [coreState, symbol, publicQuote]);

  const handleModifyTradeLine = useCallback(
    async (ticket: number, role: "sl" | "tp", newPrice: number) => {
      if (!coreState) return;
      const trade =
        coreState.positions.find((p) => p.ticket === ticket) ??
        coreState.orders.find((o) => o.ticket === ticket);
      if (!trade) return;
      const spec = coreState.specs[trade.symbol];
      const rounded = spec ? Number(newPrice.toFixed(spec.digits)) : Number(newPrice.toFixed(2));
      const op: Record<string, number | string> = {
        action: "edit",
        sl: role === "sl" ? rounded : trade.sl,
        tp: role === "tp" ? rounded : trade.tp,
      };
      if ("kind" in trade) op.entry = trade.price;
      try {
        const payload = reviewedTrade(coreState, trade, op, `mobile:${crypto.randomUUID()}`);
        const res = await trading.core("/execution/trade-action", resultDecoder, "POST", payload);
        setTradeNotice(
          res.ok
            ? `Updated #${ticket} ${role.toUpperCase()} → ${rounded}`
            : `Refused: ${res.error || "broker rejected edit"}`,
        );
        await refreshCore();
      } catch (e) {
        setTradeNotice(friendlyError(e));
      }
    },
    [coreState, trading, refreshCore],
  );

  const handleCloseTrade = useCallback(
    async (ticket: number) => {
      if (!coreState) return;
      const trade =
        coreState.positions.find((p) => p.ticket === ticket) ??
        coreState.orders.find((o) => o.ticket === ticket);
      if (!trade) {
        setTradeNotice(`#${ticket} is no longer open.`);
        return;
      }
      try {
        const result = await runGroup(trading, coreState, [trade], { action: "close" });
        setTradeNotice(groupResultWords(result, 1));
        await refreshCore();
      } catch (e) {
        setTradeNotice(friendlyError(e));
      }
    },
    [coreState, trading, refreshCore],
  );

  const handleBatchAction = useCallback(
    async (action: "be_winners" | "close_winners" | "flatten_symbol") => {
      if (!coreState) return;
      const symUp = symbol.toUpperCase();
      const matching = coreState.positions.filter((p) => p.symbol.toUpperCase() === symUp);
      const eligible = action === "flatten_symbol"
        ? matching
        : matching.filter((p) => p.profit + p.swap + p.commission > 0);
      if (eligible.length === 0) {
        setTradeNotice("No eligible positions.");
        return;
      }
      try {
        const result = await runGroup(trading, coreState, eligible,
          { action: action === "be_winners" ? "breakeven" : "close" });
        setTradeNotice(groupResultWords(result, eligible.length));
        await refreshCore();
      } catch (e) {
        setTradeNotice(friendlyError(e));
      }
    },
    [coreState, symbol, trading, refreshCore],
  );

  // Order flow lines up with this chart's own prices (each market's newest 1-minute close).
  const orderflowOn = useSwitch("orderflow");
  const startPoll = useRef<((s: string) => void) | null>(null);
  const closes = useRef<Map<string, ReturnType<typeof pollChartClose>>>(new Map());
  useEffect(() => {
    if (!orderflowOn) return;
    const polls = closes.current;
    startPoll.current = (s) => {
      // The hub's name for the S&P 500 differs from the chart's.
      if (!polls.has(s)) polls.set(s, pollChartClose((x) => hub.bars(x === "US500" ? "SPX500" : x, "M1", 2), s));
    };
    return () => {
      for (const p of polls.values()) p.stop();
      polls.clear();
      startPoll.current = null;
    };
  }, [hub, orderflowOn]);
  const chartMidFor = useCallback((s: string) => {
    startPoll.current?.(s);
    return closes.current.get(s)?.read() ?? null;
  }, []);

  const loadCompare = useCallback(
    (s: string, tf: Timeframe) => source.bars(s, tf, 500).then(cleanBars),
    [source],
  );
  const bars = liveBars ?? (chartBars.state === "ready" ? chartBars.value : []);

  const likelyNow = useRef<PriceRanges>(NO_RANGES);
  // When the last price came. The price itself is dropped once it is old, so its time is kept here.
  const quoteMs = useRef<{ symbol: string; at: number }>({ symbol: "", at: 0 });
  const newestQuote = Math.max(coreState?.quotes[symbol]?.time_ms ?? 0, publicQuote?.symbol.toUpperCase() === symbol.toUpperCase() ? publicQuote.updated_ms : 0);
  if (quoteMs.current.symbol !== symbol) quoteMs.current = { symbol, at: 0 };
  if (newestQuote > quoteMs.current.at) quoteMs.current.at = newestQuote;

  // Publish live chart candles to the on-device AI facade so opening Fast AI on /chart runs in <5 ms with zero HTTP fetch.
  useEffect(() => {
    publishActiveChartContext({
      symbol,
      timeframe,
      bars: bars.map((b) => ({
        time: b.time,
        open: b.open,
        high: b.high,
        low: b.low,
        close: b.close,
        volume: b.volume ?? 0,
      })),
      quoteMs: () => quoteMs.current.at || null,
      ranges: () => likelyNow.current,
    });
  }, [symbol, timeframe, bars]);
  useEffect(() => () => publishActiveChartContext(null), []);

  // Execute structured AI chart_actions (`draw_hline`, `draw_zone`, `clear_ai_drawings`) directly on the live chart.
  useEffect(() => {
    return subscribeAiChartActions(({ symbol: targetSym, actions }) => {
      if (!actions.length) return;
      const symKey = targetSym || symbol;
      const nowSec = Math.floor(Date.now() / 1000);
      let drawnCount = 0;
      let clearedOnly = false;
      handleShared((extra) => {
        const before = readDrawings(extra, symKey);
        let next = [...before];
        for (const act of actions) {
          if (act.type === "clear_ai_drawings") {
            next = next.filter((d) => !d.id.startsWith("ai-"));
            clearedOnly = true;
          } else if (act.type === "draw_hline" && Number.isFinite(act.price) && act.price > 0) {
            const id = act.id.startsWith("ai-") ? act.id : `ai-${act.id}`;
            next = next.filter((d) => d.id !== id);
            next.push({
              id,
              tool: "hline",
              color: act.color || "#D9A441",
              text: act.label,
              points: [{ time: nowSec, price: act.price }],
            });
            drawnCount += 1;
            clearedOnly = false;
          } else if (act.type === "draw_zone" && Number.isFinite(act.low) && Number.isFinite(act.high)) {
            const id = act.id.startsWith("ai-") ? act.id : `ai-${act.id}`;
            next = next.filter((d) => d.id !== id);
            next.push({
              id,
              tool: "rect",
              color: act.color || "#D9A441",
              text: act.label,
              points: [
                { time: nowSec - 86_400, price: act.high },
                { time: nowSec, price: act.low },
              ],
            });
            drawnCount += 1;
            clearedOnly = false;
          }
        }
        return writeDrawings(extra, symKey, before, next);
      });
      if (drawnCount > 0) {
        setTradeNotice(`AI drew ${drawnCount} line${drawnCount === 1 ? "" : "s"} on ${symKey}.`);
      } else if (clearedOnly) {
        setTradeNotice(`Cleared AI lines on ${symKey}.`);
      }
    });
  }, [symbol, handleShared]);

  const hasAiDrawings = useMemo(
    () => readDrawings(workspace.extra, symbol).some((d) => d.id.startsWith("ai-")),
    [workspace.extra, symbol],
  );

  // Phase 2: Multi-Chart Linked Workspace, Cmd/Ctrl+K Palette & Brand-Scoped Shareable Views
  const [layout, setLayout] = useState<ChartLayoutId>(() => keptCharts()?.layout ?? "1");
  // Set when the browser refused to open a chart window.
  const [popoutBlocked, setPopoutBlocked] = useState(false);
  const [linkSymbol, setLinkSymbol] = useState(() => keptCharts()?.linked ?? true);
  const [activePane, setActivePane] = useState(0);
  const [extraPanes, setExtraPanes] = useState<ExtraPane[]>(() => keptCharts()?.panes ?? [
    { symbol: "XAUUSD", timeframe: "H1" },
    { symbol: DEFAULT_MARKET, timeframe: "H1" },
    { symbol: "ETHUSD", timeframe: "H4" },
  ]);
  // Kept on this device: how many charts fit depends on its screen.
  useEffect(() => {
    try {
      window.localStorage.setItem(CHARTS_KEY, JSON.stringify({ layout, linked: linkSymbol, panes: extraPanes }));
    } catch {
      // Private windows may refuse. It then lasts until the page closes.
    }
  }, [layout, linkSymbol, extraPanes]);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [rightDock, setRightDock] = useState<"none" | "dom" | "scanner" | "analytics" | "ai">("none");
  const [sharedBanner, setSharedBanner] = useState<SharedChartSnapshot | null>(null);
  const [syncedCrosshairTime, setSyncedCrosshairTime] = useState<number | null>(null);
  const [replayCutoffTime, setReplayCutoffTime] = useState<number | null>(null);
  const syncChannelRef = useRef<BroadcastChannel | null>(null);

  useEffect(() => {
    if (typeof BroadcastChannel === "undefined") return;
    const ch = new BroadcastChannel("talyon-chart-sync");
    syncChannelRef.current = ch;
    ch.onmessage = (ev: MessageEvent) => {
      const msg = ev.data as { kind?: string; timeSec?: number | null } | null;
      if (msg?.kind === "crosshair") {
        setSyncedCrosshairTime(typeof msg.timeSec === "number" ? msg.timeSec : null);
      }
    };
    return () => {
      ch.close();
      syncChannelRef.current = null;
    };
  }, []);

  const handleCrosshairSync = useCallback((timeSec: number | null) => {
    setSyncedCrosshairTime(timeSec);
    try {
      syncChannelRef.current?.postMessage({ kind: "crosshair", timeSec });
    } catch {
      // Ignore BroadcastChannel errors in closed tabs
    }
  }, []);

  const handleCreateAlertAtPrice = useCallback(
    async (price: number) => {
      if (!user) {
        setTradeNotice("Sign in to save live price alerts across web & mobile.");
        return;
      }
      const digits = coreState?.specs[symbol]?.digits ?? fallbackDigits(bars.map((b) => b.close));
      const rounded = Number(price.toFixed(digits));
      try {
        await alertStoreFor(trading).save(draftAt(symbol, rounded));
        setTradeNotice(`Live price alert saved: ${symbol} @ ${formatPrice(rounded, digits)} (synced to web & mobile)`);
      } catch (e) {
        setTradeNotice(friendlyError(e));
      }
    },
    [user, coreState, symbol, bars, liveQuote, trading],
  );

  // Orders drawn on the chart. The request is saved before it is sent, as the
  // full ticket does, so one with no answer is asked about and never sent twice.
  const accountId = account?.id ?? null;
  const orderKey = intentKey(hub.brand, user?.id ?? 0, accountId ?? 0);
  const [, recheckIntent] = useState(0);
  const unanswered = connectedHere ? pendingIntent(orderKey) : undefined;
  const sendingOrder = useRef(false);
  const sendOrder = useCallback(
    async (intent: OrderIntentHeld): Promise<OrderOutcome> => {
      if (sendingOrder.current) return { state: "refused", words: "An order is already being sent." };
      sendingOrder.current = true;
      try {
        const outcome = await deliverOrder(orderKey, intent, (path, request) => trading.core(path, resultDecoder, "POST", request));
        setTradeNotice(outcome.words);
        return outcome;
      } finally {
        sendingOrder.current = false;
        recheckIntent((n) => n + 1);
        void refreshCore();
      }
    },
    [orderKey, trading, refreshCore],
  );
  const handlePlaceFromBox = useCallback(
    async (side: "buy" | "sell", entry: number, sl: number, tp: number) => {
      if (!coreState) {
        setTradeNotice("Connect an account to place orders.");
        return;
      }
      const spec = coreState.specs[symbol];
      const tpl =
        workspace.atmTemplates.find((t) => t.id === workspace.activeAtmId) ??
        DEFAULT_ATM_TEMPLATES[0]!;
      // Without the broker's own contract terms a lot size would be a guess.
      if (!spec) {
        setTradeNotice(`Your broker has not sent the contract details for ${symbol} yet. Nothing was placed.`);
        return;
      }
      const terms = {
        digits: spec.digits,
        point: spec.point,
        tickSize: spec.tick_size,
        tickValue: spec.tick_value,
        volumeMin: spec.volume_min,
        volumeStep: spec.volume_step,
        volumeMax: spec.volume_max,
      };
      if (!(terms.tickSize > 0 && terms.tickValue > 0 && coreState.equity > 0)) {
        setTradeNotice(`The size for ${symbol} cannot be worked out from your broker's details. Nothing was placed.`);
        return;
      }
      const plan = planAtmOrder(tpl, side, entry, sl, coreState.equity, terms, tp);
      if (!plan) {
        setTradeNotice("The stop is on the wrong side or too close. Nothing was placed.");
        return;
      }
      if (typeof plan === "string") {
        setTradeNotice(`${plan} Nothing was placed.`);
        return;
      }
      const legs = plan.legs;
      // The box sends at the market, whatever its entry line says.
      const real = account?.paper ? "pretend money" : coreState.account_mode === "demo" ? "practice money" : "real money";
      if (!window.confirm(`${side === "buy" ? "Buy" : "Sell"} ${plan.totalVolume.toFixed(2)} lots of ${symbol} now, at the market price, in ${legs.length} ${legs.length === 1 ? "order" : "orders"}? Stop ${sl.toFixed(terms.digits)}. ${account ? accountLabel(account) : `Account ${coreState.login}`}, ${real}.`)) {
        setTradeNotice("Nothing was sent.");
        return;
      }
      if (!(await sizeAgreed((path) => trading.core(path, unknownValue), symbol, plan.totalVolume))) {
        setTradeNotice("Nothing was sent.");
        return;
      }
      if (pendingIntent(orderKey)) {
        setTradeNotice("An earlier order has had no answer. Nothing new was sent.");
        return;
      }
      const command = (leg: (typeof legs)[number]) => ({
        type: "market",
        symbol,
        side,
        volume: leg.volume,
        sl: Number(sl.toFixed(terms.digits)),
        tp: Number(leg.tpPrice.toFixed(terms.digits)),
        comment: `atm:${tpl.id}:${leg.label}`,
      });
      const whole = `${plan.totalVolume.toFixed(2)} lots, ${tpl.name}`;
      if (legs.length > 1 && !sendingOrder.current) {
        // The parts are written down together first, so one that is missing is said when the page is opened again.
        const id = `web-atm-${crypto.randomUUID()}`;
        sendingOrder.current = true;
        try {
          const a = await trading.core("/orders/plan", planAnswerDecoder, "POST", { id, legs: legs.map((leg, i) => ({ id: `${id}-${i + 1}`, command: command(leg) })) });
          setTradeNotice(a.ok ? `Placed ${a.placed} of ${legs.length}, ${whole}.`
            : a.unknown ? `${a.placed} of ${legs.length} placed. Your broker has not answered for the next one yet. The rest were not sent.`
            : `${a.placed} of ${legs.length} placed. ${a.stopped ?? "The next was refused."} The rest were not sent.`);
          return;
        } catch (e) {
          // An engine from before this has sent nothing, and takes them one by one below.
          if (!(e instanceof HubError && e.status === 404)) {
            setTradeNotice(e instanceof HubError && e.status >= 400 && e.status < 500 && e.message !== "uncertain" ? friendlyError(e)
              : "No answer yet. Check your trades before trying again: any part that is missing is shown there.");
            return;
          }
        } finally {
          sendingOrder.current = false;
          void refreshCore();
        }
      }
      let placed = 0;
      for (const leg of legs) {
        const outcome = await sendOrder({
          kind: "order",
          endpoint: "/mutate",
          request: {
            client_mutation_id: `web-atm:${crypto.randomUUID()}`,
            command: command(leg),
          },
        });
        if (outcome.state !== "placed") {
          // The rest are not sent on top of one that was refused or is unknown.
          setTradeNotice(`${placed} of ${legs.length} placed. ${leg.label}: ${outcome.words} The rest were not sent.`);
          return;
        }
        placed++;
      }
      setTradeNotice(`Placed ${placed} of ${legs.length}, ${plan.totalVolume.toFixed(2)} lots, ${tpl.name}.`);
    },
    [coreState, account, symbol, workspace.atmTemplates, workspace.activeAtmId, orderKey, sendOrder, trading],
  );

  const [stopRuleList, setStopRuleList] = useState<StopRule[]>([]);
  const ruleLogin = connectedHere ? coreState?.login : undefined;
  useEffect(() => {
    setStopRuleList([]);
    if (!ruleLogin) return;
    let alive = true;
    let told = false;
    const load = () => void trading.core("/rulebook", unknownValue).then((b) => {
      if (alive) setStopRuleList(stopRules(b));
      told = false;
    }, () => {
      if (alive && !told) setTradeNotice("Your rules could not be read just now. Every order is still checked against them before it is sent.");
      told = true;
    });
    load();
    window.addEventListener("focus", load);
    const stop = desk.listen((name) => { if (name === "rulebook") load(); });
    return () => {
      alive = false;
      stop();
      window.removeEventListener("focus", load);
    };
  }, [ruleLogin, trading, desk]);
  // Only the account's own broker's candles say where price is likely to end up: without an engine there is no range here.
  const askEngine = useCallback((path: string) => trading.core(path, unknownValue), [trading]);
  const [likely, setLikely] = useState<PriceRanges>(NO_RANGES);
  useEffect(() => {
    setLikely(NO_RANGES);
    if (!connectedHere) return;
    let alive = true;
    const load = () => void askEngine(`/price-range?symbol=${encodeURIComponent(symbol)}`).then((a) => alive && setLikely(readRanges(a)), () => undefined);
    load();
    // It moves with each finished 15-minute candle.
    const again = window.setInterval(load, 5 * 60_000);
    return () => {
      alive = false;
      window.clearInterval(again);
    };
  }, [connectedHere, askEngine, symbol]);
  likelyNow.current = likely;
  const orders = useMemo<ChartOrders | undefined>(() => {
    const spec = coreState?.specs[symbol];
    if (!connectedHere || !coreState || !spec) return undefined;
    const { login, engine } = coreState;
    const broker = coreState.quotes[symbol];
    const mode = account?.paper ? "pretend money" : coreState.account_mode === "real" ? "real money" : coreState.account_mode === "demo" ? "practice money" : "check whether it is real money";
    return {
      terms: {
        digits: spec.digits, tickSize: spec.tick_size, tickValue: spec.tick_value,
        volumeMin: spec.volume_min, volumeStep: spec.volume_step, volumeMax: spec.volume_max,
      },
      quote: broker && broker.bid > 0 && broker.ask > 0 ? { bid: broker.bid, ask: broker.ask } : null,
      stopRule: stopRuleFor(stopRuleList, symbol),
      currency: coreState.currency,
      account: account ? `${accountLabel(account)}, ${mode}` : `Account ${login}, ${mode}`,
      fix: engine.armed || !engine.transport_up || unanswered ? null : { label: "Arm it", run: () => desk.open({ at: "arm" }) },
      blocked: unanswered?.kind === "trade"
          ? "A change to a trade has had no answer. Open Trades to check it."
          : !engine.transport_up
            ? "Your broker is not connected."
            : !engine.armed
              ? "Trading is not armed for this account."
              : null,
      waiting: unanswered?.kind === "order"
        ? `${String(unanswered.request.command.kind ?? unanswered.request.command.side ?? "order").replaceAll("_", " ")}, ${String(unanswered.request.command.volume ?? "")} lots, ${String(unanswered.request.command.symbol ?? "")}.`
        : null,
      send: async (command, atOnce = false) => {
        // Another tab may have switched accounts since this was drawn.
        const [now, status] = await Promise.all([refreshCore(), trading.call("/status", statusDecoder).catch(() => null)]);
        if (!now || !status) return { state: "refused", words: "Your account could not be checked, so nothing was sent." };
        if (now.login !== login || now.server !== coreState.server || status.account_id !== accountId)
          return { state: "refused", words: "The connected account has changed, so nothing was sent. Refresh the page." };
        if (pendingIntent(orderKey)) return { state: "refused", words: "An earlier order has had no answer. Nothing new was sent." };
        if (!(await sizeAgreed(askEngine, symbol, Number(command.volume), atOnce))) return { state: "refused", words: "Nothing was sent." };
        // The hub takes an order with no stop here only. The trader's own rules are checked on both.
        return sendOrder({ kind: "order", endpoint: command.sl === 0 ? "/one-click" : "/mutate", request: { client_mutation_id: `web-chart:${crypto.randomUUID()}`, command } });
      },
      ask: askEngine,
      check: async () => {
        const held = pendingIntent(orderKey);
        return held?.kind === "order" ? sendOrder(held) : { state: "refused", words: "Nothing is waiting." };
      },
    };
  }, [connectedHere, coreState, account, desk, symbol, accountId, unanswered, stopRuleList, refreshCore, trading, orderKey, sendOrder]);
  const [shareStatus, setShareStatus] = useState("");
  const [closedTrades, setClosedTrades] = useState<ClosedTradeMetricInput[]>([]);

  useEffect(() => {
    if (rightDock !== "analytics") return;
    let alive = true;
    void hub
      .call("/v1/me/journal?limit=120", unknownValue)
      .then((v) => {
        if (!alive) return;
        const obj = (v && typeof v === "object" ? v : {}) as Record<string, unknown>;
        const list = Array.isArray(obj.entries) ? obj.entries : [];
        const rows = list
          .filter((e): e is Record<string, unknown> => Boolean(e && typeof e === "object"))
          .filter((e) => typeof e.closed_ms === "number" && typeof e.profit === "number")
          .map((e): ClosedTradeMetricInput => ({
            id: Number(e.id ?? 0),
            symbol: String(e.symbol ?? ""),
            side: e.side === "sell" ? "sell" : "buy",
            openedMs: Number(e.opened_ms ?? e.closed_ms ?? 0),
            closedMs: Number(e.closed_ms ?? 0),
            profit: Number(e.profit ?? 0),
            lots: Number(e.lots ?? 0),
            openPrice: typeof e.open_price === "number" ? e.open_price : null,
            closePrice: typeof e.close_price === "number" ? e.close_price : null,
            stopLoss: typeof e.stop_loss === "number" ? e.stop_loss : null,
            takeProfit: typeof e.take_profit === "number" ? e.take_profit : null,
          }));
        setClosedTrades(rows);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [hub, rightDock]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Load brand-scoped shared view when opened via `/chart?view=<slug>`
  useEffect(() => {
    if (typeof window === "undefined") return;
    const slug = new URLSearchParams(window.location.search).get("view")?.trim();
    if (!slug) return;
    let alive = true;
    void fetchSharedChartView(hub, slug)
      .then((snap) => {
        if (!alive || !snap) return;
        setSharedBanner(snap);
        setSymbol(snap.view.symbol);
        setTimeframe(snap.view.timeframe);
        setWorkspace((prev) => {
          const exists = prev.views.some((v) => v.id === snap.view.id);
          const nextViews = exists ? prev.views : [snap.view, ...prev.views];
          return { ...prev, activeViewId: snap.view.id, views: nextViews };
        });
      })
      .catch(() => {
        if (alive) setShareStatus("Shared view not found or belongs to another brand.");
      });
    return () => {
      alive = false;
    };
  }, [hub]);

  const handlePrimarySymbolChange = useCallback(
    (nextSym: string) => {
      setSymbol(nextSym);
      if (linkSymbol) {
        setExtraPanes((prev) => prev.map((p) => ({ ...p, symbol: nextSym })));
      }
    },
    [linkSymbol],
  );

  const acceptSuggestion = useCallback(
    async (s: Suggestion) => {
      if (s.kind === "chart") {
        handlePrimarySymbolChange(s.symbol);
        setTimeframe(s.timeframe);
      } else if (s.kind === "alert") await alertStoreFor(trading).save(draftAt(s.symbol, s.price));
      else if (s.kind === "pine_script") {
        const scriptId = `pine-${s.title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || Date.now().toString(36)}`;
        handleSavePineScript({
          id: scriptId,
          title: s.title,
          source: s.source,
          inputs: {},
          enabled: true,
          overlay: s.overlay,
        });
      } else {
        const id = `d-${crypto.randomUUID()}`;
        const now = Math.floor(Date.now() / 1000);
        handleShared((extra) => applyToChart(extra, s, id, "#e0b25c", now) ?? extra);
      }
    },
    [handlePrimarySymbolChange, handleSavePineScript, handleShared, trading],
  );

  const handleShareCurrentView = useCallback(async () => {
    if (!user) {
      setShareStatus("Sign in to create shareable cloud links.");
      window.setTimeout(() => setShareStatus(""), 4000);
      return;
    }
    try {
      setShareStatus("Creating share link…");
      const activeView: SavedChartView = workspace.views.find((v) => v.id === workspace.activeViewId) ?? {
        id: `shared-${Date.now()}`,
        name: `${symbol} ${timeframe}`,
        symbol,
        timeframe,
        style: "candles",
        scaleMode: "linear",
        overlays: {
          ema20: true,
          ema50: false,
          ema200: false,
          sma20: false,
          bollinger: false,
          vwap: false,
          supertrend: false,
          levels: true,
        },
        oscPane: "none",
        volumeDock: "right",
        drawings: [],
        updatedMs: Date.now(),
      };
      const res = await shareChartView(hub, activeView.name, activeView);
      const fullUrl =
        typeof window !== "undefined" ? `${window.location.origin}${res.urlPath}` : res.urlPath;
      await navigator.clipboard?.writeText(fullUrl).catch(() => {});
      setShareStatus(`Share link copied: ${res.urlPath}`);
      window.setTimeout(() => setShareStatus(""), 5000);
    } catch (e) {
      setShareStatus(friendlyError(e));
    }
  }, [hub, symbol, timeframe, workspace.activeViewId, workspace.views]);

  const paletteItems = useMemo<PaletteItem[]>(() => {
    const items: PaletteItem[] = [];
    for (const s of symbols) {
      items.push({
        id: `sym-${s}`,
        category: "Symbol",
        title: s,
        subtitle: "Switch active chart symbol",
        onSelect: () => handlePrimarySymbolChange(s),
      });
    }
    const tfs: Timeframe[] = ["M1", "M5", "M15", "M30", "H1", "H4", "D1"];
    for (const tf of tfs) {
      items.push({
        id: `tf-${tf}`,
        category: "Timeframe",
        title: tf,
        subtitle: `Switch candles to ${tf}`,
        onSelect: () => setTimeframe(tf),
      });
    }
    for (const v of workspace.views) {
      items.push({
        id: `view-${v.id}`,
        category: "Saved View",
        title: v.name,
        subtitle: `${v.symbol} · ${v.timeframe}`,
        onSelect: () => {
          handlePrimarySymbolChange(v.symbol);
          setTimeframe(v.timeframe);
          void handleActivateView(v.id);
        },
      });
    }
    for (const atm of workspace.atmTemplates) {
      items.push({
        id: `atm-${atm.id}`,
        category: "ATM Preset",
        title: atm.name,
        subtitle: `${atm.legs.length} target leg(s)`,
        onSelect: () => void handleSelectAtm(atm.id),
      });
    }
    const layouts: { id: ChartLayoutId; label: string; keys: string }[] = [
      { id: "1", label: "Single Chart (1×1)", keys: "single full one" },
      { id: "2h", label: "2-Split Side-by-Side", keys: "two split horizontal" },
      { id: "2v", label: "2-Split Stacked", keys: "two split vertical" },
      { id: "1+2", label: "1+2 Desk Layout", keys: "three main side" },
      { id: "2x2", label: "2×2 Quad Charts", keys: "four quad grid multi" },
    ];
    for (const l of layouts) {
      items.push({
        id: `lay-${l.id}`,
        category: "Layout",
        title: l.label,
        keywords: l.keys,
        onSelect: () => setLayout(l.id),
      });
    }
    items.push({
      id: "act-share",
      category: "Action",
      title: "Copy Brand Shareable Chart Link",
      subtitle: "Creates /chart?view=<slug> for teammates in your brand",
      onSelect: () => void handleShareCurrentView(),
    });
    if (connectedHere) {
      items.push(
        {
          id: "act-be",
          category: "Action",
          title: "Move Winning Positions to Breakeven",
          onSelect: () => void handleBatchAction("be_winners"),
        },
        {
          id: "act-close-win",
          category: "Action",
          title: "Close all in profit",
          onSelect: () => void handleBatchAction("close_winners"),
        },
      );
    }
    return items;
  }, [
    symbols,
    workspace.views,
    workspace.atmTemplates,
    connectedHere,
    handlePrimarySymbolChange,
    handleActivateView,
    handleSelectAtm,
    handleShareCurrentView,
    handleBatchAction,
  ]);

  // A chart in a browser window of its own; where the browser refuses, say so
  // and offer the in-window layouts instead.
  const popOut = useCallback(
    (sym: string, tf: Timeframe) => {
      const digits = coreState?.specs[sym]?.digits;
      const outcome = openChartPopout({ symbol: sym, timeframe: tf, ...(digits === undefined ? {} : { digits }) });
      setPopoutBlocked(outcome === "blocked");
    },
    [coreState],
  );

  const extraCount = layout === "1" ? 0 : layout === "2h" || layout === "2v" ? 1 : layout === "1+2" ? 2 : 3;
  const gridClass =
    layout === "2h"
      ? "layout-2h"
      : layout === "2v"
        ? "layout-2v"
        : layout === "1+2"
          ? "layout-1-2"
          : "layout-2x2";

  const shelf = useMemo(() => readShelf(workspace.extra), [workspace.extra]);
  const chartScripts = useChartScripts({ hub, member: user?.id ?? null, own: workspace.pineScripts, shelf, symbol, timeframe, bars });
  useEffect(() => setPinePreview(null), [symbol, timeframe]);
  const pineOverlays = useMemo(
    () =>
      pinePreview && !workspace.pineScripts.some((p) => p.title === pinePreview.title)
        ? [...chartScripts.overlays, pinePreview]
        : chartScripts.overlays,
    [chartScripts.overlays, pinePreview, workspace.pineScripts],
  );
  const removeScript = (id: string) => {
    const onHub = hubScriptId(id);
    if (onHub === null) handleRemovePineScript(id);
    else void chartScripts.install(onHub, false).catch((e) => setTradeNotice(friendlyError(e)));
  };
  const addScript = async (id: string) => {
    const onHub = hubScriptId(id);
    if (onHub !== null) return chartScripts.install(onHub, true);
    const kept = shelf.find((p) => p.id === id);
    if (workspace.pineScripts.length >= 24) throw new Error("24 scripts are on the chart already. Remove one first.");
    if (kept) handleSavePineScript({ ...kept, enabled: true });
  };
  const editScript = (id: string) => {
    const onHub = hubScriptId(id);
    setScriptTab("editor");
    if (onHub === null) {
      setEditingPineScript([...workspace.pineScripts, ...shelf].find((p) => p.id === id) ?? null);
      return;
    }
    // A published script is changed by keeping a copy on the chart.
    void new Markup(hub).script(onHub).then(
      (d) => {
        if (d.source && d.script.language === "pine") setEditingPineScript({ id: `copy-${onHub}`, title: d.script.name, source: d.source, inputs: {}, enabled: true, overlay: true });
        // Not written in Pine: its own editor is on the Scripts page.
        else if (d.script.mine) navigate(`/scripts?edit=${onHub}`);
        else setTradeNotice("Its author keeps the code private, so it cannot be edited.");
      },
      (e) => setTradeNotice(friendlyError(e)),
    );
  };
  const setScriptInputs = (id: string, values: Record<string, unknown>) => {
    const onHub = hubScriptId(id);
    if (onHub !== null) return void chartScripts.setValues(onHub, values).catch((e) => setTradeNotice(friendlyError(e)));
    const own = workspace.pineScripts.find((p) => p.id === id);
    if (own) handleSavePineScript({ ...own, inputs: values });
  };

  // The member's alerts on this market, from the list every alert screen shares.
  const alertStore = alertStoreFor(trading);
  const allAlerts = useSyncExternalStore(alertStore.subscribe, alertStore.snapshot, alertStore.snapshot);
  useEffect(() => {
    if (signedIn && !alertStore.loaded) void alertStore.refresh().catch(() => {});
  }, [signedIn, alertStore]);
  const alertLines = useMemo(
    () =>
      signedIn
        ? allAlerts
            .filter((a) => sameMarket(a.symbol, symbol) && levelOf(a.trigger) !== null && (a.status === "watching" || a.status === "paused"))
            .map((a) => ({ id: a.id, price: levelOf(a.trigger)!, paused: a.status === "paused" }))
        : undefined,
    [allAlerts, signedIn, symbol],
  );
  const moveAlert = (id: string, price: number) => {
    const alert = allAlerts.find((a) => a.id === id);
    const digits = coreState?.specs[symbol]?.digits ?? fallbackDigits(bars.map((b) => b.close));
    if (alert) void alertStore.save(moved(alert, Number(price.toFixed(digits))), id).catch((e) => setTradeNotice(friendlyError(e)));
  };

  const layoutPanel = (
    <>
      <div className="uc-sheet-row" role="group" aria-label="Charts">
        <span className="uc-sheet-label">Charts</span>
        {LAYOUTS.map(([id, label]) => (
          <button key={id} type="button" className="uc-ind-pill" aria-pressed={layout === id} onClick={() => setLayout(id)}>{label}</button>
        ))}
      </div>
      <div className="uc-sheet-row">
        <span className="uc-sheet-label" aria-hidden="true" />
        {layout !== "1" && (
          <button type="button" className="uc-ind-pill" aria-pressed={linkSymbol} onClick={() => setLinkSymbol((v) => !v)}>Same market on every chart</button>
        )}
        <button type="button" className="uc-ind-pill" onClick={() => popOut(symbol, timeframe)}>Open in its own window ↗</button>
        <button type="button" className="uc-ind-pill" onClick={() => void handleShareCurrentView()}>Share this view</button>
        {shareStatus && <span className="uc-hint-line" role="status">{shareStatus}</span>}
      </div>
    </>
  );

  const primaryChart = (
    <UnifiedChart
      bars={bars}
      symbol={symbol}
      timeframe={timeframe}
      dark={dark}
      digits={coreState?.specs[symbol]?.digits}
      symbols={symbols}
      loadCompare={loadCompare}
      onSymbolChange={handlePrimarySymbolChange}
      onTimeframeChange={setTimeframe}
      pineOverlays={pineOverlays}
      pineScripts={workspace.pineScripts}
      onTogglePineScript={handleTogglePineScript}
      onEditPineScript={(sc) => editScript(sc.id)}
      onRemovePineScript={removeScript}
      installedScripts={chartScripts.installed}
      scriptRuns={chartScripts.runs}
      onScriptInputs={setScriptInputs}
      scripts={{ find: chartScripts.find, onAdd: addScript, onRemove: removeScript, onEdit: editScript, onDelete: handleDeletePineScript }}
      onOpenScripts={(tab) => {
        setEditingPineScript(null);
        setScriptTab(tab);
      }}
      layoutPanel={layoutPanel}
      alertLines={alertLines}
      onMoveAlert={moveAlert}
      onApplyPineScripts={handleApplyPineScripts}
      loading={bars.length === 0 && chartBars.state === "loading"}
      empty={bars.length > 0 || chartBars.state === "loading" ? null : { words: chartBars.state === "failed" ? `The candles for ${symbol} did not load.` : `There are no candles for ${symbol} on this timeframe.`, retry: reloadBars }}
      liveLabel={brokerPrices ? brokerLabel : publicQuote ? publicQuote.note || "Live market price" : undefined}
      liveQuote={liveQuote}
      likely={likely}
      liveTrades={liveTrades}
      atmTemplates={workspace.atmTemplates}
      activeAtmId={workspace.activeAtmId}
      onSelectAtm={handleSelectAtm}
      onModifyTradeLine={connectedHere ? handleModifyTradeLine : undefined}
      onCloseTrade={connectedHere ? handleCloseTrade : undefined}
      accountCurrency={coreState?.currency}
      tradePanel={connectedHere && coreState ? (
        <>
          <BalanceWarning api={trading} words={coreState.warning} refresh={refreshCore} />
          <UnfinishedOrders api={trading} orders={coreState.unfinished} refresh={refreshCore} />
          <MergedTrades api={trading} state={coreState} ready={coreState.engine.armed} refresh={refreshCore}
            report={(e) => setTradeNotice(friendlyError(e))} symbol={symbol} />
        </>
      ) : undefined}
      onBatchAction={connectedHere ? handleBatchAction : undefined}
      onPlaceFromBox={connectedHere ? (s, en, sl, tp) => void handlePlaceFromBox(s, en, sl, tp) : undefined}
      onCreateAlertAtPrice={user ? (p) => void handleCreateAlertAtPrice(p) : undefined}
      orders={orders}
      syncedTimeSec={syncedCrosshairTime}
      onCrosshairTimeChange={handleCrosshairSync}
      onReplayTimeChange={setReplayCutoffTime}
      tradeNotice={tradeNotice}
      savedViews={workspace.views}
      activeViewId={workspace.activeViewId}
      shared={workspaceReady ? workspace.extra : null}
      onShared={handleShared}
      viewsSyncing={viewsSyncing}
      onSaveView={handleSaveView}
      onDeleteView={handleDeleteView}
      onActivateView={handleActivateView}
      tradeHref="/orders/new"
      openScripts={askedScripts}
      pinePanel={
        <PineStudioDock
          hub={hub}
          symbol={symbol}
          timeframe={timeframe}
          bars={bars}
          defaultOpen
          savedScripts={workspace.pineScripts}
          editingScript={editingPineScript}
          onClearEditing={() => setEditingPineScript(null)}
          onOverlay={setPinePreview}
          startTab={scriptTab}
          onInstalled={() => void chartScripts.refresh().catch(() => {})}
          onSaveScript={handleSavePineScript}
          onToggleScript={handleTogglePineScript}
          onRemoveScript={handleRemovePineScript}
          onClearOverlays={handleClearPineScripts}
        />
      }
      orderflowPanel={
        orderflowOn ? (
          <OrderflowSection
            hub={hub}
            userId={user?.id ?? null}
            dark={dark}
            chartMidFor={chartMidFor}
          />
        ) : undefined
      }
    />
  );

  return (
    <section className="chart-workspace" aria-label="Full-screen chart terminal">
      {!user && (
        <div className="uc-shared-banner" role="status">
          <span>
            <strong>Free Anonymous Terminal</strong> — Live market candles, multi-chart layouts,
            scanner &amp; bar replay with zero sign-in.
          </span>
          <div className="uc-btn-group">
            {brand.registration === "open" && (
              <Link className="uc-chip uc-chip-primary" to="/create-account">
                Create free account
              </Link>
            )}
            <Link className="uc-chip" to="/sign-in">
              Sign in to sync &amp; connect MT5
            </Link>
          </div>
        </div>
      )}
      <div className="uc-workspace-strip" role="toolbar" aria-label="Chart side panels">
        <button
          type="button"
          className={`uc-chip${rightDock === "dom" ? " is-active" : ""}`}
          aria-pressed={rightDock === "dom"}
          title="Show or hide the price ladder"
          onClick={() => setRightDock((d) => (d === "dom" ? "none" : "dom"))}
        >
          Price ladder
        </button>
        <button
          type="button"
          className={`uc-chip${rightDock === "scanner" ? " is-active" : ""}`}
          aria-pressed={rightDock === "scanner"}
          title="Show or hide the market scanner"
          onClick={() => setRightDock((d) => (d === "scanner" ? "none" : "scanner"))}
        >
          Scanner
        </button>
        <button
          type="button"
          className="uc-chip uc-chip-primary"
          title="Press & talk or ask on-device local AI directly on this chart (Alt+A)"
          onClick={() => requestOpenFloatingAi({ startVoice: true })}
        >
          Talk to AI
        </button>
        {hasAiDrawings && (
          <button
            type="button"
            className="uc-chip"
            title="Remove all AI-drawn entry, SL/TP, and support/resistance lines from this chart"
            onClick={() => dispatchAiChartActions(symbol, [{ type: "clear_ai_drawings" }])}
          >
            Clear AI lines
          </button>
        )}
        {user && (
          <button
            type="button"
            className={`uc-chip${rightDock === "ai" ? " is-active" : ""}`}
            aria-pressed={rightDock === "ai"}
            title="Show or hide the chart AI side panel"
            onClick={() => setRightDock((d) => (d === "ai" ? "none" : "ai"))}
          >
            AI panel
          </button>
        )}
        <button
          type="button"
          className={`uc-chip${rightDock === "analytics" ? " is-active" : ""}`}
          aria-pressed={rightDock === "analytics"}
          title="Show or hide how your trades were filled"
          onClick={() => setRightDock((d) => (d === "analytics" ? "none" : "analytics"))}
        >
          Analytics
        </button>
      </div>

      {popoutBlocked && (
        <div className="uc-shared-banner" role="alert">
          <span>
            Your browser blocked the chart window. Allow pop-ups for this site and try again, or
            show the charts side by side here.
          </span>
          <div className="uc-btn-group">
            <button
              type="button"
              className="uc-chip uc-chip-primary"
              onClick={() => {
                setLayout("2h");
                setPopoutBlocked(false);
              }}
            >
              Show two charts here
            </button>
            <button type="button" className="uc-chip" onClick={() => setPopoutBlocked(false)}>
              Dismiss
            </button>
          </div>
        </div>
      )}

      {sharedBanner && (
        <div className="uc-shared-banner" role="status">
          <span>
            Viewing shared chart <strong>{sharedBanner.title}</strong> by {sharedBanner.ownerName}
          </span>
          <div className="uc-btn-group">
            <button
              type="button"
              className="uc-chip uc-chip-primary"
              onClick={() => {
                void handleSaveView(
                  {
                    ...sharedBanner.view,
                    id: `saved-${Date.now()}`,
                    updatedMs: Date.now(),
                  },
                  "create",
                );
                setSharedBanner(null);
              }}
            >
              Save to my views
            </button>
            <button type="button" className="uc-chip" onClick={() => setSharedBanner(null)}>
              Dismiss
            </button>
          </div>
        </div>
      )}

      <div className="uc-terminal-row">
        <div className="uc-terminal-main">
          {layout === "1" ? (
            primaryChart
          ) : (
            <div className={`uc-multi-grid ${gridClass}`}>
              <div
                className={`uc-pane-cell${activePane === 0 ? " is-active" : ""}`}
                onPointerDown={() => setActivePane(0)}
              >
                {primaryChart}
              </div>
              {extraPanes.slice(0, extraCount).map((pane, idx) => (
                <div
                  key={idx}
                  className={`uc-pane-cell${activePane === idx + 1 ? " is-active" : ""}`}
                  onPointerDown={() => setActivePane(idx + 1)}
                >
                  <div className="uc-pane-head">
                    <span>
                      {pane.symbol} · {pane.timeframe}
                    </span>
                    <button
                      type="button"
                      className="uc-pane-popout"
                      onClick={() => {
                        setExtraPanes((prev) => prev.map((p, i) => (i === idx ? { symbol, timeframe } : linkSymbol ? { ...p, symbol: pane.symbol } : p)));
                        setSymbol(pane.symbol);
                        setTimeframe(pane.timeframe);
                      }}
                    >
                      Make main
                    </button>
                    <button
                      type="button"
                      className="uc-pane-popout"
                      title="Open this chart in a window of its own"
                      onClick={() => popOut(pane.symbol, pane.timeframe)}
                    >
                      Pop out ↗
                    </button>
                  </div>
                  <SecondaryChartPane
                    source={source}
                    symbol={pane.symbol}
                    timeframe={pane.timeframe}
                    digits={coreState?.specs[pane.symbol]?.digits}
                    symbols={symbols}
                    dark={dark}
                    syncedTimeSec={syncedCrosshairTime}
                    onCrosshairTimeChange={handleCrosshairSync}
                    replayCutoffTime={replayCutoffTime}
                    onSymbolChange={(nextSym) => {
                      if (linkSymbol) {
                        handlePrimarySymbolChange(nextSym);
                      } else {
                        setExtraPanes((prev) =>
                          prev.map((p, i) => (i === idx ? { ...p, symbol: nextSym } : p)),
                        );
                      }
                    }}
                    onTimeframeChange={(nextTf) =>
                      setExtraPanes((prev) =>
                        prev.map((p, i) => (i === idx ? { ...p, timeframe: nextTf } : p)),
                      )
                    }
                  />
                </div>
              ))}
            </div>
          )}
        </div>

        {rightDock === "dom" && (
          <PriceLadder
            symbol={symbol}
            bars={bars}
            liveQuote={liveQuote}
            liveTrades={liveTrades}
            onClose={() => setRightDock("none")}
          />
        )}

        {rightDock === "scanner" && (
          <ScannerDock
            source={source}
            symbols={symbols}
            timeframe={timeframe}
            activeSymbol={symbol}
            onSelectSymbol={handlePrimarySymbolChange}
            onClose={() => setRightDock("none")}
          />
        )}

        {rightDock === "ai" && user && (
          <ComputerDock
            hub={hub}
            symbols={symbols}
            price={(s, v) => formatPrice(v, coreState?.specs[s]?.digits ?? fallbackDigits([v]))}
            context={() => chartContext(symbol, timeframe, bars, workspace.extra)}
            onSuggestion={acceptSuggestion}
            onClose={() => setRightDock("none")}
          />
        )}

        {rightDock === "analytics" && (
          <ExecutionAnalytics trades={closedTrades} onClose={() => setRightDock("none")} />
        )}
      </div>

      <CommandPalette open={paletteOpen} items={paletteItems} onClose={() => setPaletteOpen(false)} />
    </section>
  );
}
