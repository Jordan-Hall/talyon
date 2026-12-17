// True full-screen Chart Terminal workspace (mobile-first & desktop parity).
// Uses the exact same full-screen canvas + Pine Script Studio + Cloud Saved Views
// + ATM Strategy Execution + Drag SL/TP whether viewing reference feeds or live MT5.

import { DEFAULT_MARKET, DEFAULT_MARKETS } from "../trading/markets";
import { groupResultWords, runGroup } from "../trading/groups";
import { MergedTrades } from "../trading/MergedTrades";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import type { Hub } from "../api/hub";
import { liveQuote as livePublicQuote } from "../api/anonPaper";
import { subscribePublicTicks, type PaperSymbolQuote } from "../api/paper";
import { array, unknownValue } from "../api/decode";
import { friendlyError } from "../api/http";
import { Link } from "../app/router";
import { useApp, useSwitch } from "../app/context";
import { useDark } from "../app/theme";
import type { Bar } from "../api/types";
import { cleanBars, type BarSource, type Timeframe } from "../chart/bars";
import { evalFormulaBars, formulaSymbols, isFormulaExpression, parseFormula } from "../chart/formula";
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
import { AlertsApi, draftAt } from "../trading/alert-rules";
import { ExecutionAnalytics } from "../chart/ExecutionAnalytics";
import type { ClosedTradeMetricInput } from "../chart/analytics-calc";
import { PineStudioDock } from "../pine/PineStudio";
import { useLoad } from "../ui/ui";
import {
  Trading,
  barDecoder,
  quoteDecoder,
  resultDecoder,
  reviewedTrade,
  stateDecoder,
  statusDecoder,
  type CoreState,
} from "../api/trading";
import { watchMarkupStream } from "../api/markup-stream";
import { pollChartClose } from "../orderflow/feed";
import { OrderflowSection } from "../orderflow/OrderflowView";

/** The hub as a bar source: `GET /v1/market/bars`. */
export function hubBars(hub: Hub): BarSource {
  return {
    bars: (symbol, timeframe, count) => hub.bars(symbol, timeframe, count),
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
  const { hub, user } = useApp();
  const dark = useDark();
  const source = useMemo(() => (user ? hubBars(hub) : publicHubBars(hub)), [hub, user]);
  const trading = useMemo(() => new Trading(hub), [hub, hub.session.reviewContext]);
  const [connection] = useLoad(
    () => (user ? trading.call("/status", statusDecoder) : Promise.resolve({ connected: false })),
    [trading, user],
  );
  const [channels] = useLoad(
    () => (user ? hub.channels() : Promise.resolve([])),
    [hub, user],
  );
  const connectedHere = Boolean(user) && connection.state === "ready" && connection.value.connected;

  const [coreState, setCoreState] = useState<CoreState | null>(null);
  const [publicQuote, setPublicQuote] = useState<PaperSymbolQuote | null>(null);
  const [liveBars, setLiveBars] = useState<Bar[] | null>(null);
  const [tradeNotice, setTradeNotice] = useState("");

  const refreshCore = useCallback(async () => {
    if (!connectedHere) return null;
    try {
      const st = await trading.core("/state", stateDecoder);
      setCoreState(st);
      return st;
    } catch {
      return null;
    }
  }, [connectedHere, trading]);

  const brokerSymbols = useMemo(
    () => (coreState ? Object.keys(coreState.specs) : []),
    [coreState],
  );
  const brokerLabel = coreState ? `MT5 · ${coreState.login}` : connectedHere ? "MT5 Live" : "";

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
  const [pineOverlays, setPineOverlays] = useState<PineVisualOverlay[]>([]);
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
        return { ...cur, pineScripts: nextScripts.slice(0, 24) };
      };
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );

  const handleApplyPineScripts = useCallback(
    (scripts: SavedPineChartScript[]) => {
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => ({
        ...cur,
        pineScripts: scripts.slice(0, 24),
      });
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

  const handleRemovePineScript = useCallback(
    (id: string) => {
      const apply = (cur: ChartWorkspaceState): ChartWorkspaceState => ({
        ...cur,
        pineScripts: cur.pineScripts.filter((p) => p.id !== id),
      });
      persistWorkspace(apply(workspace), apply);
    },
    [persistWorkspace, workspace],
  );

  const handleClearPineScripts = useCallback(() => {
    setPineOverlays([]);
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
      connectedHere
        ? trading
            .core(
              `/bars?symbol=${encodeURIComponent(sym)}&tf=${timeframe}&count=500`,
              array(barDecoder),
            )
            .then(cleanBars)
            .catch(() => source.bars(sym, timeframe, 500).then(cleanBars))
        : source.bars(sym, timeframe, 500).then(cleanBars),
    [connectedHere, trading, source, timeframe],
  );

  const [chartBars] = useLoad(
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
  }, [symbol, timeframe]);

  // Free real-time tick-by-tick SSE stream when not attached to a personal MT5 session:
  // updates Bid/Ask and the forming candlestick instantaneously just like live broker trading.
  useEffect(() => {
    if (connectedHere || typeof EventSource === "undefined") return;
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
  }, [connectedHere, symbol, timeframe, chartBars]);

  // Live SSE streaming when MT5 is connected: real-time ticks update the forming candle & bid/ask immediately!
  useEffect(() => {
    if (!connectedHere) {
      setCoreState(null);
      return;
    }
    const controller = new AbortController();
    let retryTimer: ReturnType<typeof setTimeout>;
    let failures = 0;

    const runStream = async () => {
      try {
        await refreshCore();
        await trading.events(controller.signal, (name, data) => {
          if (controller.signal.aborted) return;
          failures = 0;
          if (name === "tick") {
            const q = quoteDecoder(data, "tick");
            setCoreState((old) =>
              old && (old.quotes[q.symbol]?.time_ms ?? 0) <= q.time_ms
                ? { ...old, quotes: { ...old.quotes, [q.symbol]: q } }
                : old,
            );
            if (q.symbol.toUpperCase() === symbol.toUpperCase() && q.bid > 0) {
              const bucket = Math.floor(q.time_ms / 1000 / TF_SEC[timeframe]) * TF_SEC[timeframe];
              setLiveBars((prev) => {
                const base = prev ?? (chartBars.state === "ready" ? chartBars.value : []);
                if (base.length === 0) return prev;
                const last = base[base.length - 1]!;
                if (bucket > last.time) {
                  return [
                    ...base.slice(-499),
                    { time: bucket, open: q.bid, high: q.bid, low: q.bid, close: q.bid },
                  ];
                }
                const nextLast: Bar = {
                  ...last,
                  high: Math.max(last.high, q.bid),
                  low: Math.min(last.low, q.bid),
                  close: q.bid,
                };
                return [...base.slice(0, -1), nextLast];
              });
            }
          } else if (["snapshot", "mutation", "lease", "transport"].includes(name)) {
            void refreshCore();
          }
        });
      } catch {
        if (!controller.signal.aborted) failures++;
      }
      if (!controller.signal.aborted) {
        retryTimer = setTimeout(() => void runStream(), Math.min(12_000, 1200 * 2 ** failures));
      }
    };
    void runStream();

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
      controller.abort();
      clearTimeout(retryTimer);
      clearInterval(syncBars);
    };
  }, [connectedHere, trading, symbol, timeframe, refreshCore, chartBars]);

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

  const handlePlaceFromBox = useCallback(
    async (side: "buy" | "sell", entry: number, sl: number, tp: number) => {
      if (!coreState) {
        setTradeNotice("Connect an MT5 account on /trade to execute live orders.");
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
      const legs = plan.legs;
      let placed = 0;
      try {
        for (const leg of legs) {
          const res = await trading.core("/mutate", resultDecoder, "POST", {
            client_mutation_id: `web-atm:${crypto.randomUUID()}`,
            command: {
              type: "market",
              symbol,
              side,
              volume: leg.volume,
              sl: Number(sl.toFixed(terms.digits)),
              tp: Number(leg.tpPrice.toFixed(terms.digits)),
              comment: `atm:${tpl.id}:${leg.label}`,
            },
          });
          if (res.ok) placed++;
          else setTradeNotice(`Refused (${leg.label}): ${res.error || "broker rejected"}`);
        }
        if (placed > 0) {
          setTradeNotice(
            `Placed ${placed} ATM leg(s) · ${tpl.name} (${plan.totalVolume.toFixed(2)} lots)`,
          );
          await refreshCore();
        }
      } catch (e) {
        setTradeNotice(friendlyError(e));
      }
    },
    [coreState, symbol, workspace.atmTemplates, workspace.activeAtmId, trading, refreshCore],
  );

  // Order flow lines up with this chart's own prices (each market's newest 1-minute close).
  const orderflowOn = useSwitch("orderflow");
  const startPoll = useRef<((s: string) => void) | null>(null);
  const closes = useRef<Map<string, ReturnType<typeof pollChartClose>>>(new Map());
  useEffect(() => {
    if (!orderflowOn || connection.state === "loading") return;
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
  }, [hub, orderflowOn, connection.state]);
  const chartMidFor = useCallback((s: string) => {
    startPoll.current?.(s);
    return closes.current.get(s)?.read() ?? null;
  }, []);

  const loadCompare = useCallback(
    (s: string, tf: Timeframe) => source.bars(s, tf, 500).then(cleanBars),
    [source],
  );
  const bars = liveBars ?? (chartBars.state === "ready" ? chartBars.value : []);

  // Phase 2: Multi-Chart Linked Workspace, Cmd/Ctrl+K Palette & Brand-Scoped Shareable Views
  const [layout, setLayout] = useState<ChartLayoutId>("1");
  const [layoutMenuOpen, setLayoutMenuOpen] = useState(false);
  // Set when the browser refused to open a chart window.
  const [popoutBlocked, setPopoutBlocked] = useState(false);
  const [linkSymbol, setLinkSymbol] = useState(true);
  const [activePane, setActivePane] = useState(0);
  const [extraPanes, setExtraPanes] = useState<{ symbol: string; timeframe: Timeframe }[]>([
    { symbol: DEFAULT_MARKET, timeframe: "H1" },
    { symbol: DEFAULT_MARKET, timeframe: "H4" },
    { symbol: "BTCUSD", timeframe: "M15" },
  ]);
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
        await new AlertsApi(trading).create(draftAt(symbol, rounded));
        setTradeNotice(`Live price alert saved: ${symbol} @ ${formatPrice(rounded, digits)} (synced to web & mobile)`);
      } catch (e) {
        setTradeNotice(friendlyError(e));
      }
    },
    [user, coreState, symbol, bars, liveQuote, trading],
  );

  const handleQuickOrderAtPrice = useCallback(
    async (side: "buy" | "sell", kind: "limit" | "stop", price: number) => {
      if (!coreState) return;
      const spec = coreState.specs[symbol];
      const digits = spec?.digits ?? fallbackDigits(bars.map((b) => b.close));
      const rounded = Number(price.toFixed(digits));
      const volume = Math.max(spec?.volume_min ?? 0.01, 0.01);
      const orderKind = `${side}_${kind}`;
      try {
        const res = await trading.core("/mutate", resultDecoder, "POST", {
          client_mutation_id: `web-axis:${crypto.randomUUID()}`,
          command: {
            type: "pending",
            symbol,
            kind: orderKind,
            price: rounded,
            volume,
            sl: 0,
            tp: 0,
            comment: "chart-axis",
          },
        });
        setTradeNotice(
          res.ok
            ? `Placed ${side.toUpperCase()} ${kind.toUpperCase()} ${volume.toFixed(2)} lots @ ${formatPrice(rounded, digits)}`
            : `Refused: ${res.error || "broker rejected order"}`,
        );
        await refreshCore();
      } catch (e) {
        setTradeNotice(friendlyError(e));
      }
    },
    [coreState, symbol, bars, trading, refreshCore],
  );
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
      } else if (s.kind === "alert") await new AlertsApi(trading).create(draftAt(s.symbol, s.price));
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

  useEffect(() => {
    let alive = true;
    const active = workspace.pineScripts.filter((p) => p.enabled);
    if (active.length === 0 || bars.length < 2) {
      if (active.length === 0) setPineOverlays([]);
      return;
    }
    const barPayload = bars.map((b) => ({
      time: b.time,
      open: b.open,
      high: b.high,
      low: b.low,
      close: b.close,
      volume: "volume" in b && typeof (b as { volume?: unknown }).volume === "number" ? (b as { volume: number }).volume : 0,
    }));
    void Promise.all(
      active.map(async (sc): Promise<PineVisualOverlay | null> => {
        try {
          const chart = (await hub.call(
            "/v1/pine/run",
            (v) => v as Record<string, unknown>,
            {
              method: "POST",
              body: {
                source: sc.source,
                symbol,
                tf: timeframe,
                bars: barPayload,
                inputs: sc.inputs ?? {},
              },
            },
          )) as Record<string, unknown>;
          if (chart.error) return null;
          return {
            title: String(chart.title ?? sc.title),
            overlay: chart.overlay !== false,
            plots: Array.isArray(chart.plots) ? (chart.plots as PineVisualOverlay["plots"]) : [],
            shapes: Array.isArray(chart.shapes) ? (chart.shapes as PineVisualOverlay["shapes"]) : [],
            hlines: Array.isArray(chart.hlines) ? (chart.hlines as PineVisualOverlay["hlines"]) : [],
            bgcolors: Array.isArray(chart.bgcolors) ? (chart.bgcolors as PineVisualOverlay["bgcolors"]) : [],
            barcolors: Array.isArray(chart.barcolors) ? (chart.barcolors as PineVisualOverlay["barcolors"]) : [],
            lines: Array.isArray(chart.lines) ? (chart.lines as PineVisualOverlay["lines"]) : [],
            boxes: Array.isArray(chart.boxes) ? (chart.boxes as PineVisualOverlay["boxes"]) : [],
            labels: Array.isArray(chart.labels) ? (chart.labels as PineVisualOverlay["labels"]) : [],
          };
        } catch {
          return null;
        }
      }),
    ).then((results) => {
      if (alive) {
        setPineOverlays(results.filter((r): r is PineVisualOverlay => r !== null));
      }
    });
    return () => {
      alive = false;
    };
  }, [hub, workspace.pineScripts, symbol, timeframe, bars]);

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
      onEditPineScript={setEditingPineScript}
      onRemovePineScript={handleRemovePineScript}
      onApplyPineScripts={handleApplyPineScripts}
      loading={bars.length === 0 && chartBars.state === "loading"}
      liveLabel={connectedHere ? brokerLabel || "MT5 Live" : publicQuote ? publicQuote.note || "Live market price" : undefined}
      liveQuote={liveQuote}
      liveTrades={liveTrades}
      atmTemplates={workspace.atmTemplates}
      activeAtmId={workspace.activeAtmId}
      onSelectAtm={handleSelectAtm}
      onModifyTradeLine={connectedHere ? handleModifyTradeLine : undefined}
      onCloseTrade={connectedHere ? handleCloseTrade : undefined}
      accountCurrency={coreState?.currency}
      tradePanel={connectedHere && coreState ? (
        <MergedTrades api={trading} state={coreState} ready={coreState.engine.armed} refresh={refreshCore}
          report={(e) => setTradeNotice(friendlyError(e))} symbol={symbol} />
      ) : undefined}
      onBatchAction={connectedHere ? handleBatchAction : undefined}
      onPlaceFromBox={connectedHere ? (s, en, sl, tp) => void handlePlaceFromBox(s, en, sl, tp) : undefined}
      onCreateAlertAtPrice={user ? (p) => void handleCreateAlertAtPrice(p) : undefined}
      onQuickOrderAtPrice={connectedHere ? (s, k, p) => void handleQuickOrderAtPrice(s, k, p) : undefined}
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
      tradeHref="/trade"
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
          onOverlay={(ov) =>
            setPineOverlays((prev) => {
              const idx = prev.findIndex((p) => p.title === ov.title);
              if (idx >= 0) {
                const next = [...prev];
                next[idx] = ov;
                return next;
              }
              return [...prev, ov];
            })
          }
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
            <Link className="uc-chip uc-chip-primary" to="/create-account">
              Create free account
            </Link>
            <Link className="uc-chip" to="/sign-in">
              Sign in to sync &amp; connect MT5
            </Link>
          </div>
        </div>
      )}
      <div className="uc-workspace-strip" role="toolbar" aria-label="Workspace layout and quick actions">
        <button
          type="button"
          className="uc-chip"
          title="Open Command Palette (Ctrl+K / Cmd+K)"
          onClick={() => setPaletteOpen(true)}
        >
          ⌘K Search
        </button>
        <button
          type="button"
          className="uc-chip uc-chip-primary"
          title="Open this chart in a window of its own"
          onClick={() => popOut(symbol, timeframe)}
        >
          Pop out ↗
        </button>
        <button
          type="button"
          className={`uc-chip${layout !== "1" ? " is-active" : ""}`}
          aria-haspopup="menu"
          aria-expanded={layoutMenuOpen}
          aria-controls="uc-layout-menu"
          title="Show more than one chart inside this window"
          onClick={() => setLayoutMenuOpen((v) => !v)}
        >
          Layout{layout !== "1" ? `: ${LAYOUTS.find(([id]) => id === layout)?.[1] ?? ""}` : ""} ▾
        </button>
        {layout !== "1" && (
          <button
            type="button"
            className={`uc-chip${linkSymbol ? " is-active" : ""}`}
            aria-pressed={linkSymbol}
            title="Sync symbol across all panes"
            onClick={() => setLinkSymbol((v) => !v)}
          >
            {linkSymbol ? "🔗 Symbol Linked" : "Unlinked"}
          </button>
        )}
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
          title="Toggle Live Multi-Market Confluence Scanner"
          onClick={() => setRightDock((d) => (d === "scanner" ? "none" : "scanner"))}
        >
          Scanner
        </button>
        {user && (
          <button
            type="button"
            className={`uc-chip${rightDock === "ai" ? " is-active" : ""}`}
            aria-pressed={rightDock === "ai"}
            title="Ask the AI on your own computer about this chart"
            onClick={() => setRightDock((d) => (d === "ai" ? "none" : "ai"))}
          >
            Ask AI
          </button>
        )}
        <button
          type="button"
          className={`uc-chip${rightDock === "analytics" ? " is-active" : ""}`}
          aria-pressed={rightDock === "analytics"}
          title="Toggle Execution Quality & Session Heatmap"
          onClick={() => setRightDock((d) => (d === "analytics" ? "none" : "analytics"))}
        >
          Analytics
        </button>
        <button
          type="button"
          className="uc-chip"
          title="Create a brand-scoped shareable chart link"
          onClick={() => void handleShareCurrentView()}
        >
          ↗ Share View
        </button>
        {shareStatus && <span className="uc-trade-notice">{shareStatus}</span>}
      </div>

      {layoutMenuOpen && (
        <div
          id="uc-layout-menu"
          className="uc-workspace-strip uc-layout-menu"
          role="menu"
          aria-label="Charts inside this window"
          onKeyDown={(e) => {
            if (e.key === "Escape") setLayoutMenuOpen(false);
          }}
        >
          {LAYOUTS.map(([id, label]) => (
            <button
              key={id}
              type="button"
              role="menuitemradio"
              aria-checked={layout === id}
              className={`uc-chip${layout === id ? " is-active" : ""}`}
              onClick={() => {
                setLayout(id);
                setLayoutMenuOpen(false);
              }}
            >
              {label}
            </button>
          ))}
          <span className="uc-layout-hint">Pop out gives each chart its own window.</span>
        </div>
      )}

      {popoutBlocked && (
        <div className="uc-shared-banner" role="alert">
          <span>
            Your browser blocked the chart window. Allow pop-ups for this site and press Pop out again, or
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
